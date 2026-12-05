//! Replays captured provider sessions, with their timing, through the real
//! transcript reducer and insertion worker into disposable owned editors:
//! a native EDIT (verified ranges) and an EDIT superclass that accessibility
//! cannot describe (keyboard revisions, like Scintilla or a terminal).
use super::*;
use crate::api::gemini_transcribe::TranscriptState;
use crate::overlay::utils::StreamingAutoPaste;
use crate::overlay::utils::streaming_paste::policy::sanitize;
use std::sync::{Arc, atomic::AtomicBool};

const KEYBOARD_ONLY_EDIT: &str = "SgtKeyboardOnlyEdit";

fn register_keyboard_only_edit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let mut class = WNDCLASSW::default();
        GetClassInfoW(None, w!("EDIT"), &mut class).unwrap();
        let name: Vec<u16> = KEYBOARD_ONLY_EDIT.encode_utf16().chain(Some(0)).collect();
        class.lpszClassName = PCWSTR(name.as_ptr());
        class.hInstance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            .unwrap()
            .into();
        assert!(RegisterClassW(&class) != 0);
        std::mem::forget(name);
    });
}

struct Frame {
    at: Duration,
    interim: Option<String>,
    document: Option<String>,
}

fn load(path: &std::path::Path) -> Vec<Frame> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let event: serde_json::Value = serde_json::from_str(line).ok()?;
            let text = event["text"].as_str().map(str::to_owned);
            let at = Duration::from_secs_f64(event["t"].as_f64()?);
            match event["kind"].as_str()? {
                "interim" => Some(Frame {
                    at,
                    interim: text,
                    document: None,
                }),
                "FINAL" => Some(Frame {
                    at,
                    interim: None,
                    document: text,
                }),
                _ => None,
            }
        })
        .collect()
}

/// Plays frames at their captured pace; `switch_after` documents, dictation
/// moves to a second editor the way a user changes apps mid-sentence.
fn replay(frames: &[Frame], editor: &'static str, switch_after: Option<usize>) -> (String, String) {
    let first = OwnedWindow::with_editor(editor);
    first.prepare("prefix ", 7);
    let mut second = None;
    let paste = StreamingAutoPaste::new(true, Arc::new(AtomicBool::new(false)));
    let mut transcript = TranscriptState::default();
    let started = Instant::now();
    let mut documents = 0;
    for frame in frames {
        if let Some(wait) = frame.at.checked_sub(started.elapsed()) {
            std::thread::sleep(wait);
        }
        if transcript.apply_update(frame.interim.as_deref(), frame.document.as_deref()) {
            paste.interim(&transcript.session_text());
        }
        documents += usize::from(frame.document.is_some());
        if second.is_none() && switch_after == Some(documents) {
            // A user switches apps once the words they said are on screen.
            first.wait_text(&format!("prefix {}", sanitize(&transcript.session_text())));
            let window = OwnedWindow::with_editor(editor);
            window.prepare("second ", 7);
            second = Some(window);
        }
    }
    paste.begin_drain();
    paste.final_text(&transcript.finish_pending());
    paste.finish();
    let expected = format!("prefix {}", sanitize(&transcript.committed()));
    match second {
        None => {
            first.wait_text(&expected);
            (first.read(), String::new())
        }
        Some(second) => {
            std::thread::sleep(Duration::from_millis(1_500));
            (first.read(), second.read())
        }
    }
}

#[test]
#[ignore = "replays SGT_PROVIDER_CAPTURES into disposable owned editors"]
fn captured_provider_sessions_replay_into_owned_editors() {
    let _exclusive = ACCEPTANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    register_keyboard_only_edit();
    let directory = std::env::var("SGT_PROVIDER_CAPTURES").unwrap();
    let mut captures: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    captures.sort();
    for path in captures {
        let frames = load(&path);
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        for editor in ["EDIT", KEYBOARD_ONLY_EDIT] {
            let (text, _) = replay(&frames, editor, None);
            eprintln!("[Replay] capture={name} editor={editor} text={text:?}");
        }
        let (first, second) = replay(&frames, KEYBOARD_ONLY_EDIT, Some(2));
        eprintln!("[Replay] capture={name} editor=switch first={first:?} second={second:?}");
        let carried = first.trim_start_matches("prefix ").trim();
        assert!(
            carried.is_empty() || !second.contains(carried),
            "{name}: the second app repeated the first app's text"
        );
    }
}
