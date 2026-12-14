//! The task editor: a rope buffer with the basic vim set (see `vim.rs` for the keys).
//!
//! It knows nothing about languages: highlighting comes in through [`Decorations`].

mod motion;
mod vim;

use std::{cell::Cell, ops::Range};

use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use ropey::Rope;

use crate::{TextInput, clipboard, width};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Normal,
    Insert,
    /// `v`: a char selection.
    Visual,
    /// `V`: a line selection.
    VisualLine,
}

/// What the editor asks of its owner, for keys about more than its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// `gf`: open the file named under the cursor.
    GotoFile,
    /// `gt`, `gT`: the next or previous tab.
    NextTab,
    PreviousTab,
}

/// How many undo steps are kept.
const UNDO_LIMIT: usize = 1000;
/// Spaces per indentation level and per Tab.
const INDENT: &str = "    ";

/// A state of the text to go back to. Rope clones are cheap: they share their chunks.
#[derive(Debug)]
struct Snapshot {
    text: Rope,
    cursor: usize,
    marks: Vec<(u64, usize)>,
}

/// The last search; `n` and `N` repeat it.
#[derive(Debug, Clone)]
struct Search {
    pattern: String,
    forward: bool,
    /// `*` and `#` look for whole words.
    whole_word: bool,
}

/// `/` or `?` being typed.
#[derive(Debug)]
struct Prompt {
    input: TextInput,
    forward: bool,
    /// Where the cursor returns on Esc; matches are searched from here while typing.
    origin: usize,
}

/// Styling of the text, from the caller: sorted, non-overlapping char ranges.
#[derive(Debug, Default)]
pub struct Decorations<'a> {
    pub spans: &'a [(usize, usize, Style)],
    /// A char range with a background, for the current statement.
    pub current: Option<(usize, usize)>,
    /// Rows of something else between the lines, sorted by line.
    pub blocks: &'a [Block],
    /// The block to scroll into view.
    pub reveal: Option<Reveal>,
    /// Text shown dimmed at the cursor, as a completion would go on; it isn't in the text.
    pub ghost: Option<&'a str>,
}

/// Rows left free under a line, for the caller to draw in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub line: usize,
    pub height: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reveal {
    pub block: usize,
    /// The block has the focus, so the text cursor may leave the view.
    pub focused: bool,
}

/// The part of a block in view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockArea {
    /// Its index in [`Decorations::blocks`].
    pub block: usize,
    pub area: Rect,
    /// The block's rows above the view.
    pub skip: u16,
}

#[derive(Debug)]
pub struct Editor {
    text: Rope,
    /// Char index; in normal mode it stays on a char of the line, if there are any.
    cursor: usize,
    /// The column `j` and `k` aim for; `usize::MAX` after `$`.
    want_col: usize,
    mode: EditorMode,
    /// The fixed end of a visual selection.
    anchor: usize,
    pending: vim::Pending,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// `version` when insert mode was entered: a session without changes leaves no undo step.
    insert_baseline: Option<u64>,
    /// Changes whenever the text does, so callers can cache what they derive from it.
    version: u64,
    /// The last yanked or deleted text; a trailing line break means whole lines.
    register: String,
    /// What the last yank covered, in chars, until the owner takes it.
    yanked: Option<Range<usize>>,
    /// What the clipboard got in place of the register: pasting it here pastes the register.
    copied: Option<String>,
    /// Positions that follow the text as it changes: an id and a char index.
    marks: Vec<(u64, usize)>,
    /// The text the marks were last moved for.
    marked_text: Rope,
    next_mark: u64,
    last_find: Option<(vim::FindKind, char)>,
    search: Option<Search>,
    /// Whether matches of the last search are highlighted (Esc turns it off).
    highlight: bool,
    prompt: Option<Prompt>,
    /// First visible line and char; updated on render to keep the cursor visible.
    scroll: Cell<(usize, usize)>,
    /// Lines that fit at the last render, for `Ctrl+d` and `Ctrl+u`.
    page: Cell<usize>,
    /// Where the cursor was at the last render, for popups next to it.
    screen_cursor: Cell<Option<Position>>,
    /// A key for the owner, until it takes it.
    request: Option<Request>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            text: Rope::new(),
            cursor: 0,
            want_col: 0,
            mode: EditorMode::Normal,
            anchor: 0,
            pending: vim::Pending::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            insert_baseline: None,
            version: 0,
            register: String::new(),
            yanked: None,
            copied: None,
            marks: Vec::new(),
            marked_text: Rope::new(),
            next_mark: 0,
            last_find: None,
            search: None,
            highlight: false,
            prompt: None,
            scroll: Cell::new((0, 0)),
            page: Cell::new(20),
            screen_cursor: Cell::new(None),
            request: None,
        }
    }
}

