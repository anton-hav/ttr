//! A task's output as lines, the way a terminal would show it: `\r` starts the line over, as
//! progress bars do, and old lines go once there are too many.

use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct Output {
    lines: VecDeque<String>,
    max: usize,
    /// Lines that went for being too old: the index of `lines[0]` among all lines.
    dropped: usize,
    /// The last line has no `\n` yet, so what comes next goes on it.
    open: bool,
    /// A `\r` ended the last chunk: the next text starts the line over, unless it's `\n`.
    pending_cr: bool,
}

impl Output {
    pub fn new(max: usize) -> Self {
        Self { lines: VecDeque::new(), max: max.max(1), dropped: 0, open: false, pending_cr: false }
    }

    /// Adds text as it came from the process; ANSI sequences stay for the view.
    pub fn push(&mut self, text: &str) {
        self.push_lines(text, &mut |_| {});
    }

    /// Adds text, giving each line that has `mark` in it, from there on, to `marked`: what it
    /// returns takes the line's place, or the line goes. Text before the mark stays a line.
    pub fn push_with(
        &mut self,
        text: &str,
        mark: char,
        mut marked: impl FnMut(&str) -> Option<String>,
    ) {
        self.push_lines(text, &mut |output: &mut Self| {
            let line = output.lines.back().expect("a line ended");
            let Some(at) = line.find(mark) else {
                return;
            };
            let found = line[at..].to_owned();
            let before = line[..at].to_owned();
            let replacement = marked(&found);
            let last = output.lines.back_mut().expect("a line ended");
            if before.is_empty() {
                match replacement {
                    Some(text) => *last = text,
                    None => {
                        output.lines.pop_back();
                    }
                }
            } else {
                *last = before;
                if let Some(text) = replacement {
                    output.note(&text);
                }
            }
        });
    }

    fn push_lines(&mut self, text: &str, ended: &mut dyn FnMut(&mut Self)) {
        for piece in text.split_inclusive('\n') {
            let ends = piece.ends_with('\n');
            let mut body = piece.strip_suffix('\n').unwrap_or(piece);
            if ends {
                body = body.strip_suffix('\r').unwrap_or(body);
            }
            if !self.open {
                self.new_line();
                self.open = true;
            }
            let line = self.lines.back_mut().expect("a line was just added");
            if self.pending_cr {
                self.pending_cr = false;
                if !body.is_empty() {
                    line.clear();
                }
            }
            if !ends && let Some(rest) = body.strip_suffix('\r') {
                body = rest;
                self.pending_cr = true;
            }
            match body.rfind('\r') {
                Some(i) => *line = body[i + 1..].to_owned(),
                None => line.push_str(body),
            }
            if ends {
                self.open = false;
                ended(self);
            }
        }
    }

    /// A line of ttr's own, such as how the run ended.
    pub fn note(&mut self, text: &str) {
        if self.open {
            self.open = false;
            self.pending_cr = false;
        }
        self.new_line();
        self.lines.back_mut().expect("a line was just added").push_str(text);
    }

    fn new_line(&mut self) {
        if self.lines.len() == self.max {
            self.lines.pop_front();
            self.dropped += 1;
        }
        self.lines.push_back(String::new());
    }

    pub fn clear(&mut self) {
        self.dropped += self.lines.len();
        self.lines.clear();
        self.open = false;
        self.pending_cr = false;
    }

    /// The index of the first line kept. Indices count every line ever added, so a view's
    /// position stays on its line while old ones go.
    pub fn first(&self) -> usize {
        self.dropped
    }

    /// One past the index of the last line.
    pub fn end(&self) -> usize {
        self.dropped + self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The line at an index, if it is still kept.
    pub fn get(&self, index: usize) -> Option<&str> {
        index.checked_sub(self.dropped).and_then(|i| self.lines.get(i)).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(output: &Output) -> Vec<&str> {
        (output.first()..output.end()).filter_map(|i| output.get(i)).collect()
    }

    #[test]
    fn splits_lines_across_chunks() {
        let mut out = Output::new(100);
        out.push("one\ntw");
        out.push("o\n\nthree");
        assert_eq!(lines(&out), ["one", "two", "", "three"]);
        out.push("\r\n");
        assert_eq!(lines(&out), ["one", "two", "", "three"]);
    }

    #[test]
    fn carriage_return_starts_the_line_over() {
        let mut out = Output::new(100);
        out.push("10%\r20%\r");
        assert_eq!(lines(&out), ["20%"]);
        out.push("30%");
        assert_eq!(lines(&out), ["30%"]);
        out.push("\rdone\n");
        assert_eq!(lines(&out), ["done"]);
        // A CRLF split between chunks is still one line break.
        out.push("next\r");
        out.push("\nafter\n");
        assert_eq!(lines(&out), ["done", "next", "after"]);
    }

    #[test]
    fn keeps_only_the_newest_lines() {
        let mut out = Output::new(2);
        out.push("a\nb\nc\n");
        assert_eq!(lines(&out), ["b", "c"]);
        assert_eq!(out.first(), 1);
        assert_eq!(out.get(0), None);
        assert_eq!(out.get(2), Some("c"));
    }

    #[test]
    fn marked_lines_are_replaced_or_go() {
        let mut out = Output::new(10);
        let mut seen = Vec::new();
        out.push_with("a\n\u{1e}one\nb", '\u{1e}', |m| {
            seen.push(m.to_owned());
            Some("-- one --".into())
        });
        out.push_with("c\u{1e}t", '\u{1e}', |_| None);
        out.push_with("wo\nd\n", '\u{1e}', |m| {
            seen.push(m.to_owned());
            None
        });
        assert_eq!(lines(&out), ["a", "-- one --", "bc", "d"]);
        assert_eq!(seen, ["\u{1e}one", "\u{1e}two"]);
    }

    #[test]
    fn notes_go_on_their_own_line() {
        let mut out = Output::new(10);
        out.push("partial");
        out.note("-- exit 0");
        out.push("x");
        assert_eq!(lines(&out), ["partial", "-- exit 0", "x"]);
        out.clear();
        assert!(out.is_empty());
        assert_eq!(out.first(), out.end());
    }
}
