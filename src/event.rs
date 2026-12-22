//! Events and the shared queue used by terminal input, logging, and routing.

use std::sync::{
    LazyLock, Mutex,
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
};

use crokey::KeyCombination;
use crossterm::event::{KeyEvent, KeyEventKind};
use serde::Serialize;
use serde_json::Value;

use crate::logger;

/// A relative move or an absolute position in a prompt or picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cursor {
    /// Move by a signed number of graphemes in the prompt or rows in the picker.
    Relative(isize),
    /// Count from the start with zero-based positions, or from the end with negative positions.
    /// 0 is the start and -1 is the end.
    Absolute(isize),
}

/// An operation on a tmux session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Switch to or attach to a session.
    Open,
    /// Stop a session.
    Kill,
    /// Create a session.
    New,
}

/// A queue item or a follow-up emitted by a control.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// A press or repeat from the terminal.
    Key {
        /// The key and its modifiers.
        key: KeyCombination,
    },
    /// Supplies a fresh list of items.
    Populate {
        /// The values in the list snapshot.
        items: Vec<String>,
    },
    /// A message published by the logger.
    Message {
        /// The log record for the UI.
        message: logger::Message,
    },
    /// Route an output emitted by a named control instance.
    Control {
        /// The name of the control instance that emitted the output.
        source: String,
        /// The control's serialized output.
        value: Value,
    },
    /// A request to act on a named session.
    Action {
        /// The requested operation.
        action: Action,
        /// The target session name.
        name: String,
    },
}

/// Shared inbox for the main event loop.
pub struct EventQueue {
    sender: SyncSender<Event>,
    receiver: Mutex<Receiver<Event>>,
}

impl EventQueue {
    /// Access the process-wide event queue.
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

    /// Take the next pending event, or return `None` if the queue is empty.
    pub fn poll(&self) -> Option<Event> {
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

    fn new(capacity: usize) -> Self {
        let (sender, receiver) = mpsc::sync_channel(capacity);
        Self {
            sender,
            receiver: Mutex::new(receiver),
        }
    }
}

impl TryFrom<KeyEvent> for Event {
    type Error = KeyEvent;

    /// Convert presses and repeats to key events, returning releases unchanged as errors.
    fn try_from(event: KeyEvent) -> Result<Self, Self::Error> {
        match event.kind {
            KeyEventKind::Press | KeyEventKind::Repeat => Ok(Self::Key { key: event.into() }),
            KeyEventKind::Release => Err(event),
        }
    }
}

static QUEUE: LazyLock<EventQueue> = LazyLock::new(|| EventQueue::new(128));

////////////////////////////////////////////////////////////////////////////////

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
        assert!(queue.submit(Event::Populate {
            items: vec!["work".into()]
        }));
        let enter = crokey::key!(enter);
        assert!(!queue.submit(Event::Key { key: enter }));
        assert!(
            matches!(queue.poll(), Some(Event::Control { source, value })
            if source == "search" && value == json!({"type": "submitted", "text": "work"}))
        );
        assert!(queue.submit(Event::Key { key: enter }));
        assert!(matches!(queue.poll(), Some(Event::Populate { items }) if items == ["work"]));
        assert!(matches!(queue.poll(), Some(Event::Key { key }) if key == enter));
        assert!(queue.poll().is_none());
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