impl Editor {
    /// What the last key asked of the owner, if anything.
    pub fn take_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    /// The line under the cursor.
    pub fn current_line(&self) -> String {
        let line = self.text.char_to_line(self.cursor.min(self.text.len_chars()));
        self.text.line(line).to_string()
    }

    pub fn mode(&self) -> EditorMode {
        self.mode
    }

    /// Changes whenever the text changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn text(&self) -> String {
        self.text.to_string()
    }

    /// Replaces the whole text, as when loading a file; forgets the undo history.
    pub fn set_text(&mut self, text: &str) {
        self.text = Rope::from_str(&normalize(text));
        self.cursor = 0;
        self.want_col = 0;
        self.mode = EditorMode::Normal;
        self.undo.clear();
        self.redo.clear();
        self.changed();
    }

    /// The cursor as a byte offset into [`Self::text`].
    pub fn cursor_byte(&self) -> usize {
        self.text.char_to_byte(self.cursor.min(self.text.len_chars()))
    }

    pub fn byte_to_char(&self, byte: usize) -> usize {
        self.text.byte_to_char(byte.min(self.text.len_bytes()))
    }

    /// Whether the next key belongs to a command in progress, whatever key it is.
    pub fn captures_keys(&self) -> bool {
        self.prompt.is_some() || self.pending.active()
    }

    /// The selection in visual modes as a byte range into [`Self::text`].
    pub fn selection_bytes(&self) -> Option<(usize, usize)> {
        let (start, end) = self.selection()?;
        Some((self.text.char_to_byte(start), self.text.char_to_byte(end)))
    }

    /// Replaces the chars `start..end` and puts the cursor after the new text (accepting a
    /// completion in insert mode, which belongs to the insert session's undo step).
    pub fn replace_range(&mut self, start: usize, end: usize, text: &str) {
        self.text.remove(start..end);
        self.text.insert(start, text);
        self.cursor = start + text.chars().count();
        self.want_col = self.column();
        self.changed();
    }

    /// Where the cursor was on the screen at the last focused render.
    pub fn screen_cursor(&self) -> Option<Position> {
        self.screen_cursor.get()
    }

    /// Back to normal mode from a visual one.
    pub fn leave_visual(&mut self) {
        if matches!(self.mode, EditorMode::Visual | EditorMode::VisualLine) {
            self.mode = EditorMode::Normal;
            self.clamp_cursor();
        }
    }

    /// The search being typed: its first char (`/` or `?`) and the input.
    pub fn prompt(&self) -> Option<(char, &TextInput)> {
        self.prompt.as_ref().map(|p| (if p.forward { '/' } else { '?' }, &p.input))
    }

    /// Inserts text at the cursor (pasting); in normal mode as one undo step.
    pub fn insert_str(&mut self, text: &str) {
        self.leave_visual();
        if self.mode != EditorMode::Insert {
            self.checkpoint();
        }
        let text = normalize(text);
        self.cursor = self.cursor.min(self.text.len_chars());
        self.text.insert(self.cursor, &text);
        self.cursor += text.chars().count();
        self.changed();
        self.clamp_cursor();
    }

    /// The selection as a char range `start..end`.
    fn selection(&self) -> Option<(usize, usize)> {
        let (low, high) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        match self.mode {
            EditorMode::Visual => Some((low, (high + 1).min(self.text.len_chars()))),
            EditorMode::VisualLine => {
                let last = self.text.char_to_line(high);
                let end = if last + 1 < self.text.len_lines() {
                    self.text.line_to_char(last + 1)
                } else {
                    self.text.len_chars()
                };
                Some((self.text.line_to_char(self.text.char_to_line(low)), end))
            }
            EditorMode::Normal | EditorMode::Insert => None,
        }
    }

    fn line(&self) -> usize {
        self.text.char_to_line(self.cursor.min(self.text.len_chars()))
    }

    fn column(&self) -> usize {
        self.cursor - self.text.line_to_char(self.line())
    }

    /// Keeps the cursor on a char of its line, except in insert mode.
    fn clamp_cursor(&mut self) {
        self.cursor = self.cursor.min(self.text.len_chars());
        if self.mode != EditorMode::Insert {
            let line = self.line();
            let last = motion::line_end(&self.text, line).saturating_sub(1);
            self.cursor = self.cursor.min(last.max(self.text.line_to_char(line)));
        }
    }

    fn changed(&mut self) {
        self.version += 1;
        self.move_marks();
    }

    /// A position that stays with its text: one inside a removed part ends up where it was.
    pub fn add_mark(&mut self, byte: usize) -> u64 {
        if self.marks.is_empty() {
            self.marked_text = self.text.clone();
        }
        self.next_mark += 1;
        self.marks.push((self.next_mark, self.byte_to_char(byte)));
        self.next_mark
    }

    pub fn retain_marks(&mut self, keep: impl Fn(u64) -> bool) {
        self.marks.retain(|(id, _)| keep(*id));
    }

    pub fn mark_byte(&self, id: u64) -> Option<usize> {
        let (_, char) = self.marks.iter().find(|(mark, _)| *mark == id)?;
        Some(self.text.char_to_byte((*char).min(self.text.len_chars())))
    }

    /// The change is whatever differs between the common start and end of the old and new text,
    /// which saves every edit from reporting what it did.
    fn move_marks(&mut self) {
        if self.marks.is_empty() {
            return;
        }
        let (old, new) = (&self.marked_text, &self.text);
        let shorter = old.len_chars().min(new.len_chars());
        let start = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
        let end = old
            .chars_at(old.len_chars())
            .reversed()
            .zip(new.chars_at(new.len_chars()).reversed())
            .take(shorter - start)
            .take_while(|(a, b)| a == b)
            .count();
        let old_end = old.len_chars() - end;
        let new_end = new.len_chars() - end;
        for (_, mark) in &mut self.marks {
            if *mark >= old_end {
                *mark = *mark - old_end + new_end;
            } else if *mark > start {
                *mark = start;
            }
        }
        self.marked_text = self.text.clone();
    }

    /// The line of a byte of the text.
    pub fn byte_to_line(&self, byte: usize) -> usize {
        self.text.byte_to_line(byte.min(self.text.len_bytes()))
    }

    /// Remembers the text for undo, before a change.
    fn checkpoint(&mut self) {
        self.undo.push(Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
            marks: self.marks.clone(),
        });
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Stores yanked or deleted text, also in the system clipboard.
    fn yank(&mut self, text: String) {
        if !text.is_empty() {
            clipboard::copy(&text);
            self.register = text;
            self.copied = None;
        }
    }

    /// The bytes the last yank covered, once: deleted text doesn't count.
    pub fn take_yank(&mut self) -> Option<Range<usize>> {
        let chars = self.yanked.take()?;
        Some(self.text.char_to_byte(chars.start)..self.text.char_to_byte(chars.end))
    }

    /// Gives the clipboard `text` for the last yank, while the register keeps what was yanked.
    pub fn copy_instead(&mut self, text: &str) {
        let mut text = normalize(text);
        // Whole lines stay whole lines.
        if self.register.ends_with('\n') && !text.ends_with('\n') {
            text.push('\n');
        }
        clipboard::copy(&text);
        self.copied = Some(text);
    }

    /// The text to paste: the system clipboard, or the register without one.
    fn paste_text(&self) -> String {
        self.pasted(clipboard::paste())
    }

    fn pasted(&self, clipboard: Option<String>) -> String {
        clipboard
            .filter(|text| !text.is_empty())
            .map(|text| normalize(&text))
            .filter(|text| self.copied.as_ref() != Some(text))
            .unwrap_or_else(|| self.register.clone())
    }

    /// The pattern to highlight: the one being typed, or the last search.
    fn highlight_search(&self) -> Option<Search> {
        if let Some(prompt) = &self.prompt {
            return Some(Search {
                pattern: prompt.input.value().to_owned(),
                forward: prompt.forward,
                whole_word: false,
            });
        }
        self.search.clone().filter(|_| self.highlight)
    }

    /// The next match after (or before) `from`, wrapping around the text.
    fn find_match(&self, search: &Search, from: usize, forward: bool) -> Option<usize> {
        let chars: Vec<char> = self.text.chars().collect();
        let matches = find_matches(&chars, search);
        if forward {
            matches.iter().find(|m| **m > from).or(matches.first()).copied()
        } else {
            matches.iter().rev().find(|m| **m < from).or(matches.last()).copied()
        }
    }

    /// Renders the text with a line-number gutter; with `focused`, places the terminal cursor.
    /// Draws the text and says where the blocks in view are, for the caller to draw them.
    pub fn render(
        &self,
        frame: &mut Frame,
        area: Rect,
        focused: bool,
        decorations: &Decorations,
    ) -> Vec<BlockArea> {
        if area.is_empty() {
            return Vec::new();
        }
        let lines = self.text.len_lines();
        let gutter = lines.to_string().len() + 1;
        let text_width = usize::from(area.width).saturating_sub(gutter).max(1);
        let height = usize::from(area.height);
        self.page.set(height);

        let cursor_line = self.line();
        let cursor_chars: Vec<char> = self.text.line(cursor_line).chars().collect();
        let column = self.column();
        let (top, left) = self.scroll.get();
        let blocks = decorations.blocks;
        let cursor_row = cursor_line
            + blocks
                .iter()
                .filter(|b| b.line < cursor_line)
                .map(|b| usize::from(b.height))
                .sum::<usize>();
        let top = visible_top(top, cursor_row, height, blocks, decorations.reveal);
        let left = width::scroll_to_cursor(&cursor_chars, left, column, text_width);
        self.scroll.set((top, left));

        let search = self.highlight_search().filter(|s| !s.pattern.is_empty());
        let selection = self.selection();
        let bottom = top + height;
        let mut rendered: Vec<Line> = Vec::with_capacity(height);
        let mut areas = Vec::new();
        let (mut row, mut next_block) = (0, 0);
        for line in 0..lines {
            if row >= bottom {
                break;
            }
            if row >= top {
                let number = format!("{:>w$} ", line + 1, w = gutter - 1);
                let number_style = if line == cursor_line {
                    Style::new().fg(Color::Gray)
                } else {
                    Style::new().fg(Color::DarkGray)
                };
                let mut spans = vec![Span::styled(number, number_style)];
                spans.extend(self.line_spans(
                    line,
                    left,
                    text_width,
                    decorations,
                    selection,
                    search.as_ref(),
                ));
                rendered.push(Line::from(spans));
            }
            row += 1;
            while let Some(block) = blocks.get(next_block).filter(|b| b.line <= line) {
                let (first, last) = (row.max(top), (row + usize::from(block.height)).min(bottom));
                if first < last {
                    rendered.resize(rendered.len() + (last - first), Line::default());
                    // All within the area, whose size fits in u16.
                    areas.push(BlockArea {
                        block: next_block,
                        area: Rect::new(
                            area.x + gutter as u16,
                            area.y + (first - top) as u16,
                            text_width as u16,
                            (last - first) as u16,
                        ),
                        skip: (first - row) as u16,
                    });
                }
                row += usize::from(block.height);
                next_block += 1;
            }
        }
        frame.render_widget(Paragraph::new(rendered), area);

        if focused && self.prompt.is_none() && (top..bottom).contains(&cursor_row) {
            // Both offsets are within the area, whose size fits in u16.
            let x = gutter + width::span_width(&cursor_chars, left, column.min(cursor_chars.len()));
            let x = area.x + x.min(usize::from(area.width) - 1) as u16;
            let y = area.y + (cursor_row - top) as u16;
            frame.set_cursor_position(Position::new(x, y));
            self.screen_cursor.set(Some(Position::new(x, y)));
        }
        areas
    }

    /// A line's visible chars as styled spans, in the order: syntax, current statement,
    /// search matches, selection.
    fn line_spans(
        &self,
        line: usize,
        left: usize,
        text_width: usize,
        decorations: &Decorations,
        selection: Option<(usize, usize)>,
        search: Option<&Search>,
    ) -> Vec<Span<'static>> {
        let start = self.text.line_to_char(line);
        let len = motion::line_len(&self.text, line);
        let chars: Vec<char> = self.text.line(line).chars().take(len).collect();
        let matches: Vec<usize> = search.map(|s| find_matches(&chars, s)).unwrap_or_default();
        let match_len = search.map_or(0, |s| s.pattern.chars().count());
        let in_range =
            |range: Option<(usize, usize)>, i: usize| range.is_some_and(|(s, e)| s <= i && i < e);

        let mut spans: Vec<Span> = Vec::new();
        let mut run = String::new();
        let mut run_style = Style::new();
        let mut used = 0;
        // The ghost goes at the cursor, in the cursor's line.
        let ghost = decorations
            .ghost
            .filter(|g| !g.is_empty() && line == self.line())
            .map(|g| (self.column(), Span::styled(g.to_owned(), ghost_style())));
        let mut ghost = ghost;
        for (column, &c) in chars.iter().enumerate().skip(left) {
            if let Some((at, _)) = &ghost
                && *at == column
            {
                if !run.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut run), run_style));
                }
                spans.push(ghost.take().expect("checked").1);
            }
            used += width::char_width(c);
            if used > text_width {
                break;
            }
            let i = start + column;
            let mut style = syntax_style(decorations.spans, i);
            if in_range(decorations.current, i) {
                style = style.bg(Color::Indexed(236));
            }
            if matches.iter().any(|&m| m <= column && column < m + match_len) {
                style = style.fg(Color::Black).bg(Color::Yellow).remove_modifier(Modifier::BOLD);
            }
            if in_range(selection, i) {
                style = style.bg(Color::Indexed(240));
            }
            if style != run_style && !run.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut run), run_style));
            }
            run_style = style;
            run.push(c);
        }
        if !run.is_empty() {
            spans.push(Span::styled(run, run_style));
        }
        if let Some((_, span)) = ghost {
            spans.push(span);
        }
        spans
    }
}

