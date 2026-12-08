//! Sprint's rules on the words of one list missed most in sprints on it: for
//! treating what sprint measures. The words are picked once, at launch, from
//! completed sprints alone; a weak drill never counts as a try, since a word
//! that comes up three times a drill among a few others says little about
//! typing it cold.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::mode::{Followup, Mode, Outcome, Strictness, Target, TargetKind};
use crate::words::WordList;

/// A word is judged on its newest tries only, so one that has been mended leaves.
pub const LAST_TRIES: usize = 20;
/// Tries at the list's own miss rate added to every word's, so that one miss
/// in one try does not outrank six in twenty.
pub const PRIOR_TRIES: f64 = 10.0;

/// Sprints in the mean a weak drill is shown against.
pub const SPRINTS: usize = 100;

fn sprint_line(wpms: &[f64]) -> Option<String> {
    if wpms.is_empty() {
        return None;
    }
    let recent = &wpms[..wpms.len().min(SPRINTS)];
    let mean = recent.iter().sum::<f64>() / recent.len() as f64;
    let mut best = wpms.to_vec();
    best.sort_by(|a, b| b.total_cmp(a));
    let best: Vec<String> = best.iter().take(3).map(|w| format!("{w:.0}")).collect();
    Some(format!("sprint μ{} {mean:.0} · best {}", recent.len(), best.join(", ")))
}

pub struct Missed {
    /// Place in the list (0 = most frequent).
    pub rank: usize,
    pub word: String,
    /// Of its last `LAST_TRIES` tries in sprints, and how many had a wrong key.
    pub tries: usize,
    pub misses: usize,
    pub rate: f64,
}

/// The `top` percent of `list` (at least one word) missed most, worst first.
/// `tries` is every word reached in the list's completed sprints, newest
/// first, and whether a wrong key landed in it, mended or not. A word never
/// missed in its last tries is left out however short the result.
pub fn most_missed(list: &WordList, tries: &[(String, bool)], top: usize) -> Vec<Missed> {
    let mut rank_of: HashMap<&str, usize> = HashMap::new();
    for (i, w) in list.words.iter().enumerate() {
        rank_of.entry(w).or_insert(i);
    }
    let mut seen: HashMap<usize, (usize, usize)> = HashMap::new();
    let (mut all, mut all_missed) = (0usize, 0usize);
    for (word, miss) in tries {
        let Some(&rank) = rank_of.get(word.as_str()) else { continue };
        all += 1;
        all_missed += *miss as usize;
        let e = seen.entry(rank).or_default();
        if e.0 < LAST_TRIES {
            e.0 += 1;
            e.1 += *miss as usize;
        }
    }
    let usual = if all == 0 { 0.0 } else { all_missed as f64 / all as f64 };
    let mut out: Vec<Missed> = seen
        .into_iter()
        .filter(|(_, (_, misses))| *misses > 0)
        .map(|(rank, (tries, misses))| Missed {
            rank,
            word: list.words[rank].clone(),
            tries,
            misses,
            rate: (misses as f64 + PRIOR_TRIES * usual) / (tries as f64 + PRIOR_TRIES),
        })
        .collect();
    out.sort_by(|a, b| b.rate.total_cmp(&a.rate).then(a.rank.cmp(&b.rank)));
    out.truncate((list.words.len() * top).div_ceil(100).max(1));
    out
}

pub struct Weak {
    list: Arc<WordList>,
    pool: Arc<Vec<Missed>>,
    top: usize,
    words: usize,
    /// What to measure a weak drill against, shown under its result.
    sprints: Option<Arc<str>>,
}

impl Weak {
    /// `pool` is `most_missed(list, …, top)` and has at least one word.
    pub fn new(list: Arc<WordList>, pool: Arc<Vec<Missed>>, top: usize, words: usize) -> Weak {
        Weak { list, pool, top, words, sprints: None }
    }

    /// `wpms` is the wpm of the list's completed sprints, newest first: their
    /// mean over the last `SPRINTS` and their three best go under each result.
    pub fn against(mut self, wpms: &[f64]) -> Weak {
        self.sprints = sprint_line(wpms).map(Arc::from);
        self
    }
}

