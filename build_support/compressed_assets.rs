//! Build-time raw-deflate packing for large embedded text assets (JS/JSON).
//! Packing shared scripts and catalogs into one stream gives cross-file LZ77
//! compression while keeping source files untouched and runtime access zero-copy
//! (`&'static str`) after first inflate.

use flate2::Compression;
use flate2::write::DeflateEncoder;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;

#[path = "../src/overlay/computer_control/orb/static_page.rs"]
mod orb_page;

const ASSETS: &[(&str, &str)] = &[
    (
        "StatusRehearsal",
        "src/overlay/status_compositor/rehearsal.js",
    ),
    (
        "StatusPlacement",
        "src/overlay/status_compositor/frame_placement.js",
    ),
    (
        "StatusFonts",
        "src/overlay/status_compositor/frame_fonts.js",
    ),
    (
        "RecordingControls",
        "src/overlay/recording/control_ownership.js",
    ),
    ("RecordingLabels", "src/overlay/recording/fit_letters.js"),
    (
        "ResultNavigation",
        "src/overlay/result/navigation_runtime.js",
    ),
    (
        "CardBridge",
        "src/overlay/result/scene_compositor/card_bridge.html",
    ),
    (
        "FitFontScriptPart1",
        "src/overlay/result/markdown_view/streaming/fit_impl/fit_font_script_part1.js",
    ),
    (
        "FitFontScriptPart2",
        "src/overlay/result/markdown_view/streaming/fit_impl/fit_font_script_part2.js",
    ),
    (
        "SceneRuntime",
        "src/overlay/result/scene_compositor/scene_runtime.js",
    ),
    (
        "SceneFrameRuntime",
        "src/overlay/result/scene_compositor/scene_frame_runtime.js",
    ),
    (
        "SceneCommandHelpers",
        "src/overlay/result/scene_compositor/scene_command_helpers.js",
    ),
    (
        "SceneBatchRuntime",
        "src/overlay/result/scene_compositor/scene_batch_runtime.js",
    ),
    (
        "DirectRuntime",
        "src/overlay/result/scene_compositor/direct_runtime.js",
    ),
    (
        "RendererBootstrap",
        "src/overlay/result/scene_compositor/renderer_bootstrap.js",
    ),
    (
        "FootprintRuntime",
        "src/overlay/result/scene_compositor/footprint_runtime.js",
    ),
    (
        "SurfaceRuntime",
        "src/overlay/result/scene_compositor/surface_runtime.js",
    ),
    (
        "ButtonSceneRuntime",
        "src/overlay/result/scene_compositor/button_scene_runtime.js",
    ),
    (
        "ShapeRuntime",
        "src/overlay/result/scene_compositor/shape_runtime.js",
    ),
    (
        "DomPatchRuntime",
        "src/overlay/result/scene_compositor/dom_patch_runtime.js",
    ),
    (
        "RevealRuntime",
        "src/overlay/result/scene_compositor/reveal_runtime.js",
    ),
    (
        "RectangleGlow",
        "src/overlay/result/scene_compositor/rectangle_glow.js",
    ),
    (
        "ContourField",
        "src/overlay/result/scene_compositor/contour_field.js",
    ),
    (
        "ContourMotion",
        "src/overlay/result/scene_compositor/contour_motion.js",
    ),
    (
        "ContourGpu",
        "src/overlay/result/scene_compositor/contour_gpu.js",
    ),
    (
        "ContourRuntime",
        "src/overlay/result/scene_compositor/contour_runtime.js",
    ),
    (
        "ResizeTypographyRuntime",
        "src/overlay/result/scene_compositor/resize_typography_runtime.js",
    ),
    (
        "ResizeRuntime",
        "src/overlay/result/scene_compositor/resize_runtime.js",
    ),
    (
        "SourceImageRuntime",
        "src/overlay/result/scene_compositor/source_image_runtime.js",
    ),
    (
        "AcceptanceCapture",
        "src/overlay/result/scene_compositor/acceptance_capture.js",
    ),
    (
        "HostFrames",
        "src/overlay/renderer_supervisor/host_frames.js",
    ),
    (
        "HostCommandRuntime",
        "src/overlay/result/scene_compositor/host_command_runtime.js",
    ),
    (
        "SettledRevealRuntime",
        "src/overlay/result/scene_compositor/settled_reveal_runtime.js",
    ),
    (
        "ControlLocalizationRuntime",
        "src/overlay/result/scene_compositor/control_surface/localization_runtime.js",
    ),
    (
        "ControlTooltipRuntime",
        "src/overlay/result/scene_compositor/control_surface/tooltip_runtime.js",
    ),
    (
        "ControlSourceAnchor",
        "src/overlay/result/scene_compositor/control_surface/source_anchor.js",
    ),
    (
        "ControlSourceDock",
        "src/overlay/result/scene_compositor/control_surface/source_dock.js",
    ),
    (
        "ControlPlacement",
        "src/overlay/result/scene_compositor/control_surface/placement.js",
    ),
    (
        "ControlSourceGeometry",
        "src/overlay/result/scene_compositor/control_surface/source_geometry.js",
    ),
    (
        "ControlProcessingPreview",
        "src/overlay/result/scene_compositor/control_surface/processing_preview.js",
    ),
    (
        "ControlLayoutRuntime",
        "src/overlay/result/scene_compositor/control_surface/layout_runtime.js",
    ),
    (
        "RealtimeCardLogic",
        "ui-shared/live-translate/realtime_overlay/logic.js",
    ),
    (
        "RealtimeCardSession",
        "src/overlay/realtime_webview/card_session.js",
    ),
    (
        "RealtimeDragRuntime",
        "src/overlay/html_components/js_main/drag_runtime.js",
    ),
    (
        "RealtimeVocabularyEditor",
        "src/overlay/html_components/js_main/vocabulary_editor.js",
    ),
    (
        "ImageToSvgStateContract",
        "parity-fixtures/image-to-svg/state-contract.json",
    ),
    ("ComponentCatalogV1", "component-catalog/catalog-v1.json"),
    (
        "UpdateCatalogSourcesV1",
        "component-delivery/update-catalog-v1.sources.json",
    ),
    ("BuiltInPresetsCatalog", "catalog/presets.json"),
    ("WhisperLanguagesCatalog", "catalog/whisper-languages.json"),
    (
        "DownloadableBackgroundsManifest",
        "screen-record/src/config/downloadable-backgrounds.json",
    ),
];

