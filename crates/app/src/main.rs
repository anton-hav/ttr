mod app;
mod cmdline;
mod complete;
mod env;
mod files;
mod form;
mod help;
mod help_text;
mod keymap;
mod layout;
mod model;
mod package;
mod powershell;
mod terminal;
mod view;

use std::{
    io::{BufRead, IsTerminal, Write},
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};

use clap::Parser;
use color_eyre::{Result, eyre::WrapErr};
use ratatui::crossterm::event;
use ttr_core::{Place, Settings};

use crate::app::{App, AppEvent};

/// How often the screen is redrawn with nothing happening, for spinners and timers.
const TICK: Duration = Duration::from_millis(100);

/// Terminal task runner: collections of commands, run in parallel, their output in one place.
///
/// Tasks are script files in the data directory, a folder per collection. Tasks without a
/// directory run in the folder ttr is started in.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {
    /// Where the files are; with a path, move them there and keep them there. TTR_DIR, if set,
    /// decides instead.
    #[arg(long, value_name = "PATH", num_args = 0..=1)]
    data_dir: Option<Option<String>>,
}

/// A path as typed: `~` is the home folder, and a relative one is against the current folder.
pub fn absolute_path(path: &str) -> PathBuf {
    let path = expand_home(path.trim());
    std::path::absolute(&path).unwrap_or(path)
}

/// `~` and `~/…` as the home folder.
pub fn expand_home(path: &str) -> PathBuf {
    let home = || directories::BaseDirs::new().map(|d| d.home_dir().to_owned());
    if path == "~" {
        return home().unwrap_or_else(|| PathBuf::from(path));
    }
    match (path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")), home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

/// Asks where the files go, on the first start in a terminal.
fn first_start(place: &mut Place) -> Result<()> {
    if !place.is_first_start() || !std::io::stdin().is_terminal() {
        return Ok(());
    }
    let default = place.default_dir().to_owned();
    println!("ttr keeps its tasks and settings in one directory.");
    print!("Where should it be? Enter takes {}: ", default.display());
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    let line = line.trim();
    let dir = if line.is_empty() { default } else { absolute_path(line) };
    place.choose(dir.clone())?;
    println!(
        "Kept in {}. ttr --data-dir <path> moves them later, as :datadir does.",
        dir.display()
    );
    Ok(())
}

/// `ttr --data-dir [path]`: says where the files are, or moves them.
fn data_dir(place: &mut Place, to: Option<&str>) -> i32 {
    let Some(to) = to else {
        println!("{} ({})", place.dir.display(), place.source.describe());
        return 0;
    };
    match place.move_to(absolute_path(to)) {
        Ok(said) => {
            println!("{said}");
            i32::from(said.starts_with("not moved"))
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// Mouse capture, bracketed paste, and key disambiguation where the terminal supports it.
/// Returns whether the keyboard enhancement was enabled.
fn enable_terminal_features() -> bool {
    use ratatui::crossterm::{
        event::{
            EnableBracketedPaste, EnableMouseCapture, KeyboardEnhancementFlags,
            PushKeyboardEnhancementFlags,
        },
        execute,
        terminal::supports_keyboard_enhancement,
    };
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, EnableBracketedPaste, EnableMouseCapture);
    let enhanced = supports_keyboard_enhancement().unwrap_or(false);
    if enhanced {
        let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES;
        let _ = execute!(stdout, PushKeyboardEnhancementFlags(flags));
    }
    enhanced
}

fn disable_terminal_features(enhanced: bool) {
    use ratatui::crossterm::{
        cursor::SetCursorStyle,
        event::{DisableBracketedPaste, DisableMouseCapture, PopKeyboardEnhancementFlags},
        execute,
    };
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, SetCursorStyle::DefaultUserShape);
    if enhanced {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(stdout, DisableBracketedPaste, DisableMouseCapture);
}

/// Forwards terminal events to the main loop until it goes away, and a tick when there are none.
fn spawn_terminal_reader(events: mpsc::Sender<AppEvent>) {
    std::thread::spawn(move || {
        loop {
            let event = match event::poll(TICK) {
                Ok(true) => match event::read() {
                    Ok(event) => AppEvent::Terminal(event),
                    Err(_) => break,
                },
                Ok(false) => AppEvent::Tick,
                Err(_) => break,
            };
            if events.send(event).is_err() {
                break;
            }
        }
    });
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let args = Args::parse();
    let mut place = Place::find()?;
    if let Some(to) = &args.data_dir {
        std::process::exit(data_dir(&mut place, to.as_deref()));
    }
    first_start(&mut place)?;
    let notice = place.bring_over_legacy();
    let settings = Settings::load(&place.settings_file())?;
    let base = std::env::current_dir().wrap_err("the current folder")?;
    let (tx, rx) = mpsc::channel();
    let app = App::new(settings, place, base, tx.clone(), notice);
    // ratatui::init sets the terminal up and restores it on a panic; the frames go through Calm.
    drop(ratatui::init());
    let backend = terminal::Calm::new(ratatui::backend::CrosstermBackend::new(std::io::stdout()));
    let mut terminal = ratatui::Terminal::new(backend)?;
    let enhanced = enable_terminal_features();
    spawn_terminal_reader(tx);
    let result = app.run(&mut terminal, rx);
    disable_terminal_features(enhanced);
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn paths_as_typed() {
        let home = directories::BaseDirs::new().unwrap().home_dir().to_owned();
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/x"), home.join("x"));
        assert_eq!(expand_home("a/~"), Path::new("a/~"));
        assert!(absolute_path("rel").is_absolute());
    }
}
