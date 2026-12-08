//! A book, one line per drill, shown alone. A play's line carries its speaker, shown above it
//! and not typed, and is laid out in the rows of its verse. Think time (shown → first key) and typing time are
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

    /// Every line of the book is measured against the others.
    fn category(&self) -> Value {
        json!({ "book": self.book })
    }

    fn targets(&mut self) -> Vec<Target> {
        // A line of the book file with tabs in it is a label (may be empty)
        // and then the rows it is shown as; one without is all text.
        let line = &self.sentences[self.start];
        let (label, rows) = line.split_once('\t').unwrap_or(("", line));
        let mut breaks = Vec::new();
        let mut at = 0;
        for row in rows.split('\t') {
            at += row.chars().count();
            breaks.push(at);   // the space after this row
            at += 1;
        }
        breaks.pop();          // the last row ends the text
        vec![Target {
            text: rows.replace('\t', " "),
            kind: TargetKind::Sentence,
            source_ref: Some(format!("{}#{}", self.book, self.start)),
            label: (!label.is_empty()).then(|| label.to_string()),
            breaks,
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
