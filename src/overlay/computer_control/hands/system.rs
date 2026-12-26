//! Decision 2-routed high-speed Windows system action & OS query dispatcher.
//!
//! Maps a plain natural request across dozens of native Win32/WASAPI/registry/OS
//! primitives in a single `gemini-decision-2` `choice` call (~250-350 ms,
//! 0 output tokens, 10,000 free RPD) without bloating Live's prompt.

mod audio;
mod catalog;

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
use windows::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{HSTRING, PCWSTR};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use super::input;
use super::keys::parse_key_sequence;
use super::open::launch_uri;
use super::playback;
use super::program::Bench;
use super::reins::Reins;
use super::showing::Before;
use super::window_ctl::{Change, change_front, snap_front};
use super::{Trouble, answer};
use crate::overlay::computer_control::eyes::{front, screen_all, screen_in_use};
use catalog::{ACTIONS, SystemAction, find_by_id};
use sgt_control_core::judge::{Evidence, Judge};
use sgt_control_core::trace;

const CHOOSE_WITHIN: Duration = Duration::from_secs(3);
const QUERY_TIMEOUT: Duration = Duration::from_secs(8);
const MIN_SYSTEM_CONF: f64 = 0.50;
/// In percent, when the request names no amount.
const VOLUME_STEP: i64 = 10;
const PANEL_SHOWS_WITHIN: Duration = Duration::from_millis(1200);
const SETTINGS_SHOW_WITHIN: Duration = Duration::from_secs(3);
const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct Request {
    pub request: String,
    pub action_id: Option<String>,
    pub value: Option<i64>,
}

pub(in crate::overlay::computer_control) fn parse(args: &Value) -> Result<Request, String> {
    let request = args
        .get("request")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "request is missing".to_string())?;
    let action_id = args
        .get("action_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let value = args
        .get("value")
        .and_then(Value::as_i64)
        .or_else(|| audio::extract_percent(request));
    Ok(Request {
        request: request.to_string(),
        action_id,
        value,
    })
}

/// Returns `(response_json, needs_fresh_view)`.
pub(super) fn execute(
    request: &Request,
    judge: &Judge,
    bench: &mut Bench,
    reins: &Reins,
) -> (Value, bool) {
    if let Err(why) = reins.check() {
        return (answer(0, 1, &[], Some(&Trouble::Stopped(why))), false);
    }
    let (action, conf) = match select_action(request, judge) {
        Ok(selected) => selected,
        Err(problem) => {
            sgt_control_core::trace_event!("event=system_action matched=none");
            return (json!({ "status": "problem", "problem": problem }), false);
        }
    };
    sgt_control_core::trace_event!(
        "event=system_action id={} conf={conf:.2} visual={}",
        action.id,
        action.visual
    );
    trace::capture_json(
        "system_action",
        json!({ "request": request.request, "id": action.id, "conf": conf, "value": request.value }),
    );
    run_action(action, request.value, bench, reins)
}

fn select_action(request: &Request, judge: &Judge) -> Result<(&'static SystemAction, f64), String> {
    if let Some(id) = &request.action_id
        && let Some(found) = find_by_id(id)
    {
        return Ok((found, 1.0));
    }
    let labels: Vec<String> = ACTIONS.iter().map(|a| a.label.to_string()).collect();
    let prompt = match request.value {
        Some(v) => format!("System request: {} (numeric value: {v})", request.request),
        None => format!("System request: {}", request.request),
    };
    let chosen = judge
        .choose(
            Evidence::default().text(&prompt),
            "Select the single Windows system action or query that best fulfills the request.",
            &labels,
            "None of these actions matches",
            CHOOSE_WITHIN,
        )
        .map_err(|e| format!("system action router unavailable: {e}"))?;
    match chosen {
        Some((idx, conf)) if conf >= MIN_SYSTEM_CONF => Ok((&ACTIONS[idx], conf)),
        _ => Err(
            "no built-in system catalog action matched; write a program or use do instead"
                .to_string(),
        ),
    }
}

pub(super) fn run_by_id(
    action_id: &str,
    value: Option<i64>,
    bench: &mut Bench,
    reins: &Reins,
) -> (Value, bool) {
    match find_by_id(action_id) {
        Some(action) => run_action(action, value, bench, reins),
        None => (
            json!({ "status": "problem", "problem": format!("unknown system action {action_id:?}") }),
            false,
        ),
    }
}

