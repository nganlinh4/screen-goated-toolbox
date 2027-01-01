use std::borrow::Cow;
use std::collections::HashSet;

use super::contract::{
    DetectedTextRegion, TranslationRegion, parse_keyed_translation, parse_streamed_translation,
};

#[derive(Clone, Copy, PartialEq)]
enum MapPhase {
    Key,
    Colon,
    Value,
}

pub(crate) struct TranslationStreamParser<'a> {
    candidates: &'a [DetectedTextRegion],
    buffer: String,
    scan: usize,
    collection_started: bool,
    keyed: bool,
    map_phase: MapPhase,
    member_key: String,
    invalid: bool,
    element_start: Option<usize>,
    nested_depth: usize,
    in_string: bool,
    escaped: bool,
    emitted: HashSet<u16>,
    rejected: usize,
    /// Whether the answer has named slot 0. One that never does may count from one, and
    /// then each of its texts belongs to the unit before the one it names.
    counts_from_zero: bool,
    /// Translations that wait for slot 0.
    held: Vec<(u16, TranslationRegion)>,
}

impl<'a> TranslationStreamParser<'a> {
    pub(crate) fn new(candidates: &'a [DetectedTextRegion]) -> Self {
        Self {
            candidates,
            buffer: String::new(),
            scan: 0,
            collection_started: false,
            keyed: false,
            map_phase: MapPhase::Key,
            member_key: String::new(),
            invalid: false,
            element_start: None,
            nested_depth: 0,
            in_string: false,
            escaped: false,
            emitted: HashSet::new(),
            rejected: 0,
            counts_from_zero: false,
            held: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, chunk: &str) -> Vec<(u16, TranslationRegion)> {
        if let Some(replacement) = chunk.strip_prefix(crate::api::WIPE_SIGNAL) {
            self.reset();
            self.buffer.push_str(replacement);
        } else {
            self.buffer.push_str(chunk);
        }
        if self.invalid || !self.locate_collection() {
            return Vec::new();
        }

        let mut completed = std::mem::take(&mut self.held);
        while self.scan < self.buffer.len() {
            let byte = self.buffer.as_bytes()[self.scan];
            if self.element_start.is_none() {
                if self.keyed {
                    if byte.is_ascii_whitespace()
                        || (byte == b',' && self.map_phase == MapPhase::Key)
                    {
                        self.scan += 1;
                        continue;
                    }
                    if self.map_phase == MapPhase::Colon {
                        if byte != b':' {
                            self.invalid = true;
                            break;
                        }
                        self.map_phase = MapPhase::Value;
                        self.scan += 1;
                        continue;
                    }
                    if self.map_phase == MapPhase::Key {
                        if byte == b'}' {
                            break;
                        }
                        if byte != b'"' {
                            self.invalid = true;
                            break;
                        }
                    }
                    if self.map_phase == MapPhase::Value && matches!(byte, b',' | b'}' | b']') {
                        self.invalid = true;
                        break;
                    }
                }
                match byte {
                    b' ' | b'\t' | b'\r' | b'\n' | b',' => {
                        self.scan += 1;
                        continue;
                    }
                    b']' => break,
                    b'"' => {
                        self.element_start = Some(self.scan);
                        self.in_string = true;
                    }
                    b'{' | b'[' => {
                        self.element_start = Some(self.scan);
                        self.nested_depth = 1;
                    }
                    _ => self.element_start = Some(self.scan),
                }
                self.scan += 1;
                continue;
            }

            if self.in_string {
                if self.escaped {
                    self.escaped = false;
                } else if byte == b'\\' {
                    self.escaped = true;
                } else if byte == b'"' {
                    self.in_string = false;
                    if self.nested_depth == 0 {
                        self.emit_element(self.scan + 1, &mut completed);
                    }
                }
                self.scan += 1;
                continue;
            }

            match byte {
                b'"' => self.in_string = true,
                b'{' | b'[' => self.nested_depth += 1,
                b'}' | b']' if self.nested_depth > 0 => {
                    self.nested_depth -= 1;
                    if self.nested_depth == 0 {
                        self.emit_element(self.scan + 1, &mut completed);
                    }
                }
                b',' | b']' | b'}' if self.nested_depth == 0 => {
                    self.emit_element(self.scan, &mut completed);
                    if byte == b']' || byte == b'}' {
                        break;
                    }
                }
                _ => {}
            }
            self.scan += 1;
        }
        if !self.counts_from_zero {
            self.held = completed;
            return Vec::new();
        }
        completed
    }

    pub(crate) fn rejected_count(&self) -> usize {
        self.rejected
    }

    fn locate_collection(&mut self) -> bool {
        if self.collection_started {
            return true;
        }
        let Some(answer) = after_thoughts(&self.buffer) else {
            return false;
        };
        let Some(start) = bare_slot_map(answer)
            .or_else(|| wrapped_collection(answer))
            .or_else(|| first_top_level_array(answer))
        else {
            return false;
        };
        let array_start = self.buffer.len() - answer.len() + start;
        self.scan = array_start + 1;
        self.keyed = self.buffer.as_bytes()[array_start] == b'{';
        self.collection_started = true;
        true
    }

    fn emit_element(&mut self, end: usize, completed: &mut Vec<(u16, TranslationRegion)>) {
        let Some(start) = self.element_start.take() else {
            return;
        };
        let value = escape_line_breaks(self.buffer[start..end].trim());
        let value = value.as_ref();
        if value.is_empty() {
            return;
        }
        if self.keyed && self.map_phase == MapPhase::Key {
            match serde_json::from_str::<String>(value) {
                Ok(key) => {
                    self.member_key = key;
                    self.map_phase = MapPhase::Colon;
                }
                Err(_) => self.invalid = true,
            }
            return;
        }
        self.counts_from_zero |= if self.keyed {
            self.member_key == "0"
        } else {
            names_slot_zero(value)
        };
        let parsed = if self.keyed {
            self.map_phase = MapPhase::Key;
            parse_keyed_translation(&self.member_key, value, self.candidates)
        } else {
            parse_streamed_translation(value, self.candidates)
        };
        match parsed {
            Ok((id, region)) if self.emitted.insert(id) => completed.push((id, region)),
            Err(_) => self.rejected += 1,
            Ok(_) => self.rejected += 1,
        }
        self.nested_depth = 0;
        self.in_string = false;
        self.escaped = false;
    }

    fn reset(&mut self) {
        self.buffer.clear();
        self.scan = 0;
        self.collection_started = false;
        self.keyed = false;
        self.map_phase = MapPhase::Key;
        self.member_key.clear();
        self.invalid = false;
        self.element_start = None;
        self.nested_depth = 0;
        self.in_string = false;
        self.escaped = false;
        self.emitted.clear();
        self.rejected = 0;
        self.counts_from_zero = false;
        self.held.clear();
    }
}

/// The answer without the thoughts that some models write in front of it. Thoughts may hold
/// a draft, so there is no answer before they have ended.
fn after_thoughts(buffer: &str) -> Option<&str> {
    match buffer.trim_start().strip_prefix("<think>") {
        Some(thoughts) => thoughts.split_once("</think>").map(|(_, answer)| answer),
        None => Some(buffer),
    }
}

/// Where the slots start behind the first "translations" name that has any.
fn wrapped_collection(buffer: &str) -> Option<usize> {
    let name = "\"translations\"";
    buffer.match_indices(name).find_map(|(at, _)| {
        let value = buffer[at + name.len()..]
            .trim_start()
            .strip_prefix(':')?
            .trim_start();
        value
            .starts_with(['[', '{'])
            .then(|| buffer.len() - value.len())
    })
}

fn names_slot_zero(element: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(element)
        .is_ok_and(|element| element["slot"].as_u64() == Some(0))
}

/// Repairs real line breaks and tabs inside a JSON text, which weaker models write.
fn escape_line_breaks(element: &str) -> Cow<'_, str> {
    if !element.contains(['\n', '\r', '\t']) {
        return Cow::Borrowed(element);
    }
    let mut repaired = String::with_capacity(element.len() + 8);
    let (mut in_text, mut escaped) = (false, false);
    for character in element.chars() {
        match character {
            '\n' if in_text => repaired.push_str("\\n"),
            '\r' if in_text => repaired.push_str("\\r"),
            '\t' if in_text => repaired.push_str("\\t"),
            _ => repaired.push(character),
        }
        in_text ^= character == '"' && !escaped;
        escaped = in_text && character == '\\' && !escaped;
    }
    Cow::Owned(repaired)
}

