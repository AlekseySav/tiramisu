use std::sync::{
    mpsc::{self, Receiver, SyncSender, TrySendError},
    LazyLock, Mutex,
};

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::logger;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    /// Move by a signed number of graphemes in the prompt or rows in the picker.
    Relative(isize),
    /// Count from the start with zero-based positions, or from the end with negative positions.
    /// 0 is the start and -1 is the end.
    Absolute(isize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    Kill,
    New,
}

#[derive(Debug)]
pub enum Event {
    Insert(String),
    Prompt(String),
    Sessions(Vec<String>),
    MoveCursor(Cursor),
    Erase(Cursor),
    MoveSelection(Cursor),
    /// Apply an operation to the current picker selection.
    Select(Action),
    /// Apply an operation to a named tmux session.
    Action {
        op: Action,
        name: String,
    },
    ToggleHelp,
    Quit,
    Resize {
        columns: u16,
        rows: u16,
    },
    Message(logger::Message),
    None,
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
}

impl From<TerminalEvent> for Event {
    fn from(event: TerminalEvent) -> Self {
        match event {
            TerminalEvent::Key(key) => key.into(),
            TerminalEvent::Paste(text) => Self::Insert(text),
            TerminalEvent::Resize(columns, rows) => Self::Resize { columns, rows },
            _ => Self::None,
        }
    }
}

impl From<KeyEvent> for Event {
    fn from(key: KeyEvent) -> Self {
        use KeyCode::*;
        use KeyModifiers as Mod;

        match (key.kind, key.code, key.modifiers) {
            (KeyEventKind::Release, _, _) => Self::None,
            (KeyEventKind::Press, Esc, Mod::NONE | Mod::SHIFT) => Self::Quit,
            (KeyEventKind::Press, Enter, Mod::NONE) => Self::Select(Action::Open),
            (KeyEventKind::Press, Char('c'), Mod::CONTROL) => Self::Quit,
            (KeyEventKind::Press, Char('x'), Mod::CONTROL) => Self::Select(Action::Kill),
            (KeyEventKind::Press, Char('7' | '?'), Mod::CONTROL) => Self::ToggleHelp,

            (_, Up, Mod::NONE) | (_, Char('p'), Mod::CONTROL) => {
                Self::MoveSelection(Cursor::Relative(-1))
            }
            (_, Down, Mod::NONE) | (_, Char('n'), Mod::CONTROL) => {
                Self::MoveSelection(Cursor::Relative(1))
            }
            (_, Left, Mod::NONE) | (_, Char('b'), Mod::CONTROL) => {
                Self::MoveCursor(Cursor::Relative(-1))
            }
            (_, Right, Mod::NONE) | (_, Char('f'), Mod::CONTROL) => {
                Self::MoveCursor(Cursor::Relative(1))
            }
            (_, Home, Mod::NONE) | (_, Char('a'), Mod::CONTROL) => {
                Self::MoveCursor(Cursor::Absolute(0))
            }
            (_, End, Mod::NONE) | (_, Char('e'), Mod::CONTROL) => {
                Self::MoveCursor(Cursor::Absolute(-1))
            }
            (_, Backspace, Mod::NONE) | (_, Char('h'), Mod::CONTROL) => {
                Self::Erase(Cursor::Relative(-1))
            }
            (_, Delete, Mod::NONE) | (_, Char('d'), Mod::CONTROL) => {
                Self::Erase(Cursor::Relative(1))
            }
            (_, Char('w'), Mod::CONTROL) => Self::Erase(Cursor::Absolute(0)),
            (_, Char('k'), Mod::CONTROL) => Self::Erase(Cursor::Absolute(-1)),
            (_, Char(ch), Mod::NONE | Mod::SHIFT) => Self::Insert(ch.to_string()),
            _ => Self::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_preserves_submission_order_and_rejects_when_full() {
        let queue = EventQueue::new(2);
        assert!(queue.submit(Event::Select(Action::Open)));
        assert!(queue.submit(Event::Select(Action::Kill)));
        assert!(!queue.submit(Event::Quit));
        assert!(matches!(queue.poll(), Event::Select(Action::Open)));
        assert!(queue.submit(Event::Quit));
        assert!(matches!(queue.poll(), Event::Select(Action::Kill)));
        assert!(matches!(queue.poll(), Event::Quit));
    }

    fn press(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::from(TerminalEvent::Key(KeyEvent::new(code, modifiers)))
    }

    #[test]
    fn moves_selection_by_rows_and_cursor_by_graphemes() {
        assert!(matches!(
            press(KeyCode::Up, KeyModifiers::NONE),
            Event::MoveSelection(Cursor::Relative(-1))
        ));
        assert!(matches!(
            press(KeyCode::Char('n'), KeyModifiers::CONTROL),
            Event::MoveSelection(Cursor::Relative(1))
        ));
        assert!(matches!(
            press(KeyCode::Left, KeyModifiers::NONE),
            Event::MoveCursor(Cursor::Relative(-1))
        ));
        assert!(matches!(
            press(KeyCode::Home, KeyModifiers::NONE),
            Event::MoveCursor(Cursor::Absolute(0))
        ));
        assert!(matches!(
            press(KeyCode::End, KeyModifiers::NONE),
            Event::MoveCursor(Cursor::Absolute(-1))
        ));
    }

    #[test]
    fn converts_text_edits() {
        assert!(matches!(
            press(KeyCode::Char('É'), KeyModifiers::SHIFT),
            Event::Insert(text) if text == "É"
        ));
        assert!(matches!(
            Event::from(TerminalEvent::Paste("👩‍💻".into())),
            Event::Insert(text) if text == "👩‍💻"
        ));
        assert!(matches!(
            press(KeyCode::Backspace, KeyModifiers::NONE),
            Event::Erase(Cursor::Relative(-1))
        ));
        assert!(matches!(
            press(KeyCode::Char('k'), KeyModifiers::CONTROL),
            Event::Erase(Cursor::Absolute(-1))
        ));
    }

    #[test]
    fn converts_actions_and_resize() {
        assert!(matches!(
            press(KeyCode::Enter, KeyModifiers::NONE),
            Event::Select(Action::Open)
        ));
        assert!(matches!(
            press(KeyCode::Char('x'), KeyModifiers::CONTROL),
            Event::Select(Action::Kill)
        ));
        assert!(matches!(
            Event::from(TerminalEvent::Resize(80, 24)),
            Event::Resize {
                columns: 80,
                rows: 24
            }
        ));
    }

    #[test]
    fn skips_unsupported_input_and_releases() {
        assert!(matches!(
            Event::from(TerminalEvent::FocusGained),
            Event::None
        ));
        assert!(matches!(
            press(KeyCode::Char('z'), KeyModifiers::CONTROL),
            Event::None
        ));

        let release = KeyEvent::new_with_kind(
            KeyCode::Char('a'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert!(matches!(
            Event::from(TerminalEvent::Key(release)),
            Event::None
        ));
    }

    #[test]
    fn repeats_navigation_but_skips_repeated_kill() {
        let down = KeyEvent::new_with_kind(KeyCode::Down, KeyModifiers::NONE, KeyEventKind::Repeat);
        assert!(matches!(
            Event::from(TerminalEvent::Key(down)),
            Event::MoveSelection(Cursor::Relative(1))
        ));

        let kill = KeyEvent::new_with_kind(
            KeyCode::Char('x'),
            KeyModifiers::CONTROL,
            KeyEventKind::Repeat,
        );
        assert!(matches!(Event::from(TerminalEvent::Key(kill)), Event::None));
    }
}
