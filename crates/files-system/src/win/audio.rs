//! Volume and mute of the default speakers and microphone.

use super::on_free_thread;
use crate::ops::Volume;
use niwcast_feature::Result;
use windows::core::Error;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

fn with_device<T: Send>(
    microphone: bool,
    work: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T> + Send,
) -> Result<T> {
    on_free_thread(|| {
        let missing = if microphone { "No microphone was found." } else { "No sound output was found." };
        // SAFETY: plain COM calls on an initialised thread.
        let device: IAudioEndpointVolume = unsafe {
            let all: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.message())?;
            let (flow, role) = if microphone { (eCapture, eCommunications) } else { (eRender, eConsole) };
            let device = all.GetDefaultAudioEndpoint(flow, role).map_err(|_| missing.to_owned())?;
            device.Activate(CLSCTX_ALL, None).map_err(|e| e.message())?
        };
        work(&device).map_err(|e: Error| format!("The volume couldn't be changed: {}", e.message()))
    })
}

pub fn volume() -> Result<Volume> {
    // SAFETY: as in with_device, here and below.
    with_device(false, |d| unsafe {
        Ok(Volume { level: d.GetMasterVolumeLevelScalar()?, muted: d.GetMute()?.as_bool() })
    })
}

/// Choosing a level also ends mute, or nothing would be heard.
pub fn set_volume(level: f32) -> Result {
    let level = level.clamp(0.0, 1.0);
    with_device(false, |d| unsafe {
        d.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
        if level > 0.0 {
            d.SetMute(false, std::ptr::null())?;
        }
        Ok(())
    })
}

/// Returns whether it is muted now.
pub fn toggle_mute(microphone: bool) -> Result<bool> {
    with_device(microphone, |d| unsafe {
        let mute = !d.GetMute()?.as_bool();
        d.SetMute(mute, std::ptr::null())?;
        Ok(mute)
    })
}
