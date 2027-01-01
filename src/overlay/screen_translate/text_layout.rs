//! Turns read lines and their places in a picture into plain text in reading order.
//!
//! ```text
//! picture ─► bands split by empty rows ─► runs of bands that share an empty column
//!               two flows side by side ─► one column after the other
//!               cells in rows          ─► row by row, a tab between cells
//!               no empty column        ─► line by line
//! ```
//!
//! Distances are compared with the height of the text itself, so the same rules
//! hold for every script, zoom and screen.

use super::geometry::PixelRegion;

/// An empty column at least this many text heights wide separates flows or cells.
const GUTTER: f32 = 1.2;
/// Text at least this many times as long as it is high runs on over several lines.
const PROSE_LENGTH: f32 = 9.0;
/// An empty row this many text heights high ends a run before a one-sided band.
const SECTION_GAP: f32 = 2.5;
/// A gap this many text heights high starts a paragraph, unless it is the usual one.
const PARAGRAPH_GAP: f32 = 0.5;
/// Lines of one cell are closer than this part of the usual gap between rows.
const WRAPPED_GAP: f32 = 0.5;

pub(super) struct Piece {
    pub region: PixelRegion,
    pub text: String,
}

/// One written line, or a block of vertical lines already in order.
struct Item {
    place: Place,
    text: String,
}

#[derive(Clone, Copy)]
struct Place {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    /// The height of its letters.
    size: f32,
}

type Group<'a> = Vec<&'a Item>;

impl Place {
    fn middle(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }

    /// The empty height between this and something below it.
    fn gap(&self, below: &Self) -> f32 {
        below.top - self.bottom
    }

    fn cover(&mut self, other: &Self) {
        self.left = self.left.min(other.left);
        self.top = self.top.min(other.top);
        self.right = self.right.max(other.right);
        self.bottom = self.bottom.max(other.bottom);
    }

    fn of(items: &[&Item]) -> Self {
        let mut whole = items[0].place;
        items.iter().for_each(|item| whole.cover(&item.place));
        whole
    }
}

/// The text of `pieces` in reading order: a line for each written line, and an
/// empty line between paragraphs, sections and columns. `tables` are the bounds
/// of known tables, which are always read row by row.
pub(super) fn plain_text(pieces: &[Piece], tables: &[[f32; 4]]) -> String {
    let (mut vertical, mut items) = (Vec::new(), Vec::new());
    for piece in pieces {
        let text = piece.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        let PixelRegion {
            x,
            y,
            width,
            height,
        } = piece.region;
        let upright = height * 2 > width * 3 && text.chars().nth(1).is_some();
        let place = Place {
            left: x as f32,
            top: y as f32,
            right: (x + width) as f32,
            bottom: (y + height) as f32,
            size: if upright { width } else { height }.max(1) as f32,
        };
        let group = if upright { &mut vertical } else { &mut items };
        group.push(Item { place, text });
    }
    items.extend(vertical_blocks(vertical));
    let mut writer = Writer {
        tables,
        lines: Vec::new(),
    };
    writer.area(items.iter().collect());
    writer.finish()
}

/// Columns of vertical writing read from right to left, and stay one block for
/// the rest of the page.
fn vertical_blocks(mut columns: Vec<Item>) -> Vec<Item> {
    columns.sort_by(|a, b| {
        let (a, b) = (a.place, b.place);
        b.left.total_cmp(&a.left).then(a.top.total_cmp(&b.top))
    });
    let mut blocks: Vec<Item> = Vec::new();
    for column in columns {
        let place = column.place;
        let near = |block: &&mut Item| {
            let block = block.place;
            block.left - place.right <= place.size * 2.0
                && place.top < block.bottom
                && block.top < place.bottom
        };
        match blocks.iter_mut().find(near) {
            Some(block) => {
                block.place.cover(&place);
                block.text.push('\n');
                block.text.push_str(&column.text);
            }
            None => blocks.push(column),
        }
    }
    blocks
}

