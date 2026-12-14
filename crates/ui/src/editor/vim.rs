//! The vim keys: `[count] [operator] [count] motion`, plus insert and visual modes and the
//! search prompt. See `docs/PLAN.md` ("Editor") for the set.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{Editor, EditorMode, INDENT, Prompt, Search, motion};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Delete,
    Change,
    Yank,
    Indent,
    Dedent,
}

/// `f`, `F`, `t` and `T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FindKind {
    To,
    ToBack,
    Till,
    TillBack,
}

impl FindKind {
    fn reversed(self) -> Self {
        match self {
            FindKind::To => FindKind::ToBack,
            FindKind::ToBack => FindKind::To,
            FindKind::Till => FindKind::TillBack,
            FindKind::TillBack => FindKind::Till,
        }
    }
}

/// A key that needs another key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prefix {
    G,
    Find(FindKind),
    Replace,
    Object { around: bool },
}

/// A command in progress.
#[derive(Debug, Default)]
pub(super) struct Pending {
    count: Option<usize>,
    op: Option<Op>,
    /// The count typed before the operator.
    op_count: Option<usize>,
    prefix: Option<Prefix>,
}

impl Pending {
    pub(super) fn active(&self) -> bool {
        self.count.is_some() || self.op.is_some() || self.prefix.is_some()
    }

    /// The count of the whole command: `2d3w` deletes 6 words.
    fn take_count(&mut self) -> Option<usize> {
        match (self.op_count.take(), self.count.take()) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordForward(bool),
    WordEnd(bool),
    WordBack(bool),
    LineStart,
    FirstNonBlank,
    LineEnd,
    DocStart,
    DocEnd,
    Find(FindKind, char),
    RepeatFind { reverse: bool },
    MatchBracket,
    ParagraphForward,
    ParagraphBack,
    HalfPageDown,
    HalfPageUp,
    SearchNext { reverse: bool },
}

/// What an operator does with a motion's target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Up to the target, without it.
    Exclusive,
    /// Up to the target, with it.
    Inclusive,
    /// Whole lines.
    Linewise,
}

