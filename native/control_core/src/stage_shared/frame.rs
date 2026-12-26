//! From the desktop to the page: coordinates, and a coarse map of where the
//! screen is calm enough to write on.

use serde_json::{Value, json};

use crate::types::{Area, Screen};

/// The calm map: small enough to compare quickly, fine enough to dodge text.
pub const MAP: (usize, usize) = (32, 18);

/// Affine transform from physical display pixels to logical overlay page pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub scale: f64,
    pub origin: (i32, i32),
}

impl Frame {
    pub fn new(scale: f64, origin: (i32, i32)) -> Self {
        Self { scale, origin }
    }

    pub fn x(&self, x: i32) -> f64 {
        f64::from(x - self.origin.0) / self.scale
    }

    pub fn y(&self, y: i32) -> f64 {
        f64::from(y - self.origin.1) / self.scale
    }

    pub fn rect(&self, area: Area) -> Value {
        json!({
            "x": self.x(area.left),
            "y": self.y(area.top),
            "w": f64::from(area.width) / self.scale,
            "h": f64::from(area.height) / self.scale,
        })
    }

    fn point(&self, pair: &Value) -> Value {
        let number = |index: usize| pair[index].as_i64().unwrap_or_default() as i32;
        json!({ "x": self.x(number(0)), "y": self.y(number(1)) })
    }

    /// Replace physical `*_px` fields with logical overlay page coordinates.
    pub fn convert(&self, look: &mut Value, area: Option<Area>) {
        if let Some(area) = area {
            look["box"] = self.rect(area);
        }
        let Some(fields) = look.as_object_mut() else {
            return;
        };
        for (from, to) in [("at_px", "at"), ("from_px", "from")] {
            if let Some(pair) = fields.remove(from) {
                fields.insert(to.to_string(), self.point(&pair));
            }
        }
        for (from, to) in [("width_px", "width"), ("height_px", "height")] {
            if let Some(length) = fields.remove(from).and_then(|value| value.as_f64()) {
                fields.insert(to.to_string(), (length / self.scale).into());
            }
        }
        if let Some(Value::Array(strokes)) = fields.remove("strokes_px") {
            let strokes: Vec<Vec<Value>> = strokes
                .iter()
                .filter_map(Value::as_array)
                .map(|points| points.iter().map(|pair| self.point(pair)).collect())
                .collect();
            fields.insert("strokes".to_string(), json!(strokes));
        }
    }
}

/// Build the JSON calm map describing busyness and brightness (0..=100) across `screen`.
pub fn calm_map_from_glance(screen: Screen, frame: &Frame, glance: &[u8]) -> Value {
    let (busy, light) = summarize_glance(glance);
    let mut map = frame.rect(screen.area);
    map["cols"] = MAP.0.into();
    map["rows"] = MAP.1.into();
    map["busy"] = json!(busy);
    map["light"] = json!(light);
    map
}

/// Summarize a `Screen::GLANCE` grayscale buffer into `(busy, light)` grids of `0..=100`.
pub fn summarize_glance(glance: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (columns, rows) = (Screen::GLANCE.0 as usize, Screen::GLANCE.1 as usize);
    let (step_x, step_y) = (columns / MAP.0, rows / MAP.1);
    let at = |x: usize, y: usize| {
        let idx = y.min(rows - 1) * columns + x.min(columns - 1);
        i32::from(glance.get(idx).copied().unwrap_or(0))
    };
    let mut busy = Vec::with_capacity(MAP.0 * MAP.1);
    let mut light = Vec::with_capacity(MAP.0 * MAP.1);
    for row in 0..MAP.1 {
        for column in 0..MAP.0 {
            let (mut change, mut sum, mut count) = (0, 0, 0);
            for y in row * step_y..(row + 1) * step_y {
                for x in column * step_x..(column + 1) * step_x {
                    let here = at(x, y);
                    change += (here - at(x + 1, y)).abs() + (here - at(x, y + 1)).abs();
                    sum += here;
                    count += 1;
                }
            }
            let safe_count = count.max(1);
            busy.push((change * 100 / (safe_count * 40)).min(100) as u8);
            light.push((sum * 100 / (safe_count * 255)) as u8);
        }
    }
    (busy, light)
}

/// Escape Unicode line separators so JSON embeds safely as a JavaScript literal.
pub fn script_json(value: &Value) -> String {
    value
        .to_string()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_busy_and_empty_space_is_calm() {
        let (columns, rows) = Screen::GLANCE;
        let mut glance = vec![250_u8; (columns * rows) as usize];
        for y in 0..rows / 2 {
            for x in 0..columns {
                if (x + y) % 2 == 0 {
                    glance[(y * columns + x) as usize] = 40;
                }
            }
        }
        let (busy, light) = summarize_glance(&glance);
        assert_eq!(busy.len(), MAP.0 * MAP.1);
        assert!(busy[0] > 90, "{}", busy[0]);
        assert_eq!(busy[MAP.0 * MAP.1 - 1], 0);
        assert!(light[MAP.0 * MAP.1 - 1] > 95);
    }

    #[test]
    fn places_become_page_pixels() {
        let frame = Frame {
            scale: 2.0,
            origin: (-1000, 0),
        };
        let mut look =
            json!({"at_px": [0, 50], "width_px": 80, "strokes_px": [[[-1000, 4], [0, 8]]]});
        let area = Area {
            left: -900,
            top: 20,
            width: 40,
            height: 10,
        };
        frame.convert(&mut look, Some(area));
        assert_eq!(look["at"], json!({"x": 500.0, "y": 25.0}));
        assert_eq!(
            look["box"],
            json!({"x": 50.0, "y": 10.0, "w": 20.0, "h": 5.0})
        );
        assert_eq!(look["width"], 40.0);
        assert_eq!(look["strokes"][0][1], json!({"x": 500.0, "y": 4.0}));
        assert!(look.get("at_px").is_none());
    }
}
