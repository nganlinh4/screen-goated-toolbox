use super::dcomp::DcompHost;
use super::mailbox::{CommandBuffer, PushResult};
use super::protocol::{ChildEvent, HostCommand, RecordingScene, StatusSnapshot};
use crate::overlay::renderer_supervisor::frames;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{LazyLock, Mutex, Once};
use webview2_com::ExecuteScriptCompletedHandler;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const WM_DRAIN_COMMANDS: u32 = WM_APP + 81;
const HEARTBEAT_TIMER_ID: usize = 1;
static HOST_HWND: AtomicIsize = AtomicIsize::new(0);
pub(super) static INPUT_HWND: AtomicIsize = AtomicIsize::new(0);
static RENDERER_READY: AtomicBool = AtomicBool::new(false);
/// The page is drawing overlays for practice and must stay awake until it is done.
static REHEARSING: AtomicBool = AtomicBool::new(false);
static SCRIPT_RESYNC_PENDING: AtomicBool = AtomicBool::new(false);
static REGISTER_CLASS: Once = Once::new();
static COMMANDS: LazyLock<Mutex<CommandBuffer>> =
    LazyLock::new(|| Mutex::new(CommandBuffer::default()));
pub(super) static SCENE: LazyLock<Mutex<StatusSnapshot>> =
    LazyLock::new(|| Mutex::new(StatusSnapshot::default()));

thread_local! {
    static HOST: RefCell<Option<DcompHost>> = const { RefCell::new(None) };
}

pub(super) fn run() -> anyhow::Result<()> {
    let _com = crate::com_scope::ComScope::enter_strict(COINIT_APARTMENTTHREADED)?;
    let hwnd = create_window()?;
    HOST_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    let input_hwnd = super::recording_pointer::create_input_window()?;
    INPUT_HWND.store(input_hwnd.0 as isize, Ordering::SeqCst);
    start_input_thread();
    let software = super::dcomp::software_rendering_requested();
    let host = match super::dcomp::build_host(hwnd, software) {
        Ok(host) => host,
        Err(error) => {
            emit_event(ChildEvent::StartupFailure {
                failure: crate::overlay::compositor_renderer::StartupFailure::from_anyhow(
                    "build_host",
                    &error,
                    software,
                ),
            });
            return Err(error);
        }
    };
    HOST.with(|slot| *slot.borrow_mut() = Some(host));

    unsafe {
        if SetTimer(Some(hwnd), HEARTBEAT_TIMER_ID, 250, None) == 0 {
            anyhow::bail!("status compositor heartbeat timer unavailable");
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    HOST.with(|slot| *slot.borrow_mut() = None);
    unsafe {
        let _ = DestroyWindow(input_hwnd);
    }
    INPUT_HWND.store(0, Ordering::SeqCst);
    HOST_HWND.store(0, Ordering::SeqCst);
    Ok(())
}

fn create_window() -> anyhow::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("SGTStatusCompositorDComp");
        REGISTER_CLASS.call_once(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: class_name,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH(std::ptr::null_mut()),
                ..Default::default()
            };
            RegisterClassW(&class);
        });
        let (x, y, width, height) = super::virtual_screen();
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT,
            class_name,
            w!("SGT Status Compositor"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .and_then(crate::overlay::shell_policy::prepare)?;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        super::region::initialize(hwnd);
        Ok(hwnd)
    }
}

#[cfg(test)]
#[test]
fn status_visual_and_input_hosts_are_nonfullscreen_before_show() {
    for hwnd in [
        create_window().unwrap(),
        super::recording_pointer::create_input_window().unwrap(),
    ] {
        unsafe {
            assert!(!IsWindowVisible(hwnd).as_bool());
            assert_eq!(GetPropW(hwnd, w!("NonRudeHWND")).0 as usize, 1);
            DestroyWindow(hwnd).unwrap();
        }
    }
}

fn start_input_thread() {
    crate::bg_thread::spawn(|| {
        for command in frames::commands::<HostCommand>() {
            match COMMANDS.lock().unwrap().push(command) {
                PushResult::Queued => post_host(WM_DRAIN_COMMANDS),
                PushResult::Overflowed => emit_event(ChildEvent::ResyncRequested),
                PushResult::AwaitingSnapshot => {}
            }
        }
        post_host(WM_CLOSE);
    });
}

