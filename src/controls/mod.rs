use linkme::distributed_slice;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Error, Value};

use crate::event::Event;

pub mod messages;
pub mod picker;
pub mod prompt;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub kind: String,
    pub config: Value,
}

pub trait ControlImpl: Serialize + DeserializeOwned + PartialEq {
    type Config: DeserializeOwned;

    fn new(config: Self::Config) -> Self;
    fn update(&mut self, event: Event);
}

pub trait Control {
    fn update(&mut self, event: Event);
    fn state(&self) -> Result<Value, Error>;
}

impl<T: ControlImpl> Control for T {
    fn update(&mut self, event: Event) {
        ControlImpl::update(self, event);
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

pub fn create_controls(configs: Vec<Config>) -> Result<Vec<Box<dyn Control>>, Error> {
    configs
        .into_iter()
        .map(
            |Config {
                 kind: r#type,
                 config,
             }| {
                let factory = CONTROLS
                    .iter()
                    .find(|factory| factory.name == r#type)
                    .ok_or_else(|| {
                        <Error as serde::de::Error>::custom(format!(
                            "unknown control type `{type_name}`",
                            type_name = r#type
                        ))
                    })?;
                (factory.new)(config)
            },
        )
        .collect()
}

#[distributed_slice]
pub(crate) static CONTROLS: [ControlFactory];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn creates_registered_controls_in_config_order() {
        let configs = serde_json::from_value(json!([
            {"kind": "picker", "config": {}},
            {"kind": "prompt", "config": {"default": "hello"}},
            {"kind": "messages", "config": {"ttl": 3}},
        ]))
        .unwrap();
        let state = serde_json::to_value(create_controls(configs).unwrap()).unwrap();

        assert_eq!(state[0]["matches"], json!([]));
        assert_eq!(state[1]["text"], "hello");
        assert_eq!(state[2]["messages"], json!([]));
    }

    #[test]
    fn reports_unknown_types_and_invalid_configs() {
        let unknown = create_controls(vec![Config {
            kind: "missing".into(),
            config: json!({}),
        }]);
        assert!(
            matches!(unknown, Err(error) if error.to_string().contains("unknown control type `missing`"))
        );

        let invalid = create_controls(vec![Config {
            kind: "messages".into(),
            config: json!({}),
        }]);
        assert!(matches!(invalid, Err(error) if error.to_string().contains("missing field `ttl`")));
    }

    #[test]
    fn factory_adapts_prompt_config_and_state() {
        let factory = ControlFactory::of::<prompt::Prompt>("prompt");
        assert!((factory.new)(json!({"default": 1})).is_err());

        let mut control = (factory.new)(json!({"default": "world"})).unwrap();
        control.update(Event::Insert("hello ".into()));
        assert_eq!(
            serde_json::to_value(vec![control]).unwrap(),
            json!([{"text": "hello world", "cursor": 6}])
        );
    }
}