/// Where the slots start when a model leaves out the "translations" wrapper and opens
/// with slot 0. Anything else at the top level is not taken for a translation.
pub(super) fn bare_slot_map(buffer: &str) -> Option<usize> {
    let start = buffer.len() - buffer.trim_start().len();
    let key = buffer[start..].strip_prefix('{')?.trim_start();
    let value = key.strip_prefix("\"0\"")?.trim_start().strip_prefix(':')?;
    value.trim_start().starts_with('"').then_some(start)
}

fn first_top_level_array(buffer: &str) -> Option<usize> {
    let start = buffer
        .char_indices()
        .find_map(|(index, character)| (!character.is_whitespace()).then_some(index))?;
    let remaining = &buffer[start..];
    if remaining.starts_with('[') {
        return Some(start);
    }
    let fenced = remaining.strip_prefix("```")?;
    let fenced = fenced
        .strip_prefix("json")
        .or_else(|| fenced.strip_prefix("JSON"))
        .unwrap_or(fenced);
    let leading = fenced.len() - fenced.trim_start().len();
    let array = fenced.trim_start();
    array
        .starts_with('[')
        .then_some(buffer.len() - fenced.len() + leading)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::screen_translate::contract::NormalizedBounds;

    fn candidates() -> Vec<DetectedTextRegion> {
        (7..=8)
            .map(|id| DetectedTextRegion {
                id,
                bounds:
                    crate::overlay::screen_translate::source_bounds::SourceBounds::from_normalized(
                        NormalizedBounds {
                            left: 1,
                            top: id * 10,
                            right: 30,
                            bottom: id * 10 + 4,
                        },
                        1000,
                        1000,
                    )
                    .unwrap(),
                source_text: format!("source {id}"),
                source_alternatives: vec![format!("source {id}")],
                recognition: Default::default(),
                appearance: None,
            })
            .collect()
    }

    #[test]
    fn keyed_members_stream_at_value_completion_across_escaped_unicode_chunks() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        let text = r#"{"translations":{"1":"a\\b \"quoted\" 名""#;
        let mut emitted = Vec::new();
        for character in text.chars() {
            emitted.extend(parser.push(&character.to_string()));
        }
        assert!(emitted.is_empty(), "slot 0 decides where the count starts");
        let emitted = parser.push(r#", "0":"first""#);
        assert_eq!(
            emitted.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [8, 7]
        );
        assert_eq!(emitted[0].1.translated_segments, [r#"a\b "quoted" 名"#]);
        assert_eq!(parser.rejected_count(), 0);
    }

    #[test]
    fn slots_without_their_wrapper_are_read_the_same_way() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        let mut emitted = Vec::new();
        for character in " {\"0\": \"first\",\"1\":\"second\"}".chars() {
            emitted.extend(parser.push(&character.to_string()));
        }
        assert_eq!(
            emitted.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [7, 8]
        );
        assert_eq!(emitted[1].1.translated_segments, ["second"]);
        assert_eq!(parser.rejected_count(), 0);
        for other in [
            r#"{"error":{"0":"not a translation"}}"#,
            r#"{"0":{"text":"not a translation"}}"#,
            r#"{"1":"starts in the middle"}"#,
        ] {
            let mut parser = TranslationStreamParser::new(&candidates);
            assert!(parser.push(other).is_empty(), "{other}");
        }
    }

    #[test]
    fn keyed_invalid_unknown_and_duplicate_members_cannot_shift_identity() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        let emitted = parser.push(r#"{"translations":{"99":"unknown","00":"alias","0":null,"1":"second","1":"duplicate","0":"first"}}"#);
        assert_eq!(parser.rejected_count(), 4);
        assert_eq!(
            emitted.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [8, 7]
        );
        assert_eq!(emitted[0].1.translated_segments, ["second"]);
    }

    #[test]
    fn missing_map_value_cannot_be_replaced_by_the_next_key() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        assert!(
            parser
                .push(r#"{"translations":{"0":,"1":"second"}}"#)
                .is_empty()
        );
    }

    #[test]
    fn keyed_replacement_resets_partial_key_and_string_state() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        assert!(parser.push(r#"{"translations":{"0":"partial"#).is_empty());
        let emitted = parser.push(&format!(
            "{}{}",
            crate::api::WIPE_SIGNAL,
            r#"{"translations":{"0":"replacement"}}"#
        ));
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].1.translated_segments, ["replacement"]);
    }

    #[test]
    fn emits_a_translation_as_soon_as_its_string_closes() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        assert!(parser.push("{\"trans").is_empty());
        let regions = parser.push("lations\":[{\"slot\":0,\"translation\":\"first\"}");
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].0, 7);
        assert_eq!(regions[0].1.translated_segments, ["first"]);
    }

    #[test]
    fn malformed_slot_does_not_shift_a_later_translation() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        let regions = parser.push(
            r#"{"translations":[{"slot":99,"translation":"bad"},{"slot":0},{"slot":1,"translation":"second"}]}"#,
        );
        assert_eq!(parser.rejected_count(), 2);
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].0, 8);
        assert_eq!(regions[0].1.translated_segments, ["second"]);
    }

    #[test]
    fn emits_translations_from_an_equivalent_top_level_array() {
        let candidates = candidates();
        let mut parser = TranslationStreamParser::new(&candidates);
        let emitted =
            parser.push(r#"[{"slot":0,"translation":"first"},{"slot":1,"translation":"second"}]"#);
        assert_eq!(
            emitted
                .iter()
                .map(|(_, region)| region.translated_segments[0].as_str())
                .collect::<Vec<_>>(),
            vec!["first", "second"]
        );
    }
}
