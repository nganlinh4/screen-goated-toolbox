//! Installed frontend bundle inlined into a self-contained HTML page.

use anyhow::Result;

use crate::component_registry::web_assets::{WebAssetComponent, WebAssetPack};

pub(super) fn build_inlined_html() -> Result<(String, WebAssetPack)> {
    crate::component_registry::web_assets::open_inlined_html(WebAssetComponent::TtsPlayground)
}
