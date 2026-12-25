//! Native WASAPI master audio volume and mute controls.

use serde_json::{Value, json};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance};

use crate::com_scope::ComScope;

fn with_audio_endpoint<T>(
    f: impl FnOnce(&IAudioEndpointVolume) -> Result<T, String>,
) -> Result<T, String> {
    let _com =
        ComScope::enter(COINIT_MULTITHREADED).map_err(|e| format!("COM init failed: {e}"))?;
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("audio enumerator failed: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("no default audio output device: {e}"))?;
        let endpoint: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("audio volume endpoint unavailable: {e}"))?;
        f(&endpoint)
    }
}

pub(super) fn status() -> Result<Value, String> {
    with_audio_endpoint(|ep| unsafe {
        let scalar = ep
            .GetMasterVolumeLevelScalar()
            .map_err(|e| format!("could not read volume: {e}"))?;
        let muted = ep
            .GetMute()
            .map_err(|e| format!("could not read mute: {e}"))?
            .as_bool();
        Ok(json!({
            "status": "done",
            "volume_percent": (scalar * 100.0).round() as i32,
            "muted": muted,
        }))
    })
}

pub(super) fn set_percent(percent: f32) -> Result<Value, String> {
    let level = (percent / 100.0).clamp(0.0, 1.0);
    with_audio_endpoint(|ep| unsafe {
        let previous = ep
            .GetMasterVolumeLevelScalar()
            .ok()
            .map(|v| (v * 100.0).round() as i32);
        ep.SetMasterVolumeLevelScalar(level, std::ptr::null())
            .map_err(|e| format!("could not set volume: {e}"))?;
        let actual = ep.GetMasterVolumeLevelScalar().unwrap_or(level);
        let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        Ok(json!({
            "status": "done",
            "previous_percent": previous,
            "volume_percent": (actual * 100.0).round() as i32,
            "muted": muted,
        }))
    })
}

pub(super) fn step(delta: f32) -> Result<Value, String> {
    with_audio_endpoint(|ep| unsafe {
        let cur = ep
            .GetMasterVolumeLevelScalar()
            .map_err(|e| format!("could not read volume: {e}"))?;
        let previous = (cur * 100.0).round() as i32;
        let next = (cur + delta).clamp(0.0, 1.0);
        ep.SetMasterVolumeLevelScalar(next, std::ptr::null())
            .map_err(|e| format!("could not adjust volume: {e}"))?;
        if delta > 0.0 {
            let _ = ep.SetMute(false, std::ptr::null());
        }
        let actual = ep.GetMasterVolumeLevelScalar().unwrap_or(next);
        let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        Ok(json!({
            "status": "done",
            "previous_percent": previous,
            "volume_percent": (actual * 100.0).round() as i32,
            "muted": muted,
        }))
    })
}

pub(super) fn set_mute(target: Option<bool>) -> Result<Value, String> {
    with_audio_endpoint(|ep| unsafe {
        let cur = ep
            .GetMute()
            .map_err(|e| format!("could not read mute: {e}"))?
            .as_bool();
        let desired = target.unwrap_or(!cur);
        ep.SetMute(desired, std::ptr::null())
            .map_err(|e| format!("could not set mute: {e}"))?;
        let level = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
        Ok(json!({
            "status": "done",
            "volume_percent": (level * 100.0).round() as i32,
            "muted": desired,
        }))
    })
}

/// Extract the first standalone `0..=100` integer from natural text when the
/// caller omitted the explicit `value` field (e.g. `"set master volume to 80%"`).
pub(super) fn extract_percent(text: &str) -> Option<i64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|tok| !tok.is_empty())
        .find_map(|tok| tok.parse::<i64>().ok().filter(|v| (0..=100).contains(v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_inline_percentage_when_value_field_is_omitted() {
        assert_eq!(extract_percent("set master volume to 80 percent"), Some(80));
        assert_eq!(extract_percent("volume 35%"), Some(35));
        assert_eq!(extract_percent("lower master volume"), None);
    }
}
