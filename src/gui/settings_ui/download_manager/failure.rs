//! Why a video download stopped, in the words its status line shows. The
//! full yt-dlp output and error chains stay in the download log.
//!
//! ```text
//!  cancel ─────────────► Cancelled ──► idle, nothing shown
//!  tool install error ─► Tool ───────► "Failed to install yt-dlp. <cause>"
//!  yt-dlp exit/output ─► YtDlp ──────► "Download failed. <cause | yt-dlp ERROR line>"
//! ```
//!
//! A failed format scan is worded the same way under its own headline.

use std::fmt;

use crate::gui::locale::LocaleText;
use crate::user_failure::{UserFailure, join_sentence, one_line};

#[derive(Debug)]
pub(super) enum DownloadError {
    /// The user cancelled, the tab closed, or the app is exiting.
    Cancelled,
    /// A downloader tool could not be prepared; `name` is its display name.
    Tool { name: String, error: anyhow::Error },
    /// yt-dlp could not run or exited with an error; the text is what it
    /// printed last, for the log and for its own `ERROR:` line.
    YtDlp(String),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Tool { name, error } => write!(f, "{name}: {error:#}"),
            Self::YtDlp(output) => f.write_str(output),
        }
    }
}

impl DownloadError {
    /// The status line for a failed download; empty for a cancellation,
    /// which shows nothing.
    pub(super) fn message(&self, lang: &str) -> String {
        self.worded(
            LocaleText::get(lang).auxiliary.download.download_failed,
            lang,
        )
    }

    /// The warning tooltip for a failed format scan; empty for a
    /// cancellation, which shows nothing.
    pub(super) fn scan_message(&self, lang: &str) -> String {
        self.worded(
            LocaleText::get(lang)
                .auxiliary
                .download
                .download_scan_failed,
            lang,
        )
    }

    fn worded(&self, headline: &str, lang: &str) -> String {
        match self {
            Self::Cancelled => String::new(),
            Self::Tool { name, error } => {
                let (title, hint) = UserFailure::from_error(error).component_text(name, lang);
                join_sentence(&title, &hint)
            }
            Self::YtDlp(output) => join_sentence(headline, &ytdlp_cause(output, lang)),
        }
    }
}

/// A cause on this computer or its connection in the app's words; otherwise
/// yt-dlp's own last `ERROR:` line, which names what the site refused.
fn ytdlp_cause(output: &str, lang: &str) -> String {
    let error_line = last_error_line(output);
    let failure = UserFailure::from_text(error_line.unwrap_or(output));
    failure
        .local_cause(lang)
        .or_else(|| error_line.map(one_line))
        .unwrap_or_else(|| failure.local_hint(lang))
}

fn last_error_line(output: &str) -> Option<&str> {
    output
        .lines()
        .rev()
        .filter_map(|line| line.trim().strip_prefix("ERROR:"))
        .map(str::trim)
        .find(|line| !line.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ytdlp_failures_keep_only_the_last_error_line() {
        let output = "Exit Code: exit code: 1\nyt-dlp stderr:\nWARNING: [youtube] slow\n\
                      ERROR: first\nERROR: [youtube] abc: Private video. Sign in if you've been granted access";
        assert_eq!(
            DownloadError::YtDlp(output.into()).message("en"),
            "Download failed. [youtube] abc: Private video. Sign in if you've been granted access"
        );
    }

    #[test]
    fn ytdlp_connection_and_disk_causes_use_the_app_words() {
        let en = LocaleText::get("en");
        let offline = "ERROR: [generic] Unable to download webpage: <urlopen error [Errno 11001] getaddrinfo failed>";
        assert_eq!(
            DownloadError::YtDlp(offline.into()).message("en"),
            format!("Download failed. {}", en.failure.offline.1)
        );
        let disk = "ERROR: unable to write data: [Errno 28] No space left on device";
        let message = DownloadError::YtDlp(disk.into()).message("ko");
        assert!(message.starts_with(LocaleText::get("ko").auxiliary.download.download_failed));
        assert!(message.contains(LocaleText::get("ko").failure.disk_full.0));
    }

    #[test]
    fn output_without_an_error_line_is_not_shown() {
        let message = DownloadError::YtDlp("Exit Code: exit code: 2".into()).message("en");
        assert_eq!(
            message,
            format!(
                "Download failed. {}",
                LocaleText::get("en").failure.other_hint
            )
        );
    }

    #[test]
    fn a_tool_failure_names_the_tool_and_its_cause() {
        let error = anyhow::anyhow!("delivered content differs from its pinned digest")
            .context("install ffmpeg-x64");
        let message = DownloadError::Tool {
            name: "FFmpeg".into(),
            error,
        }
        .message("en");
        assert!(
            message.starts_with("Failed to install FFmpeg."),
            "{message}"
        );
        assert!(!message.contains("digest"), "{message}");
        assert!(!message.contains("ffmpeg-x64"), "{message}");
        assert!(DownloadError::Cancelled.message("en").is_empty());
    }

    #[test]
    fn scan_failures_use_the_download_wording_under_their_own_headline() {
        let private = "ERROR: [youtube] abc: Private video. Sign in if you've been granted access";
        assert_eq!(
            DownloadError::YtDlp(private.into()).scan_message("en"),
            "Couldn't scan formats. [youtube] abc: Private video. Sign in if you've been granted access"
        );
        for lang in ["en", "ko", "vi"] {
            let locale = LocaleText::get(lang);
            let timeout = DownloadError::YtDlp("Analysis timed out".into()).scan_message(lang);
            assert_eq!(
                timeout,
                join_sentence(
                    locale.auxiliary.download.download_scan_failed,
                    locale.failure.timeout.1
                )
            );
            let spawn = "The system cannot find the file specified. (os error 2)";
            let message = DownloadError::YtDlp(spawn.into()).scan_message(lang);
            assert!(!message.contains("os error"), "{message}");
        }
        assert!(DownloadError::Cancelled.scan_message("en").is_empty());
    }
}