pub fn generate(manifest_dir: &Path, out_dir: &Path) {
    let mut raw = Vec::new();
    let mut ranges = Vec::with_capacity(ASSETS.len());

    for &(variant, rel_path) in ASSETS {
        println!("cargo:rerun-if-changed={rel_path}");
        let full_path = manifest_dir.join(rel_path);
        let text = fs::read_to_string(&full_path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", full_path.display()));
        let start = raw.len();
        raw.extend_from_slice(text.as_bytes());
        ranges.push((variant, start, raw.len()));
    }

    write_if_changed(&out_dir.join("embedded_text.bin"), &compress(&raw));
    // Keep this optional page out of the shared stream inflated on startup.
    let orb = orb_page::assemble();
    write_if_changed(&out_dir.join("orb_page.bin"), &compress(orb.as_bytes()));

    let mut generated = String::from("// @generated by build_support/compressed_assets.rs\n");
    writeln!(generated, "const ORB_PAGE_LEN: usize = {};", orb.len()).unwrap();
    generated
        .push_str("#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub(crate) enum TextAsset {\n");
    for &(variant, _, _) in &ranges {
        writeln!(generated, "    {variant},").unwrap();
    }
    generated.push_str("}\n\n");
    writeln!(
        generated,
        "const EMBEDDED_TEXT_RAW_LEN: usize = {};",
        raw.len()
    )
    .unwrap();
    generated.push_str(
        "const EMBEDDED_TEXT_DEFLATED: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/embedded_text.bin\"));\n\n",
    );
    generated.push_str("const TEXT_ASSET_RANGES: &[(usize, usize)] = &[\n");
    for &(_, start, end) in &ranges {
        writeln!(generated, "    ({start}, {end}),").unwrap();
    }
    generated.push_str("];\n");

    write_if_changed(
        &out_dir.join("compressed_assets_generated.rs"),
        generated.as_bytes(),
    );
}

fn compress(raw: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(raw)
        .expect("compress embedded text assets");
    encoder
        .finish()
        .expect("finalize embedded text compression")
}

fn write_if_changed(path: &Path, bytes: &[u8]) {
    if fs::read(path).is_ok_and(|existing| existing == bytes) {
        return;
    }
    fs::write(path, bytes)
        .unwrap_or_else(|err| panic!("failed to write {}: {err}", path.display()));
}