fn post_host(message: u32) {
    let value = HOST_HWND.load(Ordering::SeqCst);
    if value == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            Some(HWND(value as *mut std::ffi::c_void)),
            message,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_DRAIN_COMMANDS => {
                drain_commands(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == HEARTBEAT_TIMER_ID => {
                poll_heartbeat();
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                resize_host(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn drain_commands(hwnd: HWND) {
    if !RENDERER_READY.load(Ordering::SeqCst) {
        return;
    }
    let commands = COMMANDS.lock().unwrap().drain();
    let mut scene_changed = false;
    let mut script = Vec::new();
    for command in commands {
        if matches!(command, HostCommand::Shutdown) {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        apply_native_state(&command);
        // A level only moves the waveform; no window has to change for it.
        scene_changed |= !matches!(command, HostCommand::RecordingUpdate { .. });
        if let Ok(body) = status_script(&mut script, &command) {
            execute_script(body);
        }
    }
    if scene_changed {
        present_scene(hwnd);
    }
}

fn status_script<'a>(
    script: &'a mut Vec<u8>,
    command: &HostCommand,
) -> serde_json::Result<&'a str> {
    // Reuse the same buffer within a batch. Allow room for notification text
    // on full scene refreshes without keeping that capacity across frames.
    script.clear();
    let capacity = match command {
        HostCommand::Snapshot { scene } => {
            640 + scene
                .notifications
                .iter()
                .map(|n| n.title.len() + n.snippet.len() + 96)
                .sum::<usize>()
        }
        _ => 128,
    };
    script.reserve(capacity);
    frames::append_command(script, command)?;
    Ok(std::str::from_utf8(script).expect("serialized status command is UTF-8"))
}

#[test]
fn successive_status_scripts_have_distinct_exact_contents() {
    let mut script = Vec::new();
    for command in [
        HostCommand::Snapshot {
            scene: StatusSnapshot::default(),
        },
        HostCommand::SelectionUpdate {
            selecting: true,
            text: "è\n\\\"".repeat(128),
        },
        HostCommand::RecordingUpdate {
            state: "recording".into(),
            rms: 0.125,
        },
    ] {
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(
            status_script(&mut script, &command).unwrap(),
            format!("window.applyHostFrame({json});")
        );
    }
}

/// Matches renderer activity and the native window to the current scene: awake
/// and revealed once presented while it has content, hidden and asleep when not.
fn present_scene(hwnd: HWND) {
    let has_content = super::region::has_visible_content(&SCENE.lock().unwrap());
    if has_content {
        REHEARSING.store(false, Ordering::SeqCst);
        set_renderer_awake(true);
    }
    if let Some(request) = super::first_frame::request(has_content) {
        execute_script(&format!("window.statusFirstFrame({request});"));
    }
    super::region::update(hwnd, &SCENE.lock().unwrap());
    if !has_content && !REHEARSING.load(Ordering::SeqCst) {
        set_renderer_awake(false);
    }
}

/// Lets a renderer that starts with nothing to show draw each overlay once in
/// its hidden window, so the first real one does not wait for the graphics driver.
fn rehearse_if_idle(hwnd: HWND) {
    if super::region::has_visible_content(&SCENE.lock().unwrap()) {
        return;
    }
    REHEARSING.store(true, Ordering::SeqCst);
    set_renderer_awake(true);
    execute_script("window.statusRehearse();");
    present_scene(hwnd);
}

/// The native window is already hidden whenever the renderer sleeps, so a
/// rejected request costs idle frames, never a wrong picture.
fn set_renderer_awake(awake: bool) {
    HOST.with(|slot| {
        if let Some(host) = slot.borrow().as_ref()
            && let Err(error) = host.activity.set_awake(awake)
        {
            eprintln!("renderer activity change failed awake={awake}: {error}");
        }
    });
}

fn poll_heartbeat() {
    // A page that has not reported ready is held to its startup budget.
    if !RENDERER_READY.load(Ordering::SeqCst) {
        return;
    }
    let due = HOST.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|host| host.activity.heartbeat_due())
    });
    if due {
        execute_script(if crate::ui_assets::web_font_loaded() {
            "window.statusHeartbeat(true);"
        } else {
            "window.statusHeartbeat(false);"
        });
    }
}

fn apply_native_state(command: &HostCommand) {
    let mut scene = SCENE.lock().unwrap();
    match command {
        HostCommand::Snapshot { scene: snapshot } => *scene = snapshot.clone(),
        HostCommand::Theme { is_dark } => scene.is_dark = *is_dark,
        HostCommand::RecordingPrepare { scene: recording } => {
            scene.recording = Some(recording.clone())
        }
        HostCommand::RecordingShow { rect } => {
            let recording = scene.recording.get_or_insert_with(|| RecordingScene {
                session_id: String::new(),
                rect: *rect,
                visible: true,
                state: "warmup".to_string(),
                rms: 0.0,
                subtext: String::new(),
            });
            recording.rect = *rect;
            recording.visible = true;
        }
        HostCommand::RecordingUpdate { state, rms } => {
            if let Some(recording) = scene.recording.as_mut() {
                recording.state.clone_from(state);
                recording.rms = *rms;
            }
            return;
        }
        HostCommand::RecordingHide => {
            if let Some(recording) = scene.recording.as_mut() {
                recording.visible = false;
            }
        }
        HostCommand::ProgressUpsert { rect, progress } => {
            scene.notification_rect = *rect;
            scene.progress = Some(progress.clone());
        }
        HostCommand::ProgressRemove => {}
        HostCommand::ProgressRemoveBeforeCapture { .. } => scene.progress = None,
        HostCommand::SelectionShow { rect, text } => {
            scene.selection.rect = *rect;
            scene.selection.text_visible = true;
            scene.selection.selecting = false;
            scene.selection.text.clone_from(text);
        }
        HostCommand::SelectionHide => scene.selection.text_visible = false,
        HostCommand::SelectionUpdate { selecting, text } => {
            scene.selection.selecting = *selecting;
            scene.selection.text.clone_from(text);
        }
        HostCommand::SelectionPosition { rect } => scene.selection.rect = *rect,
        HostCommand::ImageBadgeShow { rect, text } => {
            scene.selection.rect = *rect;
            scene.selection.image_visible = true;
            scene.selection.image_text.clone_from(text);
        }
        HostCommand::ImageBadgeHide => scene.selection.image_visible = false,
        HostCommand::SelectionCapture { visible, .. } => scene.selection.capture_visible = *visible,
        HostCommand::NotificationAdd { rect, notification } => {
            scene.notification_rect = *rect;
            scene.notifications.push(notification.clone());
        }
        HostCommand::Shutdown => {}
    }
    let recording = scene.recording.clone();
    drop(scene);
    super::first_frame::sync_input_window(recording.as_ref());
}

pub(super) fn handle_renderer_message(body: &str) {
    let Ok(event) = serde_json::from_str::<ChildEvent>(body) else {
        return;
    };
    match &event {
        ChildEvent::ScenePainted { request } => {
            if super::first_frame::acknowledge(*request) {
                let scene = SCENE.lock().unwrap();
                super::region::update(HWND(HOST_HWND.load(Ordering::SeqCst) as _), &scene);
                super::first_frame::sync_input_window(scene.recording.as_ref());
            }
            return;
        }
        ChildEvent::Rehearsed => {
            REHEARSING.store(false, Ordering::SeqCst);
            present_scene(HWND(HOST_HWND.load(Ordering::SeqCst) as _));
            return;
        }
        ChildEvent::RecordingRegions { pause, cancel } => {
            super::input::set_button_regions(*pause, *cancel);
            return;
        }
        ChildEvent::Ready => {
            RENDERER_READY.store(true, Ordering::SeqCst);
            let value = HOST_HWND.load(Ordering::SeqCst);
            if value != 0 {
                let hwnd = HWND(value as *mut std::ffi::c_void);
                let display = super::display_metrics(hwnd);
                execute_script(&format!(
                    "window.statusDisplayChanged({{x:{},y:{},width:{},height:{},scale:{}}});",
                    display.x, display.y, display.width, display.height, display.scale
                ));
                drain_commands(hwnd);
                present_scene(hwnd);
                rehearse_if_idle(hwnd);
            }
        }
        ChildEvent::NotificationFinished {
            through_id,
            through_progress_order,
        } => {
            SCENE
                .lock()
                .unwrap()
                .finish_notifications(*through_id, *through_progress_order);
            let value = HOST_HWND.load(Ordering::SeqCst);
            if value != 0 {
                present_scene(HWND(value as *mut std::ffi::c_void));
            }
        }
        _ => {}
    }
    emit_event(event);
}

pub(super) fn execute_script(script: &str) {
    HOST.with(|slot| {
        if let Some(host) = slot.borrow().as_ref() {
            let script = HSTRING::from(script);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(|code, _| {
                if code.is_ok() {
                    SCRIPT_RESYNC_PENDING.store(false, Ordering::SeqCst);
                } else {
                    request_script_resync();
                }
                Ok(())
            }));
            unsafe {
                if host
                    .webview
                    .ExecuteScript(PCWSTR(script.as_ptr()), &handler)
                    .is_err()
                {
                    request_script_resync();
                }
            }
        }
    });
}

