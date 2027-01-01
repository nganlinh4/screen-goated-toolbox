use super::*;

/// Start per-app audio capture using WASAPI process loopback (Windows 10 1903+)
///
/// This function spawns a thread that captures audio from a specific process
/// and pushes samples to the provided buffer.
#[cfg(target_os = "windows")]
pub(crate) fn start_per_app_capture(
    process_id: u32,
    audio_buffer: CaptureBuffer,
    stop_signal: Arc<AtomicBool>,
    pause_signal: Arc<AtomicBool>,
    owner: Option<RealtimeCaptureOwner>,
) -> Result<CaptureWorker> {
    use std::collections::VecDeque;
    use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};
    use windows::Win32::System::Com::COINIT_MULTITHREADED;

    CaptureWorker::spawn_ready("sgt-per-app-capture", move |capture_stop, ready| {
        let fail = |reason: String| {
            request_device_reconnect(&reason, owner.as_ref());
            ready.failed(reason);
        };
        // Initialize COM for this thread (required for WASAPI)
        let Ok(_apartment) = crate::com_scope::ComScope::enter_strict(COINIT_MULTITHREADED) else {
            fail("per-app capture COM initialization failed".to_string());
            return;
        };

        // Create loopback capture client for the specified process
        // include_tree=true to include child processes (browsers often use separate audio processes)
        let audio_client = match AudioClient::new_application_loopback_client(process_id, true) {
            Ok(client) => client,
            Err(e) => {
                fail(format!(
                    "per-app capture client creation failed for PID {process_id}: {e:?}"
                ));
                return;
            }
        };

        // Configure desired format: 16kHz mono 16-bit (what Gemini expects)
        // With autoconvert=true, Windows will handle resampling from the app's native format
        let desired_format = WaveFormat::new(
            16, // bits per sample
            16, // valid bits
            SampleType::Int,
            16000, // 16kHz sample rate
            1,     // mono
            None,
        );

        // Buffer duration: 100ms in 100-nanosecond units
        let buffer_duration_hns = 1_000_000i64; // 100ms

        // Configure stream mode with auto-conversion
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns,
        };

        let mut audio_client = audio_client;
        if let Err(e) =
            audio_client.initialize_client(&desired_format, Direction::Capture, mode, None)
        {
            fail(format!(
                "per-app capture initialization failed (requires Windows 10 1903 or later): {e:?}"
            ));
            return;
        }

        // Get the capture client interface
        let capture_client = match audio_client.get_audiocaptureclient() {
            Ok(client) => client,
            Err(e) => {
                fail(format!("per-app capture client unavailable: {e:?}"));
                return;
            }
        };

        // Get event handle for efficient waiting
        let event_handle = match audio_client.set_get_eventhandle() {
            Ok(handle) => handle,
            Err(e) => {
                fail(format!("per-app capture event unavailable: {e:?}"));
                return;
            }
        };

        // Start the audio stream
        if let Err(e) = audio_client.start_stream() {
            fail(format!("per-app capture start failed: {e:?}"));
            return;
        }
        ready.opened();

        // Buffer for reading audio data
        let mut capture_buffer: VecDeque<u8> = VecDeque::new();
        let mut samples = Vec::new();
        let mut drops = crate::api::audio::retention::DropReport::default();

        // Capture loop
        while !stop_signal.load(Ordering::Relaxed) && !capture_stop.load(Ordering::Acquire) {
            if pause_signal.load(Ordering::Relaxed) {
                if CaptureWorker::wait_for_stop(&capture_stop, Duration::from_millis(100)) {
                    break;
                }
                continue;
            }
            // Wait for buffer to be ready (up to 100ms timeout)
            if event_handle.wait_for_event(100).is_err() {
                continue; // Timeout, check stop signal and try again
            }

            if capture_stop.load(Ordering::Acquire) || stop_signal.load(Ordering::Relaxed) {
                break;
            }

            // Read captured data
            match capture_client.read_from_device_to_deque(&mut capture_buffer) {
                Ok(info) => {
                    if pause_signal.load(Ordering::Relaxed)
                        || stop_signal.load(Ordering::Relaxed)
                        || capture_stop.load(Ordering::Acquire)
                    {
                        capture_buffer.clear();
                        continue;
                    }
                    read_samples(&mut capture_buffer, info.flags.silent, &mut samples);
                    if !samples.is_empty() {
                        let rms = crate::api::gemini_transcribe::compute_i16_rms(&samples);
                        drops.note("per-app", audio_buffer.append_metered(&samples, rms));
                        publish_capture_rms(rms, owner.as_ref());
                    }
                }
                Err(e) => {
                    // A read error means the target process ended or the
                    // endpoint was lost; the owner restarts capture.
                    crate::log_info!("[AudioCapture] owner=per-app read_error={e:?}");
                    request_device_reconnect("per-app capture read failed", owner.as_ref());
                    break;
                }
            }
        }

        // Cleanup
        let _ = audio_client.stop_stream();
        // Per-app capture stopped
    })
}

// Process loopback has no reliable buffer-size query. Reuse the actual packet
// bytes and decode each little-endian, mono PCM16 frame once.
fn read_samples(input: &mut std::collections::VecDeque<u8>, silent: bool, samples: &mut Vec<i16>) {
    samples.clear();
    if silent {
        samples.resize(input.len() / 2, 0);
        input.clear();
        return;
    }
    samples.extend(
        input
            .make_contiguous()
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes),
    );
    input.drain(..samples.len() * 2);
}

#[cfg(test)]
mod tests {
    use super::read_samples;
    use std::collections::VecDeque;

    #[test]
    fn wraps_and_incomplete_samples_keep_byte_order() {
        let mut input = VecDeque::with_capacity(6);
        input.extend([0, 0, 0, 0, 0xff]);
        let mut pcm = Vec::new();
        read_samples(&mut input, false, &mut pcm);
        assert_eq!(pcm, [0, 0]);
        let storage = pcm.as_ptr();
        input.extend([0x7f, 0x00, 0x80, 5]);
        read_samples(&mut input, false, &mut pcm);
        assert_eq!(storage, pcm.as_ptr());
        assert_eq!(pcm, [i16::MAX, i16::MIN]);
        read_samples(&mut input, false, &mut pcm);
        assert!(pcm.is_empty());
        input.push_back(0);
        read_samples(&mut input, false, &mut pcm);
        assert_eq!(pcm, [5]);
        assert!(input.is_empty());
        input.extend([0xff, 0x7f, 5, 0]);
        read_samples(&mut input, true, &mut pcm);
        assert_eq!(pcm, [0, 0]);
        assert!(input.is_empty());
    }
}
