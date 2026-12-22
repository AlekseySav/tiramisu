use nucleo_matcher::{
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
    Matcher, Utf32Str,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

use super::{ControlFactory, ControlImpl};
use crate::event::{Action, Cursor};

/// Settings for the session picker. Session items arrive through inputs.
#[derive(Debug, Deserialize)]
pub struct Config {}

/// A matching session name and its highlight positions.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Match {
    /// The matching session name.
    pub name: String,
    /// Character positions for highlighting the fuzzy match.
    pub indices: Vec<u32>,
}

/// A fuzzy-search list with a selected row.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Picker {
    items: Vec<String>,
    query: String,
    matches: Vec<Match>,
    selected: Option<usize>,
}

/// Inputs for ranking, navigation, and selection.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    /// Set the search query and rerank items.
    Prompt {
        /// The current query.
        text: String,
    },
    /// Replace the available sessions and rerank them.
    Items {
        /// The new session names.
        items: Vec<String>,
    },
    /// Move the selected row, wrapping at the ends of the list.
    Move {
        /// The target row or relative movement.
        cursor: Cursor,
    },
    /// Request opening the selected session.
    Select,
    /// Request stopping the selected session.
    Kill,
}

/// Events emitted by the picker.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Output {
    /// A selected session resolved for an operation.
    Selected {
        /// The requested operation.
        action: Action,
        /// The selected session name.
        name: String,
    },
}

impl ControlImpl for Picker {
    type Config = Config;
    type Input = Input;
    type Output = Output;

    fn new(_: Config) -> Self {
        Self {
            items: Vec::new(),
            query: String::new(),
            matches: Vec::new(),
            selected: None,
        }
    }

    fn update(&mut self, input: Input) -> Option<Output> {
        match input {
            Input::Prompt { text } => {
                self.query = text;
                self.refresh();
            }
            Input::Items { items } => {
                self.items = items;
                self.refresh();
            }
            Input::Move { cursor } => {
                let len = self.matches.len();
                if len == 0 {
                    self.validate();
                    return None;
                }

                let (start, offset) = match cursor {
                    Cursor::Relative(offset) => (self.selected.unwrap_or(0) % len, offset),
                    Cursor::Absolute(offset) => (0, offset),
                };
                let step = offset.unsigned_abs() % len;
                let next = if offset < 0 {
                    start + len - step
                } else {
                    start + step
                };
                self.selected = Some(next % len);
                self.validate();
            }
            Input::Select | Input::Kill => {
                let row = self.matches.get(self.selected?)?;
                let action = if matches!(input, Input::Kill) {
                    Action::Kill
                } else {
                    Action::Open
                };
                return Some(Output::Selected {
                    action,
                    name: row.name.clone(),
                });
            }
        }
        None
    }
}

impl Picker {
    fn validate(&mut self) {
        self.selected = self
            .matches
            .len()
            .checked_sub(1)
            .map(|last| self.selected.unwrap_or(0).min(last));
    }

    fn refresh(&mut self) {
        let selected = self
            .selected
            .and_then(|index| self.matches.get(index))
            .map(|row| row.name.as_str());
        let pattern = Pattern::new(
            &self.query,
            CaseMatching::Smart,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let mut matcher = Matcher::new(nucleo_matcher::Config::DEFAULT);
        let mut buffer = Vec::new();
        let mut ranked = Vec::new();

        for name in &self.items {
            let mut indices = Vec::new();
            let haystack = Utf32Str::new(name, &mut buffer);
            if let Some(score) = pattern.indices(haystack, &mut matcher, &mut indices) {
                indices.sort_unstable();
                indices.dedup();
                ranked.push((
                    score,
                    Match {
                        name: name.clone(),
                        indices,
                    },
                ));
            }
        }

        ranked.sort_by_key(|(score, _)| Reverse(*score));
        self.selected =
            selected.and_then(|name| ranked.iter().position(|(_, row)| row.name == name));
        self.matches = ranked.into_iter().map(|(_, row)| row).collect();
        self.validate();
    }
}

#[linkme::distributed_slice(super::CONTROLS)]
static PICKER: ControlFactory = ControlFactory::of::<Picker>("picker");
////////////////////////////////////////////////////////////////////////////////

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_matches_and_exposes_highlight_indices() {
        let mut picker = Picker::new(Config {});
        assert!(picker.matches.is_empty());
        assert!(picker.selected.is_none());
        picker.update(Input::Items {
            items: vec!["a-long-b".into(), "ab".into(), "other".into()],
        });
        picker.update(Input::Prompt { text: "ab".into() });

        assert_eq!(picker.matches.len(), 2);
        assert_eq!(picker.matches[0].name, "ab");
        assert_eq!(picker.matches[0].indices, [0, 1]);
        assert_eq!(picker.matches[1].indices, [0, 7]);
    }

    #[test]
    fn relative_and_absolute_moves_wrap() {
        let mut picker = Picker::new(Config {});
        picker.update(Input::Items {
            items: vec!["alpha".into(), "beta".into(), "gamma".into()],
        });
        for (cursor, expected) in [
            (Cursor::Relative(-1), 2),
            (Cursor::Relative(1), 0),
            (Cursor::Relative(-4), 2),
            (Cursor::Absolute(4), 1),
            (Cursor::Absolute(-4), 2),
            (Cursor::Absolute(0), 0),
        ] {
            picker.update(Input::Move { cursor });
            assert_eq!(picker.selected, Some(expected), "{cursor:?}");
        }
    }

    #[test]
    fn keeps_selection_across_snapshots_and_clears_it_on_no_match() {
        let mut picker = Picker::new(Config {});
        picker.update(Input::Items {
            items: vec!["alpha".into(), "beta".into()],
        });
        picker.update(Input::Move {
            cursor: Cursor::Absolute(-1),
        });
        assert_eq!(picker.selected, Some(1));

        picker.update(Input::Items {
            items: vec!["beta".into(), "alpha".into()],
        });
        assert_eq!(picker.selected, Some(0));

        picker.update(Input::Prompt { text: "zzz".into() });
        picker.update(Input::Move {
            cursor: Cursor::Relative(1),
        });
        assert!(picker.selected.is_none());
        picker.update(Input::Prompt {
            text: String::new(),
        });
        assert_eq!(picker.selected, Some(0));
    }
}
