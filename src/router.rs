use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Error, Value};

use crate::{controls::Control, event::Event};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bind: Vec<Binding>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    #[serde(rename = "match")]
    pub pattern: Value,
    pub to: String,
    pub event: Value,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Quit,
}

pub struct Router {
    config: Config,
}

impl Router {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Resolve an event and its control outputs before the caller polls the queue again.
    /// Returns `None` if no binding matched the event.
    pub fn dispatch(
        &self,
        event: &Event,
        controls: &mut HashMap<String, Box<dyn Control>>,
    ) -> Result<Option<Vec<Command>>, Error> {
        let mut commands = Vec::new();
        let mut remaining = 256;
        let matched = self.dispatch_event(event, controls, &mut commands, &mut remaining)?;
        Ok(matched.then_some(commands))
    }

    fn dispatch_event(
        &self,
        event: &Event,
        controls: &mut HashMap<String, Box<dyn Control>>,
        commands: &mut Vec<Command>,
        remaining: &mut usize,
    ) -> Result<bool, Error> {
        let context = serde_json::to_value(event)?;
        // The UI log sink itself publishes Message events.
        if !matches!(event, Event::Message { .. }) {
            log::trace!("Dispatching event: {context}");
        }
        let mut matched = false;
        for binding in &self.config.bind {
            if !matches_value(&binding.pattern, &context) {
                continue;
            }

            matched = true;
            *remaining = remaining
                .checked_sub(1)
                .ok_or_else(|| error("router exceeded its binding limit for one event"))?;

            let input = resolve(&binding.event, &context)?;

            match binding.to.as_str() {
                "ui" => commands.push(serde_json::from_value(input)?),
                name => {
                    let control = controls
                        .get_mut(name)
                        .ok_or_else(|| error(format!("unknown control `{name}`")))?;
                    if let Some(output) = control.update(name, input)? {
                        self.dispatch_event(&output, controls, commands, remaining)?;
                    }
                }
            }
        }
        Ok(matched)
    }
}

fn matches_value(pattern: &Value, value: &Value) -> bool {
    match (pattern, value) {
        (Value::Object(pattern), Value::Object(value)) => pattern.iter().all(|(key, expected)| {
            value
                .get(key)
                .is_some_and(|actual| matches_value(expected, actual))
        }),
        _ => pattern == value,
    }
}

fn resolve(input: &Value, event: &Value) -> Result<Value, Error> {
    match input {
        Value::Object(fields) if fields.len() == 1 && fields.contains_key("from") => {
            let path = fields["from"]
                .as_str()
                .ok_or_else(|| error("route reference must be a JSON Pointer string"))?;
            event
                .pointer(path)
                .cloned()
                .ok_or_else(|| error(format!("route pointer `{path}` did not match a value")))
        }
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| Ok((key.clone(), resolve(value, event)?)))
            .collect::<Result<_, Error>>()
            .map(Value::Object),
        Value::Array(values) => values
            .iter()
            .map(|value| resolve(value, event))
            .collect::<Result<_, Error>>()
            .map(Value::Array),
        value => Ok(value.clone()),
    }
}

fn error(message: impl std::fmt::Display) -> Error {
    <Error as serde::de::Error>::custom(message)
}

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
        let mut controls = example
            .control
            .into_iter()
            .map(|entry| (entry.name, controls::create_control(entry.config).unwrap()))
            .collect();
        let router = Router::new(example.router);

        router
            .dispatch(
                &Event::Sessions {
                    items: vec!["alpha".into(), "work".into()],
                },
                &mut controls,
            )
            .unwrap();
        assert_eq!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(z)
                    },
                    &mut controls
                )
                .unwrap(),
            None
        );
        assert_eq!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(w)
                    },
                    &mut controls
                )
                .unwrap(),
            Some(vec![])
        );
        assert_eq!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(enter)
                    },
                    &mut controls
                )
                .unwrap(),
            Some(vec![])
        );
        assert_eq!(
            router
                .dispatch(
                    &Event::Key {
                        key: crokey::key!(ctrl - x)
                    },
                    &mut controls
                )
                .unwrap(),
            Some(vec![])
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
    fn matches_nested_object_fields_and_requires_exact_arrays() {
        let event = json!({"type": "control", "source": "prompt", "value": {
            "type": "updated", "text": "work", "items": ["a", "b"]
        }});
        assert!(matches_value(
            &json!({"value": {"type": "updated", "items": ["a", "b"]}}),
            &event
        ));
        assert!(!matches_value(&json!({"value": {"items": ["a"]}}), &event));
        assert!(!matches_value(&json!({"value": {"missing": null}}), &event));
    }

    #[test]
    fn resolves_array_indices_and_escaped_keys() {
        let event = json!({"a/b": [{"~name": "work"}]});
        assert_eq!(
            resolve(&json!({"from": "/a~1b/0/~0name"}), &event).unwrap(),
            "work"
        );
        assert!(resolve(&json!({"from": "/a~1b/1"}), &event).is_err());
    }

    #[test]
    fn stops_recursive_binding_cycles() {
        let config = serde_json::from_value(json!({"bind": [{
            "match": {"type": "control", "source": "prompt", "value": {"type": "submitted"}},
            "to": "prompt",
            "event": {"type": "submit"}
        }]}))
        .unwrap();
        let router = Router::new(config);
        let prompt = controls::create_control(controls::Config {
            kind: "prompt".into(),
            config: json!({"default": ""}),
        })
        .unwrap();
        let mut controls = HashMap::from([("prompt".into(), prompt)]);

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
