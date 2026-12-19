use std::sync::{
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    LazyLock, Mutex,
};

use crokey::KeyCombination;
use crossterm::event::{KeyEvent, KeyEventKind};
use serde::Serialize;
use serde_json::Value;

use crate::logger;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cursor {
    /// Move by a signed number of graphemes in the prompt or rows in the picker.
    Relative(isize),
    /// Count from the start with zero-based positions, or from the end with negative positions.
    /// 0 is the start and -1 is the end.
    Absolute(isize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Open,
    Kill,
    New,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Key {
        key: KeyCombination,
    },
    Sessions {
        items: Vec<String>,
    },
    Message {
        message: logger::Message,
    },
    /// Route an output emitted by a named control instance.
    Control {
        source: String,
        value: Value,
    },
    Action {
        op: Action,
        name: String,
    },
}

static QUEUE: LazyLock<EventQueue> = LazyLock::new(|| EventQueue::new(128));

/// Shared inbox for the main event loop.
pub struct EventQueue {
    sender: SyncSender<Event>,
    receiver: Mutex<Receiver<Event>>,
}

impl EventQueue {
    fn new(capacity: usize) -> Self {
        let (sender, receiver) = mpsc::sync_channel(capacity);
        Self {
            sender,
            receiver: Mutex::new(receiver),
        }
    }

    pub fn global() -> &'static Self {
        &QUEUE
    }

    /// Returns true if the event was queued, or false if the queue was full.
    pub fn submit(&self, event: Event) -> bool {
        match self.sender.try_send(event) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => false,
            Err(TrySendError::Disconnected(_)) => panic!("event queue receiver disconnected"),
        }
    }

    /// Wait for the next event.
    pub fn poll(&self) -> Event {
        self.receiver
            .lock()
            .expect("event queue receiver mutex poisoned")
            .recv()
            .expect("event queue sender disconnected")
    }

    /// Take a pending event without waiting.
    pub fn try_poll(&self) -> Option<Event> {
        match self
            .receiver
            .lock()
            .expect("event queue receiver mutex poisoned")
            .try_recv()
        {
            Ok(event) => Some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => panic!("event queue sender disconnected"),
        }
    }
}

impl TryFrom<KeyEvent> for Event {
    type Error = KeyEvent;

    fn try_from(event: KeyEvent) -> Result<Self, Self::Error> {
        match event.kind {
            KeyEventKind::Press | KeyEventKind::Repeat => Ok(Self::Key { key: event.into() }),
            KeyEventKind::Release => Err(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers};
    use serde_json::json;

    #[test]
    fn queue_preserves_submission_order_and_rejects_when_full() {
        let queue = EventQueue::new(2);
        assert!(queue.submit(Event::Control {
            source: "search".into(),
            value: json!({"type": "submitted", "text": "work"}),
        }));
        assert!(queue.submit(Event::Sessions {
            items: vec!["work".into()]
        }));
        let enter = crokey::key!(enter);
        assert!(!queue.submit(Event::Key { key: enter }));
        assert!(matches!(queue.poll(), Event::Control { source, value }
            if source == "search" && value == json!({"type": "submitted", "text": "work"})));
        assert!(queue.submit(Event::Key { key: enter }));
        assert!(matches!(queue.poll(), Event::Sessions { items } if items == ["work"]));
        assert!(matches!(queue.poll(), Event::Key { key } if key == enter));
    }

    #[test]
    fn press_and_repeat_serialize_to_the_same_shortcut() {
        let configured: KeyCombination = serde_json::from_value(json!("ctrl-x")).unwrap();
        for kind in [KeyEventKind::Press, KeyEventKind::Repeat] {
            let key = KeyEvent::new_with_kind(KeyCode::Char('x'), KeyModifiers::CONTROL, kind);
            let event = Event::try_from(key).unwrap();
            assert!(matches!(event, Event::Key { key: received } if received == configured));
            assert_eq!(
                serde_json::to_value(event).unwrap(),
                json!({"type": "key", "key": "Ctrl-x"})
            );
        }

        let release = KeyEvent::new_with_kind(
            KeyCode::Char('x'),
            KeyModifiers::CONTROL,
            KeyEventKind::Release,
        );
        assert!(Event::try_from(release).is_err());
    }
}
