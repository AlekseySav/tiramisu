use minijinja::{Environment, Error, Value};
use serde::Deserialize;
use std::str::FromStr;

/// Configuration for the screen template.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// MiniJinja template source.
    pub template: String,
}

/// Owns the compiled screen template and its MiniJinja environment.
pub struct Engine {
    env: Environment<'static>,
}

impl Engine {
    /// Register the terminal style filters and compile the configured template.
    pub fn new(config: Config) -> Result<Self, Error> {
        let mut environment = Environment::new();
        environment.set_trim_blocks(true);
        environment.set_lstrip_blocks(true);
        register_style_filters(&mut environment);

        environment.add_template_owned("main", config.template)?;
        Ok(Self { env: environment })
    }

    /// Evaluate a MiniJinja expression with the supplied context.
    pub fn eval(&self, expression: &str, context: &Value) -> Result<Value, Error> {
        self.env.compile_expression(expression)?.eval(context)
    }

    /// Render the named widget macro with its context and dimensions.
    pub fn render(&self, name: &str, context: &Value, w: u16, h: u16) -> Result<String, Error> {
        let template = self.env.get_template("main")?;
        let captured = template.render_captured(context)?;
        captured
            .state()
            .call_macro(name, &[Value::from(w), Value::from(h)])
    }
}

macro_rules! style_filters {
    ($env:expr, $($name:literal ($($arg:ident: $ty:ty),*) => $on:expr, $off:expr);+ $(;)?) => {
        $(
            $env.add_filter($name, |text: &str $(, $arg: $ty)*| {
                let commands = || Ok::<_, ()>(($on, $off));
                let (on, off) = commands().map_err(|()| {
                    minijinja::Error::new(
                        minijinja::ErrorKind::InvalidOperation,
                        concat!("could not apply style filter `", $name, "`"),
                    )
                })?;
                Ok(format!("{on}{text}{off}"))
            });
        )+
    };
}

fn register_style_filters(environment: &mut Environment<'_>) {
    use crossterm::style::{Attribute::*, *};

    style_filters!(environment,
        "fg" (color: &str) => SetForegroundColor(Color::from_str(color)?), SetForegroundColor(Color::Reset);
        "bg" (color: &str) => SetBackgroundColor(Color::from_str(color)?), SetBackgroundColor(Color::Reset);
        "bold" () => SetAttribute(Bold), SetAttribute(NormalIntensity);
        "dim" () => SetAttribute(Dim), SetAttribute(NormalIntensity);
        "italic" () => SetAttribute(Italic), SetAttribute(NoItalic);
        "underline" () => SetAttribute(Underlined), SetAttribute(NoUnderline);
        "double_underline" () => SetAttribute(DoubleUnderlined), SetAttribute(NoUnderline);
        "undercurl" () => SetAttribute(Undercurled), SetAttribute(NoUnderline);
        "dotted_underline" () => SetAttribute(Underdotted), SetAttribute(NoUnderline);
        "dashed_underline" () => SetAttribute(Underdashed), SetAttribute(NoUnderline);
        "slow_blink" () => SetAttribute(SlowBlink), SetAttribute(NoBlink);
        "rapid_blink" () => SetAttribute(RapidBlink), SetAttribute(NoBlink);
        "reverse" () => SetAttribute(Reverse), SetAttribute(NoReverse);
        "hidden" () => SetAttribute(Hidden), SetAttribute(NoHidden);
        "crossed_out" () => SetAttribute(CrossedOut), SetAttribute(NotCrossedOut);
        "fraktur" () => SetAttribute(Fraktur), SetAttribute(NoItalic);
        "framed" () => SetAttribute(Framed), SetAttribute(NotFramedOrEncircled);
        "encircled" () => SetAttribute(Encircled), SetAttribute(NotFramedOrEncircled);
        "overline" () => SetAttribute(OverLined), SetAttribute(NotOverLined);
    );
}

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::style::{
        Attribute, Color, SetAttribute, SetBackgroundColor, SetForegroundColor,
    };
    use minijinja::{ErrorKind, context};

    #[test]
    fn reports_style_command_errors_as_template_errors() {
        let mut environment = Environment::new();
        style_filters!(environment,
            "failing_style" () => SetAttribute(Err::<Attribute, ()>(())?), SetAttribute(Attribute::Reset);
        );
        let error = environment
            .render_str("{{ 'work' | failing_style }}", context! {})
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidOperation);
        assert!(error.to_string().contains("failing_style"));
    }

    #[test]
    fn renders_style_filters() {
        let engine = Engine::new(Config {
            template:
                "{% macro widget(width, height) %}{{ text | bold | underline }}{% endmacro %}"
                    .into(),
        })
        .unwrap();
        assert_eq!(
            engine
                .render("widget", &context!(text => "work"), 4, 1)
                .unwrap(),
            "\x1b[4m\x1b[1mwork\x1b[22m\x1b[24m"
        );
    }

    #[test]
    fn renders_named_foreground_and_background_colors() {
        let engine = Engine::new(Config {
            template: r#"{% macro widget(width, height) %}{{ text | fg("cyan") | bg("dark_blue") }}{% endmacro %}"#.into(),
        })
        .unwrap();
        let styled = format!(
            "{}{}work{}{}",
            SetBackgroundColor(Color::DarkBlue),
            SetForegroundColor(Color::Cyan),
            SetForegroundColor(Color::Reset),
            SetBackgroundColor(Color::Reset)
        );
        assert_eq!(
            engine
                .render("widget", &context!(text => "work"), 4, 1)
                .unwrap(),
            styled
        );
    }
}