fn run_action(
    action: &SystemAction,
    value: Option<i64>,
    bench: &mut Bench,
    reins: &Reins,
) -> (Value, bool) {
    match action.id {
        "volume_status" => (wrap(audio::status()), false),
        "volume_set" => {
            let Some(pct) = value else {
                return (
                    json!({ "status": "problem", "problem": "volume_set requires value 0..100" }),
                    false,
                );
            };
            (wrap(audio::set_percent(pct.clamp(0, 100) as f32)), false)
        }
        "volume_up" => (wrap(audio::step(volume_step(value))), false),
        "volume_down" => (wrap(audio::step(-volume_step(value))), false),
        "volume_mute" => (wrap(audio::set_mute(Some(true))), false),
        "volume_unmute" => (wrap(audio::set_mute(Some(false))), false),
        "volume_toggle_mute" => (wrap(audio::set_mute(None)), false),
        "media_next" => (playback::skip(playback::Track::Next, reins), false),
        "media_previous" => (playback::skip(playback::Track::Previous, reins), false),
        "maximize_window" => change_front(Change::Maximize, reins),
        "minimize_window" => change_front(Change::Minimize, reins),
        "restore_window" => change_front(Change::Restore, reins),
        "snap_window_left" => snap_front("left", reins),
        "snap_window_right" => snap_front("right", reins),
        "show_desktop" => (press_hotkey("win+d", reins), true),
        "task_view" => (press_hotkey("win+tab", reins), true),
        "next_virtual_desktop" => (press_hotkey("ctrl+win+right", reins), true),
        "prev_virtual_desktop" => (press_hotkey("ctrl+win+left", reins), true),
        "new_virtual_desktop" => (press_hotkey("ctrl+win+d", reins), true),
        "close_virtual_desktop" => (press_hotkey("ctrl+win+f4", reins), true),
        "theme_status" => (wrap(read_theme_status()), false),
        "dark_mode_on" => (wrap(set_dark_mode(true)), true),
        "dark_mode_off" => (wrap(set_dark_mode(false)), true),
        "open_settings" => (open_uri("ms-settings:", reins), true),
        "open_display_settings" => (open_uri("ms-settings:display", reins), true),
        "open_sound_settings" => (open_uri("ms-settings:sound", reins), true),
        "open_wifi_settings" => (open_uri("ms-settings:network-wifi", reins), true),
        "open_bluetooth_settings" => (open_uri("ms-settings:bluetooth", reins), true),
        "open_storage_settings" => (open_uri("ms-settings:storagesense", reins), true),
        "open_power_settings" => (open_uri("ms-settings:powersleep", reins), true),
        "open_apps_settings" => (open_uri("ms-settings:appsfeatures", reins), true),
        "open_windows_update" => (open_uri("ms-settings:windowsupdate", reins), true),
        "open_night_light" => (open_uri("ms-settings:nightlight", reins), true),
        "open_task_manager" => (press_hotkey("ctrl+shift+esc", reins), true),
        "open_snipping_tool" => (press_hotkey("win+shift+s", reins), true),
        "open_clipboard_history" => (press_hotkey("win+v", reins), true),
        "open_quick_settings" => (press_hotkey("win+a", reins), true),
        "open_notifications" => (press_hotkey("win+n", reins), true),
        "open_file_explorer" => (press_hotkey("win+e", reins), true),
        "query_cursor_and_screen" => (query_cursor_and_screen(), false),
        "query_system_info" => (query_system_info(), false),
        "query_disk_space" => (query_disk_space(), false),
        "query_datetime" => (query_datetime(), false),
        "audio_devices" => (
            ps_query(
                bench,
                "Get-CimInstance Win32_SoundDevice | Select-Object Name,Status | ConvertTo-Json -Compress",
                reins,
            ),
            false,
        ),
        "query_battery" => (
            ps_query(
                bench,
                "$b = Get-CimInstance Win32_Battery; if (-not $b) { '{\"present\":false}' } else { $b | Select-Object EstimatedChargeRemaining,BatteryStatus,EstimatedRunTime | ConvertTo-Json -Compress }",
                reins,
            ),
            false,
        ),
        "query_top_processes" => (
            ps_query(
                bench,
                "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 15 Name,Id,@{N='MemoryMB';E={[math]::Round($_.WorkingSet64/1MB,1)}},@{N='CPUSec';E={[math]::Round($_.CPU,1)}} | ConvertTo-Json -Compress",
                reins,
            ),
            false,
        ),
        "query_network" => (
            ps_query(
                bench,
                "Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -ne '127.0.0.1' } | Select-Object InterfaceAlias,IPAddress,PrefixLength | ConvertTo-Json -Compress",
                reins,
            ),
            false,
        ),
        "lock_workstation" => (lock_workstation(), false),
        other => (
            json!({ "status": "problem", "problem": format!("unhandled system action {other:?}") }),
            false,
        ),
    }
}

