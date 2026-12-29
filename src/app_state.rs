use std::sync::{Arc, LazyLock, Mutex};

use crate::config::{Config, load_config};
use crate::history::HistoryManager;
use crate::screen_capture::GdiCapture;
use crate::win_types::SendHwnd;

/// The settings window publishes drafts while a save is pending. Only values
/// from a successful load or write can authorize irreversible retention work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RetentionLimits {
    pub(crate) library: usize,
    pub(crate) creation: usize,
    pub(crate) transcripts: usize,
    pub(crate) clips: usize,
    pub(crate) projects: usize,
    pub(crate) uploads: usize,
    pub(crate) include_recordings: bool,
}

impl RetentionLimits {
    pub(crate) fn from_config(config: &Config) -> Self {
        use crate::config::types::{MAX_HISTORY_LIMIT, MIN_HISTORY_LIMIT};
        Self {
            library: config
                .max_history_items
                .clamp(MIN_HISTORY_LIMIT, MAX_HISTORY_LIMIT),
            creation: config
                .max_creation_items
                .clamp(MIN_HISTORY_LIMIT, MAX_HISTORY_LIMIT),
            transcripts: config.translation_gummy.max_transcript_items,
            clips: config.tts_playground.recent_clip_limit,
            projects: config.max_screen_record_projects,
            uploads: config.max_screen_record_recent_uploads,
            include_recordings: config.auto_delete_recorded_projects,
        }
    }

    fn loaded(config: &Config) -> Self {
        if crate::config::unread_config_path().is_some() {
            let maximum = crate::config::types::MAX_HISTORY_LIMIT;
            return Self {
                library: maximum,
                creation: maximum,
                transcripts: crate::config::types::MAX_TRANSCRIPT_ITEMS,
                clips: *crate::config::types::RECENT_CLIP_RANGE.end(),
                projects: *crate::config::types::RECORDER_PROJECT_RANGE.end(),
                uploads: *crate::config::types::RECORDER_UPLOAD_RANGE.end(),
                include_recordings: false,
            };
        }
        Self::from_config(config)
    }
}

pub struct AppState {
    pub config: Config,
    pub(crate) retention_limits: RetentionLimits,
    pub screenshot_handle: Option<GdiCapture>,
    pub hotkeys_updated: bool,
    pub registered_hotkey_ids: Vec<i32>,
    pub model_usage_stats: crate::usage_stats::UsageStore,
    pub history: Arc<HistoryManager>,
    pub last_active_window: Option<SendHwnd>,
}

pub static APP: LazyLock<Arc<Mutex<AppState>>> = LazyLock::new(|| {
    Arc::new(Mutex::new({
        let config = load_config();
        let retention_limits = RetentionLimits::loaded(&config);
        let history = Arc::new(HistoryManager::new(retention_limits.library));
        AppState {
            config,
            retention_limits,
            screenshot_handle: None,
            hotkeys_updated: false,
            registered_hotkey_ids: Vec::new(),
            model_usage_stats: crate::usage_stats::UsageStore::new(),
            history,
            last_active_window: None,
        }
    }))
});
