use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{ControlFactory, ControlImpl};
use crate::{event::Event, logger::Message};

#[linkme::distributed_slice(super::CONTROLS)]
static MESSAGES: ControlFactory = ControlFactory::of::<Messages>("messages");

#[derive(Debug, Deserialize)]
pub struct Config {
    /// Time to keep a message, in seconds.
    pub ttl: u64,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Messages {
    ttl: Duration,
    messages: VecDeque<Message>,
}

impl ControlImpl for Messages {
    type Config = Config;

    fn new(config: Config) -> Self {
        Self {
            ttl: Duration::from_secs(config.ttl),
            messages: VecDeque::new(),
        }
    }

    fn update(&mut self, event: Event) {
        if let Event::Message(message) = event {
            self.messages.push_back(message);
        }
        let now = Instant::now();
        self.messages
            .retain(|message| now.saturating_duration_since(message.time) < self.ttl);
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
        let mut messages = Messages::new(Config { ttl: 5 });
        let now = Instant::now();
        messages.update(Event::Message(message("first", now)));
        messages.update(Event::Message(message("second", now)));
        messages.messages[0].time = now - Duration::from_secs(5);
        messages.update(Event::Message(message("third", now)));
        messages.messages[0].time = now - Duration::from_secs(5);

        messages.update(Event::None);

        assert_eq!(messages.messages.len(), 1);
        assert_eq!(messages.messages[0].text, "third");
    }
}
