//! The output window's rows: which lines show at a scroll position, wrapped or cut, with the
//! search's matches, the selection and the cursor marked. Columns count the chars of a line
//! without its escape sequences, tabs expanded.

use std::time::Duration;

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use ttr_core::Output;
use ttr_ui::{ansi, text_width};
use unicode_width::UnicodeWidthChar;

/// How the output is shown.
#[derive(Debug, Clone, Copy)]
pub struct Shape<'a> {
    pub width: usize,
    pub height: usize,
    pub wrap: bool,
    /// Lowercase text to mark.
    pub search: Option<&'a str>,
}

/// How many screen rows a line takes.
fn row_count(text: &str, shape: Shape) -> usize {
    if !shape.wrap {
        return 1;
    }
    let width = text_width(&ansi::strip(text));
    width.div_ceil(shape.width.max(1)).max(1)
}

/// The line, plain, with each match of `wanted` marked.
fn marked(plain: &str, wanted: &str) -> Line<'static> {
    let lower = plain.to_lowercase();
    // Lowercasing can change byte lengths; then the line is marked whole.
    if lower.len() != plain.len() {
        return Line::from(Span::styled(plain.to_owned(), found_style()));
    }
    let mut spans = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(wanted) {
        let start = at + i;
        let end = start + wanted.len();
        if start > at {
            spans.push(Span::raw(plain[at..start].to_owned()));
        }
        spans.push(Span::styled(plain[start..end].to_owned(), found_style()));
        at = end;
    }
    if at < plain.len() {
        spans.push(Span::raw(plain[at..].to_owned()));
    }
    Line::from(spans)
}

fn found_style() -> Style {
    Style::new().fg(Color::Black).bg(Color::Yellow)
}

/// Splits a line into rows of `width` cells, keeping the styles.
pub fn wrap(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let mut rows = vec![Vec::new()];
    let mut used = 0;
    for span in line.spans {
        let mut piece = String::new();
        for c in span.content.chars() {
            let w = c.width().unwrap_or(0);
            if used + w > width && used > 0 {
                if !piece.is_empty() {
                    rows.last_mut()
                        .expect("a row")
                        .push(Span::styled(std::mem::take(&mut piece), span.style));
                }
                rows.push(Vec::new());
                used = 0;
            }
            piece.push(c);
            used += w;
        }
        if !piece.is_empty() {
            rows.last_mut().expect("a row").push(Span::styled(piece, span.style));
        }
    }
    rows.into_iter().map(Line::from).collect()
}

/// The first line shown when following the end: as many of the last lines as fit.
pub fn follow_top(output: &Output, shape: Shape) -> usize {
    let mut rows = 0;
    let mut top = output.end();
    while top > output.first() && rows < shape.height {
        top -= 1;
        rows += row_count(output.get(top).unwrap_or_default(), shape);
    }
    top
}

/// How a selection takes the text between its ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    /// From one char to the other, as `v`.
    Chars,
    /// Whole lines, as `V`.
    Lines,
    /// The columns between them on each line, as `Ctrl+v`.
    Block,
}

/// A selection: where it started; the cursor is its other end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub anchor: (usize, usize),
    pub kind: SelectionKind,
}

impl Selection {
    /// The selected chars of line `i`, `len` chars long, as `from..to`, with the cursor at
    /// `cursor`.
    pub fn range(&self, cursor: (usize, usize), i: usize, len: usize) -> Option<(usize, usize)> {
        let (start, end) =
            if self.anchor <= cursor { (self.anchor, cursor) } else { (cursor, self.anchor) };
        if i < start.0 || i > end.0 {
            return None;
        }
        match self.kind {
            SelectionKind::Lines => Some((0, len)),
            SelectionKind::Chars => {
                let from = if i == start.0 { start.1 } else { 0 };
                let to = if i == end.0 { end.1 + 1 } else { len };
                Some((from, to.max(from)))
            }
            SelectionKind::Block => {
                let (left, right) = (self.anchor.1.min(cursor.1), self.anchor.1.max(cursor.1));
                Some((left, right + 1))
            }
        }
    }

