//! What the voice model may say about the download of the local visual model.
//! Asked whether it was setting something up, it denied a download that the
//! user had just seen.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::win_raii::lock_unpoisoned;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum Setup {
    Downloading,
    Installed,
    Failed,
}

/// `None` as long as nothing was downloaded.
static NOW: Mutex<Option<Setup>> = Mutex::new(None);

pub(in crate::overlay::computer_control) fn now() -> Option<Setup> {
    *lock_unpoisoned(&NOW)
}

/// One download, from the first byte to its end.
#[derive(Default)]
pub(super) struct Download {
    has_begun: AtomicBool,
}

impl Download {
    /// Parts that are there already are checked without any download.
    pub(super) fn received(&self) {
        if !self.has_begun.swap(true, Ordering::Relaxed) {
            *lock_unpoisoned(&NOW) = Some(Setup::Downloading);
        }
    }

    /// Returns whether anything was downloaded. One that was called off leaves
    /// nothing to tell.
    pub(super) fn ended(&self, end: Option<Setup>) -> bool {
        let has_begun = self.has_begun.load(Ordering::Relaxed);
        if has_begun {
            *lock_unpoisoned(&NOW) = end;
        }
        has_begun
    }
}

impl Setup {
    /// For the voice model, which passes it on in the user's language.
    pub(in crate::overlay::computer_control) fn told(self) -> &'static str {
        match self {
            Self::Downloading => {
                "This app is downloading a part of its own now: the local visual grounder, a small \
                 model on this computer that finds small things on the screen more exactly. The \
                 badge of this app shows the progress. Everything works meanwhile."
            }
            Self::Installed => {
                "The local visual grounder, a part of this app, was just downloaded and installed. \
                 It is ready, and nothing more is being set up."
            }
            Self::Failed => {
                "The local visual grounder, a part of this app, could not be installed. Everything \
                 works without it, only less exactly on small things without a name."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_download_is_told_until_it_ends() {
        let checked_only = Download::default();
        assert!(!checked_only.ended(Some(Setup::Installed)));
        assert_eq!(now(), None);
        let download = Download::default();
        download.received();
        assert_eq!(now(), Some(Setup::Downloading));
        assert!(download.ended(Some(Setup::Installed)));
        assert_eq!(now(), Some(Setup::Installed));
        assert!(download.ended(None));
        assert_eq!(now(), None);
    }
}