impl Mode for Weak {
    fn name(&self) -> &'static str {
        "weak"
    }

    fn title(&self) -> String {
        format!("weak · {} · {} most missed · {} words", self.list.name, self.pool.len(), self.words)
    }

    fn config(&self) -> Value {
        json!({ "list": self.list.name, "words": self.words, "top": self.top, "by": "miss" })
    }

    fn targets(&mut self) -> Vec<Target> {
        let n = self.pool.len();
        let mut last = n;
        (0..self.words)
            .map(|_| {
                // Never the same word twice running, when there is another.
                let mut i = rand::random_range(0..n);
                while n > 1 && i == last {
                    i = rand::random_range(0..n);
                }
                last = i;
                let m = &self.pool[i];
                Target {
                    text: m.word.clone(),
                    kind: TargetKind::Word,
                    source_ref: Some(format!("{}#{}", self.list.name, m.rank)),
                    label: None,
                    breaks: vec![],
                }
            })
            .collect()
    }

    fn strictness(&self) -> Strictness {
        Strictness::Lenient
    }

    fn footnote(&self) -> Option<String> {
        self.sprints.as_deref().map(String::from)
    }

    fn after(&self, outcome: &Outcome) -> Vec<Followup> {
        match outcome {
            Outcome::Aborted => vec![],
            _ => vec![Followup {
                mode: Box::new(Weak { sprints: self.sprints.clone(), ..Weak::new(self.list.clone(), self.pool.clone(), self.top, self.words) }),
                child: false,
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &[&str]) -> WordList {
        WordList { name: "test", words: words.iter().map(|w| w.to_string()).collect(), keep_case: false }
    }

    fn tries(spec: &[(&str, usize, usize)]) -> Vec<(String, bool)> {
        // (word, tries, misses), the misses being the newest tries
        spec.iter().flat_map(|(w, n, m)| (0..*n).map(move |i| (w.to_string(), i < *m))).collect()
    }

    #[test]
    fn worst_first_and_a_lone_miss_does_not_lead() {
        let l = list(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
        let t = tries(&[("a", 20, 6), ("b", 1, 1), ("c", 20, 0), ("d", 20, 2)]);
        let m = most_missed(&l, &t, 100);
        assert_eq!(m.iter().map(|m| m.word.as_str()).collect::<Vec<_>>(), ["a", "b", "d"]); // c was never missed
        assert_eq!((m[0].tries, m[0].misses), (20, 6));
    }

    #[test]
    fn the_share_is_of_the_list_and_at_least_one_word() {
        let l = list(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
        let t = tries(&[("a", 5, 1), ("b", 5, 2), ("c", 5, 3)]);
        assert_eq!(most_missed(&l, &t, 20).iter().map(|m| m.word.as_str()).collect::<Vec<_>>(), ["c", "b"]);
        assert_eq!(most_missed(&l, &t, 1).len(), 1);
    }

    #[test]
    fn only_the_newest_tries_count_and_other_words_are_ignored() {
        let l = list(&["a", "b"]);
        // a: 20 clean tries since its 5 misses; b: missed lately
        let mut t = tries(&[("a", 20, 0), ("b", 3, 1), ("zzz", 4, 4)]);
        t.extend(tries(&[("a", 5, 5)]));
        let m = most_missed(&l, &t, 100);
        assert_eq!(m.iter().map(|m| m.word.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn the_sprint_line_is_the_newest_hundred_and_the_best_of_all() {
        let mut wpms = vec![90.0; 100];
        wpms.push(130.0); // the oldest: outside the mean, still the best
        assert_eq!(sprint_line(&wpms).unwrap(), "sprint μ100 90 · best 130, 90, 90");
        assert_eq!(sprint_line(&[80.0, 100.0]).unwrap(), "sprint μ2 90 · best 100, 80");
        assert_eq!(sprint_line(&[]), None);
    }

    #[test]
    fn no_word_twice_running() {
        let l = Arc::new(list(&["a", "b"]));
        let pool = Arc::new(most_missed(&l, &tries(&[("a", 2, 1), ("b", 2, 1)]), 100));
        let t = Weak::new(l, pool, 100, 200).targets();
        assert!(t.windows(2).all(|w| w[0].text != w[1].text));
    }
}
