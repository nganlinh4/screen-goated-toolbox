use std::sync::atomic::Ordering;

use crate::APP;
use crate::overlay::realtime_webview::state::{
    CURRENT_TTS_VOLUME, REALTIME_TTS_AUTO_SPEED, REALTIME_TTS_SPEED,
};

pub fn set_font_size(font_size: u32) {
    let font_size = font_size.clamp(10, 40);
    persist_overlay_control(move |config| config.realtime_font_size = font_size);
}

pub fn set_tts_speed(speed: u32) {
    REALTIME_TTS_SPEED.store(speed.clamp(50, 200), Ordering::SeqCst);
    REALTIME_TTS_AUTO_SPEED.store(false, Ordering::SeqCst);
}

pub fn set_tts_auto_speed(enabled: bool) {
    REALTIME_TTS_AUTO_SPEED.store(enabled, Ordering::SeqCst);
}

pub fn set_tts_volume(volume: u32) {
    CURRENT_TTS_VOLUME.store(volume.min(100), Ordering::Relaxed);
}

pub(in crate::overlay::realtime_webview) fn persist_overlay_control(
    update: impl FnOnce(&mut crate::config::Config),
) {
    persist_overlay_config(update);
    request_overlay_repaint();
}

pub(super) fn persist_overlay_config(update: impl FnOnce(&mut crate::config::Config)) {
    if let Ok(mut app) = APP.lock() {
        update(&mut app.config);
        crate::config::save_config(&app.config);
    }
}

pub(super) fn request_overlay_repaint() {
    if let Ok(context) = crate::gui::GUI_CONTEXT.lock()
        && let Some(context) = context.as_ref()
    {
        context.request_repaint();
    }
}
