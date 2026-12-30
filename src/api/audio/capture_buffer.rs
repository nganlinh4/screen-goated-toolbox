//! PCM retained by a capture callback until its consumer is ready.
use super::retention::{MAX_PENDING_SAMPLES, MAX_RECORDING_SAMPLES, append_pending};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(crate) struct CaptureBuffer(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    samples: VecDeque<i16>,
    policy: Policy,
    signal_samples: usize,
}

#[derive(Default)]
enum Policy {
    #[default]
    Live,
    Recording(Option<Box<dyn FnOnce() + Send>>),
}

impl CaptureBuffer {
    /// A clip keeps the beginning and finishes at the recording limit. The
    /// callback may only signal its owner, which joins the stream before saving.
    pub(crate) fn recording(finish: impl FnOnce() + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Queue {
            policy: Policy::Recording(Some(Box::new(finish))),
            ..Queue::default()
        })))
    }

    /// Returns the number of live samples evicted. Under backpressure drop
    /// from the head in constant time, without moving the retained minute.
    pub(crate) fn append(&self, pcm: &[i16]) -> usize {
        self.append_metered(pcm, 0.0)
    }

    pub(crate) fn append_metered(&self, pcm: &[i16], rms: f32) -> usize {
        let Ok(mut guard) = self.0.lock() else {
            return 0;
        };
        let Queue {
            samples,
            policy,
            signal_samples,
        } = &mut *guard;
        match policy {
            Policy::Live => {
                if rms > 0.0 {
                    *signal_samples = signal_samples.saturating_add(pcm.len());
                }
                let dropped = samples
                    .len()
                    .saturating_add(pcm.len())
                    .saturating_sub(MAX_PENDING_SAMPLES);
                if dropped > 0 {
                    samples.drain(..dropped.min(samples.len()));
                }
                let newest = &pcm[pcm.len().saturating_sub(MAX_PENDING_SAMPLES)..];
                extend(samples, newest, MAX_PENDING_SAMPLES);
                dropped
            }
            Policy::Recording(finish) => {
                if finish.is_none() {
                    return 0;
                }
                let count = pcm.len().min(MAX_RECORDING_SAMPLES - samples.len());
                extend(samples, &pcm[..count], MAX_RECORDING_SAMPLES);
                if samples.len() == MAX_RECORDING_SAMPLES
                    && let Some(finish) = finish.take()
                {
                    drop(guard);
                    finish();
                }
                0
            }
        }
    }

    /// Counts samples in non-silent packets since this input opened. Neither
    /// consumer drains nor reconnect replay indicate new input.
    pub(crate) fn signal_samples(&self) -> usize {
        self.0.lock().map(|q| q.signal_samples).unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.lock().map(|q| q.samples.len()).unwrap_or_default()
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut queue) = self.0.lock() {
            queue.samples.clear();
        }
    }

    pub(crate) fn take(&self) -> Vec<i16> {
        let samples = std::mem::take(&mut self.0.lock().unwrap().samples);
        // Rotate a wrapped queue only after releasing the producer lock.
        samples.into()
    }

    pub(crate) fn drain_into(&self, output: &mut Vec<i16>) {
        let Ok(mut queue) = self.0.lock() else { return };
        let (a, b) = queue.samples.as_slices();
        output.reserve(a.len() + b.len());
        output.extend_from_slice(a);
        output.extend_from_slice(b);
        queue.samples.clear();
    }

    /// Place unsent speech before the tail captured during shutdown.
    pub(crate) fn prepend_replay(&self, mut replay: Vec<i16>) -> usize {
        let Ok(mut queue) = self.0.lock() else {
            return replay.len();
        };
        let dropped = append_pending(&mut replay, queue.samples.make_contiguous());
        queue.samples = replay.into();
        dropped
    }
}

// Allow amortized growth, bounding spare capacity on the last expansion.
fn extend(samples: &mut VecDeque<i16>, input: &[i16], limit: usize) {
    let next = samples.len() + input.len();
    if next > samples.capacity() {
        let size = next.max(samples.capacity() * 2).min(limit);
        samples.reserve_exact(size - samples.len());
    }
    samples.extend(input);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn wrapped_tail_and_oversized_writes_match_contiguous_retention() {
        let queue = CaptureBuffer::default();
        let mut reference = Vec::new();
        for (start, count) in [
            (4, MAX_PENDING_SAMPLES - 10),
            (7, 211),
            (9, 3),
            (0, 0),
            (11, 77_777),
            (19, MAX_PENDING_SAMPLES + 13),
            (2, 60),
        ] {
            let block: Vec<i16> = (0..count).map(|i| (start + i) as i16).collect();
            assert_eq!(queue.append(&block), append_pending(&mut reference, &block));
            assert_eq!(queue.len(), reference.len());
            assert!(queue.0.lock().unwrap().samples.capacity() <= MAX_PENDING_SAMPLES);
        }
        assert_eq!(queue.take(), reference);
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn wrapped_capture_follows_unsent_audio_and_drains_once() {
        let queue = CaptureBuffer::default();
        queue.append(&vec![1; MAX_PENDING_SAMPLES]);
        assert_eq!(queue.append(&[2, 3]), 2);
        assert_eq!(queue.prepend_replay(vec![4, 5]), 2);
        let mut output = vec![7];
        queue.drain_into(&mut output);
        queue.drain_into(&mut output);
        assert_eq!(output.len(), MAX_PENDING_SAMPLES + 1);
        assert_eq!(output[..2], [7, 1]);
        assert_eq!(output[output.len() - 2..], [2, 3]);
        queue.append(&[6, 7]);
        assert_eq!(queue.prepend_replay(vec![4, 5]), 0);
        assert_eq!(queue.take(), [4, 5, 6, 7]);
    }

    #[test]
    fn clip_keeps_the_first_minute_and_signals_once_at_the_exact_limit() {
        let stops = Arc::new(AtomicUsize::new(0));
        let called = stops.clone();
        let recording = CaptureBuffer::recording(move || {
            called.fetch_add(1, Ordering::SeqCst);
        });
        recording.append(&[11, 12]);
        let silence = [0; 16000];
        for _ in 0..super::super::retention::MAX_RECORDING_SECONDS - 1 {
            recording.append(&silence);
        }
        assert_eq!(stops.load(Ordering::SeqCst), 0);
        recording.append(&[45; 16000]);
        recording.append(&[99; 50]);
        assert_eq!(stops.load(Ordering::SeqCst), 1);
        let pcm = recording.take();
        assert_eq!(pcm.len(), MAX_RECORDING_SAMPLES);
        assert_eq!(&pcm[..2], &[11, 12]);
        assert_eq!(pcm.last(), Some(&45));
        recording.append(&[99]);
        assert_eq!(recording.len(), 0);
    }
}