    /// The text selected, without escape sequences; lines joined by line breaks.
    pub fn text(&self, output: &Output, cursor: (usize, usize)) -> String {
        let (first, last) = (self.anchor.0.min(cursor.0), self.anchor.0.max(cursor.0));
        let mut lines = Vec::new();
        for i in first.max(output.first())..=last.min(output.end().saturating_sub(1)) {
            let plain = ansi::strip(output.get(i).unwrap_or_default());
            let chars: Vec<char> = plain.chars().collect();
            if let Some((from, to)) = self.range(cursor, i, chars.len()) {
                let (from, to) = (from.min(chars.len()), to.min(chars.len()));
                lines.push(chars[from..to].iter().collect::<String>());
            }
        }
        lines.join("\n")
    }
}

/// What is marked besides the text: the cursor, while the window has the focus, the selection,
/// and the first column shown when lines aren't wrapped.
#[derive(Debug, Clone, Copy, Default)]
pub struct Marks {
    pub cursor: Option<(usize, usize)>,
    pub show_cursor: bool,
    pub selection: Option<Selection>,
    pub left: usize,
}

/// The rows on screen, and for each the output line and the column it starts at, for the mouse.
#[derive(Debug, Default)]
pub struct Rows {
    pub lines: Vec<Line<'static>>,
    pub map: Vec<(usize, usize)>,
}

/// The chars of a line without escape sequences.
pub fn line_len(output: &Output, i: usize) -> usize {
    ansi::strip(output.get(i).unwrap_or_default()).chars().count()
}

/// The rows on screen from `top`, or following the end if `None`, with the marks.
pub fn render(output: &Output, top: Option<usize>, shape: Shape, marks: Marks) -> Rows {
    let mut rows = Rows::default();
    let from = top.unwrap_or_else(|| follow_top(output, shape)).max(output.first());
    for i in from..output.end() {
        if top.is_some() && rows.lines.len() >= shape.height {
            break;
        }
        let text = output.get(i).unwrap_or_default();
        let line = styled(text, i, shape, marks);
        if shape.wrap {
            for (row, start) in wrap_with_starts(line, shape.width.max(1)) {
                rows.lines.push(row);
                rows.map.push((i, start));
            }
        } else {
            rows.lines.push(skip_chars(line, marks.left));
            rows.map.push((i, marks.left));
        }
    }
    if top.is_some() {
        rows.lines.truncate(shape.height);
        rows.map.truncate(shape.height);
    } else {
        // A first line too long for the window shows its end.
        let extra = rows.lines.len().saturating_sub(shape.height);
        rows.lines.drain(..extra);
        rows.map.drain(..extra);
    }
    rows
}

/// A line with its colors, the search's matches, the selection and the cursor.
fn styled(text: &str, i: usize, shape: Shape, marks: Marks) -> Line<'static> {
    let len = ansi::strip(text).chars().count();
    let mut line = match shape.search {
        Some(wanted) if !wanted.is_empty() && ansi::strip(text).to_lowercase().contains(wanted) => {
            marked(&ansi::strip(text), wanted)
        }
        _ => ansi::to_line(text),
    };
    if let (Some(selection), Some(cursor)) = (marks.selection, marks.cursor)
        && let Some((from, to)) = selection.range(cursor, i, len)
    {
        line = patch_range(line, from, to, Style::new().bg(Color::Indexed(240)));
    }
    if let (true, Some((at, column))) = (marks.show_cursor, marks.cursor)
        && at == i
    {
        let cursor = Style::new().add_modifier(Modifier::REVERSED);
        if column >= len {
            line.spans.push(Span::styled(" ".repeat(column - len + 1), Style::new()));
            line = patch_range(line, column, column + 1, cursor);
        } else {
            line = patch_range(line, column, column + 1, cursor);
        }
    }
    line
}

