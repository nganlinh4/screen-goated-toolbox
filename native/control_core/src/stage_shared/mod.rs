//! Pure portable overlay geometry, item parsing, inventory, panel builders, and tie tracking.

pub mod frame;
pub mod inventory;
pub mod items;
pub mod panels;
pub mod placing;
pub mod ties;

pub use frame::{Frame, calm_map_from_glance, script_json, summarize_glance};
pub use inventory::{Entry, Inventory, SKETCH, SketchPicture, TIMER, moment_after};
pub use items::{Item, Request, marks, parse};
pub use panels::{
    Framed, MOST_MARKS, MOST_TEXT_CHARS, build_mark_batch, build_note_request,
    build_pictures_request, is_drawn, text_request,
};
pub use placing::{
    BESIDE, Given, LARGEST_THING, POINT_SIZE, Placed, SAME_BOX_FROM, TRANSIENT_MARK_STAY_SECONDS,
    Thing, around, is_at, is_only_named, pointed_at_area, reported, shared, square_around,
    without_doubles,
};
pub use ties::{HAND, Loss, Next, TieAction, in_page};
