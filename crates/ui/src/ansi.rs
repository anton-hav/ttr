//! A line of a program's output with its ANSI colors, as ratatui text. Only colors and text
//! attributes (SGR) are kept; cursor moves and other sequences go.

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

const TAB: usize = 8;

/// One piece of a parsed line.
enum Piece<'a> {
    Text(&'a str),
    Sgr(&'a str),
}

/// Splits a line into text and SGR sequences, dropping everything else.
fn pieces(line: &str) -> Vec<Piece<'_>> {
    let bytes = line.as_bytes();
    let mut pieces = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            i += 1;
            continue;
        }
        if text_start < i {
            pieces.push(Piece::Text(&line[text_start..i]));
        }
        i += 1;
        match bytes.get(i) {
            // CSI: parameters, then a final byte in @..~.
            Some(b'[') => {
                let params = i + 1;
                let mut end = params;
                while end < bytes.len() && !(0x40..=0x7e).contains(&bytes[end]) {
                    end += 1;
                }
                if end < bytes.len() && bytes[end] == b'm' {
                    pieces.push(Piece::Sgr(&line[params..end]));
                }
                i = (end + 1).min(bytes.len());
            }
            // OSC, such as a window title or a link: up to BEL or ESC \.
            Some(b']') => {
                let mut end = i + 1;
                while end < bytes.len() {
                    if bytes[end] == 0x07 {
                        end += 1;
                        break;
                    }
                    if bytes[end] == 0x1b && bytes.get(end + 1) == Some(&b'\\') {
                        end += 2;
                        break;
                    }
                    end += 1;
                }
                i = end.min(bytes.len());
            }
            // A two-byte escape; a multibyte char after ESC stays text.
            Some(b) if b.is_ascii() => i += 1,
            _ => {}
        }
        text_start = i;
    }
    if text_start < bytes.len() {
        pieces.push(Piece::Text(&line[text_start..]));
    }
    pieces
}

/// The text without escape sequences, tabs expanded, other control chars gone.
pub fn strip(line: &str) -> String {
    let mut out = String::new();
    for piece in pieces(line) {
        if let Piece::Text(text) = piece {
            push_text(&mut out, text);
        }
    }
    out
}

fn push_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\t' => {
                let column = unicode_width::UnicodeWidthStr::width(out.as_str());
                out.push_str(&" ".repeat(TAB - column % TAB));
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
}

/// The line with its colors.
pub fn to_line(line: &str) -> Line<'static> {
    let mut spans = Vec::new();
    let mut style = Style::new();
    let mut plain = String::new();
    for piece in pieces(line) {
        match piece {
            Piece::Text(text) => {
                let before = plain.len();
                push_text(&mut plain, text);
                if plain.len() > before {
                    spans.push(Span::styled(plain[before..].to_owned(), style));
                }
            }
            Piece::Sgr(params) => style = apply_sgr(style, params),
        }
    }
    Line::from(spans)
}

fn apply_sgr(mut style: Style, params: &str) -> Style {
    let codes: Vec<u16> =
        params.split([';', ':']).map(|p| p.parse().unwrap_or(0)).collect::<Vec<_>>();
    let codes = if codes.is_empty() { vec![0] } else { codes };
    let mut i = 0;
    while i < codes.len() {
        let code = codes[i];
        match code {
            0 => style = Style::new(),
            1 => style = style.add_modifier(Modifier::BOLD),
            2 => style = style.add_modifier(Modifier::DIM),
            3 => style = style.add_modifier(Modifier::ITALIC),
            4 => style = style.add_modifier(Modifier::UNDERLINED),
            7 => style = style.add_modifier(Modifier::REVERSED),
            9 => style = style.add_modifier(Modifier::CROSSED_OUT),
            22 => style = style.remove_modifier(Modifier::BOLD | Modifier::DIM),
            23 => style = style.remove_modifier(Modifier::ITALIC),
            24 => style = style.remove_modifier(Modifier::UNDERLINED),
            27 => style = style.remove_modifier(Modifier::REVERSED),
            29 => style = style.remove_modifier(Modifier::CROSSED_OUT),
            30..=37 => style = style.fg(basic(code - 30, false)),
            39 => style.fg = None,
            40..=47 => style = style.bg(basic(code - 40, false)),
            49 => style.bg = None,
            90..=97 => style = style.fg(basic(code - 90, true)),
            100..=107 => style = style.bg(basic(code - 100, true)),
            38 | 48 => {
                let (color, used) = extended(&codes[i + 1..]);
                if let Some(color) = color {
                    style = if code == 38 { style.fg(color) } else { style.bg(color) };
                }
                i += used;
            }
            _ => {}
        }
        i += 1;
    }
    style
}

/// `5;n` or `2;r;g;b` after 38 or 48: the color, and how many codes it took.
fn extended(codes: &[u16]) -> (Option<Color>, usize) {
    let byte = |i: usize| codes.get(i).and_then(|c| u8::try_from(*c).ok());
    match codes.first() {
        Some(5) => (byte(1).map(Color::Indexed), 2),
        Some(2) => match (byte(1), byte(2), byte(3)) {
            (Some(r), Some(g), Some(b)) => (Some(Color::Rgb(r, g, b)), 4),
            _ => (None, codes.len()),
        },
        _ => (None, 0),
    }
}

fn basic(n: u16, bright: bool) -> Color {
    match (n, bright) {
        (0, false) => Color::Black,
        (1, false) => Color::Red,
        (2, false) => Color::Green,
        (3, false) => Color::Yellow,
        (4, false) => Color::Blue,
        (5, false) => Color::Magenta,
        (6, false) => Color::Cyan,
        (7, false) => Color::Gray,
        (0, true) => Color::DarkGray,
        (1, true) => Color::LightRed,
        (2, true) => Color::LightGreen,
        (3, true) => Color::LightYellow,
        (4, true) => Color::LightBlue,
        (5, true) => Color::LightMagenta,
        (6, true) => Color::LightCyan,
        _ => Color::White,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_sequences_and_expands_tabs() {
        assert_eq!(strip("\x1b[1;32mok\x1b[0m done"), "ok done");
        assert_eq!(strip("\x1b[2K\x1b[1Gline"), "line");
        assert_eq!(strip("\x1b]0;title\x07text"), "text");
        assert_eq!(strip("\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\"), "link");
        assert_eq!(strip("a\tb"), "a       b");
        assert_eq!(strip("ab\x08c"), "abc");
        assert_eq!(strip("é\x1b"), "é");
    }

    #[test]
    fn keeps_colors_and_attributes() {
        let line = to_line("\x1b[31merr\x1b[0m \x1b[1;38;5;208mwarn\x1b[22;39m x");
        let spans: Vec<(&str, Style)> =
            line.spans.iter().map(|s| (s.content.as_ref(), s.style)).collect();
        assert_eq!(spans[0], ("err", Style::new().fg(Color::Red)));
        assert_eq!(spans[1], (" ", Style::new()));
        assert_eq!(
            spans[2],
            ("warn", Style::new().fg(Color::Indexed(208)).add_modifier(Modifier::BOLD))
        );
        assert_eq!(spans[3].0, " x");
        assert_eq!(spans[3].1.fg, None);
        assert!(!spans[3].1.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn true_color_and_bright() {
        let line = to_line("\x1b[38;2;1;2;3;104mx");
        assert_eq!(line.spans[0].style.fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(line.spans[0].style.bg, Some(Color::LightBlue));
        // ESC [ m alone resets.
        let line = to_line("\x1b[31ma\x1b[mb");
        assert_eq!(line.spans[1].style, Style::new());
    }
}
