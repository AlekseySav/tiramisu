use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{ControlFactory, ControlImpl};
use crate::logger::Message;

/// Settings for the transient message feed.
#[derive(Debug, Deserialize)]
pub struct Config {
    /// Time to keep a message, as a duration string.
    #[serde(with = "humantime_serde")]
    pub ttl: Duration,
}

/// A FIFO of messages that expire after a configured duration.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Feed {
    ttl: Duration,
    messages: VecDeque<Message>,
}

/// Inputs that append messages or check for expiration.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    /// Append a message and remove expired entries.
    Message {
        /// The message to append.
        message: Message,
    },
    /// Remove expired entries.
    Tick,
}

impl ControlImpl for Feed {
    type Config = Config;
    type Input = Input;
    type Output = ();

    fn new(config: Config) -> Self {
        Self {
            ttl: config.ttl,
            messages: VecDeque::new(),
        }
    }

    fn update(&mut self, input: Input) -> Option<Self::Output> {
        if let Input::Message { message } = input {
            self.messages.push_back(message);
        }
        let now = Instant::now();
        self.messages
            .retain(|message| now.saturating_duration_since(message.time) < self.ttl);
        None
    }
}

#[linkme::distributed_slice(super::CONTROLS)]
static FEED: ControlFactory = ControlFactory::of::<Feed>("feed");
////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(text: &str, time: Instant) -> Message {
        Message {
            level: log::Level::Info,
            text: text.into(),
            time,
        }
    }

    #[test]
    fn parses_human_duration_strings() {
        let config: Config = serde_json::from_value(json!({"ttl": "1s 250ms"})).unwrap();
        assert_eq!(config.ttl, Duration::from_millis(1250));
        assert!(serde_json::from_value::<Config>(json!({"ttl": 5})).is_err());
        assert!(serde_json::from_value::<Config>(json!({"ttl": "later"})).is_err());
    }

    #[test]
    fn retains_fifo_order_and_expires_messages_on_other_events() {
        let mut messages = Feed::new(Config {
            ttl: Duration::from_secs(5),
        });
        let now = Instant::now();
        messages.update(Input::Message {
            message: message("first", now),
        });
        messages.update(Input::Message {
            message: message("second", now),
        });
        messages.messages[0].time = now - Duration::from_secs(5);
        messages.update(Input::Message {
            message: message("third", now),
        });
        messages.messages[0].time = now - Duration::from_secs(5);

        messages.update(Input::Tick);

        assert_eq!(messages.messages.len(), 1);
        assert_eq!(messages.messages[0].text, "third");
    }
}
