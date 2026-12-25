//! A question answered on another thread, of which only the latest counts.

use std::sync::mpsc::{Receiver, Sender, channel};

pub(super) struct Errand<T> {
    sender: Sender<(u64, T)>,
    results: Receiver<(u64, T)>,
    latest: u64,
    pending: bool,
}

impl<T: Send + 'static> Errand<T> {
    pub(super) fn new() -> Self {
        let (sender, results) = channel();
        Self {
            sender,
            results,
            latest: 0,
            pending: false,
        }
    }

    /// Work something out; anything still on its way no longer matters.
    pub(super) fn start(&mut self, work: impl FnOnce() -> T + Send + 'static) {
        self.latest += 1;
        self.pending = true;
        let (number, sender) = (self.latest, self.sender.clone());
        crate::overlay::computer_control::trace::spawn(move || {
            let _ = sender.send((number, work()));
        });
    }

    pub(super) fn forget(&mut self) {
        self.pending = false;
        self.latest += 1;
    }

    pub(super) fn is_pending(&self) -> bool {
        self.pending
    }

    pub(super) fn next(&mut self) -> Option<T> {
        let result = self
            .results
            .try_iter()
            .find_map(|(number, result)| (number == self.latest).then_some(result));
        self.pending &= result.is_none();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_result_counts() {
        let mut errand = Errand::new();
        errand.latest = 2;
        errand.sender.send((1, "old")).unwrap();
        errand.sender.send((2, "new")).unwrap();
        assert_eq!(errand.next(), Some("new"));
        errand.sender.send((2, "late")).unwrap();
        errand.forget();
        assert_eq!(errand.next(), None);
    }

    #[test]
    fn work_happens_beside_the_caller() {
        let mut errand = Errand::new();
        errand.start(|| 7);
        assert!(errand.is_pending());
        let result = loop {
            if let Some(result) = errand.next() {
                break result;
            }
            std::thread::yield_now();
        };
        assert_eq!(result, 7);
        assert!(!errand.is_pending());
        errand.start(|| 8);
        errand.forget();
        assert!(!errand.is_pending());
    }
}
