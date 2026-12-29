//! Centralized embedded small binary assets (app & tray icons).
//! Large product fonts and result rendering libraries (KaTeX/GridJS) are delivered
//! on demand via `crate::ui_assets` to keep the signed host thin.

#[cfg(not(feature = "recorder-worker"))]
pub static APP_ICON_DARK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app-icon-ui-dark.png"));
#[cfg(not(feature = "recorder-worker"))]
pub static APP_ICON_LIGHT: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/app-icon-ui-light.png"));
#[cfg(feature = "recorder-worker")]
pub static APP_ICON_DARK: &[u8] = include_bytes!("../assets/app-icon-small.png");
#[cfg(feature = "recorder-worker")]
pub static APP_ICON_LIGHT: &[u8] = include_bytes!("../assets/app-icon-small-light.png");
#[cfg(not(feature = "recorder-worker"))]
pub static TRAY_ICON_DARK: &[u8] = include_bytes!("../assets/tray_icon.png");
#[cfg(not(feature = "recorder-worker"))]
pub static TRAY_ICON_LIGHT: &[u8] = include_bytes!("../assets/tray_icon-light.png");
