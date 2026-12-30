//! Processing target shared by normal and continuous image-region capture.

use windows::Win32::Foundation::{HWND, RECT};

pub(crate) fn report_capture_error(error: &anyhow::Error) {
    let lang = crate::user_failure::ui_language();
    let (title, hint) = crate::gui::locale::LocaleText::get(&lang)
        .screen_translate
        .screen_translate_capture_failed;
    let failure = crate::user_failure::UserFailure::from_error(error);
    crate::user_failure::notify_worded(&failure, None, title, hint);
}

pub(super) fn copy_color(color: anyhow::Result<String>, hwnd: HWND) {
    match color {
        Ok(hex) => {
            if crate::overlay::utils::copy_to_clipboard(&hex, hwnd) {
                crate::overlay::auto_copy_badge::show_auto_copy_badge_text(&hex);
            } else {
                let lang = crate::user_failure::ui_language();
                crate::overlay::auto_copy_badge::show_error_notification(
                    crate::gui::locale::LocaleText::get(&lang)
                        .overlay
                        .overlay_copy_color_failed,
                );
            }
        }
        Err(error) => report_capture_error(&error),
    }
}

pub struct ImageCaptureHandler {
    pub prepare: fn(),
    pub process: fn(image::RgbaImage, RECT),
    pub localized_name: fn(&str) -> String,
}

#[derive(Clone, Copy)]
pub enum ImageCaptureTarget {
    Preset(usize),
    Handler(&'static ImageCaptureHandler),
}

impl std::fmt::Debug for ImageCaptureTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Preset(index) => formatter.debug_tuple("Preset").field(index).finish(),
            Self::Handler(_) => formatter.write_str("Handler"),
        }
    }
}

impl PartialEq for ImageCaptureTarget {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Preset(left), Self::Preset(right)) => left == right,
            (Self::Handler(left), Self::Handler(right)) => std::ptr::eq(*left, *right),
            _ => false,
        }
    }
}

impl Eq for ImageCaptureTarget {}

impl Default for ImageCaptureTarget {
    fn default() -> Self {
        Self::Preset(0)
    }
}

impl ImageCaptureTarget {
    pub fn prepare(self) {
        if let Self::Handler(handler) = self {
            (handler.prepare)();
        }
    }

    pub fn is_master(self) -> bool {
        let Self::Preset(index) = self else {
            return false;
        };
        crate::APP
            .lock()
            .ok()
            .and_then(|app| app.config.presets.get(index).map(|preset| preset.is_master))
            .unwrap_or(false)
    }

    pub(super) fn process_crop(
        self,
        crop: anyhow::Result<image::RgbaImage>,
        rect: RECT,
        destination: crate::overlay::process::chain::AutoPasteDestination,
    ) {
        match crop {
            Ok(image) => self.process(image, rect, destination),
            Err(error) => report_capture_error(&error),
        }
    }

    pub fn process(
        self,
        image: image::RgbaImage,
        rect: RECT,
        destination: crate::overlay::process::chain::AutoPasteDestination,
    ) {
        match self {
            Self::Preset(index) => {
                let Some((config, preset)) = crate::APP.lock().ok().and_then(|mut app| {
                    app.config.active_preset_idx = index;
                    let preset = app.config.presets.get(index)?.clone();
                    Some((app.config.clone(), preset))
                }) else {
                    return;
                };
                crate::bg_thread::spawn(move || {
                    crate::overlay::process::start_processing_pipeline(
                        image,
                        rect,
                        config,
                        preset,
                        destination,
                    );
                });
            }
            Self::Handler(handler) => (handler.process)(image, rect),
        }
    }

    pub fn localized_name(self, ui_language: &str) -> String {
        match self {
            Self::Preset(index) => crate::APP
                .lock()
                .ok()
                .and_then(|app| {
                    app.config
                        .presets
                        .get(index)
                        .map(|preset| preset.id.clone())
                })
                .map(|id| crate::gui::settings_ui::get_localized_preset_name(&id, ui_language))
                .unwrap_or_default(),
            Self::Handler(handler) => (handler.localized_name)(ui_language),
        }
    }
}
