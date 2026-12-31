//! Records through WASAPI, by way of cpal.
use crate::{
    audio::Collector,
    recorder::{collect, Ready},
    session::{MicEvent, OnMic},
};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, Error, ErrorKind, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use niwcast_feature::Result;
use std::{
    sync::{
        mpsc::{Receiver, Sender},
        Arc, Mutex,
    },
    time::Duration,
};
use windows::{
    core::{w, HSTRING},
    Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
};

/// Pairs of id and name.
pub fn microphones() -> Vec<(String, String)> {
    let Ok(devices) = cpal::default_host().input_devices() else { return vec![] };
    devices.filter_map(|d| Some((d.id().ok()?.to_string(), d.description().ok()?.name().to_owned()))).collect()
}

/// Whether Windows' privacy settings keep the microphone from desktop programs. Reads three switches and never
/// opens a microphone: access on this device, for apps, and for desktop apps.
pub fn is_blocked() -> bool {
    const MICROPHONE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    let is_off = |root, key: &str| {
        let mut value = [0u16; 16];
        let mut size = std::mem::size_of_val(&value) as u32;
        // SAFETY: the size given is that of the buffer.
        let read = unsafe {
            RegGetValueW(root, &HSTRING::from(key), w!("Value"), RRF_RT_REG_SZ, None, Some(value.as_mut_ptr().cast()), Some(&mut size))
        };
        read.is_ok() && String::from_utf16_lossy(&value).trim_end_matches('\0').eq_ignore_ascii_case("deny")
    };
    is_off(HKEY_LOCAL_MACHINE, MICROPHONE)
        || is_off(HKEY_CURRENT_USER, MICROPHONE)
        || is_off(HKEY_CURRENT_USER, &format!(r"{MICROPHONE}\NonPackaged"))
}

fn explain(e: &Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => {
            "Windows blocks the microphone. Allow desktop apps under Settings > Privacy & security > Microphone.".into()
        }
        ErrorKind::DeviceNotAvailable => "No microphone is available.".into(),
        ErrorKind::DeviceBusy => "Another program is using this microphone on its own.".into(),
        _ => "Couldn't start recording from this microphone.".into(),
    }
}

/// Records until `stopped` hears something or loses its sender.
pub fn record(id: &str, on_event: OnMic, ready: &Sender<Result<Ready>>, stopped: &Receiver<()>) {
    match open(id, on_event) {
        Ok((stream, state)) => {
            if ready.send(Ok(state)).is_ok() {
                let _ = stopped.recv();
            }
            drop(stream); // Closes the microphone, and Windows' "in use" sign with it.
        }
        Err(e) => {
            let _ = ready.send(Err(e));
        }
    }
}

fn open(id: &str, on_event: OnMic) -> Result<(Stream, Ready)> {
    let host = cpal::default_host();
    // A chosen microphone that is unplugged falls back to the default one.
    let device = id
        .parse()
        .ok()
        .and_then(|id| host.device_by_id(&id))
        .or_else(|| host.default_input_device())
        .ok_or("No microphone is available.")?;
    let config = device.default_input_config().map_err(|e| explain(&e))?;
    let format = config.sample_format();
    let config: StreamConfig = config.into();
    let shared = Arc::new(Mutex::new(Collector::new(config.sample_rate as usize)));
    let build = match format {
        SampleFormat::F32 => stream::<f32>,
        SampleFormat::I16 => stream::<i16>,
        SampleFormat::I32 => stream::<i32>,
        SampleFormat::I24 => stream::<cpal::I24>,
        SampleFormat::U8 => stream::<u8>,
        _ => return Err("This microphone uses a sound format that isn't supported.".into()),
    };
    let stream = build(&device, config, shared.clone(), on_event).map_err(|e| explain(&e))?;
    stream.play().map_err(|e| explain(&e))?;
    let bluetooth = device.id().is_ok_and(|id| super::sound::is_bluetooth(id.id()));
    Ok((stream, Ready { shared, bluetooth }))
}

fn stream<T: SizedSample>(
    device: &Device,
    config: StreamConfig,
    shared: Arc<Mutex<Collector>>,
    on_event: OnMic,
) -> std::result::Result<Stream, Error>
where
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let on_error = on_event.clone();
    let mut samples: Vec<f32> = vec![];
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            samples.clear();
            samples.extend(data.iter().map(|s| f32::from_sample(*s)));
            collect(&shared, &samples, channels, &on_event);
        },
        move |e| {
            // The others repair themselves. After these no more sound comes, so use what there is.
            if matches!(
                e.kind(),
                ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::PermissionDenied
            ) {
                on_error(MicEvent::Ended);
            }
        },
        Some(Duration::from_secs(5)),
    )
}
