use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use crossterm::style::{
    Attribute, Color, Colored, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use minijinja::{Environment, ErrorKind, Value};
use serde::{Deserialize, de::value::StrDeserializer};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const TEMPLATE: &str = "screen.txt";
const DEFAULT_SCREEN: &str = include_str!("screen.j2");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub template: PathBuf,
}

pub(super) struct TemplateEngine {
    environment: Environment<'static>,
}

macro_rules! attribute_filters {
    ($env:expr, $( $name:literal => $on:ident, $off:ident );+ $(;)?) => {
        $(
            $env.add_filter($name, |text: &str| {
                format!("{}{text}{}", SetAttribute(Attribute::$on), SetAttribute(Attribute::$off))
            });
        )+
    };
}

impl TemplateEngine {
    pub(super) fn new(config: Option<Config>, base_dir: &Path) -> Result<Self> {
        let mut environment = Environment::new();
        environment.set_trim_blocks(true);
        environment.set_lstrip_blocks(true);
        environment.add_filter("terminal_text", terminal_text);
        environment.add_filter("cursor_column", cursor_column);
        environment.add_filter("fg", foreground);
        environment.add_filter("bg", background);
        attribute_filters!(environment,
            "bold" => Bold, NormalIntensity;
            "dim" => Dim, NormalIntensity;
            "italic" => Italic, NoItalic;
            "underline" => Underlined, NoUnderline;
            "double_underline" => DoubleUnderlined, NoUnderline;
            "undercurl" => Undercurled, NoUnderline;
            "dotted_underline" => Underdotted, NoUnderline;
            "dashed_underline" => Underdashed, NoUnderline;
            "slow_blink" => SlowBlink, NoBlink;
            "rapid_blink" => RapidBlink, NoBlink;
            "reverse" => Reverse, NoReverse;
            "hidden" => Hidden, NoHidden;
            "crossed_out" => CrossedOut, NotCrossedOut;
            "fraktur" => Fraktur, NoItalic;
            "framed" => Framed, NotFramedOrEncircled;
            "encircled" => Encircled, NotFramedOrEncircled;
            "overline" => OverLined, NotOverLined;
        );

        match config {
            Some(config) => {
                let path = base_dir.join(config.template);
                let source = fs::read_to_string(&path)
                    .with_context(|| format!("read template {}", path.display()))?;
                environment
                    .add_template_owned(TEMPLATE, source)
                    .with_context(|| format!("compile template {}", path.display()))?;
            }
            None => environment.add_template(TEMPLATE, DEFAULT_SCREEN)?,
        }
        Ok(Self { environment })
    }

    pub(super) fn render(&self, context: Value) -> Result<String, minijinja::Error> {
        self.environment.get_template(TEMPLATE)?.render(context)
    }
}

pub(super) fn terminal_text(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

fn cursor_column(text: &str, position: usize) -> usize {
    let offset = text
        .grapheme_indices(true)
        .nth(position)
        .map_or(text.len(), |(offset, _)| offset);
    terminal_text(&text[..offset]).width()
}

fn color(name: &str) -> Result<Color, minijinja::Error> {
    Color::deserialize(StrDeserializer::<serde::de::value::Error>::new(name))
        .map_err(|error| minijinja::Error::new(ErrorKind::InvalidOperation, error.to_string()))
}

fn foreground(text: &str, name: &str) -> Result<String, minijinja::Error> {
    let color = color(name)?;
    if Colored::ansi_color_disabled_memoized() {
        return Ok(text.to_owned());
    }
    Ok(format!(
        "{}{text}{}",
        SetForegroundColor(color),
        SetForegroundColor(Color::Reset)
    ))
}

fn background(text: &str, name: &str) -> Result<String, minijinja::Error> {
    let color = color(name)?;
    if Colored::ansi_color_disabled_memoized() {
        return Ok(text.to_owned());
    }
    Ok(format!(
        "{}{text}{}",
        SetBackgroundColor(color),
        SetBackgroundColor(Color::Reset)
    ))
}

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use minijinja::context;

    #[test]
    fn renders_style_filters() {
        let mut engine = TemplateEngine::new(None, Path::new(".")).unwrap();
        engine
            .environment
            .add_template(TEMPLATE, "{{ text | bold | underline }}")
            .unwrap();
        assert_eq!(
            engine.render(context!(text => "work")).unwrap(),
            "\x1b[4m\x1b[1mwork\x1b[22m\x1b[24m"
        );
    }

    #[test]
    fn accepts_crossterm_color_syntax() {
        assert_eq!(color("ansi_(42)").unwrap(), Color::AnsiValue(42));
        assert_eq!(color("#010203").unwrap(), Color::Rgb { r: 1, g: 2, b: 3 });
        assert!(color("unknown").is_err());
    }
}
