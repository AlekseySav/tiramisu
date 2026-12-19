use linkme::distributed_slice;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Error, Value};

use crate::event::Event;

pub mod feed;
pub mod picker;
pub mod prompt;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub kind: String,
    #[serde(flatten)]
    pub config: Value,
}

pub trait ControlImpl: Serialize + DeserializeOwned + PartialEq {
    type Config: DeserializeOwned;
    type Input: DeserializeOwned;
    type Output: Serialize;

    fn new(config: Self::Config) -> Self;
    fn update(&mut self, input: Self::Input) -> Option<Self::Output>;
}

pub trait Control {
    fn update(&mut self, source: &str, input: Value) -> Result<Option<Event>, Error>;
    fn state(&self) -> Result<Value, Error>;
}

impl<T: ControlImpl> Control for T {
    fn update(&mut self, source: &str, input: Value) -> Result<Option<Event>, Error> {
        let Some(output) = ControlImpl::update(self, serde_json::from_value(input)?) else {
            return Ok(None);
        };
        Ok(Some(Event::Control {
            source: source.into(),
            value: serde_json::to_value(output)?,
        }))
    }

    fn state(&self) -> Result<Value, Error> {
        serde_json::to_value(self)
    }
}

impl Serialize for dyn Control + '_ {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.state()
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

pub struct ControlFactory {
    pub name: &'static str,
    pub new: fn(Value) -> Result<Box<dyn Control>, Error>,
}

impl ControlFactory {
    pub const fn of<T: ControlImpl + 'static>(name: &'static str) -> Self {
        Self {
            name,
            new: |config| {
                let config = serde_json::from_value(config)?;
                Ok(Box::new(T::new(config)))
            },
        }
    }
}

pub fn create_control(Config { kind, config }: Config) -> Result<Box<dyn Control>, Error> {
    let factory = CONTROLS
        .iter()
        .find(|factory| factory.name == kind)
        .ok_or_else(|| {
            <Error as serde::de::Error>::custom(format!("unknown control type `{kind}`"))
        })?;
    (factory.new)(config)
}

#[distributed_slice]
pub(crate) static CONTROLS: [ControlFactory];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn creates_control_from_inline_settings() {
        let config = serde_json::from_value(json!({"kind": "prompt", "default": "hello"})).unwrap();
        let control = create_control(config).unwrap();
        assert_eq!(
            control.state().unwrap(),
            json!({"text": "hello", "cursor": 0})
        );
    }

    #[test]
    fn reports_unknown_types_and_invalid_configs() {
        let unknown = create_control(Config {
            kind: "missing".into(),
            config: json!({}),
        });
        assert!(
            matches!(unknown, Err(error) if error.to_string().contains("unknown control type `missing`"))
        );

        let invalid = create_control(Config {
            kind: "feed".into(),
            config: json!({}),
        });
        assert!(matches!(invalid, Err(error) if error.to_string().contains("missing field `ttl`")));
    }

    #[test]
    fn controls_return_named_follow_up_events() {
        let factory = ControlFactory::of::<prompt::Prompt>("prompt");
        assert!((factory.new)(json!({"default": 1})).is_err());

        let mut prompt = (factory.new)(json!({"default": "world"})).unwrap();
        assert!(prompt.update("search", json!({"type": "insert"})).is_err());
        let updated = prompt
            .update("search", json!({"type": "insert", "text": "hello "}))
            .unwrap();
        let submitted = prompt.update("search", json!({"type": "submit"})).unwrap();
        assert_eq!(
            serde_json::to_value(vec![prompt]).unwrap(),
            json!([{"text": "hello world", "cursor": 6}])
        );

        let factory = ControlFactory::of::<picker::Picker>("picker");
        let mut picker = (factory.new)(json!({})).unwrap();
        assert!(picker
            .update("sessions", json!({"type": "select", "action": "open"}))
            .unwrap()
            .is_none());
        assert!(picker
            .update("sessions", json!({"type": "items", "items": ["work"]}))
            .unwrap()
            .is_none());
        assert!(picker
            .update("sessions", json!({"type": "select", "action": "new"}))
            .unwrap()
            .is_none());
        let selected = picker
            .update("sessions", json!({"type": "select", "action": "kill"}))
            .unwrap();

        assert!(matches!(updated, Some(Event::Control { source, value })
            if source == "search" && value == json!({"type": "updated", "text": "hello world"})));
        assert!(matches!(submitted, Some(Event::Control { source, value })
            if source == "search" && value == json!({"type": "submitted", "text": "hello world"})));
        assert!(matches!(selected, Some(Event::Control { source, value })
            if source == "sessions" && value == json!({"type": "selected", "action": "kill", "name": "work"})));
    }
}