impl Editor {
    /// Applies a key. Returns `false` if the editor doesn't use it, so the caller may.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if self.prompt.is_some() {
            self.prompt_key(key);
            return true;
        }
        match self.mode {
            EditorMode::Insert => self.insert_key(key),
            EditorMode::Normal | EditorMode::Visual | EditorMode::VisualLine => {
                self.command_key(key)
            }
        }
    }

    fn insert_key(&mut self, key: KeyEvent) -> bool {
        // Ctrl+z ends the insert session, which is one step, and takes it back; Ctrl+y redoes.
        if key.modifiers == KeyModifiers::CONTROL
            && let KeyCode::Char(c @ ('z' | 'y')) = key.code
        {
            self.leave_insert();
            if c == 'z' {
                self.undo_steps(1);
            } else {
                self.redo_steps(1);
            }
            return true;
        }
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return false;
        }
        match key.code {
            KeyCode::Esc => self.leave_insert(),
            KeyCode::Char(c) => self.insert_text(&c.to_string()),
            KeyCode::Tab => self.insert_text(INDENT),
            KeyCode::Enter => {
                let line_start = self.text.line_to_char(self.line());
                let indent: String = self
                    .text
                    .slice(line_start..self.cursor)
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                self.insert_text(&format!("\n{indent}"));
            }
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    self.text.remove(self.cursor - 1..self.cursor);
                    self.cursor -= 1;
                    self.changed();
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.text.len_chars() {
                    self.text.remove(self.cursor..=self.cursor);
                    self.changed();
                }
            }
            KeyCode::Left => self.move_to(self.cursor.saturating_sub(1)),
            KeyCode::Right => self.move_to((self.cursor + 1).min(self.text.len_chars())),
            KeyCode::Up => self.move_lines(-1),
            KeyCode::Down => self.move_lines(1),
            KeyCode::Home => self.move_to(self.text.line_to_char(self.line())),
            KeyCode::End => self.move_to(motion::line_end(&self.text, self.line())),
            _ => return false,
        }
        true
    }

    fn insert_text(&mut self, text: &str) {
        self.text.insert(self.cursor, text);
        self.cursor += text.chars().count();
        self.changed();
    }

    fn move_to(&mut self, position: usize) {
        self.cursor = position;
        self.want_col = self.column();
    }

    /// Moves `delta` lines, aiming for the wanted column.
    fn move_lines(&mut self, delta: isize) {
        let last = self.text.len_lines() as isize - 1;
        let line = (self.line() as isize + delta).clamp(0, last) as usize;
        let column = self.want_col.min(motion::line_len(&self.text, line));
        self.cursor = self.text.line_to_char(line) + column;
    }

    /// Enters insert mode; the caller has made the undo checkpoint.
    fn enter_insert(&mut self) {
        self.insert_baseline = Some(self.version);
        self.mode = EditorMode::Insert;
    }

    fn leave_insert(&mut self) {
        self.mode = EditorMode::Normal;
        if self.insert_baseline.take() == Some(self.version) {
            // Nothing was typed: no undo step.
            self.undo.pop();
        }
        if self.column() > 0 {
            self.cursor -= 1;
        }
        self.want_col = self.column();
        self.clamp_cursor();
    }

    fn visual(&self) -> bool {
        matches!(self.mode, EditorMode::Visual | EditorMode::VisualLine)
    }

    fn command_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::ALT) {
            self.pending = Pending::default();
            return false;
        }
        if let Some(prefix) = self.pending.prefix.take() {
            self.prefix_key(prefix, key);
            return true;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Char('r' | 'y') => {
                    let count = self.pending.take_count().unwrap_or(1);
                    self.pending = Pending::default();
                    if self.visual() {
                        self.leave_visual();
                    }
                    self.redo_steps(count);
                    true
                }
                // Undo as most editors have it, besides u.
                KeyCode::Char('z') => {
                    let count = self.pending.take_count().unwrap_or(1);
                    self.pending = Pending::default();
                    if self.visual() {
                        self.leave_visual();
                    }
                    self.undo_steps(count);
                    true
                }
                KeyCode::Char('d') => self.run_motion(Motion::HalfPageDown),
                KeyCode::Char('u') => self.run_motion(Motion::HalfPageUp),
                _ => {
                    self.pending = Pending::default();
                    false
                }
            };
        }
        match key.code {
            KeyCode::Esc => {
                if self.pending.active() {
                    self.pending = Pending::default();
                } else if self.visual() {
                    self.leave_visual();
                } else {
                    self.highlight = false;
                }
                true
            }
            KeyCode::Char(c) => self.char_command(c),
            KeyCode::Left => self.run_motion(Motion::Left),
            KeyCode::Right => self.run_motion(Motion::Right),
            KeyCode::Up => self.run_motion(Motion::Up),
            KeyCode::Down => self.run_motion(Motion::Down),
            KeyCode::Home => self.run_motion(Motion::LineStart),
            KeyCode::End => self.run_motion(Motion::LineEnd),
            KeyCode::PageDown => self.run_motion(Motion::HalfPageDown),
            KeyCode::PageUp => self.run_motion(Motion::HalfPageUp),
            KeyCode::Backspace => self.run_motion(Motion::Left),
            KeyCode::Delete => self.delete_chars(false),
            _ => {
                self.pending = Pending::default();
                false
            }
        }
    }

    fn char_command(&mut self, c: char) -> bool {
        if let Some(digit) = c.to_digit(10)
            && (digit != 0 || self.pending.count.is_some())
        {
            let count = self.pending.count.unwrap_or(0);
            self.pending.count = Some(count.saturating_mul(10).saturating_add(digit as usize));
            return true;
        }
        let motion = match c {
            'h' => Some(Motion::Left),
            'l' => Some(Motion::Right),
            'j' => Some(Motion::Down),
            'k' => Some(Motion::Up),
            'w' => Some(Motion::WordForward(false)),
            'W' => Some(Motion::WordForward(true)),
            'e' => Some(Motion::WordEnd(false)),
            'E' => Some(Motion::WordEnd(true)),
            'b' => Some(Motion::WordBack(false)),
            'B' => Some(Motion::WordBack(true)),
            '0' => Some(Motion::LineStart),
            '^' => Some(Motion::FirstNonBlank),
            '$' => Some(Motion::LineEnd),
            'G' => Some(Motion::DocEnd),
            ';' => Some(Motion::RepeatFind { reverse: false }),
            ',' => Some(Motion::RepeatFind { reverse: true }),
            '%' => Some(Motion::MatchBracket),
            '}' => Some(Motion::ParagraphForward),
            '{' => Some(Motion::ParagraphBack),
            'n' => Some(Motion::SearchNext { reverse: false }),
            'N' => Some(Motion::SearchNext { reverse: true }),
            _ => None,
        };
        if let Some(motion) = motion {
            return self.run_motion(motion);
        }
        let prefix = match c {
            'g' => Some(Prefix::G),
            'f' => Some(Prefix::Find(FindKind::To)),
            'F' => Some(Prefix::Find(FindKind::ToBack)),
            't' => Some(Prefix::Find(FindKind::Till)),
            'T' => Some(Prefix::Find(FindKind::TillBack)),
            'i' | 'a' if self.pending.op.is_some() || self.visual() => {
                Some(Prefix::Object { around: c == 'a' })
            }
            'r' if !self.visual() => Some(Prefix::Replace),
            _ => None,
        };
        if let Some(prefix) = prefix {
            self.pending.prefix = Some(prefix);
            return true;
        }
        let op = match c {
            'd' => Some(Op::Delete),
            'c' => Some(Op::Change),
            'y' => Some(Op::Yank),
            '>' => Some(Op::Indent),
            '<' => Some(Op::Dedent),
            _ => None,
        };
        if let Some(op) = op {
            self.operator_key(op);
            return true;
        }
        let used = if self.visual() { self.visual_command(c) } else { self.normal_command(c) };
        if !used {
            self.pending = Pending::default();
        }
        used
    }

    fn operator_key(&mut self, op: Op) {
        if self.visual() {
            self.pending = Pending::default();
            self.apply_to_selection(op);
        } else if self.pending.op == Some(op) {
            // dd, cc, yy, >>, <<: lines from the cursor.
            let count = self.pending.take_count().unwrap_or(1);
            self.pending = Pending::default();
            let first = self.line();
            let last = (first + count - 1).min(self.text.len_lines() - 1);
            self.apply_lines(op, first, last);
        } else if self.pending.op.is_some() {
            self.pending = Pending::default();
        } else {
            self.pending.op = Some(op);
            self.pending.op_count = self.pending.count.take();
        }
    }

    /// Commands of normal mode that aren't motions or operators.
    fn normal_command(&mut self, c: char) -> bool {
        let count = self.pending.take_count().unwrap_or(1);
        let op = self.pending.op.take();
        if op.is_some() {
            return false;
        }
        match c {
            'i' => self.start_insert(self.cursor),
            'a' => {
                let line_end = motion::line_end(&self.text, self.line());
                self.start_insert((self.cursor + 1).min(line_end));
            }
            'I' => self.start_insert(motion::first_non_blank(&self.text, self.line())),
            'A' => self.start_insert(motion::line_end(&self.text, self.line())),
            'o' => self.open_line(false),
            'O' => self.open_line(true),
            'x' => {
                self.pending.count = Some(count);
                self.delete_chars(false);
            }
            'X' => {
                self.pending.count = Some(count);
                self.delete_chars(true);
            }
            's' => {
                let end = (self.cursor + count).min(motion::line_end(&self.text, self.line()));
                self.apply_chars(Op::Change, self.cursor, end);
            }
            'S' => {
                let last = (self.line() + count - 1).min(self.text.len_lines() - 1);
                self.apply_lines(Op::Change, self.line(), last);
            }
            'D' => {
                self.apply_chars(Op::Delete, self.cursor, motion::line_end(&self.text, self.line()))
            }
            'C' => {
                self.apply_chars(Op::Change, self.cursor, motion::line_end(&self.text, self.line()))
            }
            'Y' => {
                let last = (self.line() + count - 1).min(self.text.len_lines() - 1);
                self.apply_lines(Op::Yank, self.line(), last);
            }
            'J' => self.join_lines(count),
            'p' => self.paste(false, count),
            'P' => self.paste(true, count),
            'u' => self.undo_steps(count),
            'v' => self.start_visual(EditorMode::Visual),
            'V' => self.start_visual(EditorMode::VisualLine),
            '/' => self.start_prompt(true),
            '?' => self.start_prompt(false),
            '*' => self.search_word(true),
            '#' => self.search_word(false),
            _ => return false,
        }
        true
    }

    /// Commands of the visual modes that aren't motions or operators.
    fn visual_command(&mut self, c: char) -> bool {
        self.pending = Pending::default();
        match c {
            'x' | 'X' | 'D' => self.apply_to_selection(Op::Delete),
            's' | 'S' | 'C' => self.apply_to_selection(Op::Change),
            'Y' => self.apply_to_selection(Op::Yank),
            'o' | 'O' => {
                std::mem::swap(&mut self.cursor, &mut self.anchor);
                self.want_col = self.column();
            }
            'v' => self.toggle_visual(EditorMode::Visual),
            'V' => self.toggle_visual(EditorMode::VisualLine),
            'p' | 'P' => self.paste_over_selection(),
            '*' => self.search_word(true),
            '#' => self.search_word(false),
            _ => return false,
        }
        true
    }

    /// Selects the bytes `start..end` in charwise visual mode, the cursor on the last char.
    /// Leaves insert mode first; an empty range only moves the cursor.
    pub fn select_bytes(&mut self, start: usize, end: usize) {
        if self.mode == EditorMode::Insert {
            self.leave_insert();
        }
        self.pending = Pending::default();
        let (start, end) = (self.byte_to_char(start), self.byte_to_char(end));
        if end <= start {
            self.leave_visual();
            self.move_to(start);
            self.clamp_cursor();
            return;
        }
        self.mode = EditorMode::Visual;
        self.anchor = start;
        self.move_to(end - 1);
    }

    fn start_visual(&mut self, mode: EditorMode) {
        self.anchor = self.cursor;
        self.mode = mode;
    }

    /// `v` in `v` leaves visual mode, `V` in `v` switches to lines, and the other way round.
    fn toggle_visual(&mut self, mode: EditorMode) {
        if self.mode == mode {
            self.leave_visual();
        } else {
            self.mode = mode;
        }
    }

    fn start_insert(&mut self, position: usize) {
        self.checkpoint();
        self.cursor = position;
        self.enter_insert();
    }

    /// `o` and `O`: a new line below or above, with the current indentation.
    fn open_line(&mut self, above: bool) {
        self.checkpoint();
        let line = self.line();
        let indent: String =
            self.text.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let indent = indent.chars().take(motion::line_len(&self.text, line)).collect::<String>();
        if above {
            let start = self.text.line_to_char(line);
            self.text.insert(start, &format!("{indent}\n"));
            self.cursor = start + indent.chars().count();
        } else {
            let end = motion::line_end(&self.text, line);
            self.text.insert(end, &format!("\n{indent}"));
            self.cursor = end + 1 + indent.chars().count();
        }
        self.enter_insert();
        // The new line counts as typed: leaving at once keeps it.
        self.changed();
    }

    /// `x` and `X`: chars on the line.
    fn delete_chars(&mut self, back: bool) -> bool {
        let count = self.pending.take_count().unwrap_or(1);
        self.pending = Pending::default();
        if back {
            let start = self.text.line_to_char(self.line());
            self.apply_chars(Op::Delete, self.cursor.saturating_sub(count).max(start), self.cursor);
        } else {
            let end = motion::line_end(&self.text, self.line());
            self.apply_chars(Op::Delete, self.cursor, (self.cursor + count).min(end));
        }
        true
    }

    fn prefix_key(&mut self, prefix: Prefix, key: KeyEvent) {
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let KeyCode::Char(c) = key.code else {
            self.pending = Pending::default();
            return;
        };
        if !plain {
            self.pending = Pending::default();
            return;
        }
        match prefix {
            Prefix::G if c == 'g' => {
                self.run_motion(Motion::DocStart);
            }
            Prefix::G if matches!(c, 'f' | 't' | 'T') && self.pending.op.is_none() => {
                self.pending = Pending::default();
                self.request = Some(match c {
                    'f' => super::Request::GotoFile,
                    't' => super::Request::NextTab,
                    _ => super::Request::PreviousTab,
                });
            }
            Prefix::G => self.pending = Pending::default(),
            Prefix::Find(kind) => {
                self.run_motion(Motion::Find(kind, c));
            }
            Prefix::Replace => self.replace_chars(c),
            Prefix::Object { around } => self.text_object(c, around),
        }
    }

    fn replace_chars(&mut self, c: char) {
        let count = self.pending.take_count().unwrap_or(1);
        self.pending = Pending::default();
        let end = self.cursor + count;
        if end > motion::line_end(&self.text, self.line()) {
            return;
        }
        self.checkpoint();
        self.text.remove(self.cursor..end);
        self.text.insert(self.cursor, &c.to_string().repeat(count));
        self.cursor = end - 1;
        self.changed();
    }

    fn text_object(&mut self, c: char, around: bool) {
        let op = self.pending.op;
        self.pending = Pending::default();
        let position = self.cursor;
        let text = &self.text;
        let range = match c {
            'w' => motion::word_object(text, position, false, around),
            'W' => motion::word_object(text, position, true, around),
            '(' | ')' | 'b' => motion::pair_object(text, position, '(', ')', around),
            '[' | ']' => motion::pair_object(text, position, '[', ']', around),
            '{' | '}' | 'B' => motion::pair_object(text, position, '{', '}', around),
            '"' | '\'' | '`' => motion::quote_object(text, position, c, around),
            _ => None,
        };
        let Some((start, end)) = range else {
            return;
        };
        if let Some(op) = op {
            self.apply_chars(op, start, end);
        } else if end > start {
            self.mode = EditorMode::Visual;
            self.anchor = start;
            self.move_to(end - 1);
        }
    }

    /// Runs a motion: moves the cursor, or applies the pending operator up to its target.
    fn run_motion(&mut self, motion: Motion) -> bool {
        let count = self.pending.take_count();
        let op = self.pending.op;
        self.pending = Pending::default();
        if let Motion::Find(kind, c) = motion {
            self.last_find = Some((kind, c));
        }
        let target = match (motion, op) {
            (Motion::WordForward(big), Some(Op::Change)) => self.change_word_target(big, count),
            (Motion::WordForward(big), Some(_)) => self.operator_word_target(big, count),
            _ => self.motion_target(motion, count, op.is_some()),
        };
        let Some((position, kind)) = target else {
            return true;
        };
        if let Some(op) = op {
            self.apply_motion(op, position, kind);
            return true;
        }
        let vertical =
            matches!(motion, Motion::Up | Motion::Down | Motion::HalfPageDown | Motion::HalfPageUp);
        self.cursor = position;
        self.clamp_cursor();
        if motion == Motion::LineEnd {
            self.want_col = usize::MAX;
        } else if !vertical {
            self.want_col = self.column();
        }
        true
    }

    /// `w` for an operator: the last word's end stops at the end of its line.
    fn operator_word_target(&self, big: bool, count: Option<usize>) -> Option<(usize, Kind)> {
        let mut position = self.cursor;
        let mut target = position;
        for _ in 0..count.unwrap_or(1) {
            position = target;
            target = motion::word_forward(&self.text, position, big);
        }
        let line = self.text.char_to_line(position);
        if self.text.char_to_line(target) > line {
            target = motion::line_end(&self.text, line);
        }
        Some((target, Kind::Exclusive))
    }

    /// `cw`: on a word it works like `ce`, without jumping to the next word; on spaces, only
    /// the spaces.
    fn change_word_target(&self, big: bool, count: Option<usize>) -> Option<(usize, Kind)> {
        let on_space = self.text.get_char(self.cursor).is_none_or(char::is_whitespace);
        if on_space {
            return self.operator_word_target(big, count);
        }
        let mut target = motion::word_run_end(&self.text, self.cursor, big);
        for _ in 1..count.unwrap_or(1) {
            target = motion::word_end(&self.text, target, big);
        }
        Some((target, Kind::Inclusive))
    }

    /// Where a motion leads and how an operator treats it; `None` if it can't be done.
    fn motion_target(
        &self,
        m: Motion,
        count: Option<usize>,
        for_op: bool,
    ) -> Option<(usize, Kind)> {
        let n = count.unwrap_or(1);
        let text = &self.text;
        let line = self.line();
        let last_line = text.len_lines() - 1;
        let repeat = |f: &dyn Fn(usize) -> usize| (0..n).fold(self.cursor, |p, _| f(p));
        let vertical = |target: usize| {
            let target = target.min(last_line);
            let column = self.want_col.min(motion::line_len(text, target));
            text.line_to_char(target) + column
        };
        let line_kind = if for_op { Kind::Linewise } else { Kind::Exclusive };
        Some(match m {
            Motion::Left => {
                let start = text.line_to_char(line);
                (self.cursor.saturating_sub(n).max(start), Kind::Exclusive)
            }
            Motion::Right => {
                let end = motion::line_end(text, line);
                (self.cursor.saturating_add(n).min(end), Kind::Exclusive)
            }
            Motion::Up => (vertical(line.saturating_sub(n)), line_kind),
            Motion::Down => (vertical(line.saturating_add(n)), line_kind),
            Motion::WordForward(big) => {
                (repeat(&|p| motion::word_forward(text, p, big)), Kind::Exclusive)
            }
            Motion::WordEnd(big) => (repeat(&|p| motion::word_end(text, p, big)), Kind::Inclusive),
            Motion::WordBack(big) => {
                (repeat(&|p| motion::word_back(text, p, big)), Kind::Exclusive)
            }
            Motion::LineStart => (text.line_to_char(line), Kind::Exclusive),
            Motion::FirstNonBlank => (motion::first_non_blank(text, line), Kind::Exclusive),
            Motion::LineEnd => {
                let target = (line + n - 1).min(last_line);
                (motion::line_end(text, target), Kind::Exclusive)
            }
            Motion::DocStart => {
                let target = count.map_or(0, |c| c.saturating_sub(1)).min(last_line);
                (motion::first_non_blank(text, target), Kind::Linewise)
            }
            Motion::DocEnd => {
                let target = count.map_or(last_line, |c| c.saturating_sub(1)).min(last_line);
                (motion::first_non_blank(text, target), Kind::Linewise)
            }
            Motion::Find(kind, c) => (self.find_on_line(kind, c, n, false)?, find_op_kind(kind)),
            Motion::RepeatFind { reverse } => {
                let (kind, c) = self.last_find?;
                let kind = if reverse { kind.reversed() } else { kind };
                (self.find_on_line(kind, c, n, true)?, find_op_kind(kind))
            }
            Motion::MatchBracket => (motion::match_bracket(text, self.cursor)?, Kind::Inclusive),
            Motion::ParagraphForward => {
                (repeat(&|p| motion::paragraph_forward(text, p)), Kind::Exclusive)
            }
            Motion::ParagraphBack => {
                (repeat(&|p| motion::paragraph_back(text, p)), Kind::Exclusive)
            }
            Motion::HalfPageDown => (vertical(line + n * (self.page.get() / 2).max(1)), line_kind),
            Motion::HalfPageUp => {
                (vertical(line.saturating_sub(n * (self.page.get() / 2).max(1))), line_kind)
            }
            Motion::SearchNext { reverse } => {
                let search = self.search.as_ref()?;
                let forward = search.forward != reverse;
                (self.find_match(search, self.cursor, forward)?, Kind::Exclusive)
            }
        })
    }

    /// The `n`-th `c` on the line. Repeating `t`/`T` looks past the char right next to the
    /// cursor, or it would never move.
    fn find_on_line(&self, kind: FindKind, c: char, n: usize, repeating: bool) -> Option<usize> {
        let line = self.line();
        let (start, end) = (self.text.line_to_char(line), motion::line_end(&self.text, line));
        let skip = usize::from(repeating && matches!(kind, FindKind::Till | FindKind::TillBack));
        match kind {
            FindKind::To | FindKind::Till => {
                let found =
                    (self.cursor + 1 + skip..end).filter(|&i| self.text.char(i) == c).nth(n - 1)?;
                Some(if kind == FindKind::Till { found - 1 } else { found })
            }
            FindKind::ToBack | FindKind::TillBack => {
                let found = (start..self.cursor.saturating_sub(skip))
                    .rev()
                    .filter(|&i| self.text.char(i) == c)
                    .nth(n - 1)?;
                Some(if kind == FindKind::TillBack { found + 1 } else { found })
            }
        }
    }

    /// Applies an operator from the cursor to a motion's target.
    fn apply_motion(&mut self, op: Op, target: usize, kind: Kind) {
        let (low, high) = (self.cursor.min(target), self.cursor.max(target));
        match kind {
            Kind::Linewise => {
                let (first, last) = (self.text.char_to_line(low), self.text.char_to_line(high));
                self.apply_lines(op, first, last);
            }
            Kind::Inclusive => {
                let end = (high + 1).min(self.text.len_chars());
                self.apply_chars(op, low, end);
            }
            Kind::Exclusive => {
                // Ending at the start of a line means ending at the end of the previous one.
                let line = self.text.char_to_line(high);
                let end = if high > low && high == self.text.line_to_char(line) && line > 0 {
                    motion::line_end(&self.text, line - 1).max(low)
                } else {
                    high
                };
                self.apply_chars(op, low, end);
            }
        }
    }

    fn apply_to_selection(&mut self, op: Op) {
        let linewise = self.mode == EditorMode::VisualLine;
        let (low, high) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        self.mode = EditorMode::Normal;
        self.cursor = low;
        if linewise {
            let (first, last) = (self.text.char_to_line(low), self.text.char_to_line(high));
            self.apply_lines(op, first, last);
        } else {
            let end = (high + 1).min(self.text.len_chars());
            self.apply_chars(op, low, end);
        }
    }

    /// Applies an operator to the chars `start..end`.
    fn apply_chars(&mut self, op: Op, start: usize, end: usize) {
        if matches!(op, Op::Indent | Op::Dedent) {
            let last = end.saturating_sub(1).max(start);
            let (first, last) = (self.text.char_to_line(start), self.text.char_to_line(last));
            return self.apply_lines(op, first, last);
        }
        let removed = self.text.slice(start..end).to_string();
        self.yank(removed);
        match op {
            Op::Yank => {
                self.yanked = Some(start..end);
                self.cursor = start;
            }
            Op::Delete | Op::Change => {
                self.checkpoint();
                self.text.remove(start..end);
                self.cursor = start;
                self.changed();
                if op == Op::Change {
                    self.enter_insert();
                    // Even with nothing typed, the change is done.
                    self.insert_baseline = None;
                }
            }
            Op::Indent | Op::Dedent => {}
        }
        self.clamp_cursor();
        self.want_col = self.column();
    }

    /// Applies an operator to the lines `first..=last`.
    fn apply_lines(&mut self, op: Op, first: usize, last: usize) {
        let start = self.text.line_to_char(first);
        let last_line = self.text.len_lines() - 1;
        let end =
            if last < last_line { self.text.line_to_char(last + 1) } else { self.text.len_chars() };
        match op {
            Op::Yank => {
                let mut text = self.text.slice(start..end).to_string();
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                self.yank(text);
                self.yanked = Some(start..end);
                if first != self.line() {
                    self.cursor = motion::first_non_blank(&self.text, first);
                }
            }
            Op::Delete => {
                let mut text = self.text.slice(start..end).to_string();
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                self.yank(text);
                self.checkpoint();
                // The last line has no break of its own: the one before it goes.
                let from = if last == last_line && first > 0 { start - 1 } else { start };
                self.text.remove(from..end);
                self.changed();
                let line = first.min(self.text.len_lines() - 1);
                self.cursor = motion::first_non_blank(&self.text, line);
            }
            Op::Change => {
                let mut text = self.text.slice(start..end).to_string();
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                self.yank(text);
                self.checkpoint();
                let content_start = motion::first_non_blank(&self.text, first);
                let content_end = motion::line_end(&self.text, last);
                self.text.remove(content_start..content_end);
                self.changed();
                self.cursor = content_start;
                self.enter_insert();
                self.insert_baseline = None;
            }
            Op::Indent | Op::Dedent => {
                self.checkpoint();
                for line in first..=last {
                    self.shift_line(line, op == Op::Indent);
                }
                self.changed();
                self.cursor = motion::first_non_blank(&self.text, first);
            }
        }
        self.clamp_cursor();
        self.want_col = self.column();
    }

    fn shift_line(&mut self, line: usize, indent: bool) {
        let start = self.text.line_to_char(line);
        if indent {
            if motion::line_len(&self.text, line) > 0 {
                self.text.insert(start, INDENT);
            }
        } else {
            let blanks = motion::first_non_blank(&self.text, line) - start;
            self.text.remove(start..start + blanks.min(INDENT.len()));
        }
    }

    fn join_lines(&mut self, count: usize) {
        let joins = count.saturating_sub(1).max(1);
        if self.line() + 1 >= self.text.len_lines() {
            return;
        }
        self.checkpoint();
        for _ in 0..joins {
            let line = self.line();
            if line + 1 >= self.text.len_lines() {
                break;
            }
            let end = motion::line_end(&self.text, line);
            let next_content = motion::first_non_blank(&self.text, line + 1);
            let next_empty = next_content == motion::line_end(&self.text, line + 1);
            let separate = motion::line_len(&self.text, line) > 0
                && !next_empty
                && self.text.char(next_content) != ')';
            self.text.remove(end..next_content);
            if separate {
                self.text.insert(end, " ");
            }
            self.cursor = end;
        }
        self.changed();
        self.clamp_cursor();
        self.want_col = self.column();
    }

    /// `p` and `P`. Text ending with a line break goes on lines of its own.
    fn paste(&mut self, before: bool, count: usize) {
        let text = self.paste_text();
        if text.is_empty() {
            return;
        }
        self.checkpoint();
        let line = self.line();
        if let Some(body) = text.strip_suffix('\n') {
            let body = format!("{body}\n").repeat(count);
            let target = if before { line } else { line + 1 };
            if target < self.text.len_lines() {
                self.text.insert(self.text.line_to_char(target), &body);
            } else {
                // After the last line, which has no break of its own.
                let end = self.text.len_chars();
                self.text.insert(end, &format!("\n{}", body.trim_end_matches('\n')));
            }
            self.cursor = motion::first_non_blank(&self.text, target);
        } else {
            let body = text.repeat(count);
            let line_end = motion::line_end(&self.text, line);
            let at = if before { self.cursor } else { (self.cursor + 1).min(line_end) };
            self.text.insert(at, &body);
            self.cursor = at + body.chars().count() - 1;
        }
        self.changed();
        self.clamp_cursor();
        self.want_col = self.column();
    }

    /// `p` in a visual mode: the selection is replaced, the register stays.
    fn paste_over_selection(&mut self) {
        let text = self.paste_text();
        let Some((start, end)) = self.selection() else {
            return;
        };
        let linewise = self.mode == EditorMode::VisualLine;
        self.mode = EditorMode::Normal;
        self.checkpoint();
        self.text.remove(start..end);
        let mut body = text;
        if linewise && end == self.text.len_chars() + (end - start) && !body.ends_with('\n') {
            body.push('\n');
        }
        if !linewise {
            body = body.strip_suffix('\n').map_or(body.clone(), str::to_owned);
        }
        self.text.insert(start, &body);
        self.cursor = start;
        self.changed();
        self.clamp_cursor();
        self.want_col = self.column();
    }

    /// Takes back every change kept, back to the text as it was set; redo brings them back.
    pub fn undo_all(&mut self) -> bool {
        if self.mode == EditorMode::Insert {
            self.leave_insert();
        }
        if self.visual() {
            self.leave_visual();
        }
        let any = !self.undo.is_empty();
        self.undo_steps(usize::MAX);
        any
    }

    fn undo_steps(&mut self, count: usize) {
        for _ in 0..count {
            let Some(snapshot) = self.undo.pop() else {
                break;
            };
            let replaced = self.swap_in(snapshot);
            self.redo.push(replaced);
        }
    }

    fn redo_steps(&mut self, count: usize) {
        for _ in 0..count {
            let Some(snapshot) = self.redo.pop() else {
                break;
            };
            let replaced = self.swap_in(snapshot);
            self.undo.push(replaced);
        }
    }

    /// Restores a snapshot and returns the replaced state.
    fn swap_in(&mut self, snapshot: super::Snapshot) -> super::Snapshot {
        let replaced = super::Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
            marks: self.marks.clone(),
        };
        self.text = snapshot.text;
        self.cursor = snapshot.cursor;
        self.changed();
        // Marks that were there go back to their places, which a removed text can't tell.
        for (id, position) in &snapshot.marks {
            if let Some((_, mark)) = self.marks.iter_mut().find(|(mark, _)| mark == id) {
                *mark = *position;
            }
        }
        self.clamp_cursor();
        self.want_col = self.column();
        replaced
    }

    fn start_prompt(&mut self, forward: bool) {
        self.prompt = Some(Prompt { input: Default::default(), forward, origin: self.cursor });
    }

    fn prompt_key(&mut self, key: KeyEvent) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        let (origin, forward) = (prompt.origin, prompt.forward);
        match key.code {
            KeyCode::Esc => {
                self.cursor = origin;
                self.prompt = None;
            }
            KeyCode::Backspace if prompt.input.is_empty() => {
                self.cursor = origin;
                self.prompt = None;
            }
            KeyCode::Enter => {
                let pattern = prompt.input.value().to_owned();
                self.prompt = None;
                // An empty pattern repeats the last search.
                if pattern.is_empty() {
                    if let Some(search) = &mut self.search {
                        search.forward = forward;
                    }
                } else {
                    self.search = Some(Search { pattern, forward, whole_word: false });
                }
                self.highlight = true;
                let found = self.search.as_ref().and_then(|s| self.find_match(s, origin, forward));
                self.cursor = found.unwrap_or(origin);
                self.clamp_cursor();
                self.want_col = self.column();
            }
            _ => {
                prompt.input.handle_key(key);
                // Show the first match while typing.
                let search =
                    Search { pattern: prompt.input.value().to_owned(), forward, whole_word: false };
                self.cursor = self.find_match(&search, origin, forward).unwrap_or(origin);
            }
        }
    }

    /// `*` and `#`: searches for the word under the cursor.
    fn search_word(&mut self, forward: bool) {
        self.pending = Pending::default();
        let Some((start, end)) = motion::word_object(&self.text, self.cursor, false, false) else {
            return;
        };
        let pattern = self.text.slice(start..end).to_string();
        let search = Search { pattern, forward, whole_word: true };
        if let Some(found) = self.find_match(&search, self.cursor, forward) {
            self.cursor = found;
            self.want_col = self.column();
        }
        self.search = Some(search);
        self.highlight = true;
    }
}

