//! A book, one line per drill, with the lines after it faint underneath so
//! the eyes can run ahead. Think time (shown → first key) and typing time are
//! both recoverable from the data. Wrong words are let through (lenient
//! strictness) and the book moves on whatever the line looked like: nothing
//! is practised and nothing is repeated.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::mode::{Followup, Mode, Outcome, Strictness, Target, TargetKind};

/// Lines after the current one shown faint under it.
const AHEAD: usize = 2;

pub struct Literature {
    book: String,
    sentences: Arc<Vec<String>>,
    /// Index of the sentence this drill shows.
    start: usize,
}

impl Literature {
    pub fn new(book: String, sentences: Arc<Vec<String>>, start: usize) -> Literature {
        Literature { book, sentences, start }
    }

    fn from(&self, start: usize) -> Box<dyn Mode> {
        Box::new(Literature::new(self.book.clone(), self.sentences.clone(), start))
    }
}

impl Mode for Literature {
    fn name(&self) -> &'static str {
        "literature"
    }

    fn title(&self) -> String {
        format!("{} · line {} of {}", self.book, self.start + 1, self.sentences.len())
    }

    fn config(&self) -> Value {
        json!({ "book": self.book, "start": self.start })
    }

    fn targets(&mut self) -> Vec<Target> {
        vec![Target {
            text: self.sentences[self.start].clone(),
            kind: TargetKind::Sentence,
            source_ref: Some(format!("{}#{}", self.book, self.start)),
        }]
    }

    fn strictness(&self) -> Strictness {
        Strictness::Lenient
    }

    fn upcoming(&self) -> Vec<String> {
        self.sentences.iter().skip(self.start + 1).take(AHEAD).cloned().collect()
    }

    fn flows(&self) -> bool {
        true
    }

    fn after(&self, outcome: &Outcome) -> Vec<Followup> {
        let next = match outcome {
            Outcome::Completed { .. } => self.start + 1,
            // Pause mid-line: the same line again.
            Outcome::Afk => self.start,
            Outcome::Failed { .. } | Outcome::Aborted => return vec![],
        };
        if next < self.sentences.len() { vec![Followup { mode: self.from(next), child: false }] } else { vec![] }
    }
}
