//! A backend that writes only what changed. ratatui shows the cursor and moves it to its place
//! after every frame, even one with nothing new, and a terminal takes that as the cursor moving:
//! its blink starts over, so with ten frames a second it flickers. Here the cursor is shown,
//! hidden or moved only when that changes or cells were drawn over it, and a frame's writes go
//! as one synchronized update, so the cursor isn't seen going about the screen.

use std::io::{self, Write};

use ratatui::{
    backend::{Backend, ClearType, WindowSize},
    buffer::Cell,
    crossterm::{
        queue,
        terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
    },
    layout::{Position, Size},
};

pub struct Calm<B> {
    inner: B,
    /// Whether the cursor is shown, if known.
    visible: Option<bool>,
    /// Where the cursor is, if known.
    position: Option<Position>,
    /// A synchronized update is open: something was written since the last flush.
    updating: bool,
}

impl<B: Backend + Write> Calm<B> {
    pub fn new(inner: B) -> Self {
        Self { inner, visible: None, position: None, updating: false }
    }

    /// Opens a synchronized update before the first write of a frame.
    fn begin(&mut self) -> io::Result<()> {
        if !self.updating {
            self.updating = true;
            queue!(self.inner, BeginSynchronizedUpdate)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn inner(&self) -> &B {
        &self.inner
    }
}

impl<B> Backend for Calm<B>
where
    B: Backend<Error = io::Error> + Write,
{
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let mut content = content.peekable();
        if content.peek().is_none() {
            return Ok(());
        }
        self.begin()?;
        // Drawing moves the cursor.
        self.position = None;
        self.inner.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.position = None;
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        if self.visible == Some(false) {
            return Ok(());
        }
        self.begin()?;
        self.visible = Some(false);
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        if self.visible == Some(true) {
            return Ok(());
        }
        self.begin()?;
        self.visible = Some(true);
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let position = position.into();
        if self.position == Some(position) {
            return Ok(());
        }
        self.begin()?;
        self.position = Some(position);
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.begin()?;
        self.position = None;
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.begin()?;
        self.position = None;
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> io::Result<Size> {
        self.inner.size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.updating {
            return Ok(());
        }
        self.updating = false;
        queue!(self.inner, EndSynchronizedUpdate)?;
        Backend::flush(&mut self.inner)
    }
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, widgets::Paragraph};

    use super::*;

    /// Records what reaches the terminal.
    #[derive(Default)]
    struct Recorder {
        calls: Vec<String>,
    }

    impl Write for Recorder {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let text = String::from_utf8_lossy(buf);
            let call = if text.contains("?2026h") {
                "begin".to_owned()
            } else if text.contains("?2026l") {
                "end".to_owned()
            } else {
                format!("write {text}")
            };
            self.calls.push(call);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Backend for Recorder {
        type Error = io::Error;

        fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
        where
            I: Iterator<Item = (u16, u16, &'a Cell)>,
        {
            let drawn: String = content.map(|(_, _, cell)| cell.symbol().to_owned()).collect();
            self.calls.push(format!("draw {drawn}"));
            Ok(())
        }
        fn hide_cursor(&mut self) -> io::Result<()> {
            self.calls.push("hide".into());
            Ok(())
        }
        fn show_cursor(&mut self) -> io::Result<()> {
            self.calls.push("show".into());
            Ok(())
        }
        fn get_cursor_position(&mut self) -> io::Result<Position> {
            Ok(Position::ORIGIN)
        }
        fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
            let position = position.into();
            self.calls.push(format!("move {} {}", position.x, position.y));
            Ok(())
        }
        fn clear(&mut self) -> io::Result<()> {
            self.calls.push("clear".into());
            Ok(())
        }
        fn clear_region(&mut self, _: ClearType) -> io::Result<()> {
            Ok(())
        }
        fn size(&self) -> io::Result<Size> {
            Ok(Size::new(4, 1))
        }
        fn window_size(&mut self) -> io::Result<WindowSize> {
            Ok(WindowSize { columns_rows: Size::new(4, 1), pixels: Size::new(0, 0) })
        }
        fn flush(&mut self) -> io::Result<()> {
            self.calls.push("flush".into());
            Ok(())
        }
    }

    #[test]
    fn writes_only_what_changed() {
        let mut terminal = Terminal::new(Calm::new(Recorder::default())).unwrap();
        let mut frame = |text: &'static str, cursor: Option<(u16, u16)>| {
            terminal
                .draw(|frame| {
                    frame.render_widget(Paragraph::new(text), frame.area());
                    if let Some(cursor) = cursor {
                        frame.set_cursor_position(cursor);
                    }
                })
                .unwrap();
        };
        frame("ab", Some((1, 0)));
        frame("ab", Some((1, 0)));
        frame("ab", Some((1, 0)));
        frame("ac", Some((1, 0)));
        frame("ac", Some((2, 0)));
        frame("ac", None);
        frame("ac", None);
        let calls = std::mem::take(&mut terminal.backend_mut().inner.calls);
        assert_eq!(
            calls,
            [
                // The first frame: everything.
                "begin", "draw ab", "show", "move 1 0", "end", "flush",
                // The same frames again: nothing.
                // A cell changes: it is drawn and the cursor put back, in one update.
                "begin", "draw c", "move 1 0", "end", "flush", // The cursor moves.
                "begin", "move 2 0", "end", "flush", // It hides, once.
                "begin", "hide", "end", "flush",
            ]
        );
        assert!(terminal.backend().inner().calls.is_empty());
    }
}
