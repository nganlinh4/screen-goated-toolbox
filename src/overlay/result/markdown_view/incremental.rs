//! Incremental Markdown rendering for streamed result text.
//!
//! A streamed answer only grows at its end, so blocks before the last stable
//! block boundary render once and are reused. A boundary is the start of a
//! line that follows a blank line, outside fenced code and multi-line HTML,
//! and that cannot continue the previous block (no indentation, list marker,
//! quote, or HTML). Link reference definitions connect distant blocks, so a
//! document that has one is always rendered whole.

use super::conversion::{
    CompositorRender, render_for_compositor, render_markdown_segment,
    should_enable_interactive_word_wrap,
};
use super::html_utils::normalize_html_content;

#[derive(Default)]
pub struct IncrementalMarkdown {
    /// Source through the last classified line; later text must extend it.
    scanned: String,
    /// `scanned[..committed_len]` ends at a stable boundary.
    committed_len: usize,
    committed_html: String,
    word_wrap: bool,
    scan: LineScan,
    #[cfg(test)]
    parsed_bytes: usize,
}

#[derive(Clone, Copy)]
struct ScanFence {
    marker: u8,
    length: usize,
    quote_depth: usize,
    container_indent: usize,
}

#[derive(Clone, Copy)]
struct ScanMathBlock {
    end: &'static str,
    quote_depth: usize,
    container_indent: usize,
}

#[derive(Default)]
struct LineScan {
    previous_blank: bool,
    /// The fence character, length, and enclosing container for an open code block.
    fence: Option<ScanFence>,
    /// Active quote depth and open list item content indents for container-relative fences.
    active_quote_depth: usize,
    list_indents: Vec<usize>,
    /// The closing delimiter and container of an open multi-line display math block.
    math_block: Option<ScanMathBlock>,
    /// The marker that closes an open HTML block that may span blank lines.
    html_end: Option<&'static str>,
    has_reference_definition: bool,
    /// The newest stable boundary found since the last commit.
    boundary: Option<usize>,
}

impl IncrementalMarkdown {
    pub fn render(&mut self, markdown: &str) -> CompositorRender {
        if normalize_html_content(markdown).is_some() {
            *self = Self::default();
            return render_for_compositor(markdown);
        }
        CompositorRender {
            body: self.render_markdown(markdown),
            isolated_document: None,
        }
    }

    fn render_markdown(&mut self, markdown: &str) -> String {
        let word_wrap = should_enable_interactive_word_wrap(markdown);
        if word_wrap != self.word_wrap || !markdown.starts_with(self.scanned.as_str()) {
            *self = Self {
                word_wrap,
                #[cfg(test)]
                parsed_bytes: self.parsed_bytes,
                ..Self::default()
            };
        }
        let from = self.scanned.len();
        let classified = self.scan.advance(markdown, from);
        self.scanned.push_str(&markdown[from..classified]);
        let open_line = &markdown[classified..];
        if self.scan.has_reference_definition
            || (self.scan.fence.is_none() && open_line.contains("]:"))
        {
            return self.parse(markdown);
        }
        if let Some(boundary) = self.scan.boundary.take() {
            let html = self.parse(&markdown[self.committed_len..boundary]);
            self.committed_html.push_str(&html);
            self.committed_len = boundary;
        }
        let tail = self.parse(&markdown[self.committed_len..]);
        let mut body = String::with_capacity(self.committed_html.len() + tail.len());
        body.push_str(&self.committed_html);
        body.push_str(&tail);
        body
    }

    fn parse(&mut self, markdown: &str) -> String {
        #[cfg(test)]
        {
            self.parsed_bytes += markdown.len();
        }
        render_markdown_segment(markdown, self.word_wrap)
    }
}

const HTML_BLOCKS_SPANNING_BLANK_LINES: [(&str, &str); 8] = [
    ("<script", "</script>"),
    ("<pre", "</pre>"),
    ("<style", "</style>"),
    ("<textarea", "</textarea>"),
    ("<!--", "-->"),
    ("<?", "?>"),
    ("<![cdata[", "]]>"),
    ("<!", ">"),
];

impl LineScan {
    /// Classify complete lines from `offset`; returns the end of the last one.
    fn advance(&mut self, markdown: &str, mut offset: usize) -> usize {
        while let Some(length) = markdown[offset..].find('\n') {
            self.classify(offset, &markdown[offset..offset + length]);
            offset += length + 1;
        }
        offset
    }

