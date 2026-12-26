//! Windows `HostEyes` adapter over UIA, WIC capture, WinRT OCR, and Deixis-0.8B.

use anyhow::Result;
use sgt_control_core::host::{Cancel, HostEyes};
use sgt_control_core::types::{Area, Control, PageText, Screen, View, WindowSummary};

use crate::overlay::computer_control::{eyes, hands};

pub(in crate::overlay::computer_control) struct WindowsHostEyes;

impl HostEyes for WindowsHostEyes {
    fn active_screen(&self) -> Result<Screen> {
        eyes::screen_in_use()
    }

    fn look(&self, screen: Screen, pointer_px: Option<(i32, i32)>) -> Result<View> {
        eyes::Eyes::new()?.look_marked(screen, pointer_px)
    }

    fn glance(&self, screen: Screen) -> Result<Vec<u8>> {
        eyes::screen_glance(screen)
    }

    fn picture(&self, screen: Screen, pointer_px: Option<(i32, i32)>) -> Result<Vec<u8>> {
        eyes::screen_picture_marked(screen, pointer_px)
    }

    fn close_up(&self, screen: Screen, place: (i32, i32)) -> Result<(Area, Vec<u8>)> {
        eyes::screen_close_up(screen, place)
    }

    fn crop_picture(&self, screen: Screen, box_norm: [f64; 4]) -> Result<Vec<u8>> {
        eyes::screen_crop_picture(screen, box_norm[0], box_norm[1], box_norm[2], box_norm[3])
            .map(|(_, jpeg)| jpeg)
    }

    fn page_text(&self, cancel: &Cancel) -> Option<PageText> {
        eyes::text_in_front(|| !cancel.is_set())
    }

    fn front_window(&self) -> Option<WindowSummary> {
        eyes::front().map(|window| window.to_summary())
    }

    fn open_windows(&self) -> Vec<WindowSummary> {
        eyes::titled()
            .into_iter()
            .map(|window| window.to_summary())
            .collect()
    }

    fn controls(&self, screen: Screen) -> Vec<Control> {
        eyes::Eyes::new()
            .map(|reader| reader.controls_on(screen))
            .unwrap_or_default()
    }

    fn front_url(&self) -> Option<String> {
        eyes::Eyes::new().ok().and_then(|reader| reader.front_url())
    }

    fn cursor_pos(&self) -> Option<(i32, i32)> {
        eyes::cursor_pixels()
    }

    fn media_summary(&self) -> Option<String> {
        hands::playback::summary()
    }
}
