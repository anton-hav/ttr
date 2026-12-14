//! A list popup next to the cursor, for autocomplete.

use ratatui::{
    Frame,
    layout::{Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};

use crate::width::{fit, text_width};

/// The most rows shown at once.
const MAX_ROWS: usize = 10;
/// The widest a popup gets, in cells.
const MAX_WIDTH: usize = 72;
/// The widest the detail column gets.
const MAX_DETAIL: usize = 44;

#[derive(Debug, Clone, Copy)]
pub struct PopupRow<'a> {
    /// A one-cell mark of the kind of item.
    pub mark: &'a str,
    pub label: &'a str,
    pub detail: &'a str,
}

/// Renders the rows below `anchor`, or above it if there is no room, with `selected` in view.
pub fn render_popup(frame: &mut Frame, anchor: Position, rows: &[PopupRow], selected: usize) {
    let screen = frame.area();
    if rows.is_empty() || screen.is_empty() {
        return;
    }
    let label_width = rows.iter().map(|r| text_width(r.label)).max().unwrap_or(0);
    let detail_width = rows.iter().map(|r| text_width(r.detail)).max().unwrap_or(0).min(MAX_DETAIL);
    let gap = usize::from(detail_width > 0);
    // Mark, space, label, gap, detail, and a cell of padding on each side.
    let wanted = (label_width + gap + detail_width + 4).min(MAX_WIDTH);
    let width = wanted.min(usize::from(screen.width));

    let below = usize::from(screen.bottom().saturating_sub(anchor.y + 1));
    let above = usize::from(anchor.y.saturating_sub(screen.y));
    let height = rows.len().min(MAX_ROWS);
    let (y, height) = if height <= below || below >= above {
        (anchor.y + 1, height.min(below))
    } else {
        let height = height.min(above);
        (anchor.y - height as u16, height)
    };
    if height == 0 {
        return;
    }
    let x = anchor.x.min(screen.right().saturating_sub(width as u16));
    let area = Rect { x, y, width: width as u16, height: height as u16 };
    frame.render_widget(Clear, area);

    // Keep the selection in view.
    let first = (selected + 1).saturating_sub(height);
    // A scrollbar in the padding cell shows there is more than fits.
    let thumb = (rows.len() > height).then(|| {
        let size = (height * height / rows.len()).max(1);
        let last_first = rows.len() - height;
        let top = first * (height - size) / last_first;
        top..top + size
    });
    let label_width = label_width.min(width.saturating_sub(4 + gap + detail_width.min(8)));
    let detail_width = width.saturating_sub(4 + label_width + gap);
    let lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(first)
        .take(height)
        .map(|(i, row)| {
            let base = if i == selected {
                Style::new().fg(Color::Black).bg(Color::Cyan)
            } else {
                Style::new().fg(Color::White).bg(Color::Indexed(237))
            };
            let dim = if i == selected { base } else { base.fg(Color::Gray) };
            Line::from(vec![
                Span::styled(format!(" {} ", row.mark), dim),
                Span::styled(fit(row.label, label_width, false), base),
                Span::styled(" ".repeat(gap), base),
                Span::styled(fit(row.detail, detail_width, false), dim),
                match &thumb {
                    Some(thumb) if thumb.contains(&(i - first)) => Span::styled("█", dim),
                    Some(_) => Span::styled("│", dim),
                    None => Span::styled(" ", base),
                },
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}
