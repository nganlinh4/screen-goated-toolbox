//! Build-time raw-deflated embedded JS/JSON text assets.
//! Inflates once on first access and hands out `&'static str` slices.

use flate2::read::DeflateDecoder;
use std::io::Read as _;
use std::sync::{LazyLock, OnceLock};

include!(concat!(env!("OUT_DIR"), "/compressed_assets_generated.rs"));

static INFLATED_TEXT: LazyLock<String> =
    LazyLock::new(|| inflate(EMBEDDED_TEXT_DEFLATED, EMBEDDED_TEXT_RAW_LEN));

fn inflate(data: &[u8], len: usize) -> String {
    let mut raw = String::with_capacity(len);
    DeflateDecoder::new(data)
        .read_to_string(&mut raw)
        .expect("embedded compressed text assets inflate");
    assert_eq!(raw.len(), len);
    raw
}

pub(crate) fn inflate_cached(
    cache: &'static OnceLock<String>,
    data: &[u8],
    len: usize,
) -> &'static str {
    cache.get_or_init(|| inflate(data, len))
}

pub(crate) fn render(template: &str, slots: &[usize], args: &[&dyn std::fmt::Display]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(template.len());
    let mut parts = template.split('\0');
    out.push_str(parts.next().unwrap());
    for &index in slots {
        write!(out, "{}", args[index]).unwrap();
        out.push_str(parts.next().unwrap());
    }
    out
}

pub(crate) fn text(asset: TextAsset) -> &'static str {
    let (start, end) = TEXT_ASSET_RANGES[asset as usize];
    &INFLATED_TEXT[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_templates_preserve_braces_and_never_reparse_values() {
        let value = "{number}\0✨";
        let actual = sgt_templates::packed_format!(
            "{{{label}}}: {number} {label}",
            number = 17,
            label = value
        );
        assert_eq!(actual, format!("{{{value}}}: 17 {value}"));
        assert_eq!(sgt_templates::packed_str!("{{raw}}"), "{{raw}}");
    }

    #[test]
    fn compressed_blob_is_compact_and_slices_valid_utf8() {
        assert!(EMBEDDED_TEXT_DEFLATED.len() < EMBEDDED_TEXT_RAW_LEN / 2);
        assert!(!text(TextAsset::BuiltInPresetsCatalog).is_empty());
        assert!(!text(TextAsset::FitFontScriptPart1).is_empty());
        assert!(!text(TextAsset::DirectRuntime).is_empty());
    }
}
