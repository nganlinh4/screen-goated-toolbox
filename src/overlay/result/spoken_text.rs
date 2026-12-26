//! What is read aloud from an answer. Answers are Markdown, and a voice that gets
//! them as they are reads out stars, table bars and whole link addresses.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::markdown_view::math::{MathPiece, protect_math, spoken_math};
use super::markdown_view::math_prose::{replace_prose_math_symbols, update_html_literal_depth};

/// The words of a Markdown text, one block on a line.
pub(crate) fn spoken_text(markdown: &str) -> String {
    let protected = protect_math(markdown);
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut spoken = String::with_capacity(markdown.len());
    let mut link: Option<String> = None;
    let mut in_code_block = false;
    let mut html_literal_depth = 0usize;
    let mut numbers: Vec<Option<u64>> = Vec::new();
    let mut pending_text = String::new();

    let flush_text = |pending: &mut String,
                      spoken: &mut String,
                      link: &mut Option<String>,
                      in_code_block: bool,
                      html_literal_depth: usize| {
        if pending.is_empty() {
            return;
        }
        let text = std::mem::take(pending);
        let target = link.as_mut().unwrap_or(spoken);
        let in_literal = in_code_block || html_literal_depth > 0;
        let normalized = if !in_literal {
            replace_prose_math_symbols(&text, &protected.prefix)
        } else {
            std::borrow::Cow::Borrowed(text.as_str())
        };
        protected.visit_pieces(&normalized, |piece| match piece {
            MathPiece::Prose(prose) => target.push_str(prose),
            MathPiece::Span(span) => {
                if in_literal {
                    target.push_str(&span.raw);
                } else {
                    target.push_str(&spoken_math(&span.tex));
                }
            }
        });
    };

    for event in Parser::new_ext(&protected.text, options) {
        if let Event::Text(text) = event {
            pending_text.push_str(&text);
            continue;
        }
        flush_text(
            &mut pending_text,
            &mut spoken,
            &mut link,
            in_code_block,
            html_literal_depth,
        );
        let target = link.as_mut().unwrap_or(&mut spoken);
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code_block = true,
            Event::Code(text) => target.push_str(&protected.restore_raw(&text)),
            Event::Html(raw) | Event::InlineHtml(raw) => {
                update_html_literal_depth(&raw, &mut html_literal_depth);
            }
            Event::SoftBreak | Event::HardBreak => target.push('\n'),
            Event::Start(Tag::Link { .. }) => link = Some(String::new()),
            Event::End(TagEnd::Link) => {
                let label = link.take().unwrap_or_default();
                if !is_footnote(&label) {
                    spoken.push_str(&label);
                }
            }
            Event::Start(Tag::List(first)) => {
                spoken.push('\n');
                numbers.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                spoken.push('\n');
                numbers.pop();
            }
            Event::Start(Tag::Item) => {
                spoken.push('\n');
                if let Some(Some(number)) = numbers.last_mut() {
                    spoken.push_str(&format!("{number}. "));
                    *number += 1;
                }
            }
            Event::End(TagEnd::TableCell) => {
                html_literal_depth = 0;
                spoken.push_str(", ");
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                spoken.push('\n');
            }
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::TableHead | TagEnd::TableRow,
            ) => {
                html_literal_depth = 0;
                spoken.push('\n');
            }
            _ => {}
        }
    }
    flush_text(
        &mut pending_text,
        &mut spoken,
        &mut link,
        in_code_block,
        html_literal_depth,
    );
    let lines: Vec<String> = spoken
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|line| line.trim_end_matches(',').to_string())
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .collect();
    if lines.is_empty() {
        return markdown.to_string();
    }
    lines.join("\n")
}

/// `¹`, or `¹ site.example` in the list of sources.
fn is_footnote(label: &str) -> bool {
    label.starts_with(['¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_gets_the_words_of_an_answer() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../parity-fixtures/preset-system/spoken-text.json"
        ))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let spoken = spoken_text(case["markdown"].as_str().unwrap());
            assert_eq!(spoken, case["spoken"], "{}", case["name"]);
        }
    }
}