fn wrap(res: Result<Value, String>) -> Value {
    match res {
        Ok(v) => v,
        Err(problem) => json!({ "status": "problem", "problem": problem }),
    }
}

/// How far to turn the volume, as a share of the whole.
fn volume_step(value: Option<i64>) -> f32 {
    let percent = value.map(i64::abs).filter(|percent| *percent > 0);
    percent.unwrap_or(VOLUME_STEP).min(100) as f32 / 100.0
}

fn press_hotkey(keys: &str, reins: &Reins) -> Value {
    let chords = match parse_key_sequence(keys) {
        Ok(c) => c,
        Err(e) => return json!({ "status": "problem", "problem": e.to_string() }),
    };
    let before = Before::now();
    let shown = input::press_chords(&chords, reins)
        .and_then(|()| Ok(before.wait_for_more(PANEL_SHOWS_WITHIN, reins)?));
    match shown {
        Ok(true) => json!({ "status": "done", "keys": keys }),
        Ok(false) => json!({
            "status": "done",
            "keys": keys,
            "note": format!("{keys} was pressed, but nothing new came to the screen"),
        }),
        Err(trouble) => answer(0, 1, &[], Some(&trouble)),
    }
}

fn open_uri(uri: &str, reins: &Reins) -> Value {
    let before = Before::now();
    if let Err(error) = launch_uri(uri) {
        return json!({ "status": "problem", "problem": format!("{error:#}") });
    }
    match before.wait_for_more(SETTINGS_SHOW_WITHIN, reins) {
        Ok(_) => json!({ "status": "done", "opened": uri }),
        Err(why) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
    }
}

fn read_theme_status() -> Result<Value, String> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(PERSONALIZE_KEY)
        .map_err(|e| format!("cannot read theme registry: {e}"))?;
    let apps_light: u32 = key.get_value("AppsUseLightTheme").unwrap_or(1);
    let sys_light: u32 = key.get_value("SystemUsesLightTheme").unwrap_or(1);
    Ok(json!({
        "status": "done",
        "apps_theme": if apps_light == 0 { "dark" } else { "light" },
        "system_theme": if sys_light == 0 { "dark" } else { "light" },
    }))
}

fn set_dark_mode(dark: bool) -> Result<Value, String> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(PERSONALIZE_KEY)
        .map_err(|e| format!("cannot open theme registry: {e}"))?;
    let val: u32 = if dark { 0 } else { 1 };
    key.set_value("AppsUseLightTheme", &val)
        .map_err(|e| format!("cannot update AppsUseLightTheme: {e}"))?;
    key.set_value("SystemUsesLightTheme", &val)
        .map_err(|e| format!("cannot update SystemUsesLightTheme: {e}"))?;
    let param = HSTRING::from("ImmersiveColorSet");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(PCWSTR::from_raw(param.as_ptr()).0 as isize),
            SMTO_ABORTIFHUNG,
            500,
            None,
        );
    }
    Ok(json!({
        "status": "done",
        "theme": if dark { "dark" } else { "light" },
    }))
}

fn query_cursor_and_screen() -> Value {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let screens = screen_all();
    let active = screen_in_use().ok();
    let model = active
        .filter(|s| s.area.contains((pt.x, pt.y)))
        .map(|s| s.to_model((pt.x, pt.y)));
    let monitors: Vec<Value> = screens
        .iter()
        .map(|s| {
            json!({
                "number": s.number,
                "left": s.area.left,
                "top": s.area.top,
                "width": s.area.width,
                "height": s.area.height,
            })
        })
        .collect();
    json!({
        "status": "done",
        "cursor_pixels": [pt.x, pt.y],
        "cursor_model_0_1000": model.map(|(x, y)| [x, y]),
        "active_screen": active.map(|s| s.number),
        "front_window": front().map(|w| w.title),
        "monitors": monitors,
    })
}

