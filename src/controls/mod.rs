//! Each control implements the private, typed `ControlImpl` trait and registers a factory with `linkme`.
//! `Control::new` looks up the configured kind and wraps it as a named `Control` for event routing and rendering.

use linkme::distributed_slice;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Error, Value};

use crate::{event::Event, router::Handler};

pub mod feed;
pub mod picker;
pub mod prompt;

/// A control kind and its inline settings.
#[derive(Debug, Deserialize)]
pub struct Config {
    /// Registered control kind.
    pub kind: String,
    /// Settings decoded by the selected control factory.
    #[serde(flatten)]
    pub config: Value,
}

/// A named control instance with type-erased state.
pub struct Control {
    name: String,
    inner: Box<dyn ControlAdapter>,
}

impl Control {
    /// Create a named instance of the control kind specified in the config.
    pub fn new(name: impl Into<String>, Config { kind, config }: Config) -> anyhow::Result<Self> {
        let factory = CONTROLS
            .iter()
            .find(|factory| factory.name == kind)
            .ok_or_else(|| anyhow::anyhow!("unknown control type `{kind}`"))?;
        Ok(Self {
            name: name.into(),
            inner: (factory.new)(config)?,
        })
    }

    /// Return the configured instance name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Apply a routed input and return any serialized output.
    pub fn update(&mut self, input: Value) -> Result<Option<Value>, Error> {
        self.inner.update(input)
    }

    /// Serialize the current state for rendering.
    pub fn state(&self) -> Result<Value, Error> {
        self.inner.state()
    }
}

trait ControlImpl: Serialize + DeserializeOwned + PartialEq {
    type Config: DeserializeOwned;
    type Input: DeserializeOwned;
    type Output: Serialize;

    fn new(config: Self::Config) -> Self;
    fn update(&mut self, input: Self::Input) -> Option<Self::Output>;
}

trait ControlAdapter {
    fn update(&mut self, input: Value) -> Result<Option<Value>, Error>;
    fn state(&self) -> Result<Value, Error>;
}

impl<T: ControlImpl> ControlAdapter for T {
    fn update(&mut self, input: Value) -> Result<Option<Value>, Error> {
        ControlImpl::update(self, serde_json::from_value(input)?)
            .map(serde_json::to_value)
            .transpose()
    }

    fn state(&self) -> Result<Value, Error> {
        serde_json::to_value(self)
    }
}

impl Serialize for Control {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.state()
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

impl Handler for Control {
    fn handle(&mut self, input: Value) -> anyhow::Result<Option<Event>> {
        Ok(self.update(input)?.map(|value| Event::Control {
            source: self.name().to_owned(),
            value,
        }))
    }
}

struct ControlFactory {
    name: &'static str,
    new: fn(Value) -> Result<Box<dyn ControlAdapter>, Error>,
}

impl ControlFactory {
    const fn of<T: ControlImpl + 'static>(name: &'static str) -> Self {
        Self {
            name,
            new: |config| {
                let config = serde_json::from_value(config)?;
                Ok(Box::new(T::new(config)))
            },
        }
    }
}

/// Factories registered by the control modules.
#[distributed_slice]
static CONTROLS: [ControlFactory];

////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn creates_control_from_inline_settings() {
        let config = serde_json::from_value(json!({"kind": "prompt", "default": "hello"})).unwrap();
        let control = Control::new("search", config).unwrap();
        assert_eq!(
            control.state().unwrap(),
            json!({"text": "hello", "cursor": 0})
        );
    }

    #[test]
    fn reports_unknown_types_and_invalid_configs() {
        let unknown = Control::new(
            "unknown",
            Config {
                kind: "missing".into(),
                config: json!({}),
            },
        );
        assert!(
            matches!(unknown, Err(error) if error.to_string().contains("unknown control type `missing`"))
        );

        let invalid = Control::new(
            "feed",
            Config {
                kind: "feed".into(),
                config: json!({}),
            },
        );
        assert!(matches!(invalid, Err(error) if error.to_string().contains("missing field `ttl`")));
    }

    #[test]
    fn controls_return_serialized_outputs() {
        let factory = ControlFactory::of::<prompt::Prompt>("prompt");
        assert!((factory.new)(json!({"default": 1})).is_err());

        let mut prompt = Control::new(
            "search",
            Config {
                kind: "prompt".into(),
                config: json!({"default": "world"}),
            },
        )
        .unwrap();
        assert!(prompt.update(json!({"type": "insert"})).is_err());
        let updated = prompt
            .update(json!({"type": "insert", "text": "hello "}))
            .unwrap();
        let submitted = prompt.update(json!({"type": "submit"})).unwrap();
        assert!(matches!(prompt.handle(json!({"type": "submit"})).unwrap(),
            Some(Event::Control { source, value })
                if source == "search" && value == json!({"type": "submitted", "text": "hello world"})));
        assert_eq!(
            serde_json::to_value(vec![prompt]).unwrap(),
            json!([{"text": "hello world", "cursor": 6}])
        );

        let mut picker = Control::new(
            "results",
            Config {
                kind: "picker".into(),
                config: json!({}),
            },
        )
        .unwrap();
        assert!(picker.update(json!({"type": "select"})).unwrap().is_none());
        assert!(picker
            .update(json!({"type": "items", "items": ["work"]}))
            .unwrap()
            .is_none());
        assert!(picker.update(json!({"type": "new"})).is_err());
        let selected = picker.update(json!({"type": "kill"})).unwrap();

        assert_eq!(
            updated,
            Some(json!({"type": "updated", "text": "hello world"}))
        );
        assert_eq!(
            submitted,
            Some(json!({"type": "submitted", "text": "hello world"}))
        );
        assert_eq!(
            selected,
            Some(json!({"type": "selected", "action": "kill", "name": "work"}))
        );
    }
}
