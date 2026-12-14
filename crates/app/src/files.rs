//! The files window: the scripts folder as a tree.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

use ratatui::{
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
};
use ttr_core::{ScriptDir, scripts::Entry};
use ttr_ui::{fit, text_width};

#[derive(Debug, Default)]
pub struct Files {
    entries: Vec<Entry>,
    /// Folders closed by the user, by path.
    closed: HashSet<String>,
    pub cursor: usize,
    /// The first row shown.
    offset: Cell<usize>,
}

impl Files {
    /// Reads the folder again, keeping the cursor on its entry.
    pub fn scan(&mut self, scripts: &ScriptDir) {
        let at = self.selected().map(|e| e.path.clone());
        self.entries = scripts.scan();
        match at {
            Some(path) => self.select(&path),
            None => self.clamp(),
        }
    }

    /// The entries shown: none inside a closed folder.
    pub fn visible(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                let mut folder = e.folder();
                while !folder.is_empty() {
                    if self.closed.contains(folder) {
                        return false;
                    }
                    folder = folder.rsplit_once('/').map_or("", |(up, _)| up);
                }
                true
            })
            .collect()
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.visible().get(self.cursor).copied()
    }

    /// Puts the cursor on a path, opening the folders above it.
    pub fn select(&mut self, path: &str) {
        let mut folder = path.rsplit_once('/').map_or("", |(f, _)| f).to_owned();
        while !folder.is_empty() {
            self.closed.remove(&folder);
            folder = folder.rsplit_once('/').map_or("", |(up, _)| up).to_owned();
        }
        match self.visible().iter().position(|e| e.path == path) {
            Some(i) => self.cursor = i,
            None => self.clamp(),
        }
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.visible().len().saturating_sub(1));
    }

    /// The first row shown at the last render, for the mouse.
    pub fn offset(&self) -> usize {
        self.offset.get()
    }

    pub fn move_cursor(&mut self, step: isize) {
        let last = self.visible().len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(step).min(last);
    }

    pub fn is_open(&self, folder: &str) -> bool {
        !self.closed.contains(folder)
    }

    pub fn set_open(&mut self, folder: &str, open: bool) {
        if open {
            self.closed.remove(folder);
        } else {
            self.closed.insert(folder.to_owned());
        }
        self.clamp();
    }

    /// The folder a new script goes to: the selected folder, or the selected file's.
    pub fn folder_here(&self) -> String {
        match self.selected() {
            Some(entry) if entry.is_dir => entry.path.clone(),
            Some(entry) => entry.folder().to_owned(),
            None => String::new(),
        }
    }

    /// The rows in view, `height` of them and `width` wide; `uses` is how many items run each
    /// script, `edited` the one in the editor.
    pub fn lines(
        &self,
        width: usize,
        height: usize,
        focused: bool,
        uses: &HashMap<String, usize>,
        edited: Option<&str>,
    ) -> Vec<Line<'static>> {
        let mut offset = self.offset.get();
        if self.cursor < offset {
            offset = self.cursor;
        } else if height > 0 && self.cursor >= offset + height {
            offset = self.cursor + 1 - height;
        }
        self.offset.set(offset);
        let visible = self.visible();
        if visible.is_empty() {
            return vec![
                Line::from("No scripts yet.".dark_gray()),
                Line::from("a makes one; dir/ a folder.".dark_gray()),
            ];
        }
        visible
            .iter()
            .enumerate()
            .skip(offset)
            .take(height)
            .map(|(i, entry)| {
                let indent = "  ".repeat(entry.depth());
                let (mark, name) = if entry.is_dir {
                    let arrow = if self.is_open(&entry.path) { "▾ " } else { "▸ " };
                    (arrow.dark_gray(), Span::raw(format!("{}/", entry.name())).bold())
                } else if edited == Some(entry.path.as_str()) {
                    ("✎ ".cyan(), Span::raw(entry.name().to_owned()))
                } else {
                    ("  ".into(), Span::raw(entry.name().to_owned()))
                };
                let count = uses.get(&entry.path).copied().unwrap_or(0);
                let right =
                    if entry.is_dir || count == 0 { String::new() } else { format!("{count}×") };
                let used = text_width(&indent) + text_width(&mark.content);
                let room = width.saturating_sub(used + text_width(&right) + 1);
                let line = Line::from(vec![
                    indent.into(),
                    mark,
                    Span::styled(fit(&name.content, room, false), name.style),
                    " ".into(),
                    right.dark_gray(),
                ]);
                if i == self.cursor {
                    let style = if focused {
                        Style::new().bg(Color::Indexed(238)).add_modifier(Modifier::BOLD)
                    } else {
                        Style::new().bg(Color::Indexed(236))
                    };
                    line.patch_style(style)
                } else {
                    line
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_folders_and_keeps_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let scripts = ScriptDir::new(dir.path().to_owned());
        scripts.write("web/dev.sh", "").unwrap();
        scripts.write("web/admin/panel.sh", "").unwrap();
        scripts.write("top.sh", "").unwrap();
        let mut files = Files::default();
        files.scan(&scripts);
        assert_eq!(files.visible().len(), 5);
        files.select("web/admin/panel.sh");
        assert_eq!(files.cursor, 2);
        assert_eq!(files.folder_here(), "web/admin");
        files.set_open("web", false);
        assert_eq!(files.visible().len(), 2);
        // A new file deep inside opens the way to it.
        scripts.write("web/admin/new.sh", "").unwrap();
        files.scan(&scripts);
        files.select("web/admin/new.sh");
        assert_eq!(files.selected().unwrap().path, "web/admin/new.sh");
        assert!(files.is_open("web"));
    }
}