fn query_system_info() -> Value {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let mem_ok = unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok();
    let uptime_secs = unsafe { GetTickCount64() } / 1000;
    let cpus = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let monitors: Vec<String> = screen_all()
        .into_iter()
        .map(|s| format!("{}x{}", s.area.width, s.area.height))
        .collect();
    json!({
        "status": "done",
        "logical_cpus": cpus,
        "ram_total_gb": if mem_ok { (mem.ullTotalPhys as f64 / 1_073_741_824.0 * 10.0).round() / 10.0 } else { 0.0 },
        "ram_available_gb": if mem_ok { (mem.ullAvailPhys as f64 / 1_073_741_824.0 * 10.0).round() / 10.0 } else { 0.0 },
        "ram_load_percent": if mem_ok { mem.dwMemoryLoad } else { 0 },
        "uptime_minutes": uptime_secs / 60,
        "monitors": monitors,
    })
}

fn query_disk_space() -> Value {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for bit in 0..26_u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = HSTRING::from(format!("{letter}:\\"));
        let (mut avail, mut total, mut free) = (0_u64, 0_u64, 0_u64);
        if unsafe {
            GetDiskFreeSpaceExW(&root, Some(&mut avail), Some(&mut total), Some(&mut free))
        }
        .is_ok()
            && total > 0
        {
            let gb = |bytes: u64| (bytes as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
            drives.push(json!({
                "drive": format!("{letter}:"),
                "free_gb": gb(avail),
                "total_gb": gb(total),
            }));
        }
    }
    json!({ "status": "done", "drives": drives })
}

fn query_datetime() -> Value {
    let now = chrono::Local::now();
    json!({
        "status": "done",
        "iso": now.to_rfc3339(),
        "date": now.format("%A, %B %-d, %Y").to_string(),
        "time": now.format("%H:%M:%S").to_string(),
    })
}

fn ps_query(bench: &mut Bench, script: &str, reins: &Reins) -> Value {
    match bench.ask(script, QUERY_TIMEOUT, reins) {
        Ok(out) => {
            let parsed: Value = serde_json::from_str(&out).unwrap_or(Value::String(out));
            json!({ "status": "done", "data": parsed })
        }
        Err(Trouble::Stopped(why)) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
        Err(Trouble::Problem(_, msg)) => json!({ "status": "problem", "problem": msg }),
    }
}

fn lock_workstation() -> Value {
    let ok = Command::new("rundll32.exe")
        .args(["user32.dll,LockWorkStation"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
        .is_ok();
    if ok {
        json!({ "status": "done", "note": "Workstation locked." })
    } else {
        json!({ "status": "problem", "problem": "could not lock workstation" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_validates_system_request_and_optional_fields() {
        assert!(parse(&json!({})).is_err());
        let req = parse(&json!({"request": "set volume to 50", "value": 50})).unwrap();
        assert_eq!(req.request, "set volume to 50");
        assert_eq!(req.value, Some(50));
    }

    #[test]
    fn the_volume_goes_as_far_as_asked() {
        assert_eq!(volume_step(None), 0.1);
        assert_eq!(volume_step(Some(30)), 0.3);
        assert_eq!(volume_step(Some(-5)), 0.05);
        assert_eq!(volume_step(Some(0)), 0.1);
        assert_eq!(volume_step(Some(400)), 1.0);
    }

    #[test]
    fn native_read_queries_return_structured_done_json() {
        let dt = query_datetime();
        assert_eq!(dt["status"], "done");
        assert!(dt["iso"].as_str().is_some_and(|s| !s.is_empty()));

        let info = query_system_info();
        assert_eq!(info["status"], "done");
        assert!(info["logical_cpus"].as_u64().unwrap_or(0) >= 1);

        let disks = query_disk_space();
        assert_eq!(disks["status"], "done");
        assert!(!disks["drives"].as_array().unwrap().is_empty());

        let cursor = query_cursor_and_screen();
        assert_eq!(cursor["status"], "done");
        assert_eq!(cursor["cursor_pixels"].as_array().unwrap().len(), 2);
    }
}
