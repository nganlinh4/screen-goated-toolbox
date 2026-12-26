//! Portable argument parsers for Action Core tool calls (`look`, `open_url`,
//! `playback`, `program`, `system`).

use serde_json::Value;

use crate::types::{LookRequest, PlaybackAction, PlaybackRequest, ProgramRequest, SystemRequest};

const MIN_REGION_SPAN: f64 = 20.0;
const DEFAULT_PROGRAM_TIMEOUT_S: u64 = 60;
const MAX_PROGRAM_TIMEOUT_S: u64 = 600;
const MAX_PROGRAM_CHARS: usize = 60_000;

pub fn parse_look(args: &Value) -> Result<LookRequest, String> {
    let num = |k: &str| args.get(k).and_then(Value::as_f64);
    let bounds = [num("left"), num("top"), num("right"), num("bottom")];
    let present = bounds.iter().filter(|v| v.is_some()).count();
    let area = match present {
        0 => None,
        4 => {
            let [Some(l), Some(t), Some(r), Some(b)] = bounds else {
                unreachable!()
            };
            let clamp = |v: f64| v.clamp(0.0, 1000.0);
            let (left, top, right, bottom) = (clamp(l), clamp(t), clamp(r), clamp(b));
            if right - left < MIN_REGION_SPAN || bottom - top < MIN_REGION_SPAN {
                return Err(
                    "zoom region requires right > left + 20 and bottom > top + 20 (in 0..1000)"
                        .into(),
                );
            }
            Some([left, top, right, bottom])
        }
        _ => {
            return Err(
                "pass all four of left, top, right, bottom (0..1000) to zoom, or omit all four"
                    .into(),
            );
        }
    };
    let screen = args
        .get("screen")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    Ok(LookRequest {
        screen,
        name: String::new(),
        area,
    })
}

pub fn parse_open_url(args: &Value) -> Result<String, String> {
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "url is missing".to_string())?;
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("open_url requires an http:// or https:// URL".to_string());
    }
    Ok(url.to_string())
}

pub fn parse_playback(args: &Value) -> Result<PlaybackRequest, String> {
    let action = match args["action"].as_str() {
        Some("status") => PlaybackAction::Status,
        Some("pause") => PlaybackAction::Pause,
        Some("resume") | Some("play") => PlaybackAction::Play,
        Some("toggle") => PlaybackAction::Toggle,
        Some("next") => PlaybackAction::Next,
        Some("previous") | Some("prev") => PlaybackAction::Previous,
        Some("stop") => PlaybackAction::Stop,
        _ => return Err("playback needs action pause, resume or status".into()),
    };
    let player = match args.get("player") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) if !id.trim().is_empty() => Some(id.trim().to_string()),
        _ => return Err("omit player or supply a valid player ID".into()),
    };
    Ok(PlaybackRequest { action, player })
}

pub fn parse_program(args: &Value) -> Result<(String, ProgramRequest), String> {
    let text = |field: &str| args[field].as_str().map(str::trim).unwrap_or_default();
    let code = text("code");
    if code.is_empty() {
        return Err("code is missing".to_string());
    }
    if code.chars().count() > MAX_PROGRAM_CHARS {
        return Err(format!(
            "code is longer than {MAX_PROGRAM_CHARS} characters"
        ));
    }
    let seconds = args["timeout_seconds"]
        .as_u64()
        .unwrap_or(DEFAULT_PROGRAM_TIMEOUT_S)
        .clamp(1, MAX_PROGRAM_TIMEOUT_S);
    let purpose = text("purpose").to_string();
    Ok((
        purpose,
        ProgramRequest {
            source: code.to_string(),
            timeout_ms: Some(seconds * 1_000),
        },
    ))
}

#[cfg(test)]
pub(crate) fn parse_system(args: &Value) -> Result<SystemRequest, String> {
    parse_system_for_platform(args, "")
}

pub fn parse_system_for_platform(args: &Value, platform: &str) -> Result<SystemRequest, String> {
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
    let action = action_id.unwrap_or_else(|| request.to_string());
    validate_system_args(&action.to_lowercase(), request, args, platform)?;
    Ok(SystemRequest {
        action,
        args: args.clone(),
    })
}

/// Matches Windows `hands/system/audio.rs::extract_percent`.
fn extract_inline_percent(text: &str) -> Option<i64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|tok| !tok.is_empty())
        .find_map(|tok| tok.parse::<i64>().ok().filter(|v| (0..=100).contains(v)))
}