/// The line with the chars `from..to` restyled by `patch`.
fn patch_range(line: Line<'static>, from: usize, to: usize, patch: Style) -> Line<'static> {
    let mut spans = Vec::new();
    let mut at = 0;
    for span in line.spans {
        let chars: Vec<char> = span.content.chars().collect();
        let (start, end) = (at, at + chars.len());
        at = end;
        let (a, b) = (from.clamp(start, end) - start, to.clamp(start, end) - start);
        if a == b {
            spans.push(span);
            continue;
        }
        let part = |range: std::ops::Range<usize>| chars[range].iter().collect::<String>();
        if a > 0 {
            spans.push(Span::styled(part(0..a), span.style));
        }
        spans.push(Span::styled(part(a..b), span.style.patch(patch)));
        if b < chars.len() {
            spans.push(Span::styled(part(b..chars.len()), span.style));
        }
    }
    Line::from(spans)
}

/// The line without its first `n` chars.
fn skip_chars(line: Line<'static>, n: usize) -> Line<'static> {
    let mut left = n;
    let mut spans = Vec::new();
    for span in line.spans {
        let count = span.content.chars().count();
        if left >= count {
            left -= count;
            continue;
        }
        let rest: String = span.content.chars().skip(left).collect();
        left = 0;
        spans.push(Span::styled(rest, span.style));
    }
    Line::from(spans)
}

/// Rows of `width` cells, each with the column of its first char.
fn wrap_with_starts(line: Line<'static>, width: usize) -> Vec<(Line<'static>, usize)> {
    let rows = wrap(line, width);
    let mut start = 0;
    rows.into_iter()
        .map(|row| {
            let here = start;
            start += row.spans.iter().map(|s| s.content.chars().count()).sum::<usize>();
            (row, here)
        })
        .collect()
}

/// The first line shown so that line `at` is in view, keeping `top` if it is.
pub fn top_for(output: &Output, at: usize, top: usize, shape: Shape) -> usize {
    if at < top {
        return at;
    }
    let mut top = top;
    let mut rows: usize =
        (top..=at).map(|i| row_count(output.get(i).unwrap_or_default(), shape)).sum();
    while rows > shape.height && top < at {
        rows -= row_count(output.get(top).unwrap_or_default(), shape);
        top += 1;
    }
    top
}

/// The next line from `from` (not including it) with the text, going down or up, around the end.
pub fn find(output: &Output, wanted: &str, from: usize, down: bool) -> Option<usize> {
    let (first, end) = (output.first(), output.end());
    let count = end - first;
    if count == 0 || wanted.is_empty() {
        return None;
    }
    let from = from.clamp(first, end - 1) - first;
    (1..=count)
        .map(|step| {
            let i =
                if down { (from + step) % count } else { (from + count - step % count) % count };
            first + i
        })
        .find(|&i| {
            output.get(i).is_some_and(|line| ansi::strip(line).to_lowercase().contains(wanted))
        })
}

/// A duration as people say it: 4.2s, 42s, 3m05s, 1h02m.
pub fn duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 10 {
        format!("{:.1}s", d.as_secs_f64())
    } else if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, secs % 3600 / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(text: &str) -> Output {
        let mut out = Output::new(100);
        out.push(text);
        out
    }

    fn plain(rows: &[Line]) -> Vec<String> {
        rows.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    fn rows_of(out: &Output, top: Option<usize>, shape: Shape) -> Vec<Line<'static>> {
        render(out, top, shape, Marks::default()).lines
    }

    fn shape(width: usize, height: usize, wrap: bool) -> Shape<'static> {
        Shape { width, height, wrap, search: None }
    }

    #[test]
    fn follows_the_end() {
        let out = output("a\nb\nc\nd\n");
        assert_eq!(follow_top(&out, shape(10, 2, false)), 2);
        assert_eq!(plain(&rows_of(&out, None, shape(10, 2, false))), ["c", "d"]);
        assert_eq!(plain(&rows_of(&out, None, shape(10, 9, false))), ["a", "b", "c", "d"]);
        assert_eq!(plain(&rows_of(&out, Some(1), shape(10, 2, false))), ["b", "c"]);
    }

    #[test]
    fn wraps_by_cells_keeping_colors() {
        let rows = wrap(ansi::to_line("ab\x1b[31mcdef"), 3);
        assert_eq!(plain(&rows), ["abc", "def"]);
        assert_eq!(rows[0].spans[1].style.fg, Some(Color::Red));
        assert_eq!(plain(&wrap(Line::from("王美人"), 3)), ["王", "美", "人"]);
        let out = output("1\nlong line!\n");
        assert_eq!(follow_top(&out, shape(5, 2, true)), 1);
        assert_eq!(plain(&rows_of(&out, None, shape(5, 2, true))), ["long ", "line!"]);
        // A line taller than the window shows its end.
        assert_eq!(plain(&rows_of(&out, None, shape(5, 1, true))), ["line!"]);
    }

    #[test]
    fn finds_around_the_end_ignoring_case() {
        let out = output("Error one\nok\nerror two\nok\n");
        assert_eq!(find(&out, "error", 0, true), Some(2));
        assert_eq!(find(&out, "error", 2, true), Some(0));
        assert_eq!(find(&out, "error", 2, false), Some(0));
        assert_eq!(find(&out, "error", 0, false), Some(2));
        assert_eq!(find(&out, "nope", 0, true), None);
    }

    #[test]
    fn marks_matches() {
        let line = marked("an Error here", "error");
        assert_eq!(line.spans[1].content, "Error");
        assert_eq!(line.spans[1].style, found_style());
    }

    #[test]
    fn selections_take_chars_lines_or_a_block() {
        let out = output("abcdef\n\x1b[31mghijkl\x1b[0m\nmnopqr\n");
        let chars = Selection { anchor: (0, 3), kind: SelectionKind::Chars };
        assert_eq!(chars.text(&out, (1, 1)), "def\ngh");
        // The cursor may be before the anchor.
        assert_eq!(chars.text(&out, (0, 1)), "bcd");
        let lines = Selection { anchor: (2, 4), kind: SelectionKind::Lines };
        assert_eq!(lines.text(&out, (1, 0)), "ghijkl\nmnopqr");
        let block = Selection { anchor: (0, 1), kind: SelectionKind::Block };
        assert_eq!(block.text(&out, (2, 2)), "bc\nhi\nno");
    }

    #[test]
    fn marks_the_cursor_and_the_selection() {
        let out = output("ab\x1b[32mcd\x1b[0m\nxy\n");
        let marks = Marks {
            cursor: Some((0, 2)),
            show_cursor: true,
            selection: Some(Selection { anchor: (0, 1), kind: SelectionKind::Chars }),
            left: 0,
        };
        let rows = render(&out, Some(0), shape(10, 5, false), marks);
        assert_eq!(plain(&rows.lines), ["abcd", "xy"]);
        let spans = &rows.lines[0].spans;
        assert_eq!(spans[1].content, "b");
        assert_eq!(spans[1].style.bg, Some(Color::Indexed(240)));
        assert_eq!(spans[2].content, "c");
        assert!(spans[2].style.add_modifier.contains(Modifier::REVERSED));
        assert_eq!(spans[2].style.fg, Some(Color::Green));
        assert_eq!(rows.map, [(0, 0), (1, 0)]);
        // Past the end of a line, the cursor is a space.
        let marks = Marks { cursor: Some((1, 2)), show_cursor: true, ..Marks::default() };
        assert_eq!(plain(&render(&out, Some(0), shape(10, 5, false), marks).lines)[1], "xy ");
        // Cut lines start at the left column; wrapped ones say where each row starts.
        let marks = Marks { left: 1, ..Marks::default() };
        assert_eq!(plain(&render(&out, Some(0), shape(10, 5, false), marks).lines), ["bcd", "y"]);
        let rows = render(&out, Some(0), shape(3, 5, true), Marks::default());
        assert_eq!(rows.map, [(0, 0), (0, 3), (1, 0)]);
    }

    #[test]
    fn keeps_a_line_in_view() {
        let out = output("1\n2\n3\n4\n5\n6\n");
        assert_eq!(top_for(&out, 5, 0, shape(10, 3, false)), 3);
        assert_eq!(top_for(&out, 1, 3, shape(10, 3, false)), 1);
        assert_eq!(top_for(&out, 2, 1, shape(10, 3, false)), 1);
    }

    #[test]
    fn says_durations() {
        assert_eq!(duration(Duration::from_millis(4200)), "4.2s");
        assert_eq!(duration(Duration::from_secs(42)), "42s");
        assert_eq!(duration(Duration::from_secs(185)), "3m05s");
        assert_eq!(duration(Duration::from_secs(3720)), "1h02m");
    }
}
