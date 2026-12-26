//! Pure portable screen-reading, control matching, listing, and motion helpers.

pub mod alike;
pub mod annotate;
pub mod matching;
pub mod page_listing;
pub mod page_selection;
pub mod page_text;
pub mod settle;

pub use alike::{Again, Finding, One, Place, Spot, Which, fitting, marked};
pub use annotate::draw_crosshair_bgra;
pub use matching::{Match, has_words, is_titled_prefix, likeness, pick, plain};
pub use page_listing::{
    drop_occluded_duplicate_fields, is_same_name, listed, notes, short_to, snapshot,
};
pub use page_selection::{Section, Selection, WRITTEN_KIND, can_own, is_known_kind, owns, select};
pub use page_text::{
    clean_text, collapse_inline, filter_by_query, looks_like_browser_address, looks_like_url,
    may_be_same_tab, strip_tab_status, truncate_chars,
};
pub use settle::{
    Patience, attended, changed, changed_around, changed_share, differ, wait_for_rest_with,
};