fn ghost_style() -> Style {
    Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC)
}

/// The first row in view, of the text and blocks together: the text cursor stays in view, then as
/// much of the block as fits. A block with the focus goes by itself.
fn visible_top(
    top: usize,
    cursor_row: usize,
    height: usize,
    blocks: &[Block],
    reveal: Option<Reveal>,
) -> usize {
    let near_cursor = top.clamp(cursor_row.saturating_sub(height - 1), cursor_row);
    let Some((reveal, block)) = reveal.and_then(|r| Some((r, blocks.get(r.block)?))) else {
        return near_cursor;
    };
    let before: usize = blocks[..reveal.block].iter().map(|b| usize::from(b.height)).sum();
    let start = block.line + 1 + before;
    let end = start + usize::from(block.height);
    if reveal.focused {
        top.max(end.saturating_sub(height)).min(start)
    } else {
        near_cursor.max(end.saturating_sub(height)).min(cursor_row)
    }
}

/// The syntax style of char `i`, from sorted ranges.
fn syntax_style(spans: &[(usize, usize, Style)], i: usize) -> Style {
    let at = spans.partition_point(|(_, end, _)| *end <= i);
    match spans.get(at) {
        Some((start, _, style)) if *start <= i => *style,
        _ => Style::new(),
    }
}

/// Start positions of the matches of a search in `chars`. Smart case: case matters only if
/// the pattern has an upper-case letter.
fn find_matches(chars: &[char], search: &Search) -> Vec<usize> {
    let pattern: Vec<char> = search.pattern.chars().collect();
    if pattern.is_empty() {
        return Vec::new();
    }
    let ignore_case = !pattern.iter().any(|c| c.is_uppercase());
    let same = |a: char, b: char| {
        if ignore_case { a.to_lowercase().eq(b.to_lowercase()) } else { a == b }
    };
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut matches = Vec::new();
    for start in 0..chars.len().saturating_sub(pattern.len() - 1) {
        let end = start + pattern.len();
        if chars[start..end].iter().zip(&pattern).all(|(a, b)| same(*a, *b))
            && (!search.whole_word
                || ((start == 0 || !is_word(chars[start - 1]))
                    && chars.get(end).is_none_or(|c| !is_word(*c))))
        {
            matches.push(start);
        }
    }
    matches
}

/// The editor only has `\n` line breaks.
fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}
