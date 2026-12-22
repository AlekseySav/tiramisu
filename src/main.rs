pub mod controls;
pub mod event;
pub mod logger;
pub mod render;
pub mod router;
pub mod utils;

use std::{
    collections::{HashMap, hash_map::Entry},
    env, fs, io,
};

use crossterm::{
    event::{self as terminal_event, Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    controls::Control,
    event::{Event, EventQueue},
    router::{Handler, Router},
};

type Handlers = HashMap<String, DemoHandler>;

const DEMO_TEMPLATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/template.jinja");

#[derive(Deserialize)]
struct Config {
    control: Vec<NamedControl>,
    router: router::Config,
    logger: Option<logger::Config>,
    render: DemoRenderConfig,
}

#[derive(Deserialize)]
struct DemoRenderConfig {
    grid: render::grid::Config,
    cursor: Option<(String, String)>,
    #[serde(rename = "widget")]
    widgets: Vec<render::Widget>,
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
        execute!(io::stdout(), EnterAlternateScreen)?;
        Ok(terminal)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = match env::args_os().nth(1) {
        Some(path) => fs::read_to_string(path)?,
        None => include_str!("../examples/config.toml").to_owned(),
    };
    let config: Config = toml::from_str(&source)?;
    let renderer = render::Renderer::new(render::Config {
        template: fs::read_to_string(DEMO_TEMPLATE)?,
        grid: config.render.grid,
        cursor: config.render.cursor,
        widgets: config.render.widgets,
    })?;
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
        let context: HashMap<_, _> = handlers
            .values()
            .filter_map(|handler| match handler {
                DemoHandler::Control(control) => Some((control.name(), control)),
                DemoHandler::Ui(_) => None,
            })
            .collect();
        renderer.render(minijinja::context!(context))?;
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

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use minijinja::context;
    use render::{engine, grid, screen::Align};

    #[test]
    fn bundled_config_renders_widget_macros() {
        let example: Config = toml::from_str(include_str!("../examples/config.toml")).unwrap();
        let engine = engine::Engine::new(engine::Config {
            template: fs::read_to_string(DEMO_TEMPLATE).unwrap(),
        })
        .unwrap();
        let context = context!(context => context!(
            prompt => context!(text => "work", cursor => 3),
            feed => context!(messages => [context!(level => "INFO", text => "Session ready")]),
            picker => context!(
                matches => [context!(name => "alpha"), context!(name => "work")],
                items => ["alpha", "work"],
                selected => 1,
            ),
        ));
        let (x, y) = example.render.cursor.unwrap();
        let cursor_context = context! { height => 8, ..context.clone() };
        assert_eq!(
            engine.eval(&x, &cursor_context).unwrap(),
            minijinja::Value::from(5)
        );
        assert_eq!(
            engine.eval(&y, &cursor_context).unwrap(),
            minijinja::Value::from(7)
        );
        let layout = grid::Grid::new(example.render.grid).with(80, 8);
        for widget in &example.render.widgets {
            let area = layout.area(widget.x, widget.y).unwrap();
            let source = engine
                .render(&widget.name, &context, area.width, area.height)
                .unwrap();
            if widget.name == "prompt" {
                assert!(source.contains("work"));
            } else if widget.name == "picker" {
                assert_eq!(widget.align, Align::Bottom);
                assert_eq!(source.lines().count(), 2);
                assert!(source.lines().last().unwrap().ends_with("alpha"));
                let selected = source.lines().next().unwrap();
                assert!(selected.contains("▌ "));
                assert!(selected.contains("work"));
            } else if widget.name == "feed" {
                assert_eq!(widget.align, Align::Bottom);
                assert!(source.contains("Session ready"));
            }
        }
    }
}
