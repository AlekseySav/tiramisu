pub mod controls;
pub mod event;
pub mod logger;
pub mod render;
pub mod router;
pub mod utils;

use std::{
    collections::{hash_map::Entry, HashMap},
    env, fs, io,
    path::{Path, PathBuf},
};

use crossterm::{
    cursor::{Hide, Show},
    event::{self as terminal_event, Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{self, DisableLineWrap, EnableLineWrap, EnterAlternateScreen, LeaveAlternateScreen},
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    controls::Control,
    event::{Event, EventQueue},
    router::{Handler, Router},
};

type Handlers = HashMap<String, DemoHandler>;

#[derive(Deserialize)]
struct Config {
    control: Vec<NamedControl>,
    router: router::Config,
    logger: Option<logger::Config>,
    render: Option<render::Config>,
}

#[derive(Deserialize)]
struct NamedControl {
    name: String,
    #[serde(flatten)]
    config: controls::Config,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum UiInput {
    Quit,
}

struct Ui {
    quit: bool,
}

impl Handler for Ui {
    fn handle(&mut self, input: Value) -> anyhow::Result<Option<Event>> {
        match serde_json::from_value(input)? {
            UiInput::Quit => self.quit = true,
        }
        Ok(None)
    }
}

enum DemoHandler {
    Control(Control),
    Ui(Ui),
}

impl Handler for DemoHandler {
    fn handle(&mut self, input: Value) -> anyhow::Result<Option<Event>> {
        match self {
            Self::Control(control) => control.handle(input),
            Self::Ui(ui) => ui.handle(input),
        }
    }
}

fn quitting(handlers: &Handlers) -> bool {
    matches!(handlers.get("ui"), Some(DemoHandler::Ui(Ui { quit: true })))
}

struct Terminal;

impl Terminal {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let terminal = Self;
        execute!(io::stdout(), EnterAlternateScreen, DisableLineWrap, Hide)?;
        Ok(terminal)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show, EnableLineWrap, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config_path = env::args_os().nth(1).map(PathBuf::from);
    let source = match &config_path {
        Some(path) => fs::read_to_string(path)?,
        None => include_str!("../examples/config.toml").to_owned(),
    };
    let config: Config = toml::from_str(&source)?;
    let base_dir = config_path
        .as_deref()
        .and_then(Path::parent)
        .unwrap_or(Path::new("."));
    let renderer = render::Renderer::new(config.render, base_dir)?;
    if let Some(logger) = config.logger {
        logger::install(logger)?;
    }
    let mut handlers = HashMap::from([("ui".into(), DemoHandler::Ui(Ui { quit: false }))]);
    for NamedControl { name, config } in config.control {
        let control = Control::new(name, config)?;
        match handlers.entry(control.name().to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(DemoHandler::Control(control));
            }
            Entry::Occupied(entry) => {
                return Err(
                    io::Error::other(format!("duplicate handler `{}`", entry.key())).into(),
                );
            }
        }
    }

    let router = Router::new(config.router);
    router.dispatch(
        &Event::Populate {
            items: ["dotfiles", "notes", "project-alpha", "tiramisu", "work"]
                .map(str::to_owned)
                .to_vec(),
        },
        &mut handlers,
    )?;
    if quitting(&handlers) {
        return Ok(());
    }
    log::info!("Using sample sessions");

    let _terminal = Terminal::enter()?;
    'terminal: while !quitting(&handlers) {
        while let Some(event) = EventQueue::global().poll() {
            router.dispatch(&event, &mut handlers)?;
            if quitting(&handlers) {
                break 'terminal;
            }
        }
        let controls: HashMap<_, _> = handlers
            .values()
            .filter_map(|handler| match handler {
                DemoHandler::Control(control) => Some((control.name(), control)),
                DemoHandler::Ui(_) => None,
            })
            .collect();
        renderer.draw(&controls)?;
        if let TerminalEvent::Key(key) = terminal_event::read()?
            && let Ok(event) = Event::try_from(key)
        {
            if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
                break;
            }
            handle_key(key, &event, &router, &mut handlers)?;
        }
    }
    Ok(())
}

fn handle_key(
    key: KeyEvent,
    event: &Event,
    router: &Router,
    handlers: &mut Handlers,
) -> anyhow::Result<()> {
    if router.dispatch(event, handlers)? {
        return Ok(());
    }

    // The showcase inserts unbound text directly. Shortcut routing stays in TOML.
    if let KeyCode::Char(ch) = key.code
        && !ch.is_control()
        && (key.modifiers - KeyModifiers::SHIFT).is_empty()
        && let Some(DemoHandler::Control(prompt)) = handlers.get_mut("prompt")
        && let Some(output) = prompt.handle(json!({"type": "insert", "text": ch.to_string()}))?
    {
        router.dispatch(&output, handlers)?;
    }
    Ok(())
}
