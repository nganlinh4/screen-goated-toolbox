//! Expand values inside their owning script first, then assemble the document
//! once. Inserted scripts and libraries are never scanned for unrelated slots.
use crate::compressed_assets::{TextAsset, text};

pub(super) fn render(card_css_json: &str) -> String {
    let radius = crate::overlay::BOX_CORNER_RADIUS_PHYSICAL_PX.to_string();
    let scene = text(TextAsset::SceneRuntime).replace("__SGT_CARD_CSS_JSON__", card_css_json);
    let helpers = text(TextAsset::SceneCommandHelpers).replace("__SGT_BOX_RADIUS_PX__", &radius);
    let resize = text(TextAsset::ResizeRuntime)
        .replace(
            "__SGT_MIN_WINDOW_WIDTH_PX__",
            &crate::overlay::result::event_handler::MIN_WINDOW_WIDTH.to_string(),
        )
        .replace(
            "__SGT_MIN_WINDOW_HEIGHT_PX__",
            &crate::overlay::result::event_handler::MIN_WINDOW_HEIGHT.to_string(),
        );
    let export_css = serde_json::to_string(&super::font::face_css("__SGT_EXPORT_FONT_URL__"))
        .expect("font CSS must serialize");
    let image_host =
        text(TextAsset::SourceImageRuntime).replace("__SGT_EXPORT_FONT_CSS_JSON__", &export_css);
    let has_font = super::font::bytes().is_some();
    let (font_face, optional_font) = if has_font {
        (super::font::face_css("font.woff2"), "")
    } else {
        (String::new(), "window.__SGT_FONT_OPTIONAL__ = true;\n")
    };
    let has_results = crate::ui_assets::result_assets_ready();
    let grid = has_results
        .then(crate::overlay::html_components::grid_js::get_lib_js)
        .unwrap_or_default();
    let katex = has_results
        .then(crate::overlay::html_components::katex::get_lib_js)
        .unwrap_or_default();
    sgt_templates::packed_text_format!(
        r#"<!doctype html>
<html><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<style id="sgt-theme-css"></style><style id="sgt-controls-theme-css"></style>
<style>{font_face}{katex_font_face}{button_css}
html,body,#scene{{position:fixed;inset:0;margin:0;overflow:hidden;background:transparent}}
body{{font-family:'Google Sans Flex';user-select:none}}
#scene{{pointer-events:none}}
.font-prewarm{{position:absolute;visibility:hidden;pointer-events:none;font:400 16px 'Google Sans Flex'}}
.result-card{{position:absolute;overflow:hidden;border-radius:var(--sgt-box-radius,{radius}px);pointer-events:auto;
  left:0;top:0;box-shadow:inset 0 0 0 1px var(--result-outline);contain:layout paint style;user-select:text}}
.result-card[data-presentation="text_only"]{{background:transparent!important;box-shadow:none;border-radius:3px;pointer-events:auto;user-select:text}}
.processing-glow{{position:absolute;inset:0;z-index:3;width:100%;height:100%;overflow:hidden;pointer-events:none;opacity:0}}
.result-card[data-surface="native"]{{background:transparent!important;box-shadow:none!important}}
.region-backdrop{{position:absolute;inset:0;width:100%;height:100%;object-fit:fill;pointer-events:none;z-index:0}}
.card-visual-surface{{position:absolute;inset:0;width:100%;height:100%;overflow:hidden;pointer-events:auto}}
.source-backdrops{{position:absolute;inset:0;pointer-events:none;z-index:0}}
.source-backdrop-card{{position:absolute;left:0;top:0;overflow:hidden;pointer-events:none}}
.direct-host,.result-frame{{position:absolute;inset:0;z-index:1;display:block;width:100%;height:100%;border:0;background:transparent;user-select:text}}
.direct-host,.result-frame{{pointer-events:auto}}
.result-frame{{border-radius:inherit;clip-path:inset(0 round var(--sgt-box-radius,{radius}px))}}
.result-card[data-source-replacement="true"]{{border-radius:0;box-shadow:none}}
.result-card[data-source-replacement="true"] .result-frame{{border-radius:0;clip-path:none}}
.direct-host[hidden],.result-frame[hidden]{{display:none!important}}
.result-card[data-presentation="text_only"] .direct-host,.result-card[data-presentation="text_only"] .result-frame{{user-select:text;cursor:text}}
.resize-handle{{position:absolute;z-index:4;touch-action:none;user-select:none}}
.resize-handle[data-edge="n"],.resize-handle[data-edge="s"]{{left:calc(8px * var(--sgt-monitor-scale,1));right:calc(8px * var(--sgt-monitor-scale,1));height:calc(6px * var(--sgt-monitor-scale,1));cursor:ns-resize}}
.resize-handle[data-edge="n"]{{top:0}}.resize-handle[data-edge="s"]{{bottom:0}}
.resize-handle[data-edge="e"],.resize-handle[data-edge="w"]{{top:calc(8px * var(--sgt-monitor-scale,1));bottom:calc(8px * var(--sgt-monitor-scale,1));width:calc(6px * var(--sgt-monitor-scale,1));cursor:ew-resize}}
.resize-handle[data-edge="e"]{{right:0}}.resize-handle[data-edge="w"]{{left:0}}
.resize-handle[data-edge="nw"],.resize-handle[data-edge="ne"],.resize-handle[data-edge="sw"],.resize-handle[data-edge="se"]{{width:calc(10px * var(--sgt-monitor-scale,1));height:calc(10px * var(--sgt-monitor-scale,1))}}
.resize-handle[data-edge="nw"]{{left:0;top:0;cursor:nwse-resize}}.resize-handle[data-edge="ne"]{{right:0;top:0;cursor:nesw-resize}}
.resize-handle[data-edge="sw"]{{left:0;bottom:0;cursor:nesw-resize}}.resize-handle[data-edge="se"]{{right:0;bottom:0;cursor:nwse-resize}}
.result-card[data-source-replacement="true"] .resize-handle{{display:none}}
</style></head><body><span class="font-prewarm" aria-hidden="true">SGT</span>
<main id="scene"></main><aside id="button-container"></aside>
<script>{grid}</script><script>{katex}</script><script>{shape}</script><script>{dom_patch}</script><script>{reveal}</script><script>{direct}</script><script>{glow}{field}{motion}{gpu}{contour}</script><script>{typography}</script><script>{resize}</script>
<script>{footprint}{surface}
window.__SGT_RUN_FIT__ = function(streaming) {{ {fit} }};
{scene}{frames}{helpers}{batch}
{image_host}{host_commands}

</script><script>{button_script}</script><script>{button_scene}</script><script>{settled_reveal}</script><script>{host_frames}
installHostFrames(window.applyHostCommand);
{capture}{optional_font}{bootstrap}</script>
</body>
</html>"#,
        katex_font_face = crate::overlay::html_components::katex::get_font_face_css("katex-fonts/"),
        button_css = super::control_surface::document_css(),
        shape = text(TextAsset::ShapeRuntime),
        dom_patch = text(TextAsset::DomPatchRuntime),
        reveal = text(TextAsset::RevealRuntime),
        direct = text(TextAsset::DirectRuntime),
        glow = text(TextAsset::RectangleGlow),
        field = text(TextAsset::ContourField),
        motion = text(TextAsset::ContourMotion),
        gpu = text(TextAsset::ContourGpu),
        contour = text(TextAsset::ContourRuntime),
        typography = text(TextAsset::ResizeTypographyRuntime),
        footprint = text(TextAsset::FootprintRuntime),
        surface = text(TextAsset::SurfaceRuntime),
        fit = crate::overlay::result::markdown_view::fit::runtime_fit_script(),
        frames = text(TextAsset::SceneFrameRuntime),
        batch = text(TextAsset::SceneBatchRuntime),
        host_commands = text(TextAsset::HostCommandRuntime),
        button_script = super::control_surface::document_script(),
        button_scene = text(TextAsset::ButtonSceneRuntime),
        settled_reveal = text(TextAsset::SettledRevealRuntime),
        host_frames = text(TextAsset::HostFrames),
        capture = if super::acceptance_offscreen() {
            text(TextAsset::AcceptanceCapture)
        } else {
            ""
        },
        bootstrap = text(TextAsset::RendererBootstrap),
    )
}
