use nucleo_matcher::{
    Matcher, Utf32Str,
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

use super::{ControlFactory, ControlImpl};
use crate::event::{Action, Cursor, Event, EventQueue};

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

impl ControlImpl for Picker {
    type Config = Config;

    fn new(_: Config) -> Self {
        Self {
            sessions: Vec::new(),
            query: String::new(),
            matches: Vec::new(),
            selected: None,
        }
    }

    fn update(&mut self, event: Event) {
        match event {
            Event::Prompt(query) => self.query = query,
            Event::Sessions(sessions) => self.sessions = sessions,
            Event::MoveSelection(cursor) => {
                self.move_selection(cursor);
                return;
            }
            Event::Select(op @ (Action::Open | Action::Kill)) => {
                self.submit_selected(op);
                return;
            }
            _ => return,
        }
        self.rank_matches();
    }
}

impl Picker {
    fn submit_selected(&self, op: Action) {
        if let Some(row) = self.selected.and_then(|index| self.matches.get(index)) {
            EventQueue::global().submit(Event::Action {
                op,
                name: row.name.clone(),
            });
        }
    }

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
        picker.update(Event::Sessions(vec![
            "a-long-b".into(),
            "ab".into(),
            "other".into(),
        ]));
        picker.update(Event::Prompt("ab".into()));

        assert_eq!(picker.matches.len(), 2);
        assert_eq!(picker.matches[0].name, "ab");
        assert_eq!(picker.matches[0].indices, [0, 1]);
        assert_eq!(picker.matches[1].indices, [0, 7]);
    }

    #[test]
    fn keeps_selection_across_snapshots_and_clears_it_on_no_match() {
        let mut picker = Picker::new(Config {});
        picker.update(Event::Sessions(vec!["alpha".into(), "beta".into()]));
        picker.update(Event::MoveSelection(Cursor::Absolute(-1)));
        assert_eq!(picker.selected, Some(1));

        picker.update(Event::Sessions(vec!["beta".into(), "alpha".into()]));
        assert_eq!(picker.selected, Some(0));

        picker.update(Event::Prompt("zzz".into()));
        picker.update(Event::MoveSelection(Cursor::Relative(1)));
        assert!(picker.selected.is_none());
        picker.update(Event::Prompt(String::new()));
        assert_eq!(picker.selected, Some(0));
    }
}