    fn classify(&mut self, start: usize, line: &str) {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let (quote_depth, inner) = super::math_markdown::strip_quote_prefix(line);
        let indent = inner.len() - inner.trim_start_matches(' ').len();
        let content = inner.trim_start_matches([' ', '\t']);

        if let Some(open) = self.fence {
            let container_ended = quote_depth < open.quote_depth
                || (!content.is_empty()
                    && quote_depth == open.quote_depth
                    && indent < open.container_indent);
            if container_ended {
                self.fence = None;
            } else {
                if quote_depth == open.quote_depth
                    && indent >= open.container_indent
                    && indent <= open.container_indent + 3
                    && super::math_markdown::is_fence_closer(content, open.marker, open.length)
                {
                    self.fence = None;
                }
                self.previous_blank = false;
                return;
            }
        }
        if let Some(open_math) = self.math_block {
            let aborted = quote_depth < open_math.quote_depth
                || (!content.is_empty()
                    && quote_depth == open_math.quote_depth
                    && indent < open_math.container_indent)
                || (indent <= open_math.container_indent + 3
                    && super::math_markdown::parse_fence_opener(content).is_some())
                || super::math_markdown::is_table_separator_line(inner);
            if aborted {
                self.math_block = None;
            } else {
                let closes = if open_math.end == "$$" {
                    let trimmed = inner.trim_end();
                    trimmed.ends_with("$$") && !trimmed.ends_with("$$$")
                } else {
                    inner.contains(open_math.end)
                };
                if closes {
                    self.math_block = None;
                }
                self.previous_blank = false;
                return;
            }
        }
        if let Some(end) = self.html_end {
            if line.to_ascii_lowercase().contains(end) {
                self.html_end = None;
            }
            self.previous_blank = false;
            return;
        }
        if content.is_empty() {
            if quote_depth < self.active_quote_depth {
                self.list_indents.clear();
                self.active_quote_depth = quote_depth;
            }
            self.previous_blank = true;
            return;
        }
        if self.previous_blank && starts_independent_block(line) {
            self.boundary = Some(start);
        }
        self.previous_blank = false;
        if quote_depth != self.active_quote_depth {
            self.list_indents.clear();
            self.active_quote_depth = quote_depth;
        }
        while self.list_indents.last().is_some_and(|&top| indent < top) {
            self.list_indents.pop();
        }
        let list_base = self.list_indents.last().copied().unwrap_or(0);
        // Definitions may also sit in quotes and list items; over-matching
        // only costs a whole render.
        if line.contains("]:") {
            self.has_reference_definition = true;
        }
        if indent <= list_base + 3
            && let Some((content_indent, after_marker)) =
                super::math_markdown::list_item_content_indent(inner, indent)
        {
            self.list_indents.push(content_indent);
            if let Some((marker, run)) = super::math_markdown::parse_fence_opener(after_marker) {
                self.fence = Some(ScanFence {
                    marker,
                    length: run,
                    quote_depth,
                    container_indent: content_indent,
                });
                return;
            }
        }
        if indent <= list_base + 3
            && let Some((marker, run)) = super::math_markdown::parse_fence_opener(content)
        {
            self.fence = Some(ScanFence {
                marker,
                length: run,
                quote_depth,
                container_indent: list_base,
            });
            return;
        }
        if indent > list_base + 3 {
            return;
        }
        let lower = content.to_ascii_lowercase();
        if quote_depth == 0
            && indent <= 3
            && let Some((_, end)) = HTML_BLOCKS_SPANNING_BLANK_LINES
                .iter()
                .find(|(open, _)| lower.starts_with(open))
            && !lower[1..].contains(end)
        {
            self.html_end = Some(end);
            return;
        }
        let line_looks_like_table = inner.contains('|');
        let math_container_indent = self.list_indents.last().copied().unwrap_or(0);
        if !line_looks_like_table
            && let Some(pos) = line.find("$$")
            && super::math_markdown::at_block_prefix(&line[..pos])
            && !line[pos + 2..].starts_with('$')
            && !line[pos + 2..].contains("$$")
        {
            self.math_block = Some(ScanMathBlock {
                end: "$$",
                quote_depth,
                container_indent: math_container_indent,
            });
        } else if !line_looks_like_table
            && let Some(pos) = line.find("\\[")
            && super::math_markdown::at_block_prefix(&line[..pos])
            && !line[pos + 2..].contains("\\]")
        {
            self.math_block = Some(ScanMathBlock {
                end: "\\]",
                quote_depth,
                container_indent: math_container_indent,
            });
        }
    }
}

/// Whether a line after a blank line always starts a new top-level block.
fn starts_independent_block(line: &str) -> bool {
    line.bytes().next().is_some_and(|first| {
        !first.is_ascii_whitespace()
            && !first.is_ascii_digit()
            && !matches!(first, b'-' | b'+' | b'*' | b'>' | b'<' | b'|' | b'[')
    })
}

#[cfg(test)]
#[path = "incremental_tests.rs"]
mod tests;
