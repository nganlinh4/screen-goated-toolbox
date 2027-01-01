use super::{Piece, plain_text};
use crate::overlay::screen_translate::geometry::PixelRegion;

fn piece(text: &str, x: u32, y: u32, width: u32, height: u32) -> Piece {
    Piece {
        region: PixelRegion {
            x,
            y,
            width,
            height,
        },
        text: text.into(),
    }
}

/// Lines 20 high and as wide as their text, in the order the reader may give them.
fn read(pieces: &[(&str, u32, u32)]) -> String {
    let mut pieces: Vec<_> = pieces
        .iter()
        .map(|&(text, x, y)| piece(text, x, y, text.chars().count() as u32 * 10, 20))
        .collect();
    let forwards = plain_text(&pieces, &[]);
    pieces.reverse();
    assert_eq!(
        plain_text(&pieces, &[]),
        forwards,
        "the order found must not matter"
    );
    forwards
}

#[test]
fn lines_stay_lines_and_wider_gaps_start_paragraphs() {
    assert_eq!(
        read(&[
            ("The first paragraph runs", 10, 10),
            ("on over three lines and", 10, 36),
            ("ends here.", 10, 62),
            ("The second one is short.", 10, 110),
        ]),
        "The first paragraph runs\non over three lines and\nends here.\n\nThe second one is short."
    );
}

#[test]
fn a_list_with_even_wide_gaps_is_one_list() {
    assert_eq!(
        read(&[("Sound", 10, 10), ("Display", 10, 60), ("Network", 10, 110)]),
        "Sound\nDisplay\nNetwork"
    );
}

#[test]
fn pieces_of_a_line_join_and_distant_fields_keep_a_tab() {
    assert_eq!(
        read(&[("Total", 10, 12), ("amount", 66, 10), ("42,000", 400, 11)]),
        "Total amount\t42,000"
    );
}

#[test]
fn columns_are_read_one_after_the_other_below_their_heading() {
    let text = [
        ("A heading over the whole page that is long", 60, 10),
        ("Left column begins with", 10, 60),
        ("this text and continues", 10, 86),
        ("until it ends there.", 10, 112),
        ("Right column begins now", 320, 60),
        ("and has its own ending.", 320, 86),
        ("A last line under both of the columns here", 20, 190),
    ];
    let expected = "A heading over the whole page that is long\n\n\
        Left column begins with\nthis text and continues\nuntil it ends there.\n\n\
        Right column begins now\nand has its own ending.\n\n\
        A last line under both of the columns here";
    assert_eq!(read(&text), expected);
    // Columns whose lines do not stand at the same height.
    let shifted = text.map(|(text, x, y)| (text, x, if x == 320 { y + 13 } else { y }));
    assert_eq!(read(&shifted), expected);
}

#[test]
fn table_rows_stay_rows_with_wrapped_and_missing_cells() {
    assert_eq!(
        read(&[
            ("Item", 10, 10),
            ("Price", 300, 10),
            ("Note", 500, 10),
            ("Rice", 10, 50),
            ("12", 300, 50),
            ("Steamed every", 500, 40),
            ("morning", 500, 62),
            ("Tea", 10, 92),
            ("3", 300, 92),
        ]),
        "Item\tPrice\tNote\nRice\t12\tSteamed every morning\nTea\t3"
    );
}

#[test]
fn a_known_table_is_read_by_rows_even_with_long_cells() {
    let long = [
        ("What the first question asks", 10, 10),
        ("What the first answer replies", 400, 10),
        ("What the second question asks", 10, 50),
        ("What the second answer replies", 400, 50),
    ];
    let pieces = long.map(|(text, x, y)| piece(text, x, y, text.len() as u32 * 10, 20));
    assert_eq!(
        plain_text(&pieces, &[[0.0, 0.0, 720.0, 80.0]]),
        "What the first question asks\tWhat the first answer replies\n\
         What the second question asks\tWhat the second answer replies"
    );
}

#[test]
fn a_menu_beside_a_page_does_not_mix_into_it() {
    assert_eq!(
        read(&[
            ("Home", 10, 20),
            ("Files", 10, 60),
            ("About", 10, 100),
            ("Welcome to the page with its first", 200, 10),
            ("sentence, followed by a second one", 200, 36),
            ("and by a third that ends the text.", 200, 62),
            ("Another paragraph closes the page.", 200, 108),
        ]),
        "Home\nFiles\nAbout\n\n\
         Welcome to the page with its first\nsentence, followed by a second one\n\
         and by a third that ends the text.\n\nAnother paragraph closes the page."
    );
}

#[test]
fn a_conversation_keeps_its_turns() {
    assert_eq!(
        read(&[
            ("Are you there?", 10, 10),
            ("Yes, on my way", 400, 60),
            ("Bring the keys", 10, 110),
            ("I have them", 400, 160),
        ]),
        "Are you there?\nYes, on my way\nBring the keys\nI have them"
    );
}

#[test]
fn vertical_writing_reads_from_right_to_left() {
    let pieces = [
        piece("三行目です", 20, 20, 24, 120),
        piece("一行目です", 100, 20, 24, 120),
        piece("二行目です", 60, 20, 24, 120),
    ];
    assert_eq!(
        plain_text(&pieces, &[]),
        "一行目です\n二行目です\n三行目です"
    );
}

#[test]
fn nothing_read_gives_nothing() {
    assert_eq!(plain_text(&[], &[]), "");
    assert_eq!(plain_text(&[piece("  ", 1, 1, 10, 10)], &[]), "");
}
