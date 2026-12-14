//! Terminal display width: CJK and most emoji take two cells, combining marks none.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Display width of `text` in terminal cells.
pub fn text_width(text: &str) -> usize {
    text.width()
}

pub(crate) fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// The first visible char of a single-line view `width` cells wide, so that the cell under
/// `cursor` (a char index, possibly one past the end) is visible. Keeps `left` when it still
/// works, to avoid jumping while the cursor moves inside the view.
pub(crate) fn scroll_to_cursor(chars: &[char], left: usize, cursor: usize, width: usize) -> usize {
    let cursor_width = chars.get(cursor).map_or(1, |&c| char_width(c).max(1));
    let mut left = left.min(cursor);
    while left < cursor
        && chars[left..cursor].iter().map(|&c| char_width(c)).sum::<usize>() + cursor_width > width
    {
        left += 1;
    }
    left
}

/// Chars from `left` that fit in `width` cells.
pub(crate) fn visible(chars: &[char], left: usize, width: usize) -> String {
    let mut used = 0;
    chars
        .iter()
        .skip(left)
        .take_while(|&&c| {
            used += char_width(c);
            used <= width
        })
        .collect()
}

/// Width of `chars[from..to]` in cells: the terminal column of `to` relative to `from`.
pub(crate) fn span_width(chars: &[char], from: usize, to: usize) -> usize {
    chars[from..to].iter().map(|&c| char_width(c)).sum()
}

/// Pads or cuts `text` to exactly `width` cells, aligned left or right; cut text ends with `…`.
pub fn fit(text: &str, width: usize, right: bool) -> String {
    let text_width = text_width(text);
    if text_width <= width {
        let pad = " ".repeat(width - text_width);
        return if right { pad + text } else { text.to_owned() + &pad };
    }
    if width == 0 {
        return String::new();
    }
    let mut cut = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = char_width(c);
        if used + w > width - 1 {
            break;
        }
        cut.push(c);
        used += w;
    }
    // A wide char that didn't fit leaves a gap before the ellipsis.
    cut + &" ".repeat(width - 1 - used) + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn measures_wide_chars() {
        assert_eq!(text_width("abc"), 3);
        assert_eq!(text_width("Иван"), 4);
        assert_eq!(text_width("王美"), 4);
        assert_eq!(text_width("🎉"), 2);
    }

    #[test]
    fn fits_by_cells() {
        assert_eq!(fit("abc", 5, false), "abc  ");
        assert_eq!(fit("42", 4, true), "  42");
        assert_eq!(fit("abcdef", 4, false), "abc…");
        assert_eq!(fit("王美", 5, false), "王美 ");
        // "王" takes cells 0-1; "美" doesn't fit before the ellipsis at cell 3.
        assert_eq!(fit("王美人", 4, false), "王 …");
        assert_eq!(text_width(&fit("王美人", 4, false)), 4);
    }

    #[test]
    fn scrolls_by_cells() {
        let line = chars("王美人abc");
        // Cursor on 'c' (index 5): 王美人ab = 8 cells + 1 for 'c'; a 5-cell view starts at '人'.
        assert_eq!(scroll_to_cursor(&line, 0, 5, 5), 2);
        assert_eq!(visible(&line, 2, 5), "人abc");
        assert_eq!(span_width(&line, 2, 5), 4);
        // Cursor past the end needs one cell.
        assert_eq!(scroll_to_cursor(&line, 0, 6, 10), 0);
        assert_eq!(scroll_to_cursor(&line, 0, 6, 9), 1);
        // Moving left keeps the cursor visible.
        assert_eq!(scroll_to_cursor(&line, 4, 1, 5), 1);
    }
}