fn request_script_resync() {
    super::first_frame::retry();
    if !SCRIPT_RESYNC_PENDING.swap(true, Ordering::SeqCst) {
        emit_event(ChildEvent::ResyncRequested);
    }
}

pub(super) fn emit_event(event: ChildEvent) {
    let _ = frames::emit(&event);
}

fn resize_host(hwnd: HWND) {
    let display = super::display_metrics(hwnd);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            display.x,
            display.y,
            display.width,
            display.height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    HOST.with(|slot| {
        if let Some(host) = slot.borrow().as_ref() {
            let _ = host.update_display(display);
        }
    });
    execute_script(&format!(
        "window.statusDisplayChanged({{x:{},y:{},width:{},height:{},scale:{}}});",
        display.x, display.y, display.width, display.height, display.scale
    ));
    reconcile_recording_after_display_change(display);
}

fn reconcile_recording_after_display_change(display: super::DisplayMetrics) {
    let moved = {
        let mut scene = SCENE.lock().unwrap();
        scene.recording.as_mut().and_then(|recording| {
            let fitted = super::fit_rect_to_display(recording.rect, display);
            (fitted != recording.rect).then(|| {
                recording.rect = fitted;
                recording.clone()
            })
        })
    };
    if let Some(recording) = moved {
        super::first_frame::sync_input_window(Some(&recording));
        if let Ok(rect) = serde_json::to_string(&recording.rect) {
            execute_script(&format!("window.moveStatusRecording({rect});"));
        }
        emit_event(ChildEvent::RecordingMoved {
            rect: recording.rect,
        });
    }
}
