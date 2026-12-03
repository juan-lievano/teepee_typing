//! A book, one line per drill, shown alone. Think time (shown → first key) and typing time are
//! both recoverable from the data. Wrong words are let through (lenient
//! strictness) and the book moves on whatever the line looked like: nothing
//! is practised and nothing is repeated.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::mode::{Followup, Mode, Outcome, Strictness, Target, TargetKind};

pub struct Literature {
    book: String,
    sentences: Arc<Vec<String>>,
    /// Each chapter's first line and heading, in order.
    chapters: Arc<Vec<(usize, String)>>,
    /// Index of the sentence this drill shows.
    start: usize,
}

impl Literature {
    pub fn new(book: String, sentences: Arc<Vec<String>>, chapters: Arc<Vec<(usize, String)>>, start: usize) -> Literature {
        Literature { book, sentences, chapters, start }
    }

    fn from(&self, start: usize) -> Box<dyn Mode> {
        Box::new(Literature::new(self.book.clone(), self.sentences.clone(), self.chapters.clone(), start))
    }
}

impl Mode for Literature {
    fn name(&self) -> &'static str {
        "literature"
    }

    fn title(&self) -> String {
        let chapter = self.chapters.iter().rev().find(|(line, _)| *line <= self.start);
        let chapter = chapter.map(|(_, heading)| format!(" · {heading}")).unwrap_or_default();
        format!("{}{chapter} · line {} of {}", self.book, self.start + 1, self.sentences.len())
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
