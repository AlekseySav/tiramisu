//! Configurable event dispatch and control follow-up routing.

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

use crate::event::Event;

/// Configuration for routing events to controls and the UI.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Bindings in dispatch order.
    pub bind: Vec<Binding>,
    /// Maximum depth for event resolve recursion
    pub depth: usize,
}

/// A pattern and the input to deliver when it matches.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    /// The fields that must match the serialized event.
    #[serde(rename = "match")]
    pub pattern: Value,
    /// The name of the handler destination.
    pub to: String,
    /// The destination input, with optional JSON Pointer references.
    pub event: Value,
}

/// Receives a routed input and may emit a follow-up.
pub trait Handler {
    /// Apply the input and return any event it produces.
    fn handle(&mut self, input: Value) -> Result<Option<Event>>;
}

impl Handler for Box<dyn Handler + '_> {
    fn handle(&mut self, input: Value) -> Result<Option<Event>> {
        self.as_mut().handle(input)
    }
}

/// Applies configured bindings to events and their follow-ups.
pub struct Router {
    config: Config,
}

impl Router {
    /// Build a router from its configured bindings.
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Route an event and its follow-ups, returning whether any binding matched.
    pub fn dispatch(
        &self,
        event: &Event,
        handlers: &mut HashMap<String, impl Handler>,
    ) -> Result<bool> {
        self.dispatch_event(event, handlers, &mut self.config.depth.clone())
    }

    fn find(&self, event: &Value) -> Option<&Binding> {
        for bind in self.config.bind.iter() {
            if !crate::utils::json::is_subset(&bind.pattern, &event) {
                continue;
            }
            return Some(bind);
        }
        None
    }

    fn dispatch_event(
        &self,
        event: &Event,
        handlers: &mut HashMap<String, impl Handler>,
        depth: &mut usize,
    ) -> Result<bool> {
        *depth = depth
            .checked_sub(1)
            .ok_or_else(|| anyhow!("router exceeded its binding limit for one event"))?;

        let context = serde_json::to_value(event)?;
        let bind = match self.find(&context) {
            Some(b) => b,
            None => return Ok(false),
        };

        let input = crate::utils::json::resolve_references(&bind.event, &context)
            .with_context(|| format!("resolve input for handler `{}`", bind.to))?;

        let handler = handlers
            .get_mut(&bind.to)
            .ok_or_else(|| anyhow!("unknown handler `{}`", bind.to))?;
        if let Some(output) = handler
            .handle(input)
            .with_context(|| format!("handler `{}` failed", bind.to))?
        {
            self.dispatch_event(&output, handlers, depth)?;
        }
        Ok(true)
    }
}

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{controls, logger};
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn example_routes_the_query_before_confirming_selection() {
        #[derive(Deserialize)]
        struct NamedControl {
            name: String,
            #[serde(flatten)]
            config: controls::Config,
        }

        #[derive(Deserialize)]
        struct Example {
            control: Vec<NamedControl>,
            router: Config,
        }

        let mut example: Example = toml::from_str(include_str!("../examples/config.toml")).unwrap();
        example.router.bind.push(Binding {
            pattern: json!({"type": "key", "key": "w"}),
            to: "prompt".into(),
            event: json!({"type": "insert", "text": "w"}),
        });
        let mut controls: HashMap<_, _> = example
            .control
            .into_iter()
            .map(|entry| {
                let control = controls::Control::new(entry.name, entry.config).unwrap();
                (control.name().to_owned(), control)
            })
            .collect();
        let router = Router::new(example.router);

        router
            .dispatch(
                &Event::Populate {
                    items: vec!["alpha".into(), "work".into()],
                },
                &mut controls,
            )
            .unwrap();
        assert!(
            !router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(z)
                    },
                    &mut controls
                )
                .unwrap()
        );
        assert!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(w)
                    },
                    &mut controls
                )
                .unwrap()
        );
        assert!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(enter)
                    },
                    &mut controls
                )
                .unwrap()
        );
        assert!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(ctrl - x)
                    },
                    &mut controls
                )
                .unwrap()
        );
        assert_eq!(controls["prompt"].state().unwrap()["text"], "w");
        let messages = controls["feed"].state().unwrap();
        assert_eq!(messages["messages"][0]["text"], "work");
        assert_eq!(messages["messages"][1]["text"], "work");

        router
            .dispatch(
                &Event::Message {
                    message: logger::Message {
                        level: log::Level::Info,
                        text: "ready".into(),
                        time: Instant::now(),
                    },
                },
                &mut controls,
            )
            .unwrap();
        assert_eq!(
            controls["feed"].state().unwrap()["messages"][2]["text"],
            "ready"
        );
    }

    #[test]
    fn stops_recursive_binding_cycles() {
        let config = serde_json::from_value(json!({"depth": 256, "bind": [{
            "match": {"type": "control", "source": "prompt", "value": {"type": "submitted"}},
            "to": "prompt",
            "event": {"type": "submit"}
        }]}))
        .unwrap();
        let router = Router::new(config);
        let prompt = controls::Control::new(
            "prompt",
            controls::Config {
                kind: "prompt".into(),
                config: json!({"default": ""}),
            },
        )
        .unwrap();
        let mut controls = HashMap::from([(prompt.name().to_owned(), prompt)]);

        let error = router
            .dispatch(
                &Event::Control {
                    source: "prompt".into(),
                    value: json!({"type": "submitted", "text": ""}),
                },
                &mut controls,
            )
            .unwrap_err();
        assert!(error.to_string().contains("binding limit"));
    }
}