/// `f` and `t` include the target; their backward forms exclude it.
fn find_op_kind(kind: FindKind) -> Kind {
    match kind {
        FindKind::To | FindKind::Till => Kind::Inclusive,
        FindKind::ToBack | FindKind::TillBack => Kind::Exclusive,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{find_matches, normalize},
        *,
    };

    /// Presses keys: `⎋` Esc, `⏎` Enter, `⌫` Backspace, `^x` Ctrl+x; everything else as is.
    fn keys(editor: &mut Editor, keys: &str) {
        let mut chars = keys.chars();
        while let Some(c) = chars.next() {
            let key = match c {
                '⎋' => KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                '⏎' => KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                '⌫' => KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
                '^' if keys.contains('^')
                    && chars.as_str().starts_with(['r', 'd', 'u', 'z', 'y']) =>
                {
                    KeyEvent::new(KeyCode::Char(chars.next().unwrap()), KeyModifiers::CONTROL)
                }
                c => KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            };
            editor.handle_key(key);
        }
    }

    fn editor(text: &str) -> Editor {
        let mut editor = Editor::default();
        editor.set_text(text);
        editor
    }

    /// The text after pressing keys.
    fn after(text: &str, pressed: &str) -> String {
        let mut e = editor(text);
        keys(&mut e, pressed);
        e.text()
    }

    /// The cursor as (line, column) after pressing keys.
    fn position(text: &str, pressed: &str) -> (usize, usize) {
        let mut e = editor(text);
        keys(&mut e, pressed);
        (e.line(), e.column())
    }

    #[test]
    fn types_multiline_text_and_keeps_indent() {
        assert_eq!(after("", "iselect 1⏎from t⎋"), "select 1\nfrom t");
        assert_eq!(after("  a", "A⏎b⎋"), "  a\n  b");
        assert_eq!(after("ab", "a⌫⌫⎋"), "b");
    }

    #[test]
    fn insert_entries() {
        assert_eq!(after("  bc", "Ia⎋"), "  abc");
        assert_eq!(after("ab", "Ac⎋"), "abc");
        assert_eq!(after("ac", "ab⎋"), "abc");
        assert_eq!(after("a\nc", "ob⎋"), "a\nb\nc");
        assert_eq!(after("b", "Oa⎋"), "a\nb");
        assert_eq!(after("  a", "ob⎋"), "  a\n  b");
    }

    #[test]
    fn motions() {
        let text = "foo bar baz\n  second line\n\nlast";
        assert_eq!(position(text, "w"), (0, 4));
        assert_eq!(position(text, "2w"), (0, 8));
        assert_eq!(position(text, "e"), (0, 2));
        assert_eq!(position(text, "$"), (0, 10));
        assert_eq!(position(text, "$j"), (1, 12));
        assert_eq!(position(text, "$jj"), (2, 0));
        assert_eq!(position(text, "$jjj"), (3, 3));
        assert_eq!(position(text, "j^"), (1, 2));
        assert_eq!(position(text, "j$0"), (1, 0));
        assert_eq!(position(text, "G"), (3, 0));
        assert_eq!(position(text, "Ggg"), (0, 0));
        assert_eq!(position(text, "2G"), (1, 2));
        assert_eq!(position(text, "}"), (2, 0));
        assert_eq!(position(text, "}}"), (3, 3));
        assert_eq!(position(text, "G{"), (2, 0));
        assert_eq!(position(text, "fb"), (0, 4));
        assert_eq!(position(text, "tb"), (0, 3));
        assert_eq!(position(text, "fb;"), (0, 8));
        assert_eq!(position(text, "$Fb"), (0, 8));
        assert_eq!(position(text, "$Fb,"), (0, 8));
        assert_eq!(position(text, "fz"), (0, 10));
        assert_eq!(position(text, "fq"), (0, 0));
        assert_eq!(position("f(a(b))", "%"), (0, 6));
    }

    #[test]
    fn half_pages() {
        let text = "1\n2\n3\n4\n5\n6\n7\n8\n9";
        let mut e = editor(text);
        e.page.set(4);
        keys(&mut e, "^d");
        assert_eq!(e.line(), 2);
        keys(&mut e, "^u");
        assert_eq!(e.line(), 0);
    }

    #[test]
    fn delete_with_motions() {
        assert_eq!(after("foo bar baz", "dw"), "bar baz");
        assert_eq!(after("foo bar baz", "2dw"), "baz");
        assert_eq!(after("foo bar baz", "d2w"), "baz");
        assert_eq!(after("foo bar\nbaz", "wdw"), "foo \nbaz");
        assert_eq!(after("foo bar", "de"), " bar");
        assert_eq!(after("foo bar", "wdb"), "bar");
        assert_eq!(after("foo bar", "fbd$"), "foo ");
        assert_eq!(after("foo bar", "$d0"), "r");
        assert_eq!(after("foo bar", "dfo"), "o bar");
        assert_eq!(after("foo bar", "dtb"), "bar");
        assert_eq!(after("foo bar", "$dFo"), "for");
        assert_eq!(after("(a) b", "d%"), " b");
        assert_eq!(after("foo", "dl"), "oo");
        assert_eq!(after("foo", "x"), "oo");
        assert_eq!(after("foo", "2x"), "o");
        assert_eq!(after("foo", "$X"), "fo");
        assert_eq!(after("foo bar", "wD"), "foo ");
    }

    #[test]
    fn delete_lines() {
        let text = "a\nb\nc\nd";
        assert_eq!(after(text, "dd"), "b\nc\nd");
        assert_eq!(after(text, "2dd"), "c\nd");
        assert_eq!(after(text, "Gdd"), "a\nb\nc");
        assert_eq!(after(text, "dj"), "c\nd");
        assert_eq!(after(text, "jdk"), "c\nd");
        assert_eq!(after(text, "jdG"), "a");
        assert_eq!(after(text, "jdgg"), "c\nd");
        assert_eq!(after("only", "dd"), "");
    }

    #[test]
    fn change() {
        assert_eq!(after("foo bar", "cwbaz⎋"), "baz bar");
        assert_eq!(after("foo bar baz", "2cwX⎋"), "X baz");
        assert_eq!(after("foo bar", "ciwX⎋"), "X bar");
        assert_eq!(after("foo bar", "Cx⎋"), "x");
        assert_eq!(after("  foo\nbar", "ccx⎋"), "  x\nbar");
        assert_eq!(after("foo", "sX⎋"), "Xoo");
        assert_eq!(after("a\nfoo", "jSx⎋"), "a\nx");
    }

    #[test]
    fn text_objects() {
        assert_eq!(after("foo bar baz", "wdiw"), "foo  baz");
        assert_eq!(after("foo bar baz", "wdaw"), "foo baz");
        assert_eq!(after("f(a, b) c", "fadi("), "f() c");
        assert_eq!(after("f(a, b) c", "fada("), "f c");
        assert_eq!(after("f(a, b) c", "fadib"), "f() c");
        assert_eq!(after("x = 'abc' y", "ci'Z⎋"), "x = 'Z' y");
        assert_eq!(after("x = \"abc\" y", "da\""), "x =  y");
        assert_eq!(after("[a b]", "ldi["), "[]");
        assert_eq!(after("{a b}", "ldaB"), "");
    }

    #[test]
    fn marks_follow_the_text() {
        let mut e = editor("select 1;\nselect 2;\nselect 3");
        let second = e.add_mark(10);
        let at = |e: &Editor| e.mark_byte(second).unwrap();

        keys(&mut e, "ggOnew⎋");
        assert_eq!(at(&e), 14);
        assert_eq!(&e.text()[at(&e)..at(&e) + 8], "select 2");
        // Typing in the statement itself.
        keys(&mut e, "jA more⎋jA more⎋");
        assert_eq!(&e.text()[at(&e)..at(&e) + 8], "select 2");

        // Back with undo where it was, even after its whole line went.
        let before = (e.text(), at(&e));
        keys(&mut e, "dd");
        assert_ne!(e.text(), before.0);
        keys(&mut e, "u");
        assert_eq!((e.text(), at(&e)), before);

        e.retain_marks(|_| false);
        assert_eq!(e.mark_byte(second), None);
    }

    #[test]
    fn blocks_take_rows_between_the_lines() {
        use ratatui::{Terminal, backend::TestBackend, layout::Rect};

        use crate::editor::{Block, BlockArea, Decorations, Reveal};

        let text = (1..=20).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
        let mut e = editor(&text);
        let mut terminal = Terminal::new(TestBackend::new(20, 6)).unwrap();
        let blocks = [Block { line: 0, height: 2 }, Block { line: 2, height: 3 }];
        let mut draw = |e: &Editor, reveal| {
            let mut areas = Vec::new();
            terminal
                .draw(|frame| {
                    let decorations = Decorations { blocks: &blocks, reveal, ..Default::default() };
                    areas = e.render(frame, Rect::new(0, 0, 20, 6), true, &decorations);
                })
                .unwrap();
            let screen: Vec<String> = (0..6)
                .map(|y| {
                    let buffer = terminal.backend().buffer();
                    let row: String = (0..3).map(|x| buffer[(x, y)].symbol()).collect();
                    row.trim().to_owned()
                })
                .collect();
            (areas, screen)
        };

        let (areas, screen) = draw(&e, None);
        assert_eq!(screen, ["1", "", "", "2", "3", ""]);
        assert_eq!(
            areas,
            [
                BlockArea { block: 0, area: Rect::new(3, 1, 17, 2), skip: 0 },
                BlockArea { block: 1, area: Rect::new(3, 5, 17, 1), skip: 0 },
            ]
        );

        // The text cursor goes past them, and the rows above leave the view.
        keys(&mut e, "3j");
        let (areas, screen) = draw(&e, None);
        assert_eq!(screen, ["2", "3", "", "", "", "4"]);
        assert_eq!(areas, [BlockArea { block: 1, area: Rect::new(3, 2, 17, 3), skip: 0 }]);

        // Revealing keeps the cursor in view, unless the block has the focus.
        keys(&mut e, "gg");
        let (_, screen) = draw(&e, None);
        assert_eq!(screen[0], "1");
        let (areas, screen) = draw(&e, Some(Reveal { block: 1, focused: true }));
        assert_eq!(screen, ["", "2", "3", "", "", ""]);
        assert_eq!(
            areas,
            [
                BlockArea { block: 0, area: Rect::new(3, 0, 17, 1), skip: 1 },
                BlockArea { block: 1, area: Rect::new(3, 3, 17, 3), skip: 0 },
            ]
        );
        let (_, screen) = draw(&e, Some(Reveal { block: 1, focused: false }));
        assert_eq!(screen[0], "1");
    }

    #[test]
    fn a_yank_can_be_taken_once_and_a_delete_is_not_one() {
        let mut e = editor("héllo wörld\nnext");
        keys(&mut e, "wyw");
        assert_eq!(e.take_yank(), Some(7..13));
        assert_eq!(e.take_yank(), None);
        keys(&mut e, "ggyy");
        assert_eq!(e.take_yank(), Some(0..14));
        keys(&mut e, "dd");
        assert_eq!(e.take_yank(), None);
    }

    #[test]
    fn what_was_copied_instead_pastes_as_the_register() {
        let mut e = editor("select :id");
        keys(&mut e, "yy");
        e.copy_instead("select 5");
        assert_eq!(e.copied.as_deref(), Some("select 5\n"));
        assert_eq!(e.pasted(Some("select 5\r\n".into())), "select :id\n");
        // Something else got into the clipboard since.
        assert_eq!(e.pasted(Some("other".into())), "other");
        keys(&mut e, "dd");
        assert_eq!(e.copied, None);
        assert_eq!(e.pasted(Some("select 5\n".into())), "select 5\n");
    }

    #[test]
    fn yank_and_paste() {
        let mut e = editor("foo bar");
        keys(&mut e, "yw");
        assert_eq!(e.register, "foo ");
        keys(&mut e, "$p");
        assert_eq!(e.text(), "foo barfoo ");
        assert_eq!(after("foo", "ylP"), "ffoo");
        assert_eq!(after("ab", "yl3p"), "aaaab");
        assert_eq!(after("a\nb", "yyp"), "a\na\nb");
        assert_eq!(after("a\nb", "yyjp"), "a\nb\na");
        assert_eq!(after("a\nb", "jyyP"), "a\nb\nb");
        assert_eq!(after("a\nb\nc", "yjGp"), "a\nb\nc\na\nb");
        assert_eq!(after("a\nb", "ddp"), "b\na");
        assert_eq!(after("foo bar", "dw$p"), "barfoo ");
    }

    #[test]
    fn replace_join_indent() {
        assert_eq!(after("abc", "rx"), "xbc");
        assert_eq!(after("abc", "2rx"), "xxc");
        assert_eq!(after("abc", "9rx"), "abc");
        assert_eq!(after("a\n  b\nc", "J"), "a b\nc");
        assert_eq!(after("a\nb\nc", "3J"), "a b c");
        assert_eq!(after("a\n)", "J"), "a)");
        assert_eq!(after("a\nb", ">>"), "    a\nb");
        assert_eq!(after("a\nb", "2>>"), "    a\n    b");
        assert_eq!(after("      a", "<<"), "  a");
        assert_eq!(after("a\nb", ">j"), "    a\n    b");
    }

    #[test]
    fn undo_redo() {
        assert_eq!(after("abc", "xu"), "abc");
        assert_eq!(after("abc", "xxu"), "bc");
        assert_eq!(after("abc", "xxuu"), "abc");
        assert_eq!(after("abc", "xu^r"), "bc");
        assert_eq!(after("abc", "xxuu2^r"), "c");
        // An insert session is one step.
        assert_eq!(after("", "ione two⎋u"), "");
        assert_eq!(after("a", "Ab⏎c⎋u"), "a");
        // A session without changes leaves no step.
        assert_eq!(after("abc", "xi⎋u"), "abc");
        // Ctrl+z and Ctrl+y, also in insert mode.
        assert_eq!(after("abc", "xx^z"), "bc");
        assert_eq!(after("abc", "xx^z^z^y"), "bc");
        assert_eq!(after("abc", "A def^z"), "abc");
        assert_eq!(after("abc", "A def^z^y"), "abc def");
        assert_eq!(after("abc", "xvl^z"), "abc");
        // A new change forgets the redo history.
        assert_eq!(after("abc", "xux^r"), "bc");
        assert_eq!(after("a\nb", "ddu"), "a\nb");
        assert_eq!(after("a", "oX⎋u"), "a");
    }

    #[test]
    fn g_keys_ask_the_owner() {
        let mut e = editor("# include: a\nx");
        keys(&mut e, "gf");
        assert_eq!(e.take_request(), Some(super::super::Request::GotoFile));
        assert_eq!(e.take_request(), None);
        keys(&mut e, "gTgt");
        assert_eq!(e.take_request(), Some(super::super::Request::NextTab));
        assert_eq!(e.current_line(), "# include: a\n");
        keys(&mut e, "dgf");
        assert_eq!(e.take_request(), None);
        assert_eq!(e.text(), "# include: a\nx");
    }

    #[test]
    fn undoes_everything_back_to_the_text_set() {
        let mut e = editor("one");
        keys(&mut e, "xxA two⎋");
        assert!(e.undo_all());
        assert_eq!(e.text(), "one");
        assert!(!e.undo_all());
        keys(&mut e, "^y^y^y");
        assert_eq!(e.text(), "e two");
    }

    #[test]
    fn visual() {
        let mut e = editor("foo bar");
        keys(&mut e, "ve");
        assert_eq!(e.mode(), EditorMode::Visual);
        assert_eq!(e.selection_bytes(), Some((0, 3)));
        keys(&mut e, "d");
        assert_eq!((e.text().as_str(), e.mode()), (" bar", EditorMode::Normal));

        assert_eq!(after("foo bar", "wvby"), "foo bar");
        assert_eq!(after("foo bar", "vlx"), "o bar");
        assert_eq!(after("foo bar", "veX⎋"), " bar");
        assert_eq!(after("foo bar", "vecX⎋"), "X bar");
        assert_eq!(after("a\nb\nc", "Vjd"), "c");
        assert_eq!(after("a\nb\nc", "jVd"), "a\nc");
        assert_eq!(after("a\nb", "Vj>"), "    a\n    b");
        assert_eq!(after("foo bar", "wviwd"), "foo ");
        assert_eq!(after("f(a b)", "llvi(d"), "f()");
        // The other end of the selection.
        assert_eq!(after("abcd", "lvlohd"), "d");
        // v and V inside visual modes.
        assert_eq!(after("a\nb", "vVd"), "b");
        let mut e = editor("abc");
        keys(&mut e, "vv");
        assert_eq!(e.mode(), EditorMode::Normal);
        keys(&mut e, "v⎋");
        assert_eq!(e.mode(), EditorMode::Normal);
    }

    #[test]
    fn visual_paste_replaces_and_keeps_the_register() {
        let mut e = editor("foo bar");
        keys(&mut e, "yiw");
        keys(&mut e, "wviwp");
        assert_eq!(e.text(), "foo foo");
        assert_eq!(e.register, "foo");
    }

    #[test]
    fn linewise_selection_bytes() {
        let mut e = editor("ab\ncd\nef");
        keys(&mut e, "jV");
        assert_eq!(e.selection_bytes(), Some((3, 6)));
        keys(&mut e, "j");
        assert_eq!(e.selection_bytes(), Some((3, 8)));
    }

    #[test]
    fn search() {
        let text = "select a\nfrom Foo\nwhere foo = a";
        let mut e = editor(text);
        keys(&mut e, "/foo⏎");
        assert_eq!((e.line(), e.column()), (1, 5));
        assert!(e.highlight);
        keys(&mut e, "n");
        assert_eq!((e.line(), e.column()), (2, 6));
        // Wraps around.
        keys(&mut e, "n");
        assert_eq!((e.line(), e.column()), (1, 5));
        keys(&mut e, "N");
        assert_eq!((e.line(), e.column()), (2, 6));
        // Smart case: an upper-case letter makes it exact.
        keys(&mut e, "/Foo⏎");
        assert_eq!((e.line(), e.column()), (1, 5));
        // Esc turns the highlight off, n still works.
        keys(&mut e, "⎋");
        assert!(!e.highlight);
        // Backward.
        let mut e = editor(text);
        keys(&mut e, "?select⏎");
        assert_eq!((e.line(), e.column()), (0, 0));
        keys(&mut e, "?a⏎");
        assert_eq!((e.line(), e.column()), (2, 12));
    }

    #[test]
    fn search_prompt_previews_and_cancels() {
        let mut e = editor("one two three");
        keys(&mut e, "/tw");
        assert_eq!(e.column(), 4);
        assert_eq!(
            e.prompt().map(|(c, input)| (c, input.value().to_owned())),
            Some(('/', "tw".into()))
        );
        assert!(e.captures_keys());
        keys(&mut e, "⎋");
        assert_eq!(e.column(), 0);
        assert!(e.prompt().is_none());
        // Enter with an empty pattern repeats the last search.
        keys(&mut e, "/t⏎");
        assert_eq!(e.column(), 4);
        keys(&mut e, "/⏎");
        assert_eq!(e.column(), 8);
    }

    #[test]
    fn search_word_under_cursor() {
        let mut e = editor("foo foobar foo");
        keys(&mut e, "*");
        assert_eq!(e.column(), 11);
        keys(&mut e, "#");
        assert_eq!(e.column(), 0);
        keys(&mut e, "n");
        assert_eq!(e.column(), 11);
    }

    #[test]
    fn operators_with_search() {
        assert_eq!(after("foo bar baz", "/baz⏎"), "foo bar baz");
        let mut e = editor("foo bar baz");
        keys(&mut e, "/baz⏎gg0dn");
        assert_eq!(e.text(), "baz");
    }

    #[test]
    fn leaves_unknown_keys_to_the_caller() {
        let mut e = editor("a");
        assert!(!e.handle_key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE)));
        assert!(!e.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)));
        assert!(!e.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL)));
        keys(&mut e, "i");
        assert!(e.handle_key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE)));
        assert!(!e.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn pending_commands_capture_keys() {
        let mut e = editor("a b");
        keys(&mut e, "f");
        assert!(e.captures_keys());
        keys(&mut e, " ");
        assert_eq!(e.column(), 1);
        assert!(!e.captures_keys());
        keys(&mut e, "d");
        assert!(e.captures_keys());
        keys(&mut e, "⎋");
        assert!(!e.captures_keys());
    }

    #[test]
    fn pastes_text_with_any_line_breaks() {
        let mut e = editor("");
        e.insert_str("a\r\nb\rc");
        assert_eq!(e.text(), "a\nb\nc");
        keys(&mut e, "u");
        assert_eq!(e.text(), "");
        assert_eq!(normalize("x\r\n"), "x\n");
    }

    #[test]
    fn matches_whole_words_only_when_asked() {
        let chars: Vec<char> = "foo foobar foo_x foo".chars().collect();
        let search = |whole_word| Search { pattern: "foo".into(), forward: true, whole_word };
        assert_eq!(find_matches(&chars, &search(false)), vec![0, 4, 11, 17]);
        assert_eq!(find_matches(&chars, &search(true)), vec![0, 17]);
    }

    #[test]
    fn empty_text_is_safe() {
        for pressed in [
            "x", "dd", "dw", "D", "J", "p", "u", "$", "G", "w", "b", "e", "}", "{", "%", "viwd",
            "Vd", "*", "n", ">>",
        ] {
            let mut e = editor("");
            keys(&mut e, pressed);
            assert_eq!(e.text(), "", "{pressed}");
        }
    }

    #[test]
    fn multibyte_text_is_safe() {
        assert_eq!(after("Иван Петров", "wD"), "Иван ");
        assert_eq!(after("王美人", "lx"), "王人");
        let mut e = editor("é\nж");
        keys(&mut e, "j");
        assert_eq!(e.cursor_byte(), 3);
    }
}
