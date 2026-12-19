use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{ControlFactory, ControlImpl};
use crate::logger::Message;

#[linkme::distributed_slice(super::CONTROLS)]
static FEED: ControlFactory = ControlFactory::of::<Feed>("feed");

#[derive(Debug, Deserialize)]
pub struct Config {
    /// Time to keep a message, in seconds.
    pub ttl: u64,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Feed {
    ttl: Duration,
    messages: VecDeque<Message>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    Message { message: Message },
    Tick,
}

impl ControlImpl for Feed {
    type Config = Config;
    type Input = Input;
    type Output = serde_json::Value;

    fn new(config: Config) -> Self {
        Self {
            ttl: Duration::from_secs(config.ttl),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str, time: Instant) -> Message {
        Message {
            level: log::Level::Info,
            text: text.into(),
            time,
        }
    }

    #[test]
    fn retains_fifo_order_and_expires_messages_on_other_events() {
        let mut messages = Feed::new(Config { ttl: 5 });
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
