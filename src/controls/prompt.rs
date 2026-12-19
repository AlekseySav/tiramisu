use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use super::{ControlFactory, ControlImpl};
use crate::event::{Cursor, Event, EventQueue};

#[linkme::distributed_slice(super::CONTROLS)]
static PICKER: ControlFactory = ControlFactory::of::<Prompt>("prompt");

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Prompt {
    text: String,
    cursor: usize,
}

#[derive(Deserialize, Debug)]
pub struct Config {
    default: String,
}

impl ControlImpl for Prompt {
    type Config = Config;

    fn new(config: Self::Config) -> Self {
        Self {
            text: config.default,
            cursor: 0,
        }
    }

    fn update(&mut self, event: Event) {
        match event {
            Event::Insert(text) => {
                if text.is_empty() {
                    return;
                }
                let offset = self.byte_offset(self.cursor);
                self.text.insert_str(offset, &text);
                self.set_cursor_at_byte(offset + text.len());
            }
            Event::MoveCursor(cursor) => {
                self.cursor = self.cursor(cursor);
                return;
            }
            Event::Erase(cursor) => {
                let cursor = self.cursor(cursor);
                let (a, b) = (cursor.min(self.cursor), cursor.max(self.cursor));
                let start = self.byte_offset(a);
                let end = self.byte_offset(b);
                if start == end {
                    return;
                }
                self.text.replace_range(start..end, "");
                self.set_cursor_at_byte(start);
            }
            _ => return,
        }
        EventQueue::global().submit(Event::Prompt(self.text.clone()));
    }
}

impl Prompt {
    fn cursor(&self, cursor: Cursor) -> usize {
        let end = self.text.graphemes(true).count();
        match cursor {
            Cursor::Relative(offset) => self.cursor.saturating_add_signed(offset).min(end),
            Cursor::Absolute(position) if position < 0 => {
                end.saturating_sub(position.unsigned_abs() - 1)
            }
            Cursor::Absolute(position) => (position as usize).min(end),
        }
    }

    fn byte_offset(&self, cursor: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .nth(cursor)
            .map_or(self.text.len(), |(offset, _)| offset)
    }

    fn set_cursor_at_byte(&mut self, offset: usize) {
        // An edit can join graphemes across the edit boundary.
        self.cursor = self
            .text
            .grapheme_indices(true)
            .take_while(|&(start, _)| start < offset)
            .count();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_into_empty_prompt_and_at_end() {
        let mut prompt = Prompt::new(Config {
            default: String::new(),
        });
        prompt.update(Event::MoveCursor(Cursor::Relative(1)));
        prompt.update(Event::Erase(Cursor::Relative(-1)));
        assert_eq!(prompt.cursor, 0);

        prompt.update(Event::Insert("👩‍💻".into()));
        assert_eq!(prompt.cursor, 1);
        prompt.update(Event::Insert("!".into()));
        assert_eq!(prompt.text, "👩‍💻!");
        assert_eq!(prompt.cursor, 2);
    }

    #[test]
    fn paste_advances_past_the_resulting_grapheme() {
        let mut prompt = Prompt::new(Config {
            default: "ex".into(),
        });
        prompt.update(Event::MoveCursor(Cursor::Absolute(1)));
        prompt.update(Event::Insert("\u{301}".into()));
        assert_eq!(prompt.text, "e\u{301}x");
        assert_eq!(prompt.cursor, 1);
    }

    #[test]
    fn movement_clamps_to_both_ends() {
        let mut prompt = Prompt::new(Config {
            default: "e\u{301}👩‍💻x".into(),
        });
        prompt.update(Event::MoveCursor(Cursor::Absolute(-1)));
        assert_eq!(prompt.cursor, 3);
        prompt.update(Event::MoveCursor(Cursor::Absolute(-2)));
        assert_eq!(prompt.cursor, 2);
        prompt.update(Event::MoveCursor(Cursor::Absolute(isize::MIN)));
        assert_eq!(prompt.cursor, 0);
        prompt.update(Event::MoveCursor(Cursor::Absolute(isize::MAX)));
        assert_eq!(prompt.cursor, 3);
        prompt.update(Event::MoveCursor(Cursor::Relative(-1)));
        assert_eq!(prompt.cursor, 2);
        prompt.update(Event::MoveCursor(Cursor::Relative(isize::MIN)));
        assert_eq!(prompt.cursor, 0);
    }

    #[test]
    fn erase_removes_whole_graphemes_in_both_directions() {
        let mut prompt = Prompt::new(Config {
            default: "ae\u{301}👩‍💻b".into(),
        });
        prompt.update(Event::MoveCursor(Cursor::Absolute(2)));
        prompt.update(Event::Erase(Cursor::Relative(-1)));
        assert_eq!(prompt.text, "a👩‍💻b");
        assert_eq!(prompt.cursor, 1);

        prompt.update(Event::Erase(Cursor::Absolute(3)));
        assert_eq!(prompt.text, "a");
        assert_eq!(prompt.cursor, 1);

        prompt.update(Event::Erase(Cursor::Relative(-1)));
        assert!(prompt.text.is_empty());
        assert_eq!(prompt.cursor, 0);
    }
}
