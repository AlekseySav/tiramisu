pub mod controls;
pub mod event;
pub mod logger;
pub mod router;

use std::{
    collections::{hash_map::Entry, HashMap},
    env, fs,
    io::{self, Write},
};

use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self as terminal_event, Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers},
    execute, queue,
    style::Print,
    terminal::{
        self, Clear, ClearType, DisableLineWrap, EnableLineWrap, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use serde::Deserialize;
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    controls::{create_control, Control},
    event::{Event, EventQueue},
    router::{Command, Router},
};

type Controls = HashMap<String, Box<dyn Control>>;

#[derive(Deserialize)]
struct Config {
    control: Vec<NamedControl>,
    router: router::Config,
    logger: Option<logger::Config>,
}

#[derive(Deserialize)]
struct NamedControl {
    name: String,
    #[serde(flatten)]
    config: controls::Config,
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
    let source = match env::args_os().nth(1) {
        Some(path) => fs::read_to_string(path)?,
        None => include_str!("../examples/config.toml").to_owned(),
    };
    let config: Config = toml::from_str(&source)?;
    if let Some(logger) = config.logger {
        logger::install(logger)?;
    }
    let mut controls = HashMap::new();
    for NamedControl { name, config } in config.control {
        match controls.entry(name) {
            Entry::Vacant(entry) => {
                entry.insert(create_control(config)?);
            }
            Entry::Occupied(entry) => {
                return Err(
                    io::Error::other(format!("duplicate control `{}`", entry.key())).into(),
                );
            }
        }
    }

    let router = Router::new(config.router);
    if router
        .dispatch(
            &Event::Sessions {
                items: ["dotfiles", "notes", "project-alpha", "tiramisu", "work"]
                    .map(str::to_owned)
                    .to_vec(),
            },
            &mut controls,
        )?
        .is_some_and(|commands| commands.contains(&Command::Quit))
    {
        return Ok(());
    }
    log::info!("Using sample sessions");

    let _terminal = Terminal::enter()?;
    'terminal: loop {
        while let Some(event) = EventQueue::global().try_poll() {
            let commands = router.dispatch(&event, &mut controls)?.unwrap_or_default();
            if commands.contains(&Command::Quit) {
                break 'terminal;
            }
        }
        render(&controls)?;
        let commands = match terminal_event::read()? {
            TerminalEvent::Key(key) => {
                let Ok(event) = Event::try_from(key) else {
                    continue;
                };
                if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
                    break;
                }
                handle_key(key, &event, &router, &mut controls)?
            }
            TerminalEvent::Resize(_, _) => continue,
            _ => continue,
        };
        if commands.contains(&Command::Quit) {
            break;
        }
    }
    Ok(())
}

fn handle_key(
    key: KeyEvent,
    event: &Event,
    router: &Router,
    controls: &mut Controls,
) -> serde_json::Result<Vec<Command>> {
    if let Some(commands) = router.dispatch(event, controls)? {
        return Ok(commands);
    }

    // The showcase inserts unbound text directly. Shortcut routing stays in TOML.
    if let KeyCode::Char(ch) = key.code
        && !ch.is_control()
        && (key.modifiers - KeyModifiers::SHIFT).is_empty()
        && let Some(prompt) = controls.get_mut("prompt")
        && let Some(output) =
            prompt.update("prompt", json!({"type": "insert", "text": ch.to_string()}))?
    {
        return Ok(router.dispatch(&output, controls)?.unwrap_or_default());
    }
    Ok(Vec::new())
}

fn render(controls: &Controls) -> Result<(), Box<dyn std::error::Error>> {
    let prompt = control_state(controls, "prompt")?;
    let picker = control_state(controls, "picker")?;
    let messages = control_state(controls, "feed")?;
    let text = prompt["text"].as_str().unwrap_or_default();
    let cursor = prompt["cursor"].as_u64().unwrap_or_default() as usize;
    let offset = text
        .grapheme_indices(true)
        .nth(cursor)
        .map_or(text.len(), |(offset, _)| offset);
    let results = picker["matches"].as_array().map_or(&[][..], Vec::as_slice);
    let selected = picker["selected"].as_u64().map(|row| row as usize);
    let (_, height) = terminal::size()?;
    let messages = messages["messages"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let message_rows = messages
        .len()
        .min(3)
        .min(usize::from(height.saturating_sub(3)));
    let visible = usize::from(height.saturating_sub(3)) - message_rows;
    let first = selected.map_or(0, |row| row.saturating_add(1).saturating_sub(visible));

    let mut stdout = io::stdout().lock();
    queue!(
        stdout,
        Clear(ClearType::All),
        MoveTo(0, 0),
        Print("Tiramisu demo")
    )?;
    if height > 1 {
        queue!(
            stdout,
            MoveTo(0, 1),
            Print(format!(
                "Search: {}│{}",
                terminal_text(&text[..offset]),
                terminal_text(&text[offset..])
            ))
        )?;
    }
    for (row, result) in results.iter().enumerate().skip(first).take(visible) {
        let marker = if Some(row) == selected { ">" } else { " " };
        let name = terminal_text(result["name"].as_str().unwrap_or_default());
        queue!(
            stdout,
            MoveTo(0, (row - first) as u16 + 2),
            Print(format!("{marker} {name}"))
        )?;
    }
    let first_message_row = height.saturating_sub(1 + message_rows as u16);
    for (row, message) in messages[messages.len() - message_rows..].iter().enumerate() {
        let text = message["text"].as_str().unwrap_or_default();
        let level = message["level"].as_str().unwrap_or_default();
        queue!(
            stdout,
            MoveTo(0, first_message_row + row as u16),
            Print(format!(
                "[{}] {}",
                terminal_text(level),
                terminal_text(text)
            ))
        )?;
    }
    if height > 2 {
        queue!(
            stdout,
            MoveTo(0, height - 1),
            Print("Enter / Ctrl-X show selection · Esc quit")
        )?;
    }
    stdout.flush()?;
    Ok(())
}

fn control_state(controls: &Controls, name: &str) -> serde_json::Result<Value> {
    controls
        .get(name)
        .map_or(Ok(Value::Null), |control| control.state())
}

fn terminal_text(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}
