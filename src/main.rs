mod app;
mod event;
mod files;
mod git;
mod highlight;
mod model;
mod preview;
mod theme;
mod ui;

use std::env;
use std::io;
use std::time::Duration;

use crossterm::{
    event::{DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

use app::{Action, App};
use event::{AppEvent, EventHandler};
use model::workspace::Workspace;

struct TerminalGuard {
    active: bool,
}

impl TerminalGuard {
    fn new() -> Self {
        Self { active: false }
    }

    fn init(&mut self) -> anyhow::Result<Terminal<CrosstermBackend<io::Stdout>>> {
        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
            original_hook(info);
        }));

        enable_raw_mode()?;
        self.active = true;

        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;

        Ok(terminal)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let root = match env::args().nth(1) {
        Some(p) => std::path::PathBuf::from(p).canonicalize()?,
        None => env::current_dir()?,
    };

    let workspace = Workspace::discover(root)?;
    let file_tree = files::build_file_tree(workspace.root())?;
    let highlight = crate::highlight::HighlightAssets::new();

    // Query terminal capabilities BEFORE entering alternate screen.
    // from_query_stdio sends escape sequences that only work in normal mode.
    let picker = ratatui_image::picker::Picker::from_query_stdio()
        .unwrap_or_else(|_| ratatui_image::picker::Picker::halfblocks());

    let mut guard = TerminalGuard::new();
    let mut terminal = guard.init()?;

    run(&mut terminal, workspace, file_tree, highlight, picker)
}

fn run(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    workspace: Workspace,
    file_tree: crate::model::file_tree::FileTree,
    highlight: crate::highlight::HighlightAssets,
    picker: ratatui_image::picker::Picker,
) -> anyhow::Result<()> {
    let mut app = App::new(workspace, file_tree, highlight, picker);
    let events = EventHandler::new(Duration::from_millis(250));

    loop {
        terminal.draw(|frame| ui::draw(frame, &mut app))?;

        match events.next()? {
            AppEvent::Key(key) => match app.handle_key(key) {
                Action::Quit => return Ok(()),
                Action::RevealInFinder(path) => {
                    // Open containing folder in system file manager
                    let dir = if path.is_dir() {
                        &path
                    } else {
                        path.parent().unwrap_or(&path)
                    };
                    #[cfg(target_os = "macos")]
                    {
                        let _ = std::process::Command::new("open").arg(dir).spawn();
                    }
                    #[cfg(target_os = "linux")]
                    {
                        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                    }
                }
                Action::None => {}
            },
            AppEvent::Mouse(mouse) => {
                let _ = app.handle_mouse(mouse);
            }
            AppEvent::Resize => {}
            AppEvent::Tick => {
                app.tick();
            }
        }
    }
}
