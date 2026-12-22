use std::ops::Range;

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use super::{ControlFactory, ControlImpl};
use crate::event::Cursor;

/// Editable text with a grapheme-based cursor.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Prompt {
    text: String,
    cursor: usize,
}

/// Settings that supply the prompt's initial text.
#[derive(Deserialize, Debug)]
pub struct Config {
    default: String,
}

/// Editing and submission inputs for the prompt.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    /// Insert text at the cursor.
    Insert {
        /// The text to insert.
        text: String,
    },
    /// Move the cursor without editing.
    Move {
        /// The target position or relative movement.
        cursor: Cursor,
    },
    /// Erase the text between the cursor and the target.
    Erase {
        /// The other end of the range to erase.
        cursor: Cursor,
    },
    /// Emit the current text as a submission.
    Submit,
}

/// Text emitted after an edit or submission.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Output {
    /// The prompt text changed.
    Updated {
        /// The full text after editing.
        text: String,
    },
    /// The current text was submitted.
    Submitted {
        /// The full submitted text.
        text: String,
    },
}

impl ControlImpl for Prompt {
    type Config = Config;
    type Input = Input;
    type Output = Output;

    fn new(config: Self::Config) -> Self {
        Self {
            text: config.default,
            cursor: 0,
        }
    }

    fn update(&mut self, input: Input) -> Option<Output> {
        match input {
            Input::Insert { text } => {
                let offset = self.byte_offset(self.cursor);
                self.edit(offset..offset, &text)
            }
            Input::Move { cursor } => {
                self.cursor = self.resolve_cursor(cursor);
                None
            }
            Input::Erase { cursor } => {
                let from = self.byte_offset(self.cursor);
                let to = self.byte_offset(self.resolve_cursor(cursor));
                self.edit(from.min(to)..from.max(to), "")
            }
            Input::Submit => Some(Output::Submitted {
                text: self.text.clone(),
            }),
        }
    }
}

impl Prompt {
    fn edit(&mut self, range: Range<usize>, text: &str) -> Option<Output> {
        if range.is_empty() && text.is_empty() {
            return None;
        }

        let end = range.start + text.len();
        self.text.replace_range(range, text);
        // An edit can join graphemes across the edit boundary.
        self.cursor = self
            .text
            .grapheme_indices(true)
            .take_while(|&(start, _)| start < end)
            .count();
        Some(Output::Updated {
            text: self.text.clone(),
        })
    }

    fn resolve_cursor(&self, cursor: Cursor) -> usize {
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
}

#[linkme::distributed_slice(super::CONTROLS)]
static PROMPT: ControlFactory = ControlFactory::of::<Prompt>("prompt");
////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_into_empty_prompt_and_at_end() {
        let mut prompt = Prompt::new(Config {
            default: String::new(),
        });
        assert!(prompt
            .update(Input::Move {
                cursor: Cursor::Relative(1),
            })
            .is_none());
        assert!(prompt
            .update(Input::Erase {
                cursor: Cursor::Relative(-1),
            })
            .is_none());
        assert!(prompt
            .update(Input::Insert {
                text: String::new()
            })
            .is_none());
        assert_eq!(prompt.cursor, 0);

        prompt.update(Input::Insert {
            text: "👩‍💻".into()
        });
        assert_eq!(prompt.cursor, 1);
        prompt.update(Input::Insert { text: "!".into() });
        assert_eq!(prompt.text, "👩‍💻!");
        assert_eq!(prompt.cursor, 2);
    }

    #[test]
    fn paste_advances_past_the_resulting_grapheme() {
        let mut prompt = Prompt::new(Config {
            default: "ex".into(),
        });
        prompt.update(Input::Move {
            cursor: Cursor::Absolute(1),
        });
        prompt.update(Input::Insert {
            text: "\u{301}".into(),
        });
        assert_eq!(prompt.text, "e\u{301}x");
        assert_eq!(prompt.cursor, 1);
    }

    #[test]
    fn movement_clamps_to_both_ends() {
        let mut prompt = Prompt::new(Config {
            default: "e\u{301}👩‍💻x".into(),
        });
        for (cursor, expected) in [
            (Cursor::Absolute(-1), 3),
            (Cursor::Absolute(-2), 2),
            (Cursor::Absolute(isize::MIN), 0),
            (Cursor::Absolute(isize::MAX), 3),
            (Cursor::Relative(-1), 2),
            (Cursor::Relative(isize::MIN), 0),
        ] {
            prompt.update(Input::Move { cursor });
            assert_eq!(prompt.cursor, expected, "{cursor:?}");
        }
    }

    #[test]
    fn erase_removes_whole_graphemes_in_both_directions() {
        let mut prompt = Prompt::new(Config {
            default: "ae\u{301}👩‍💻b".into(),
        });
        prompt.update(Input::Move {
            cursor: Cursor::Absolute(2),
        });
        prompt.update(Input::Erase {
            cursor: Cursor::Relative(-1),
        });
        assert_eq!(prompt.text, "a👩‍💻b");
        assert_eq!(prompt.cursor, 1);

        prompt.update(Input::Erase {
            cursor: Cursor::Absolute(3),
        });
        assert_eq!(prompt.text, "a");
        assert_eq!(prompt.cursor, 1);

        prompt.update(Input::Erase {
            cursor: Cursor::Relative(-1),
        });
        assert!(prompt.text.is_empty());
        assert_eq!(prompt.cursor, 0);
    }
}