fn require_non_blank_str<'a>(
    args: &'a Value,
    field: &str,
    action: &str,
) -> Result<&'a str, String> {
    args.get(field)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{action} requires non-empty string field '{field}'"))
}

fn validate_system_args(
    action: &str,
    request: &str,
    args: &Value,
    platform: &str,
) -> Result<(), String> {
    match action {
        "clipboard_set" => {
            if !args.get("text").is_some_and(Value::is_string) {
                return Err("clipboard_set requires string field 'text'".to_string());
            }
        }
        "volume_set" => {
            let allows_inline_percent = !platform.eq_ignore_ascii_case("android");
            match args.get("value") {
                Some(v) if v.is_i64() => {}
                Some(Value::Null) | None
                    if allows_inline_percent && extract_inline_percent(request).is_some() => {}
                _ => return Err("volume_set requires integer field 'value'".to_string()),
            }
        }
        "list_files" => {
            require_non_blank_str(args, "path", action)?;
        }
        "exact_edit" => {
            require_non_blank_str(args, "path", action)?;
            require_non_blank_str(args, "expected_sha256", action)?;
            let replacements = args
                .get("replacements")
                .and_then(Value::as_array)
                .filter(|items| !items.is_empty())
                .ok_or_else(|| {
                    "exact_edit requires non-empty array field 'replacements'".to_string()
                })?;
            for item in replacements {
                let obj = item
                    .as_object()
                    .ok_or_else(|| "exact_edit replacement entry must be an object".to_string())?;
                if !obj
                    .get("old_text")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty())
                {
                    return Err(
                        "exact_edit replacement requires non-empty string 'old_text'".to_string(),
                    );
                }
                if !obj.get("new_text").is_some_and(Value::is_string) {
                    return Err("exact_edit replacement requires string 'new_text'".to_string());
                }
                if let Some(count) = obj.get("expected_count").filter(|v| !v.is_null())
                    && !count.as_i64().is_some_and(|n| n >= 1)
                {
                    return Err(
                        "exact_edit replacement 'expected_count' must be a positive integer"
                            .to_string(),
                    );
                }
            }
        }
        "save_artifact" => {
            require_non_blank_str(args, "artifact_id", action)?;
            require_non_blank_str(args, "path", action)?;
        }
        "read_artifact" => {
            require_non_blank_str(args, "artifact_id", action)?;
        }
        "browser_history" => {
            let dir = require_non_blank_str(args, "direction", action)?;
            if !matches!(dir, "back" | "forward") {
                return Err("browser_history 'direction' must be 'back' or 'forward'".to_string());
            }
        }
        "browser_eval" => {
            require_non_blank_str(args, "code", action)?;
        }
        "browser_dialog" => {
            if !args.get("accept").is_some_and(Value::is_boolean) {
                return Err("browser_dialog requires boolean field 'accept'".to_string());
            }
        }
        "browser_upload" => {
            require_non_blank_str(args, "selector", action)?;
            require_non_blank_str(args, "path", action)?;
        }
        "browser_wait_for" => {
            require_non_blank_str(args, "selector", action)?;
            if let Some(timeout) = args.get("timeout_ms").filter(|v| !v.is_null())
                && !timeout.as_i64().is_some_and(|n| n >= 1)
            {
                return Err("browser_wait_for 'timeout_ms' must be a positive integer".to_string());
            }
        }
        "launch_app" => {
            let has_name = args
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            let has_pkg = args
                .get("package")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !has_name && !has_pkg {
                return Err(
                    "launch_app requires non-empty string field 'name' or 'package'".to_string(),
                );
            }
        }
        "settings" => {
            let has_section = args
                .get("section")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            let has_target = args
                .get("target")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !has_section && !has_target {
                return Err(
                    "settings requires non-empty string field 'section' or 'target'".to_string(),
                );
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parse_accepts_full_screen_and_valid_zoom_regions() {
        assert_eq!(parse_look(&json!({})).unwrap(), LookRequest::default());
        assert_eq!(
            parse_look(&json!({ "screen": 2 })).unwrap(),
            LookRequest {
                screen: Some(2),
                name: String::new(),
                area: None,
            }
        );
        let zoom =
            parse_look(&json!({"left": 380, "top": 420, "right": 620, "bottom": 860})).unwrap();
        assert_eq!(zoom.area, Some([380.0, 420.0, 620.0, 860.0]));
        assert!(parse_look(&json!({"left": 380, "top": 420})).is_err());
        assert!(
            parse_look(&json!({"left": 500, "top": 400, "right": 505, "bottom": 600})).is_err()
        );
    }

    #[test]
    fn a_program_needs_code_and_ends_in_time() {
        assert!(parse_program(&json!({ "purpose": "nothing" })).is_err());
        assert!(parse_program(&json!({ "code": "x".repeat(MAX_PROGRAM_CHARS + 1) })).is_err());
        assert_eq!(
            parse_program(&json!({ "purpose": "a test", "code": "1", "timeout_seconds": 99_999 }))
                .unwrap()
                .1
                .timeout_ms,
            Some(MAX_PROGRAM_TIMEOUT_S * 1_000)
        );
        assert_eq!(
            parse_program(&json!({ "code": "1" })).unwrap().1.timeout_ms,
            Some(DEFAULT_PROGRAM_TIMEOUT_S * 1_000)
        );
    }

    #[test]
    fn parses_valid_and_rejects_invalid_tool_requests() {
        assert_eq!(parse_look(&json!({})).unwrap().area, None);
        assert_eq!(parse_look(&json!({})).unwrap().screen, None);
        let look_on_two = parse_look(&json!({
            "screen": 2,
            "left": 100,
            "top": 200,
            "right": 300,
            "bottom": 500
        }))
        .unwrap();
        assert_eq!(look_on_two.screen, Some(2));
        assert_eq!(look_on_two.area, Some([100.0, 200.0, 300.0, 500.0]));
        assert_eq!(
            parse_look(&json!({ "screen": 3 })).unwrap(),
            LookRequest {
                screen: Some(3),
                name: String::new(),
                area: None,
            }
        );
        assert!(parse_look(&json!({ "left": 10, "top": 20 })).is_err());
        assert!(parse_look(&json!({ "left": 10, "top": 20, "right": 20, "bottom": 200 })).is_err());

        assert_eq!(
            parse_open_url(&json!({ "url": "https://example.test" })).unwrap(),
            "https://example.test"
        );
        assert!(parse_open_url(&json!({ "url": "file:///tmp/x" })).is_err());

        assert_eq!(
            parse_playback(&json!({ "action": "status" })).unwrap(),
            PlaybackRequest {
                action: PlaybackAction::Status,
                player: None,
            }
        );
        assert_eq!(
            parse_playback(&json!({ "action": "pause", "player": "PlayerA" })).unwrap(),
            PlaybackRequest {
                action: PlaybackAction::Pause,
                player: Some("PlayerA".to_string()),
            }
        );
        assert_eq!(
            parse_playback(&json!({ "action": "resume", "player": null })).unwrap(),
            PlaybackRequest {
                action: PlaybackAction::Play,
                player: None,
            }
        );
        assert!(parse_playback(&json!({ "action": "pause", "player": "   " })).is_err());
        assert!(parse_playback(&json!({ "action": "pause", "player": 7 })).is_err());
        assert!(parse_playback(&json!({ "action": "dance" })).is_err());

        let (purpose, prog) = parse_program(
            &json!({ "purpose": "inspect", "code": "echo 1", "timeout_seconds": 12 }),
        )
        .unwrap();
        assert_eq!(purpose, "inspect");
        assert_eq!(prog.timeout_ms, Some(12_000));
        assert!(parse_program(&json!({ "purpose": "nothing" })).is_err());
        assert!(parse_program(&json!({ "code": "   " })).is_err());
        assert!(parse_program(&json!({ "code": "x".repeat(MAX_PROGRAM_CHARS + 1) })).is_err());
        assert_eq!(
            parse_program(&json!({ "code": "1" })).unwrap().1.timeout_ms,
            Some(DEFAULT_PROGRAM_TIMEOUT_S * 1_000)
        );
        assert_eq!(
            parse_program(&json!({ "code": "1", "timeout_seconds": 99_999 }))
                .unwrap()
                .1
                .timeout_ms,
            Some(MAX_PROGRAM_TIMEOUT_S * 1_000)
        );

        let sys = parse_system(&json!({ "request": "volume up", "value": 10 })).unwrap();
        assert_eq!(sys.action, "volume up");
        assert!(parse_system(&json!({})).is_err());
    }
}
