//! The sizes of the windows: the width of the left column, and how its height and the right
//! column's height are split. Kept in `layout.toml` between runs.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The fewest columns, or rows, a window gets.
pub const MIN: u16 = 3;
/// The fewest columns the left windows get.
pub const MIN_LEFT: u16 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sizes {
    /// The left column's width, in columns.
    pub left: u16,
    /// The Tasks window's part of the left column's height, 0 to 1; Files has the rest.
    pub tasks: f32,
    /// The editor's part of the right column's height, while it is open; the output has the rest.
    pub editor: f32,
}

impl Default for Sizes {
    fn default() -> Self {
        Self { left: 36, tasks: 0.6, editor: 0.55 }
    }
}

/// A border that can be dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divider {
    /// Between the left and the right columns.
    Columns,
    /// Between Tasks and Files.
    Left,
    /// Between the editor and the output.
    Right,
}

/// What a size becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    By(i32),
    To(u16),
    /// As large as the others let it.
    Max,
}

impl Change {
    /// `N`, `+N`, `-N`, or nothing for the most.
    pub fn parse(arg: &str) -> Option<Self> {
        let arg = arg.trim();
        if arg.is_empty() {
            return Some(Change::Max);
        }
        if let Some(n) = arg.strip_prefix('+') {
            return n.parse().ok().map(Change::By);
        }
        if let Some(n) = arg.strip_prefix('-') {
            return n.parse::<i32>().ok().map(|n| Change::By(-n));
        }
        arg.parse().ok().map(Change::To)
    }

    /// The new size of something `current` big, of `total`, leaving `MIN` for the other.
    pub fn apply(self, current: u16, total: u16, min: u16) -> u16 {
        let wanted = match self {
            Change::By(n) => (i32::from(current) + n).max(0) as u16,
            Change::To(n) => n,
            Change::Max => total,
        };
        wanted.clamp(min.min(total), total.saturating_sub(MIN).max(min.min(total)))
    }
}

impl Sizes {
    /// The sizes kept, or the defaults with `left` as the left width.
    pub fn load(path: &Path, left: u16) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or(Sizes { left, ..Sizes::default() })
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)
    }

    /// The left column's width in a screen `total` wide.
    pub fn left_width(&self, total: u16) -> u16 {
        self.left.min(total.saturating_sub(MIN_LEFT)).max(MIN_LEFT.min(total))
    }

    /// The rows of the first window of a column `total` high, split by `share`.
    pub fn rows(share: f32, total: u16) -> u16 {
        let rows = (f32::from(total) * share).round() as u16;
        rows.clamp(MIN.min(total), total.saturating_sub(MIN).max(MIN.min(total)))
    }

    /// The share that gives the first window `rows` of `total`.
    pub fn share(rows: u16, total: u16) -> f32 {
        if total == 0 { 0.5 } else { (f32::from(rows) / f32::from(total)).clamp(0.0, 1.0) }
    }

    /// Even: the columns split in half, the left column a third of `width`.
    pub fn equal(&mut self, width: u16) {
        self.tasks = 0.5;
        self.editor = 0.5;
        self.left = (width / 3).max(MIN_LEFT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_parse_and_stay_in_bounds() {
        assert_eq!(Change::parse("+3"), Some(Change::By(3)));
        assert_eq!(Change::parse("-2"), Some(Change::By(-2)));
        assert_eq!(Change::parse("40"), Some(Change::To(40)));
        assert_eq!(Change::parse(""), Some(Change::Max));
        assert_eq!(Change::parse("x"), None);
        assert_eq!(Change::By(5).apply(10, 30, MIN), 15);
        assert_eq!(Change::By(-20).apply(10, 30, MIN), MIN);
        assert_eq!(Change::Max.apply(10, 30, MIN), 27);
        assert_eq!(Change::To(100).apply(10, 30, MIN), 27);
    }

    #[test]
    fn rows_and_shares() {
        assert_eq!(Sizes::rows(0.5, 20), 10);
        assert_eq!(Sizes::rows(0.0, 20), MIN);
        assert_eq!(Sizes::rows(1.0, 20), 17);
        assert_eq!(Sizes::rows(0.5, 2), 2);
        assert!((Sizes::share(5, 20) - 0.25).abs() < f32::EPSILON);
        let sizes = Sizes { left: 200, ..Sizes::default() };
        assert_eq!(sizes.left_width(100), 84);
        assert_eq!(Sizes { left: 1, ..sizes }.left_width(100), MIN_LEFT);
    }

    #[test]
    fn kept_between_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.toml");
        assert_eq!(Sizes::load(&path, 40).left, 40);
        let sizes = Sizes { left: 50, tasks: 0.3, editor: 0.7 };
        sizes.save(&path).unwrap();
        assert_eq!(Sizes::load(&path, 40), sizes);
        std::fs::write(&path, "nonsense = [").unwrap();
        assert_eq!(Sizes::load(&path, 40), Sizes { left: 40, ..Sizes::default() });
    }
}
