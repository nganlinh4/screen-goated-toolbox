//! The default microphone, opened the way Windows removes echo from it: as a
//! stream for understanding speech, on which it takes away what the speakers
//! play. A stream for calls would do the same, but turns other sounds down.

use std::os::windows::io::{AsRawHandle, OwnedHandle};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDCLNT_STREAMOPTIONS_NONE, AUDIO_STREAM_CATEGORY, AudioCategory_Other, AudioCategory_Speech,
    AudioClientProperties, IAudioCaptureClient, IAudioClient2, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::HSTRING;

use crate::com_scope::ComScope;
use crate::win_raii::own_handle;
use sgt_control_core::ear::RATE;

const BUFFER_100_NS: i64 = 1_000_000;
/// Data arrives every 10 ms; silence for this long means the stream is dead.
const DEAD_AFTER_MS: u32 = 2_000;

pub(in crate::overlay::computer_control) struct OpenMicrophone {
    device: String,
    client: IAudioClient2,
    capture: IAudioCaptureClient,
    ready: OwnedHandle,
    _com: ComScope,
}

impl OpenMicrophone {
    pub(in crate::overlay::computer_control) fn open() -> Result<Self> {
        let com = ComScope::enter(COINIT_MULTITHREADED)?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let properties = AudioClientProperties {
            cbSize: size_of::<AudioClientProperties>() as u32,
            bIsOffload: false.into(),
            eCategory: category(),
            Options: AUDCLNT_STREAMOPTIONS_NONE,
        };
        unsafe {
            let device = crate::audio_input::microphone_endpoint_id()
                .context("no microphone is connected")?;
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let microphone = devices.GetDevice(&HSTRING::from(&device))?;
            let client: IAudioClient2 = microphone.Activate(CLSCTX_ALL, None)?;
            client.SetClientProperties(&properties)?;
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    BUFFER_100_NS,
                    0,
                    &format,
                    None,
                )
                .context("open the microphone")?;
            let ready = own_handle(CreateEventW(None, false, false, None)?)
                .context("no event for the microphone")?;
            client.SetEventHandle(HANDLE(ready.as_raw_handle()))?;
            let capture = client.GetService()?;
            client.Start().context("start the microphone")?;
            Ok(Self {
                device,
                client,
                capture,
                ready,
                _com: com,
            })
        }
    }

    /// Wait for new sound and append it. An error means the device is gone.
    pub(in crate::overlay::computer_control) fn read(&self, samples: &mut Vec<i16>) -> Result<()> {
        unsafe {
            let ready = HANDLE(self.ready.as_raw_handle());
            if WaitForSingleObject(ready, DEAD_AFTER_MS) != WAIT_OBJECT_0 {
                bail!("the microphone went silent");
            }
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let count = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    samples.extend(std::iter::repeat_n(0, count));
                } else {
                    // 16-bit mono, as asked for above.
                    let sound = std::slice::from_raw_parts(data.cast::<i16>(), count);
                    samples.extend_from_slice(sound);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }

    /// Whether the user has chosen another microphone since.
    pub(in crate::overlay::computer_control) fn is_outdated(&self) -> bool {
        crate::audio_input::microphone_endpoint_id().as_ref() != Some(&self.device)
    }
}

impl Drop for OpenMicrophone {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// A rehearsal can open the microphone the plain way, to compare.
fn category() -> AUDIO_STREAM_CATEGORY {
    if cfg!(test) && std::env::var_os("CONTROL_PLAIN").is_some() {
        return AudioCategory_Other;
    }
    AudioCategory_Speech
}
