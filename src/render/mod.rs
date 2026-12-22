use anyhow::{Context, Result};
use crossterm::terminal;
use minijinja::{Value, context};
use serde::Deserialize;

pub mod engine;
pub mod grid;
pub mod screen;

use engine::Engine;
use screen::{Align, Screen};

/// Configuration for the screen template and widget layout.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub template: String,
    pub grid: grid::Config,
    pub cursor: Option<(String, String)>,
    #[serde(rename = "widget")]
    pub widgets: Vec<Widget>,
}

/// A template macro and its inclusive column and row bounds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    pub name: String,
    pub x: (u16, u16),
    pub y: (u16, u16),
    #[serde(default)]
    pub align: Align,
}

/// Renders the configured widgets into one terminal frame.
pub struct Renderer {
    engine: Engine,
    grid: grid::Grid,
    cursor: Option<(String, String)>,
    widgets: Vec<Widget>,
}

impl Renderer {
    /// Compile the template and retain the widget layout.
    pub fn new(config: Config) -> Result<Self, minijinja::Error> {
        Ok(Self {
            engine: Engine::new(engine::Config {
                template: config.template,
            })?,
            grid: grid::Grid::new(config.grid),
            cursor: config.cursor,
            widgets: config.widgets,
        })
    }

    /// Draw a frame at the current terminal size.
    pub fn render(&self, context: Value) -> Result<()> {
        let (width, height) = terminal::size()?;
        let Some(mut screen) = Screen::new(width, height) else {
            return Ok(());
        };
        let layout = self.grid.with(width, height);

        for widget in &self.widgets {
            let area = layout
                .area(widget.x, widget.y)
                .with_context(|| format!("invalid grid area for widget {:?}", widget.name))?;

            if area.width == 0 || area.height == 0 {
                continue;
            }

            let source = self
                .engine
                .render(&widget.name, &context, area.width, area.height)?;

            screen.render(&source, area, widget.align);
        }

        if let Some((x, y)) = &self.cursor {
            let context = context! { width, height, ..context };
            let x = self.engine.eval(x, &context)?.try_into()?;
            let y = self.engine.eval(y, &context)?.try_into()?;
            screen.move_cursor(x, y);
        }

        screen.flush()?;
        Ok(())
    }
}
