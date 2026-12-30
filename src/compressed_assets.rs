//! Build-time raw-deflated embedded JS/JSON text assets.
//! Shared assets inflate once. One-off pages inflate into their owned string.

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

pub(crate) fn orb_template() -> String {
    inflate(
        include_bytes!(concat!(env!("OUT_DIR"), "/orb_page.bin")),
        ORB_PAGE_LEN,
    )
}

pub(crate) fn inflate_cached(
    cache: &'static OnceLock<String>,
    data: &[u8],
    len: usize,
) -> &'static str {
    cache.get_or_init(|| inflate(data, len))
}

fn assemble(
    template: &str,
    slots: &[(u32, u32)],
    extra: usize,
    mut insert: impl FnMut(&mut String, usize),
) -> String {
    let mut out = String::with_capacity(template.len() + extra);
    let mut start = 0;
    for &(end, index) in slots {
        let end = end as usize;
        out.push_str(&template[start..end]);
        insert(&mut out, index as usize);
        start = end;
    }
    out.push_str(&template[start..]);
    out
}

pub(crate) fn render(
    template: &str,
    slots: &[(u32, u32)],
    args: &[&dyn std::fmt::Display],
) -> String {
    use std::fmt::Write;
    assemble(template, slots, 0, |out, i| {
        write!(out, "{}", args[i]).unwrap()
    })
}

pub(crate) fn render_text(template: &str, slots: &[(u32, u32)], args: &[&str]) -> String {
    let extra = slots.iter().map(|&(_, i)| args[i as usize].len()).sum();
    assemble(template, slots, extra, |out, i| out.push_str(args[i]))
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
    fn text_slots_reserve_repeats_and_preserve_adjacent_unicode_fields() {
        let body: std::sync::Arc<str> = "©{title}\0".repeat(4096).into();
        let label = "찾기";
        let page = sgt_templates::packed_text_format!(
            "{body}—{{{title}}}{label}{body}",
            title = String::from("Đọc"),
        );
        assert_eq!(page, format!("{body}—{{Đọc}}{label}{body}"));
        assert_eq!(page.capacity(), page.len());
        assert_eq!(sgt_templates::packed_text_format!("Καλή {{}}"), "Καλή {}");
    }

    #[test]
    fn compressed_blob_is_compact_and_slices_valid_utf8() {
        assert!(EMBEDDED_TEXT_DEFLATED.len() < EMBEDDED_TEXT_RAW_LEN / 2);
        assert!(!text(TextAsset::BuiltInPresetsCatalog).is_empty());
        assert!(!text(TextAsset::FitFontScriptPart1).is_empty());
        assert!(!text(TextAsset::DirectRuntime).is_empty());
    }
}
