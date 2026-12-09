//! Source-contract guard ensuring production overlay windows cannot bypass
//! `crate::overlay::shell_policy` or pass creation-time `WS_VISIBLE`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Standard top-level windows with `WS_EX_APPWINDOW` that are intentionally
/// managed by the Shell as normal applications rather than overlays.
const APP_WINDOWS: &[&str] = &[
    "src/overlay/app_window_host.rs",
    "src/overlay/screen_record/webview_setup.rs",
];

/// Hidden, non-topmost message/controller/probe windows never revealed over
/// user applications.
const HIDDEN_NON_TOPMOST_HELPERS: &[&str] = &[
    "src/overlay/process/window.rs",
    "src/overlay/realtime_webview/manager.rs",
    "src/overlay/recording/window.rs",
    "src/overlay/result/scene_compositor/control_surface/work_areas.rs",
];

#[test]
fn production_overlay_windows_apply_shell_policy_before_first_show() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src/overlay", "src/gui"] {
        collect_rs_files(&root.join(dir), &mut files);
    }

    let app_allow: BTreeSet<&str> = APP_WINDOWS.iter().copied().collect();
    let helper_allow: BTreeSet<&str> = HIDDEN_NON_TOPMOST_HELPERS.iter().copied().collect();
    let mut seen_app = BTreeSet::new();
    let mut seen_helper = BTreeSet::new();
    let mut violations = Vec::new();

    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if is_skipped_file(&rel) {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read rust source");
        let prod = strip_cfg_test_items(&strip_comments_and_strings(&raw));

        for (open_idx, close_idx, args) in find_calls(&prod, "CreateWindowExW") {
            let line = 1 + raw[..open_idx].bytes().filter(|&b| b == b'\n').count();
            if args.len() != 12 {
                violations.push(format!("{rel}:{line}: expected 12 CreateWindowExW args"));
                continue;
            }
            let ex_style = args[0];
            let style = args[3];
            let parent = args[8];
            if has_ident(parent, "HWND_MESSAGE") || has_ident(style, "WS_CHILD") {
                continue;
            }
            if app_allow.contains(rel.as_str()) {
                seen_app.insert(rel.clone());
                if !has_ident(ex_style, "WS_EX_APPWINDOW") {
                    violations.push(format!(
                        "{rel}:{line}: listed in APP_WINDOWS without WS_EX_APPWINDOW"
                    ));
                }
                continue;
            }
            if helper_allow.contains(rel.as_str()) {
                seen_helper.insert(rel.clone());
                if has_ident(ex_style, "WS_EX_TOPMOST") || has_ident(style, "WS_VISIBLE") {
                    violations.push(format!(
                        "{rel}:{line}: helper window must stay hidden and non-topmost"
                    ));
                }
                continue;
            }
            if has_ident(style, "WS_VISIBLE") {
                violations.push(format!(
                    "{rel}:{line}: CreateWindowExW must not set WS_VISIBLE on an overlay"
                ));
            }
            let trailing = prod[close_idx + 1..].trim_start();
            let chains_prepare = trailing
                .strip_prefix(".and_then(")
                .map(|rest| rest.trim_start())
                .is_some_and(|rest| {
                    rest.starts_with("crate::overlay::shell_policy::prepare)")
                        || rest.starts_with("shell_policy::prepare)")
                });
            if !chains_prepare {
                violations.push(format!(
                    "{rel}:{line}: route overlay creation through shell_policy::create_window or chain shell_policy::prepare"
                ));
            }
        }

        for (open_idx, _, args) in find_calls(&prod, "shell_policy::create_window") {
            let line = 1 + raw[..open_idx].bytes().filter(|&b| b == b'\n').count();
            if args.len() == 12 && has_ident(args[3], "WS_VISIBLE") {
                violations.push(format!(
                    "{rel}:{line}: shell_policy::create_window must not set WS_VISIBLE"
                ));
            }
        }
    }

    for entry in app_allow {
        if !seen_app.contains(entry) {
            violations.push(format!("{entry}: stale entry in APP_WINDOWS allowlist"));
        }
    }
    for entry in helper_allow {
        if !seen_helper.contains(entry) {
            violations.push(format!(
                "{entry}: stale entry in HIDDEN_NON_TOPMOST_HELPERS allowlist"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "Overlay shell policy violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn overlays_do_not_reintroduce_one_pixel_shorter_virtual_screen_hacks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src/overlay", "src/gui"] {
        collect_rs_files(&root.join(dir), &mut files);
    }

    let mut violations = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if is_skipped_file(&rel) {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read rust source");
        let prod = strip_cfg_test_items(&strip_comments_and_strings(&raw));
        let compact: String = prod.chars().filter(|c| !c.is_whitespace()).collect();
        for forbidden in [
            "GetSystemMetrics(SM_CYVIRTUALSCREEN)-1",
            "GetSystemMetrics(SM_CYSCREEN)-1",
        ] {
            if compact.contains(forbidden) {
                violations.push(format!(
                    "{rel}: found `{forbidden}`; use full virtual bounds with shell_policy instead"
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "Legacy 1px fullscreen workarounds detected:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_rust_contains_no_static_mut_globals() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "native"] {
        collect_rs_files(&root.join(dir), &mut files);
    }

    let mut violations = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel.contains("/target/") || is_skipped_file(&rel) {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read rust source");
        let prod = strip_cfg_test_items(&strip_comments_and_strings(&raw));
        let mut search = 0;
        while let Some(rel_pos) = prod[search..].find("static") {
            let start = search + rel_pos;
            let after_static = start + "static".len();
            let left_ok = start == 0 || !is_ident_byte(prod.as_bytes()[start - 1]);
            let rest = &prod[after_static..];
            let trimmed = rest.trim_start();
            let ws_skipped = rest.len() - trimmed.len();
            if left_ok
                && ws_skipped > 0
                && let Some(after_mut) = trimmed.strip_prefix("mut")
                && after_mut
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_whitespace())
            {
                let line = 1 + raw[..start].bytes().filter(|&b| b == b'\n').count();
                violations.push(format!(
                    "{rel}:{line}: `static mut` is forbidden in production code"
                ));
            }
            search = after_static;
        }
    }

    assert!(
        violations.is_empty(),
        "Mutable global `static mut` declarations found:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_code_uses_centralized_win32_raii_helpers() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "native"] {
        collect_rs_files(&root.join(dir), &mut files);
    }

    let forbidden: &[(&str, &[&str], &str)] = &[
        (
            "SetWindowRgn",
            &[],
            "use shell_policy::replace_window_rgn or clear_visible_region",
        ),
        (
            "AttachThreadInput",
            &[],
            "use shell_policy::ThreadInputAttachment",
        ),
        ("SetWindowsHookExW", &[], "use shell_policy::HookGuard"),
        (
            "SetWinEventHook",
            &[],
            "use shell_policy::WinEventHookGuard",
        ),
        ("CoInitialize", &[], "use crate::com_scope::ComScope"),
        (
            "CoInitializeEx",
            &[
                "src/com_scope.rs",
                "src/initialization.rs",
                "native/recorder_worker/src/initialization.rs",
            ],
            "use crate::com_scope::ComScope",
        ),
        (
            "CoUninitialize",
            &["src/com_scope.rs"],
            "use crate::com_scope::ComScope",
        ),
        (
            "OpenClipboard",
            &["src/win_raii.rs"],
            "use crate::win_raii::ClipboardGuard",
        ),
        (
            "GlobalLock",
            &["src/win_raii.rs"],
            "use crate::win_raii::GlobalLockGuard",
        ),
        (
            "CoTaskMemFree",
            &["src/win_raii.rs"],
            "use crate::win_raii::CoTaskMemGuard",
        ),
        (
            "LocalFree",
            &["src/win_raii.rs"],
            "use crate::win_raii::LocalMemGuard",
        ),
        ("GetDC", &["src/win_gdi.rs"], "use crate::win_gdi::WindowDc"),
        (
            "CreateCompatibleDC",
            &["src/win_gdi.rs"],
            "use crate::win_gdi::MemoryDc",
        ),
    ];

    let mut violations = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if is_skipped_file(&rel) {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read rust source");
        let prod = strip_cfg_test_items(&strip_comments_and_strings(&raw));
        for &(callee, allowed, guidance) in forbidden {
            if allowed.contains(&rel.as_str()) {
                continue;
            }
            for (open_idx, _, _) in find_calls(&prod, callee) {
                let line = 1 + raw[..open_idx].bytes().filter(|&b| b == b'\n').count();
                violations.push(format!("{rel}:{line}: raw `{callee}` call; {guidance}"));
            }
        }
        for (open_idx, close_idx, _) in find_calls(&prod, "GetMessageW") {
            let trailing = prod[close_idx + 1..].trim_start();
            if trailing.starts_with(".as_bool()") || trailing.starts_with(".into()") {
                let line = 1 + raw[..open_idx].bytes().filter(|&b| b == b'\n').count();
                violations.push(format!(
                    "{rel}:{line}: `GetMessageW` treats -1 as truthy with `.as_bool()`/`.into()`; check `.0 > 0`"
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Centralized Win32 helper violations:\n{}",
        violations.join("\n")
    );
}

fn is_skipped_file(rel: &str) -> bool {
    rel == "src/overlay/shell_policy.rs"
        || rel == "src/overlay/shell_policy_contract_tests.rs"
        || rel.ends_with("_tests.rs")
        || rel.ends_with("/tests.rs")
        || rel.ends_with("/test_support.rs")
        || rel.ends_with("/native_verification.rs")
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) != Some("target") {
                collect_rs_files(&path, out);
            }
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Replace comments and string/char literal bodies with spaces while preserving
/// byte length and newlines so line numbers map cleanly back to the raw file.
fn strip_comments_and_strings(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = vec![b' '; bytes.len()];
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            out[i] = b'\n';
            i += 1;
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < bytes.len() && depth > 0 {
                if bytes[i] == b'\n' {
                    out[i] = b'\n';
                    i += 1;
                } else if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else if bytes[i] == b'r'
            && (i == 0
                || !is_ident_byte(bytes[i - 1])
                || (bytes[i - 1] == b'b' && (i == 1 || !is_ident_byte(bytes[i - 2]))))
        {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] == b'#' {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' {
                let hashes = j - (i + 1);
                i = j + 1;
                while i < bytes.len() {
                    if bytes[i] == b'\n' {
                        out[i] = b'\n';
                    } else if bytes[i] == b'"'
                        && i + 1 + hashes <= bytes.len()
                        && bytes[i + 1..i + 1 + hashes].iter().all(|&b| b == b'#')
                    {
                        i += 1 + hashes;
                        break;
                    }
                    i += 1;
                }
            } else {
                out[i] = bytes[i];
                i += 1;
            }
        } else if bytes[i] == b'\'' {
            if i + 2 < bytes.len() && bytes[i + 2] == b'\'' && bytes[i + 1] != b'\\' {
                i += 3;
            } else if i + 3 < bytes.len() && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
                i += 4;
            } else {
                out[i] = bytes[i];
                i += 1;
            }
        } else if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\n' {
                    out[i] = b'\n';
                } else if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            out[i] = bytes[i];
            i += 1;
        }
    }
    String::from_utf8(out).expect("ascii-masked utf8")
}

/// Blank out `#[cfg(test)]` and `#[cfg(all(test, ...))]` items (braced blocks
/// or semicolon-terminated items) while keeping byte offsets and newlines intact.
fn strip_cfg_test_items(src: &str) -> String {
    let mut out = src.as_bytes().to_vec();
    let bytes = src.as_bytes();
    let mut search = 0;
    while let Some(rel_pos) = src[search..].find("#[cfg(") {
        let start = search + rel_pos;
        let expr_start = start + "#[cfg(".len();
        let mut attr_depth = 1usize;
        let mut i = expr_start;
        while i < bytes.len() && attr_depth > 0 {
            match bytes[i] {
                b'(' => attr_depth += 1,
                b')' => attr_depth -= 1,
                _ => {}
            }
            i += 1;
        }
        if attr_depth != 0 {
            break;
        }
        let expr = &src[expr_start..i - 1];
        if !is_test_only_cfg(expr) {
            search = i;
            continue;
        }
        if i < bytes.len() && bytes[i] == b']' {
            i += 1;
        }
        let mut depth = 0usize;
        let mut saw_brace = false;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    saw_brace = true;
                    depth += 1;
                }
                b'}' if saw_brace => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                b';' if !saw_brace => {
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        for slot in &mut out[start..i] {
            if *slot != b'\n' {
                *slot = b' ';
            }
        }
        search = i;
    }
    String::from_utf8(out).expect("utf8 preserved")
}

fn is_test_only_cfg(expr: &str) -> bool {
    let trimmed = expr.trim();
    if trimmed == "test" {
        return true;
    }
    let Some(inner) = trimmed
        .strip_prefix("all(")
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return false;
    };
    let mut depth = 0usize;
    let mut part_start = 0;
    for (idx, b) in inner.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                if inner[part_start..idx].trim() == "test" {
                    return true;
                }
                part_start = idx + 1;
            }
            _ => {}
        }
    }
    inner[part_start..].trim() == "test"
}

fn find_calls<'a>(src: &'a str, callee: &str) -> Vec<(usize, usize, Vec<&'a str>)> {
    let needle = format!("{callee}(");
    let mut results = Vec::new();
    let bytes = src.as_bytes();
    let mut search = 0;
    while let Some(rel_pos) = src[search..].find(&needle) {
        let start = search + rel_pos;
        let prev_is_ident = start > 0 && is_ident_byte(bytes[start - 1]);
        if prev_is_ident {
            search = start + needle.len();
            continue;
        }
        let open = start + callee.len();
        let mut depth = 1usize;
        let mut arg_start = open + 1;
        let mut args = Vec::new();
        let mut i = open + 1;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        let tail = src[arg_start..i].trim();
                        if !tail.is_empty() {
                            args.push(tail);
                        }
                        results.push((start, i, args));
                        break;
                    }
                }
                b',' if depth == 1 => {
                    args.push(src[arg_start..i].trim());
                    arg_start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        search = i.max(start + needle.len());
    }
    results
}

fn has_ident(expr: &str, ident: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut search = 0;
    while let Some(rel_pos) = expr[search..].find(ident) {
        let start = search + rel_pos;
        let end = start + ident.len();
        let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        search = end;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}
