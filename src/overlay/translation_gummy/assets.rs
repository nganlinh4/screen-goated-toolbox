//! Installed frontend bundle inlined into a single page.

use anyhow::Result;

use crate::component_registry::web_assets::{WebAssetComponent, WebAssetPack};

pub(super) fn build_inlined_html() -> Result<(String, WebAssetPack)> {
    crate::component_registry::web_assets::open_inlined_html(WebAssetComponent::TranslationGummy)
}
