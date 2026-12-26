use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::worker::Files;
use super::*;
use crate::component_registry::{canonical_regular_dir, canonical_regular_file};

const fn screen(width: i32, height: i32) -> Screen {
    Screen {
        area: Area {
            left: 0,
            top: 0,
            width,
            height,
        },
        number: 1,
        count: 1,
    }
}

#[test]
fn the_piece_around_a_hint_grows_with_the_monitor() {
    assert_eq!(piece_size(screen(1920, 1080).area), (768, 540));
    assert_eq!(piece_size(screen(2560, 1080).area), (768, 540));
    assert_eq!(piece_size(screen(3840, 2160).area), (1152, 1080));
}

#[test]
fn an_answer_far_from_the_hint_is_about_something_else() {
    let wide = screen(2560, 1080);
    assert!(is_near(wide, (1100, 500), (1280, 540)));
    assert!(!is_near(wide, (713, 1047), (225, 956)));
    // The other side of the monitor, and the other end of a tall one.
    assert!(!is_near(wide, (200, 540), (1280, 540)));
    assert!(!is_near(screen(1080, 1920), (540, 1800), (540, 960)));
}

#[test]
fn nothing_is_asked_without_a_name() {
    let search = Search::new(screen(1920, 1080), "  ");
    let check = || Err("asked");
    assert_eq!(search.near((10, 10), check), Ok(None));
    assert_eq!(search.anywhere(check), Ok(None));
}

/// End-to-end smoke test against already-installed local visual grounder
/// components under `SGT_SMOKE_COMPONENTS_DIR`; the folder of the VC runtime is
/// given in `SGT_SMOKE_VC_RUNTIME_DIR`.
#[test]
#[ignore]
fn real_installed_grounder_starts_and_localizes() {
    let folder = |name: &str| {
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
    };
    let root = folder("SGT_SMOKE_COMPONENTS_DIR");
    let file = |path: &str| canonical_regular_file(&root.join(path), "smoke file").unwrap();
    let vc_runtime: &Path = &folder("SGT_SMOKE_VC_RUNTIME_DIR");
    let models = "visual-grounder-deixis-0.8b/1.0.0/models/deixis-0.8b";
    let files = Files {
        server: file("llama-vulkan-runtime/b13683/bin/x64/llama-server.exe"),
        model: file(&format!("{models}/Deixis-0.8B-Q4_K_M.gguf")),
        projector: file(&format!("{models}/mmproj-Deixis-0.8B-Q8_0.gguf")),
        vc_runtime: canonical_regular_dir(vc_runtime, "smoke VC runtime").unwrap(),
    };
    let worker = Worker::launch(&files, &Arc::new(()), &AtomicBool::new(false)).unwrap();
    let screen = crate::overlay::computer_control::eyes::screen_in_use().unwrap();
    let picture = crate::overlay::computer_control::eyes::screen_picture_within(
        screen,
        screen.area,
        worker.backend().longest_side(),
    )
    .unwrap();
    let ask = |prompt: String| {
        let started = Instant::now();
        let raw = worker.ask(&picture, &prompt, started + Duration::from_secs(60));
        eprintln!("{raw:?} after {:?}", started.elapsed());
        raw.unwrap()
    };
    let point = ask(parse::click_prompt("taskbar Start button"));
    let area = ask(parse::box_prompt("taskbar Start button"));
    worker.shutdown();
    assert!(parse::parse_point(&point, screen).is_some());
    assert!(parse::parse_box(&area, screen).is_some());
}
