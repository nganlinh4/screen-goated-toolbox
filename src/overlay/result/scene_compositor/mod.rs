pub(super) mod acceptance_capture;
pub(super) mod activation;
mod button_input;
mod capture_exclusion;
mod card_bridge;
mod card_document;
mod child;
mod child_commands;
mod control_surface;
mod controls;
mod dcomp;
mod delivery;
mod diagnostics;
pub(crate) mod font;
mod geometry_delivery;
mod gesture;
mod html;
mod input_surface;
mod isolated_server;
mod localization;
mod mailbox;
#[cfg(test)]
mod native_verification;
mod parent;
mod pointer_input;
mod processing;
pub(crate) mod protocol;
mod reconciliation;
mod region;
mod scene_groups;
mod source_image;
mod supervisor;
mod sync_scheduler;
mod visual_region;

pub(crate) use capture_exclusion::{capture_is_excluded, exclude_from_capture};
pub use controls::{
    is_dragging, is_point_over_result_window, set_control_scope_opacity, set_external_drag,
    set_refine_text, sync as sync_controls, sync_all as sync_all_controls,
    update_cached_refine_draft,
};
pub(crate) use delivery::update_locale;
pub use parent::{
    defer_window_sync, raise_window, register_window, remove_window, sync_geometry, sync_window,
    update_theme, warmup,
};
pub(crate) use processing::ProcessingGlow;
pub(crate) use scene_groups::{
    SourceCardHandle, SourceCardSpec, SourceGroupHandle, SourceGroupRestoreSnapshot,
    group_ids as source_group_ids, is_group_alive as source_group_is_alive, move_source_group,
    prewarm_source_group, register_retirement_wake as register_source_group_retirement_wake,
    remove_source_group, restore_snapshot as source_group_restore_snapshot, reveal_source_card,
};
pub(super) use supervisor::wait_for_card_pixels;
pub(crate) use supervisor::{recover_after_failure_and_wait, restart_and_wait, wait_until_ready};
pub(crate) use sync_scheduler::queue_window_sync;

pub(crate) fn shutdown_for_exit() {
    supervisor::shutdown_for_exit();
}

pub(crate) const CHILD_FLAG: &str = "--internal-result-compositor";
const OFFSCREEN_ACCEPTANCE_ENV: &str = "SGT_RESULT_COMPOSITOR_ACCEPTANCE_OFFSCREEN";

pub(crate) fn acceptance_offscreen() -> bool {
    static OFFSCREEN: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var(OFFSCREEN_ACCEPTANCE_ENV).as_deref() == Ok("1"));
    *OFFSCREEN
}

pub(crate) fn compositor_host_x(virtual_x: i32, width: i32) -> i32 {
    host_x_for_mode(virtual_x, width, acceptance_offscreen())
}

fn host_x_for_mode(virtual_x: i32, width: i32, offscreen: bool) -> i32 {
    if offscreen {
        virtual_x.saturating_sub(width).saturating_sub(4096)
    } else {
        virtual_x
    }
}

/// The off-screen host and its native proxy windows are parked together.
/// The scene protocol always carries virtual desktop coordinates, including
/// when a snapshot is replayed after a renderer restart.
fn desktop_window_rect(
    mut rect: windows::Win32::Foundation::RECT,
    desktop_x: i32,
    width: i32,
) -> windows::Win32::Foundation::RECT {
    let parked_x = host_x_for_mode(desktop_x, width, true);
    if rect.right > parked_x && rect.left < parked_x.saturating_add(width) {
        let offset = desktop_x.saturating_sub(parked_x);
        rect.left = rect.left.saturating_add(offset);
        rect.right = rect.right.saturating_add(offset);
    }
    rect
}

pub(crate) fn is_child_process() -> bool {
    std::env::args_os().any(|arg| arg == CHILD_FLAG)
}

pub(crate) fn run_child() -> anyhow::Result<()> {
    child::run()
}

#[cfg(test)]
mod tests {
    use super::{desktop_window_rect, host_x_for_mode};
    use windows::Win32::Foundation::RECT;

    #[test]
    fn parked_windows_reach_the_same_scene_position_as_desktop_windows() {
        for (x, width) in [(0, 2560), (-1920, 4480)] {
            let window = |origin| RECT {
                left: origin + 80,
                right: origin + 700,
                top: 70,
                bottom: 280,
            };
            let parked = window(host_x_for_mode(x, width, true));
            let scene = desktop_window_rect(parked, x, width);
            assert_eq!(scene, window(x));
            assert_eq!(desktop_window_rect(scene, x, width), scene);
        }
    }

    #[test]
    fn acceptance_renderer_is_placed_beyond_the_virtual_desktop() {
        assert_eq!(host_x_for_mode(0, 2560, false), 0);
        assert_eq!(host_x_for_mode(-1920, 4480, true), -10_496);
    }
}
