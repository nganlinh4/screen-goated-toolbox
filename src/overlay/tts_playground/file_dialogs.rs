//! File dialogs used by the TTS Playground (pick a source audio file, save a
//! WAV / MP3). Promoted here from the now-retiring egui module so the WRY
//! mini-app + any other callers don't have to depend on the old GUI tree.

use std::path::PathBuf;

/// Picks an existing audio file (WAV / FLAC / OGG / AIFF…) via the Windows
/// system open-file dialog. Returns `Ok(None)` when the user cancels.
pub fn pick_audio_file_dialog() -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    {
        pick_audio_file_dialog_windows()
    }
    #[cfg(not(windows))]
    {
        Ok(None)
    }
}

/// Writes the WAV bytes for a TTS Playground clip to a user-chosen path and
/// returns the path. Cancel returns Err("Save cancelled") so callers can
/// distinguish cancel from real I/O errors.
#[cfg(not(feature = "recorder-worker"))]
pub fn save_wav(default_filename: &str, wav_bytes: &[u8]) -> Result<PathBuf, String> {
    let path = save_file_dialog(default_filename, "WAV Audio (*.wav)", "*.wav", "wav")?;
    std::fs::write(&path, wav_bytes).map_err(|err| err.to_string())?;
    Ok(path)
}

/// Transcodes WAV bytes to MP3 using ffmpeg and writes the result to a
/// user-chosen path. Uses the FFmpeg dependency manager so an automatic
/// download happens if missing.
#[cfg(not(feature = "recorder-worker"))]
pub fn save_mp3(default_filename: &str, wav_bytes: &[u8]) -> Result<PathBuf, String> {
    let ffmpeg =
        crate::gui::settings_ui::download_manager::ffmpeg_dependency::acquire_ffmpeg_with_badge()?;
    let output_path = save_file_dialog(default_filename, "MP3 Audio (*.mp3)", "*.mp3", "mp3")?;
    encode_mp3(&ffmpeg.executable(), wav_bytes, &output_path)?;
    Ok(output_path)
}

#[cfg(not(feature = "recorder-worker"))]
fn encode_mp3(
    ffmpeg: &std::path::Path,
    wav_bytes: &[u8],
    path: &std::path::Path,
) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = crate::system_command::background_command(ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-nostats",
            "-xerror",
            "-y",
        ])
        .args([
            "-f",
            "wav",
            "-i",
            "pipe:0",
            "-codec:a",
            "libmp3lame",
            "-b:a",
            "192k",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Failed to launch FFmpeg: {err}"))?;
    let mut input = child.stdin.take().expect("piped FFmpeg input");
    // Drain diagnostics while sending the clip. Both pipes have finite capacity.
    let (output, sent) = std::thread::scope(|scope| {
        let sender = std::thread::Builder::new()
            .name("mp3-input".to_owned())
            .spawn_scoped(scope, move || input.write_all(wav_bytes));
        let output = child.wait_with_output();
        let sent = sender.and_then(|thread| {
            thread
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("audio writer stopped")))
        });
        (output, sent)
    });
    let output = output.map_err(|error| format!("FFmpeg MP3 export failed: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("FFmpeg MP3 export failed: {stderr}"));
    }
    sent.map_err(|error| format!("Failed to send WAV data: {error}"))
}

#[cfg(all(test, not(feature = "recorder-worker")))]
#[test]
#[ignore = "requires an installed FFmpeg via SGT_TEST_FFMPEG"]
fn mp3_export_streams_long_clips_and_surfaces_input_errors() {
    let ffmpeg = PathBuf::from(std::env::var_os("SGT_TEST_FFMPEG").unwrap());
    let root = crate::paths::TestTempDir::new("mp3-export");
    let out = root.join("export.mp3");
    let wav = crate::api::audio::encode_wav(&vec![0; 24_000 * 30], 24_000, 1);
    encode_mp3(&ffmpeg, &wav, &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.len() > 500_000);
    assert!(encode_mp3(&ffmpeg, &vec![0; wav.len()], &out).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), bytes);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
}

#[cfg(not(feature = "recorder-worker"))]
fn save_file_dialog(
    default_name: &str,
    filter_name: &str,
    filter_pattern: &str,
    default_ext: &str,
) -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        save_file_dialog_windows(default_name, filter_name, filter_pattern, default_ext)
    }
    #[cfg(not(windows))]
    {
        let path = dirs::download_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(default_name);
        let _ = (filter_name, filter_pattern, default_ext);
        Ok(path)
    }
}

#[cfg(windows)]
fn pick_audio_file_dialog_windows() -> Result<Option<PathBuf>, String> {
    use crate::native_file_dialog::{Filter, Kind, Options, select};
    use windows::Win32::UI::Shell::FOLDERID_Music;
    select(
        None,
        &Options {
            kind: Kind::Files,
            filters: &[
                Filter {
                    label: "Audio files",
                    pattern: "*.wav;*.flac;*.ogg;*.aiff;*.aif",
                },
                Filter {
                    label: "All files",
                    pattern: "*.*",
                },
            ],
            default_folder: &FOLDERID_Music,
            initial_folder: None,
            initial_name: None,
            default_extension: None,
            maximum_selections: 1,
        },
    )
    .map(|mut paths| paths.pop())
    .map_err(|error| error.to_string())
}

#[cfg(all(windows, not(feature = "recorder-worker")))]
fn save_file_dialog_windows(
    default_name: &str,
    filter_name: &str,
    filter_pattern: &str,
    default_ext: &str,
) -> Result<PathBuf, String> {
    use crate::native_file_dialog::{Filter, Kind, Options, select};
    use windows::Win32::UI::Shell::FOLDERID_Downloads;
    select(
        None,
        &Options {
            kind: Kind::Save,
            initial_name: Some(default_name),
            default_extension: Some(default_ext),
            filters: &[Filter {
                label: filter_name,
                pattern: filter_pattern,
            }],
            default_folder: &FOLDERID_Downloads,
            initial_folder: None,
            maximum_selections: 1,
        },
    )
    .map_err(|error| error.to_string())?
    .pop()
    .ok_or_else(|| "Save cancelled".to_string())
}
