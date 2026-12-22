use std::{
    collections::HashSet,
    error::Error,
    io::{self, Write},
    path::Path,
    sync::{Arc, LazyLock, Mutex},
};

use crossterm::{
    cursor::{Hide, MoveTo, Show},
    queue,
    style::{Attribute, Colored, Print, ResetColor},
    terminal::{self, Clear, ClearType},
};
use minijinja::{Value, context};
use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

mod template;

pub use template::Config;
use template::{TemplateEngine, terminal_text};

pub struct Renderer {
    templates: TemplateEngine,
}

struct Frame {
    text: String,
    cursor: Option<(u16, u16)>,
}

impl Renderer {
    pub fn new(config: Option<Config>, base_dir: &Path) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            templates: TemplateEngine::new(config, base_dir)?,
        })
    }

    fn render(
        &self,
        controls: &impl Serialize,
        width: u16,
        height: u16,
    ) -> Result<Frame, Box<dyn Error>> {
        let controls = serde_json::to_value(controls)?;
        let position = Arc::new(Mutex::new(None));
        let cursor = Value::from_function({
            let position = Arc::clone(&position);
            move |column: usize, row: usize| {
                *position.lock().unwrap() = Some((column, row));
                ""
            }
        });
        let text = self.templates.render(context! {
            controls,
            width,
            height,
            cursor,
        })?;
        let cursor = position
            .lock()
            .unwrap()
            .filter(|&(column, row)| column < usize::from(width) && row < usize::from(height))
            .map(|(column, row)| (column as u16, row as u16));
        Ok(Frame { text, cursor })
    }

    pub fn draw(&self, controls: &impl Serialize) -> Result<(), Box<dyn Error>> {
        let (width, height) = terminal::size()?;
        let frame = self.render(controls, width, height)?;
        let mut stdout = io::stdout().lock();
        queue!(stdout, Hide, Clear(ClearType::All))?;
        for (row, line) in frame.text.lines().take(usize::from(height)).enumerate() {
            queue!(stdout, MoveTo(0, row as u16), Print(clip_line(line, width)))?;
        }
        if let Some((column, row)) = frame.cursor {
            queue!(stdout, MoveTo(column, row), Show)?;
        }
        stdout.flush()?;
        Ok(())
    }
}

static ATTRIBUTE_CODES: LazyLock<HashSet<String>> =
    LazyLock::new(|| Attribute::iterator().map(Attribute::sgr).collect());

fn clip_line(line: &str, width: u16) -> String {
    let mut output = String::new();
    let mut remaining = usize::from(width);
    let mut styled = false;
    for (index, chunk) in line.split('\x1b').enumerate() {
        let mut text = chunk;
        if index > 0
            && let Some((parameters, rest)) = chunk
                .strip_prefix('[')
                .and_then(|chunk| chunk.split_once('m'))
        {
            if ATTRIBUTE_CODES.contains(parameters) {
                use std::fmt::Write as _;
                let _ = write!(output, "\x1b[{parameters}m");
                styled = true;
                text = rest;
            } else if let Some(
                color @ (Colored::ForegroundColor(_) | Colored::BackgroundColor(_)),
            ) = Colored::parse_ansi(parameters)
            {
                text = rest;
                if !Colored::ansi_color_disabled_memoized() {
                    use std::fmt::Write as _;
                    let _ = write!(output, "\x1b[{color}m");
                    styled = true;
                }
            }
        }

        let text = terminal_text(text);
        let mut clipped = false;
        for grapheme in text.graphemes(true) {
            let Some(next) = remaining.checked_sub(grapheme.width()) else {
                clipped = true;
                break;
            };
            remaining = next;
            output.push_str(grapheme);
        }
        if clipped {
            break;
        }
    }
    if styled {
        output.push_str(&ResetColor.to_string());
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn bundled_template_renders_named_controls() {
        let renderer = Renderer::new(None, Path::new(".")).unwrap();
        let mut controls = HashMap::new();
        for (name, kind, config) in [
            ("prompt", "prompt", json!({"default": "👩‍💻"})),
            ("picker", "picker", json!({})),
            ("feed", "feed", json!({"ttl": "5s"})),
        ] {
            let control = controls::Control::new(
                name,
                controls::Config {
                    kind: kind.into(),
                    config,
                },
            )
            .unwrap();
            controls.insert(control.name().to_owned(), control);
        }
        let picker = controls.get_mut("picker").unwrap();
        picker
            .update(json!({"type": "items", "items": ["alpha", "work"]}))
            .unwrap();
        picker
            .update(json!({"type": "move", "cursor": {"absolute": -1}}))
            .unwrap();
        controls
            .get_mut("feed")
            .unwrap()
            .update(json!({"type": "message", "message": {"level": "warn", "text": "ready\nnow"}}))
            .unwrap();

        controls
            .get_mut("prompt")
            .unwrap()
            .update(json!({"type": "move", "cursor": {"absolute": -1}}))
            .unwrap();
        let frame = renderer.render(&controls, 80, 5).unwrap();
        let rows: Vec<_> = frame.text.lines().collect();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[1], "Search: 👩‍💻");
        assert_eq!(frame.cursor, Some((10, 1)));
        assert!(renderer.render(&controls, 10, 5).unwrap().cursor.is_none());
        assert!(rows[2].contains("> work"));
        assert!(rows[3].ends_with(" readynow"));
    }

    #[test]
    fn clips_wide_graphemes_at_column_boundaries() {
        assert_eq!(clip_line("a👩‍💻b", 2), "a");
        assert_eq!(clip_line("a👩‍💻b", 3), "a👩‍💻");
    }

    #[test]
    fn preserves_ansi_colors_when_clipping_and_drops_other_escapes() {
        let colors = "\x1b[38;5;42m\x1b[48;2;1;2;3m";
        let input = format!("{colors}👩‍💻x");
        let expected = if Colored::ansi_color_disabled_memoized() {
            "👩‍💻".to_owned()
        } else {
            format!("{colors}👩‍💻{}", ResetColor)
        };
        assert_eq!(clip_line(&input, 2), expected);
        assert!(!clip_line("before\x1b[2Jafter", 80).contains('\x1b'));
    }

    #[test]
    fn clips_styled_text_without_counting_attribute_codes() {
        let line = "\x1b[1m\x1b[4:3mabcdef";
        assert_eq!(clip_line(line, 3), "\x1b[1m\x1b[4:3mabc\x1b[0m");
    }
}
