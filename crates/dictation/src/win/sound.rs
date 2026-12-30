//! The speakers' volume, the cues, and whether a device is a Bluetooth one.
use crate::{ducker::Volume, session::Cue};
use niwcast_feature::Result;
use windows::{
    core::{GUID, HSTRING, PCWSTR},
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{
            eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
            PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
        },
    },
};

/// COM for as long as this lives, on this thread only.
struct Com(bool);
impl Com {
    fn new() -> Self {
        // SAFETY: matched by the `CoUninitialize` below when it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs with the successful initialisation in `new`, on the same thread.
            unsafe { CoUninitialize() }
        }
    }
}

fn devices() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialised by the callers.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Make and use it on one thread.
pub struct Speakers {
    // Fields drop in this order: the interface must go before COM does.
    devices: Option<IMMDeviceEnumerator>,
    _com: Com,
}

impl Speakers {
    pub fn new() -> Self {
        let com = Com::new();
        Self { devices: devices().ok(), _com: com }
    }

    fn volume(&self, device: &str) -> Option<IAudioEndpointVolume> {
        // SAFETY: the id is a valid string for the length of the call.
        unsafe {
            let device: IMMDevice = self.devices.as_ref()?.GetDevice(&HSTRING::from(device)).ok()?;
            device.Activate(CLSCTX_ALL, None).ok()
        }
    }
}

impl Volume for Speakers {
    fn device(&self) -> Option<String> {
        // SAFETY: Windows allocates the id and expects it to be freed once.
        unsafe {
            let id = self.devices.as_ref()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.GetId().ok()?;
            let text = id.to_string().ok();
            CoTaskMemFree(Some(id.0 as *const _));
            text
        }
    }
    fn read(&self, device: &str) -> Option<f32> {
        // SAFETY: a plain call on a live interface.
        unsafe { self.volume(device)?.GetMasterVolumeLevelScalar().ok() }
    }
    fn write(&self, device: &str, level: f32) -> Result {
        let volume = self.volume(device).ok_or("The speakers are gone.")?;
        // SAFETY: as above. No event context is given, which is allowed.
        unsafe { volume.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()) }.map_err(|e| e.message())
    }
}

const ENUMERATOR_NAME: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 24 };

pub fn is_bluetooth(device: &str) -> bool {
    let _com = Com::new();
    let bus = || -> windows::core::Result<String> {
        // SAFETY: COM is initialised, and the property value frees itself.
        unsafe {
            let store = devices()?.GetDevice(&HSTRING::from(device))?.OpenPropertyStore(STGM_READ)?;
            Ok(store.GetValue(&ENUMERATOR_NAME)?.to_string())
        }
    };
    bus().is_ok_and(|bus| bus.to_uppercase().starts_with("BTH"))
}

/// Returns at once. The sound plays on its own thread.
pub fn play(cue: Cue) {
    std::thread::spawn(move || {
        let wav = crate::cues::wav(cue);
        // SAFETY: with SND_SYNC the call returns when the sound is over, so the buffer outlives it.
        unsafe {
            let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT);
        }
    });
}
