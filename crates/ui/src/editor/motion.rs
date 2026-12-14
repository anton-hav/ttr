//! Cursor motions and text objects as pure functions over the text. Positions are char
//! indices; the text has `\n` line breaks only.

use ropey::Rope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char, big: bool) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if big || c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

/// Line length without the line break.
pub fn line_len(text: &Rope, line: usize) -> usize {
    let slice = text.line(line);
    let len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' { len - 1 } else { len }
}

/// Position just after the last char of the line (on its line break).
pub fn line_end(text: &Rope, line: usize) -> usize {
    text.line_to_char(line) + line_len(text, line)
}

pub fn first_non_blank(text: &Rope, line: usize) -> usize {
    let start = text.line_to_char(line);
    let blanks = text.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').count();
    start + blanks.min(line_len(text, line))
}

/// `w` / `W`: the start of the next word; an empty line counts as a word.
pub fn word_forward(text: &Rope, pos: usize, big: bool) -> usize {
    let len = text.len_chars();
    let mut i = pos;
    if i >= len {
        return len;
    }
    let start = class(text.char(i), big);
    if start != Class::Space {
        while i < len && class(text.char(i), big) == start {
            i += 1;
        }
    }
    while i < len && class(text.char(i), big) == Class::Space {
        if text.char(i) == '\n' && i + 1 < len && text.char(i + 1) == '\n' {
            return i + 1;
        }
        i += 1;
    }
    i
}

/// `e` / `E`: the end of this or the next word.
pub fn word_end(text: &Rope, pos: usize, big: bool) -> usize {
    let len = text.len_chars();
    if len == 0 {
        return 0;
    }
    let mut i = pos + 1;
    while i < len && class(text.char(i), big) == Class::Space {
        i += 1;
    }
    if i >= len {
        return len - 1;
    }
    let word = class(text.char(i), big);
    while i + 1 < len && class(text.char(i + 1), big) == word {
        i += 1;
    }
    i
}

/// `b` / `B`: the start of this or the previous word; an empty line counts as a word.
pub fn word_back(text: &Rope, pos: usize, big: bool) -> usize {
    if pos == 0 {
        return 0;
    }
    let mut i = pos.min(text.len_chars()) - 1;
    while i > 0 && class(text.char(i), big) == Class::Space {
        if text.char(i) == '\n' && text.char(i - 1) == '\n' {
            return i;
        }
        i -= 1;
    }
    let word = class(text.char(i), big);
    while i > 0 && class(text.char(i - 1), big) == word {
        i -= 1;
    }
    i
}

/// The end of the word run at `pos` (inclusive), for `cw`, which doesn't jump to the next word.
pub fn word_run_end(text: &Rope, pos: usize, big: bool) -> usize {
    let len = text.len_chars();
    if pos >= len {
        return pos;
    }
    let run = class(text.char(pos), big);
    let mut i = pos;
    while i + 1 < len && class(text.char(i + 1), big) == run {
        i += 1;
    }
    i
}

/// `}`: the next empty line, or the end of the text.
pub fn paragraph_forward(text: &Rope, pos: usize) -> usize {
    let mut line = text.char_to_line(pos);
    let last = text.len_lines() - 1;
    while line < last {
        line += 1;
        if line_len(text, line) == 0 {
            return text.line_to_char(line);
        }
    }
    text.len_chars()
}

/// `{`: the previous empty line, or the start of the text.
pub fn paragraph_back(text: &Rope, pos: usize) -> usize {
    let mut line = text.char_to_line(pos);
    while line > 0 {
        line -= 1;
        if line_len(text, line) == 0 {
            return text.line_to_char(line);
        }
    }
    0
}

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// `%`: from the first bracket at or after `pos` on the line to its partner.
pub fn match_bracket(text: &Rope, pos: usize) -> Option<usize> {
    let end = line_end(text, text.char_to_line(pos));
    let at = (pos..end)
        .find(|&i| PAIRS.iter().any(|(o, c)| *o == text.char(i) || *c == text.char(i)))?;
    let c = text.char(at);
    if let Some((open, close)) = PAIRS.iter().find(|(o, _)| *o == c) {
        scan_forward(text, at + 1, *open, *close)
    } else {
        let (open, close) = PAIRS.iter().find(|(_, x)| *x == c)?;
        scan_back(text, at, *open, *close)
    }
}

