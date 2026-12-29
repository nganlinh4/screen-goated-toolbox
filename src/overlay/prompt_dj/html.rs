use anyhow::Result;

use crate::component_registry::web_assets::{WebAssetComponent, WebAssetPack};

/// Build a self-contained HTML with CSS/JS/font inlined.
/// Served via the shared font server so all WebViews share one browser process.
pub fn build_inlined_html() -> Result<(String, WebAssetPack)> {
    crate::component_registry::web_assets::open_inlined_html(WebAssetComponent::PromptDj)
}
