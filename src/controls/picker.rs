use nucleo_matcher::{
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
    Matcher, Utf32Str,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

use super::{ControlFactory, ControlImpl};
use crate::event::{Action, Cursor};

#[linkme::distributed_slice(super::CONTROLS)]
static PICKER: ControlFactory = ControlFactory::of::<Picker>("picker");

#[derive(Debug, Deserialize)]
pub struct Config {}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Match {
    pub name: String,
    pub indices: Vec<u32>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Picker {
    sessions: Vec<String>,
    query: String,
    matches: Vec<Match>,
    selected: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    Prompt { text: String },
    Items { items: Vec<String> },
    Move { cursor: Cursor },
    Select { action: Action },
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Output {
    Selected { action: Action, name: String },
}

impl ControlImpl for Picker {
    type Config = Config;
    type Input = Input;
    type Output = Output;

    fn new(_: Config) -> Self {
        Self {
            sessions: Vec::new(),
            query: String::new(),
            matches: Vec::new(),
            selected: None,
        }
    }

    fn update(&mut self, input: Input) -> Option<Output> {
        match input {
            Input::Prompt { text: query } => {
                self.query = query;
                self.rank_matches();
            }
            Input::Items { items: sessions } => {
                self.sessions = sessions;
                self.rank_matches();
            }
            Input::Move { cursor } => self.move_selection(cursor),
            Input::Select {
                action: action @ (Action::Open | Action::Kill),
            } => {
                if let Some(row) = self.selected.and_then(|index| self.matches.get(index)) {
                    return Some(Output::Selected {
                        action,
                        name: row.name.clone(),
                    });
                }
            }
            Input::Select {
                action: Action::New,
            } => {}
        }
        None
    }
}

impl Picker {
    fn move_selection(&mut self, cursor: Cursor) {
        let Some(last) = self.matches.len().checked_sub(1) else {
            return;
        };
        let position = match cursor {
            Cursor::Relative(offset) => self.selected.unwrap_or(0).saturating_add_signed(offset),
            Cursor::Absolute(position) if position < 0 => {
                last.saturating_sub(position.unsigned_abs() - 1)
            }
            Cursor::Absolute(position) => position as usize,
        };
        self.selected = Some(position.min(last));
    }

    fn rank_matches(&mut self) {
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

        for name in &self.sessions {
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
        self.selected = selected
            .and_then(|name| ranked.iter().position(|(_, row)| row.name == name))
            .or_else(|| (!ranked.is_empty()).then_some(0));
        self.matches = ranked.into_iter().map(|(_, row)| row).collect();
    }
}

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