/// One line of the result.
struct Line {
    place: Place,
    text: String,
    /// It has several cells, so it is a row among rows.
    row: bool,
}

struct Writer<'a> {
    tables: &'a [[f32; 4]],
    lines: Vec<Line>,
}

impl Writer<'_> {
    fn area(&mut self, items: Group) {
        let size = text_size(&items);
        for run in runs(items, size) {
            let sides = run.sides();
            let rows = run.rows(&sides);
            if run.is_columns(&sides, &rows, self.tables) {
                sides.into_iter().for_each(|column| self.area(column));
            } else {
                rows.iter().for_each(|row| self.row(row, size));
            }
        }
    }

    /// What stands at one height: a line in pieces, or cells next to each other.
    fn row(&mut self, items: &[&Item], size: f32) {
        let cells = side_by_side(items.to_vec(), size);
        if let [cell] = &cells[..] {
            for line in written_lines(cell) {
                let text = join(&line, size);
                self.push(&line, text, false);
            }
            return;
        }
        let cells = cells.iter().map(|cell| {
            let lines = written_lines(cell);
            let lines: Vec<_> = lines.iter().map(|line| join(line, size)).collect();
            lines.join(" ")
        });
        let text = cells.collect::<Vec<_>>().join("\t");
        self.push(items, text, true);
    }

    fn push(&mut self, items: &[&Item], text: String, row: bool) {
        let place = Place::of(items);
        self.lines.push(Line { place, text, row });
    }

    fn finish(self) -> String {
        let mut text = String::new();
        // A line that does not go further down begins another column.
        let goes_down = |above: &Line, below: &Line| below.place.top > above.place.middle();
        for flow in self.lines.chunk_by(goes_down) {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&flow[0].text);
            let gaps = flow
                .windows(2)
                .map(|pair| pair[0].place.gap(&pair[1].place));
            // One gap alone does not tell what is usual.
            let usual = if flow.len() > 2 { median(gaps) } else { 0.0 };
            for pair in flow.windows(2) {
                let (above, below) = (&pair[0], &pair[1]);
                let rows = above.row && below.row;
                let least = if rows { SECTION_GAP } else { PARAGRAPH_GAP };
                let least = least * above.place.size.min(below.place.size);
                let paragraph = above.place.gap(&below.place) > least.max(usual * 1.6);
                text.push_str(if paragraph { "\n\n" } else { "\n" });
                text.push_str(&below.text);
            }
        }
        text
    }
}

/// The lower one of two middle values, or zero without any.
fn median(values: impl Iterator<Item = f32>) -> f32 {
    let mut values: Vec<f32> = values.collect();
    values.sort_by(f32::total_cmp);
    let middle = values.len().saturating_sub(1) / 2;
    values.get(middle).copied().unwrap_or(0.0)
}

fn text_size(items: &[&Item]) -> f32 {
    median(items.iter().map(|item| item.place.size)).max(1.0)
}

/// Groups items along one axis wherever at least `gap` between them is empty.
fn split<'a>(
    mut items: Group<'a>,
    gap: f32,
    extent: impl Fn(&Place) -> (f32, f32),
) -> Vec<Group<'a>> {
    items.sort_by(|a, b| extent(&a.place).0.total_cmp(&extent(&b.place).0));
    let mut groups: Vec<Group> = Vec::new();
    let mut end = f32::NEG_INFINITY;
    for item in items {
        let (from, to) = extent(&item.place);
        match groups.last_mut() {
            Some(group) if from - end < gap => group.push(item),
            _ => groups.push(vec![item]),
        }
        end = end.max(to);
    }
    groups
}

fn side_by_side(items: Group, size: f32) -> Vec<Group> {
    split(items, size * GUTTER, |place| (place.left, place.right))
}