/// The `close` matching an already open bracket, searching from `from`.
fn scan_forward(text: &Rope, from: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for i in from..text.len_chars() {
        let c = text.char(i);
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// The `open` matching an already open pair, searching back from before `from`.
fn scan_back(text: &Rope, from: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for i in (0..from).rev() {
        let c = text.char(i);
        if c == close {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// `iw` / `aw` (`iW` / `aW`): a range `start..end`. `aw` adds the spaces after the word, or
/// before it at the end of a line.
pub fn word_object(text: &Rope, pos: usize, big: bool, around: bool) -> Option<(usize, usize)> {
    let line = text.char_to_line(pos);
    let (line_start, end_of_line) = (text.line_to_char(line), line_end(text, line));
    if pos >= end_of_line {
        return None;
    }
    let run = class(text.char(pos), big);
    let same = |i: usize| class(text.char(i), big) == run;
    let mut start = pos;
    while start > line_start && same(start - 1) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < end_of_line && same(end) {
        end += 1;
    }
    if around {
        let blank = |i: usize| class(text.char(i), big) == Class::Space;
        if end < end_of_line && blank(end) {
            while end < end_of_line && blank(end) {
                end += 1;
            }
        } else {
            while start > line_start && blank(start - 1) {
                start -= 1;
            }
        }
    }
    Some((start, end))
}

/// `i(` / `a(` and the like: the innermost pair around `pos`.
pub fn pair_object(
    text: &Rope,
    pos: usize,
    open: char,
    close: char,
    around: bool,
) -> Option<(usize, usize)> {
    let at = text.get_char(pos);
    let start = if at == Some(open) { pos } else { scan_back(text, pos, open, close)? };
    let end = scan_forward(text, start + 1, open, close)?;
    Some(if around { (start, end + 1) } else { (start + 1, end) })
}

/// `i"` / `a"` and the like: on the current line, the quoted part around or after `pos`.
pub fn quote_object(text: &Rope, pos: usize, quote: char, around: bool) -> Option<(usize, usize)> {
    let line = text.char_to_line(pos);
    let (line_start, end_of_line) = (text.line_to_char(line), line_end(text, line));
    let quotes: Vec<usize> = (line_start..end_of_line).filter(|&i| text.char(i) == quote).collect();
    let (start, end) = quotes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0], pair[1]))
        .find(|&(_, end)| pos <= end)?;
    Some(if around { (start, end + 1) } else { (start + 1, end) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rope(s: &str) -> Rope {
        Rope::from_str(s)
    }

    #[test]
    fn words() {
        let t = rope("foo.bar  baz\n\nqux");
        assert_eq!(word_forward(&t, 0, false), 3);
        assert_eq!(word_forward(&t, 3, false), 4);
        assert_eq!(word_forward(&t, 0, true), 9);
        // baz -> the empty line -> qux -> the end
        assert_eq!(word_forward(&t, 9, false), 13);
        assert_eq!(word_forward(&t, 13, false), 14);
        assert_eq!(word_forward(&t, 14, false), 17);

        assert_eq!(word_end(&t, 0, false), 2);
        assert_eq!(word_end(&t, 2, false), 3);
        assert_eq!(word_end(&t, 0, true), 6);
        assert_eq!(word_end(&t, 16, false), 16);

        assert_eq!(word_back(&t, 14, false), 13);
        assert_eq!(word_back(&t, 13, false), 9);
        assert_eq!(word_back(&t, 9, false), 4);
        assert_eq!(word_back(&t, 9, true), 0);
        assert_eq!(word_back(&t, 0, false), 0);
    }

    #[test]
    fn multibyte_words() {
        let t = rope("Иван Петров");
        assert_eq!(word_forward(&t, 0, false), 5);
        assert_eq!(word_end(&t, 0, false), 3);
    }

    #[test]
    fn brackets() {
        let t = rope("f(a, (b), c) [x]");
        assert_eq!(match_bracket(&t, 1), Some(11));
        assert_eq!(match_bracket(&t, 11), Some(1));
        // From before a bracket on the line.
        assert_eq!(match_bracket(&t, 0), Some(11));
        assert_eq!(match_bracket(&t, 13), Some(15));
        assert_eq!(match_bracket(&rope("no brackets"), 0), None);
    }

    #[test]
    fn paragraphs() {
        let t = rope("a\nb\n\nc\n\nd");
        assert_eq!(paragraph_forward(&t, 0), 4);
        assert_eq!(paragraph_forward(&t, 4), 7);
        assert_eq!(paragraph_forward(&t, 7), 9);
        assert_eq!(paragraph_back(&t, 8), 7);
        assert_eq!(paragraph_back(&t, 7), 4);
        assert_eq!(paragraph_back(&t, 2), 0);
    }

    #[test]
    fn objects() {
        let t = rope("select foo  bar");
        assert_eq!(word_object(&t, 8, false, false), Some((7, 10)));
        assert_eq!(word_object(&t, 8, false, true), Some((7, 12)));
        // At the end of the line, `aw` takes the spaces before.
        assert_eq!(word_object(&t, 13, false, true), Some((10, 15)));

        let t = rope("f(a, (b), c)");
        assert_eq!(pair_object(&t, 2, '(', ')', false), Some((2, 11)));
        assert_eq!(pair_object(&t, 6, '(', ')', false), Some((6, 7)));
        assert_eq!(pair_object(&t, 5, '(', ')', true), Some((5, 8)));
        assert_eq!(pair_object(&t, 0, '(', ')', false), None);

        let t = rope("a 'b c' d 'e'");
        assert_eq!(quote_object(&t, 3, '\'', false), Some((3, 6)));
        assert_eq!(quote_object(&t, 3, '\'', true), Some((2, 7)));
        // Before the first quoted part, it is the next one.
        assert_eq!(quote_object(&t, 0, '\'', false), Some((3, 6)));
        assert_eq!(quote_object(&t, 8, '\'', false), Some((11, 12)));
    }
}