/// The written lines of one cell from top to bottom, pieces from left to right.
fn written_lines<'a>(items: &[&'a Item]) -> Vec<Group<'a>> {
    let mut items = items.to_vec();
    items.sort_by(|a, b| a.place.middle().total_cmp(&b.place.middle()));
    let mut lines: Vec<Group> = Vec::new();
    for item in items {
        let fits = |line: &&mut Group| {
            let level = item.place.middle() - line[line.len() - 1].place.middle();
            level < item.place.size.min(line[0].place.size) * 0.5
                && line.iter().all(|other| beside(&other.place, &item.place))
        };
        match lines.last_mut().filter(fits) {
            Some(line) => line.push(item),
            None => lines.push(vec![item]),
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.place.left.total_cmp(&b.place.left));
    }
    lines
}

fn beside(a: &Place, b: &Place) -> bool {
    a.right.min(b.right) - a.left.max(b.left) < a.size.min(b.size) * 0.5
}

fn join(line: &[&Item], size: f32) -> String {
    let mut text = line[0].text.clone();
    for pair in line.windows(2) {
        let apart = pair[1].place.left - pair[0].place.right >= size * GUTTER;
        text.push(if apart { '\t' } else { ' ' });
        text.push_str(&pair[1].text);
    }
    text
}

/// Neighbouring bands with a column that stays empty in all of them.
struct Run<'a> {
    size: f32,
    bands: Vec<Group<'a>>,
    /// What was added last, which may be only a part of the last band.
    last: Group<'a>,
}

fn runs(items: Group, size: f32) -> Vec<Run> {
    // Boxes of neighbouring lines may touch, so only the middle of the letters counts.
    let bands = split(items, 0.0, |place| {
        let trim = place.size * 0.25;
        (place.top + trim, place.bottom - trim)
    });
    let mut runs: Vec<Run> = Vec::new();
    for band in bands {
        let refused = match runs.last_mut() {
            Some(run) => run.take(band),
            None => Some(band),
        };
        runs.extend(refused.map(|band| Run {
            size,
            last: band.clone(),
            bands: vec![band],
        }));
    }
    runs
}

impl<'a> Run<'a> {
    fn items(&self) -> Group<'a> {
        self.bands.iter().flatten().copied().collect()
    }

    fn sides(&self) -> Vec<Group<'a>> {
        side_by_side(self.items(), self.size)
    }

    /// Adds a band, or gives it back when it does not belong to this run.
    fn take(&mut self, band: Group<'a>) -> Option<Group<'a>> {
        let items = self.items();
        let gap = Place::of(&items).gap(&Place::of(&band));
        let sides = side_by_side(items.iter().chain(&band).copied().collect(), self.size);
        // Lines next to each other whose heights differ a little.
        let (new, last) = (cells(&sides, &band), cells(&sides, &self.last));
        let meet = new
            .iter()
            .zip(&last)
            .any(|(new, last)| new.is_some() && last.is_some());
        let beside = gap < 0.0 && !meet;
        let several = new.iter().flatten().count() > 1;
        let goes_on = self.sides().len() > 1 && (several || gap <= self.size * SECTION_GAP);
        if sides.len() < 2 || !(beside || goes_on) {
            return Some(band);
        }
        self.last.clone_from(&band);
        match self.bands.last_mut() {
            Some(last) if beside => last.extend(band),
            _ => self.bands.push(band),
        }
        None
    }

    /// The bands, with the wrapped lines of a cell back in its row.
    fn rows(&self, sides: &[Group<'a>]) -> Vec<Group<'a>> {
        let gap = |pair: &[Group]| Place::of(&pair[0]).gap(&Place::of(&pair[1]));
        let several = |band: &Group| is_shared(sides, band);
        let whole = |pair: &&[Group]| several(&pair[0]) && several(&pair[1]);
        let mut usual = median(self.bands.windows(2).filter(whole).map(gap));
        if usual <= 0.0 {
            usual = self.bands.windows(2).map(gap).fold(0.0, f32::max);
        }
        let has_rows = self.bands.iter().any(several);
        let wrapped = |pair: &[Group]| has_rows && !whole(&pair) && gap(pair) < usual * WRAPPED_GAP;
        let mut rows = vec![self.bands[0].clone()];
        for pair in self.bands.windows(2) {
            match rows.last_mut() {
                Some(row) if wrapped(pair) => row.extend(&pair[1]),
                _ => rows.push(pair[1].clone()),
            }
        }
        rows
    }

    /// Whether to read one side after the other instead of row by row.
    fn is_columns(&self, sides: &[Group], rows: &[Group], tables: &[[f32; 4]]) -> bool {
        let whole = Place::of(&self.items());
        let in_table = tables.iter().any(|[left, top, right, bottom]| {
            let x = (whole.left + whole.right) / 2.0;
            (*left..=*right).contains(&x) && (*top..=*bottom).contains(&whole.middle())
        });
        if sides.len() < 2 || in_table || sides.iter().any(|side| written_lines(side).len() < 2) {
            return false;
        }
        let shared = rows.iter().filter(|row| is_shared(sides, row));
        let shared: Vec<_> = shared.map(|row| cells(sides, row)).collect();
        // Texts that take turns, like a conversation, never stand beside each other.
        if shared.is_empty() {
            return false;
        }
        let level = shared.iter().filter(|cells| is_level(cells)).count();
        let in_rows = level * 5 >= shared.len() * 4
            && shared.len() * 5 >= rows.len() * 3
            && sides.iter().all(|side| stands_apart(side, rows));
        !in_rows || sides.iter().all(is_prose)
    }
}

/// The part of `items` that stands in each of the sides, where there is any.
fn cells<'a>(sides: &[Group<'a>], items: &[&'a Item]) -> Vec<Option<Group<'a>>> {
    let cells = sides.iter().map(|side| {
        let side = Place::of(side);
        let inside = |item: &&&Item| item.place.left >= side.left && item.place.right <= side.right;
        let cell: Group = items.iter().filter(inside).copied().collect();
        (!cell.is_empty()).then_some(cell)
    });
    cells.collect()
}

fn is_shared(sides: &[Group], band: &Group) -> bool {
    cells(sides, band).iter().flatten().count() > 1
}

/// Cells of one row start or are centred at the same height, and one of them is
/// a single line; wrapped text can stand beside it.
fn is_level(cells: &[Option<Group>]) -> bool {
    let places = cells.iter().flatten().map(|cell| Place::of(cell));
    let places: Vec<Place> = places.collect();
    let level = |height: fn(&Place) -> f32| {
        let first = height(&places[0]);
        let mut places = places.iter();
        places.all(|place| (height(place) - first).abs() <= place.size * 0.5)
    };
    cells
        .iter()
        .flatten()
        .any(|cell| written_lines(cell).len() == 1)
        && (level(Place::middle) || level(|place| place.top))
}

/// Rows are further from each other than the lines inside them; text that runs
/// on past every row is not made of cells.
fn stands_apart(side: &Group, rows: &[Group]) -> bool {
    let side = std::slice::from_ref(side);
    let parts = rows.iter().flat_map(|row| cells(side, row));
    let parts: Vec<Group> = parts.flatten().collect();
    let inside = parts.iter().flat_map(|part| {
        let lines = written_lines(part);
        let gaps = lines
            .windows(2)
            .map(|pair| Place::of(&pair[0]).gap(&Place::of(&pair[1])));
        gaps.collect::<Vec<_>>()
    });
    let Some(widest) = inside.reduce(f32::max) else {
        return true;
    };
    let mut between = parts
        .windows(2)
        .map(|pair| Place::of(&pair[0]).gap(&Place::of(&pair[1])));
    between.all(|gap| gap > widest.max(0.0) * 1.3)
}

/// Most of its lines are long enough to run on into the next one.
fn is_prose(side: &Group) -> bool {
    let long = side.iter().filter(|item| {
        let place = item.place;
        place.right - place.left >= place.size * PROSE_LENGTH
    });
    long.count() * 2 > side.len()
}

#[cfg(test)]
#[path = "text_layout_tests.rs"]
mod tests;
