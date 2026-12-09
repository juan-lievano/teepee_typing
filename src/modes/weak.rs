//! Sprint's rules on the words of one list typed slowest in sprints on it, or the most missed there: for
//! treating what sprint measures. The words are picked once, at launch, from
//! completed sprints alone; a weak drill never counts as a try, since a word
//! that comes up three times a drill among a few others says little about
//! typing it cold.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::mode::{Followup, Mode, Outcome, Strictness, Target, TargetKind};
use crate::words::WordList;

/// A word is judged on its newest tries only, so one that has been mended leaves. On 20 a list of
/// 20 words was half chance: made twice from two halves of the same tries, 9 of them came up in both; on 40, 14 to 16.
pub const LAST_TRIES: usize = 40;
/// Tries at the list's own miss rate added to every word's, so that one miss
/// in one try does not outrank six in twenty.
pub const PRIOR_TRIES: f64 = 10.0;

/// Sprints in the mean a weak drill is shown against.
pub const SPRINTS: usize = 100;

fn sprint_line(scores: &[(f64, f64)]) -> Option<String> {
    if scores.is_empty() {
        return None;
    }
    let recent = &scores[..scores.len().min(SPRINTS)];
    let n = recent.len() as f64;
    let (mean, acc) = (recent.iter().map(|s| s.0).sum::<f64>() / n, recent.iter().map(|s| s.1).sum::<f64>() / n);
    let mut best: Vec<f64> = scores.iter().map(|s| s.0).collect();
    best.sort_by(|a, b| b.total_cmp(a));
    let best: Vec<String> = best.iter().take(3).map(|w| format!("{w:.0}")).collect();
    Some(format!("sprint μ{} {mean:.0} · {acc:.0}% · best {}", recent.len(), best.join(", ")))
}

/// What makes a word weak.
#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum By {
    /// The wpm it is typed at, a try left wrong or skipped counting as 0.
    Wpm,
    /// A wrong key landed in it, mended or not.
    Miss,
}

impl By {
    /// As stored in the config.
    pub fn name(self) -> &'static str {
        match self {
            By::Wpm => "wpm",
            By::Miss => "miss",
        }
    }
}

pub struct Slow {
    /// Place in the list (0 = most frequent).
    pub rank: usize,
    pub word: String,
    /// Its last `LAST_TRIES` tries in sprints, and how many of them were left wrong or skipped.
    pub tries: usize,
    pub wrong: usize,
    /// The mean of the wpm of each of those tries.
    pub wpm: f64,
    steadied: f64,
}

/// Characters a ms to words a minute: 5 characters a word, 60000 ms a minute.
pub const WPM: f64 = 12000.0;

/// The `top` percent of `list` (at least one word) typed slowest, slowest first. `times` is
/// `Store::sprint_word_times`: every word of the list's completed sprints, newest first, the
/// characters it scored and the ms it took. A try's wpm is its characters over its time, so 0
/// for a word left wrong or skipped, however quickly; a word's is the mean of that over its
/// last `LAST_TRIES` tries. A mean of the tries and not their characters over their time: a
/// word skipped with one press of the space bar adds next to no time, and must still count as
/// a whole try that came to nothing. A long pause can take a try no lower than 0, so none is
/// cut out. A word is ranked with `PRIOR_TRIES` tries at the mean of every try added, so that
/// one slow try does not lead; a word no slower than that mean is left out however short the
/// result.
pub fn slowest(list: &WordList, times: &[(String, f64, f64)], top: usize) -> Vec<Slow> {
    let mut rank_of: HashMap<&str, usize> = HashMap::new();
    for (i, w) in list.words.iter().enumerate() {
        rank_of.entry(w).or_insert(i);
    }
    // Per word: tries, those left wrong, the sum of their wpm.
    let mut seen: HashMap<usize, (usize, usize, f64)> = HashMap::new();
    for (word, chars, ms) in times {
        let Some(&rank) = rank_of.get(word.as_str()) else { continue };
        let e = seen.entry(rank).or_default();
        if e.0 < LAST_TRIES && *ms > 0.0 {
            e.0 += 1;
            e.1 += (*chars == 0.0) as usize;
            e.2 += WPM * chars / ms;
        }
    }
    let (all, sum) = seen.values().fold((0usize, 0.0), |a, e| (a.0 + e.0, a.1 + e.2));
    if all == 0 {
        return Vec::new();
    }
    let usual = sum / all as f64;
    let mut out: Vec<Slow> = seen
        .into_iter()
        .map(|(rank, (tries, wrong, sum))| Slow {
            rank,
            word: list.words[rank].clone(),
            tries,
            wrong,
            wpm: sum / tries as f64,
            steadied: (sum + PRIOR_TRIES * usual) / (tries as f64 + PRIOR_TRIES),
        })
        .filter(|s| s.steadied < usual)
        .collect();
    out.sort_by(|a, b| a.steadied.total_cmp(&b.steadied).then(a.rank.cmp(&b.rank)));
    out.truncate((list.words.len() * top).div_ceil(100).max(1));
    out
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
    /// The words drilled, each with its place in the list.
    pool: Arc<Vec<(usize, String)>>,
    by: By,
    top: usize,
    words: usize,
    /// What to measure a weak drill against, shown under its result.
    sprints: Option<Arc<str>>,
}

impl Weak {
    /// `pool` is the rank and word of each of `slowest(list, …, top)` or `most_missed(list, …, top)`,
    /// whichever `by` says, and has at least one word.
    pub fn new(list: Arc<WordList>, pool: Arc<Vec<(usize, String)>>, by: By, top: usize, words: usize) -> Weak {
        Weak { list, pool, by, top, words, sprints: None }
    }

    /// `scores` is the wpm and accuracy of the list's completed sprints, newest first: the
    /// mean of each over the last `SPRINTS` and the three best wpm go under each result.
    pub fn against(mut self, scores: &[(f64, f64)]) -> Weak {
        self.sprints = sprint_line(scores).map(Arc::from);
        self
    }
}

impl Mode for Weak {
    fn name(&self) -> &'static str {
        "weak"
    }

    fn title(&self) -> String {
        let what = if self.by == By::Miss { "most missed" } else { "slowest" };
        format!("weak · {} · {} {what} · {} words", self.list.name, self.pool.len(), self.words)
    }

    fn config(&self) -> Value {
        json!({ "list": self.list.name, "words": self.words, "top": self.top, "by": self.by.name() })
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
                let (rank, word) = &self.pool[i];
                Target {
                    text: word.clone(),
                    kind: TargetKind::Word,
                    source_ref: Some(format!("{}#{}", self.list.name, rank)),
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
                mode: Box::new(Weak { sprints: self.sprints.clone(), ..Weak::new(self.list.clone(), self.pool.clone(), self.by, self.top, self.words) }),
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
        // a: LAST_TRIES clean tries since its 5 misses; b: missed lately
        let mut t = tries(&[("a", LAST_TRIES, 0), ("b", 3, 1), ("zzz", 4, 4)]);
        t.extend(tries(&[("a", 5, 5)]));
        let m = most_missed(&l, &t, 100);
        assert_eq!(m.iter().map(|m| m.word.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn the_sprint_line_is_the_newest_hundred_and_the_best_of_all() {
        let mut scores = vec![(90.0, 96.0); 100];
        scores.push((130.0, 50.0)); // the oldest: outside the means, still the best
        assert_eq!(sprint_line(&scores).unwrap(), "sprint μ100 90 · 96% · best 130, 90, 90");
        assert_eq!(sprint_line(&[(80.0, 94.0), (100.0, 98.0)]).unwrap(), "sprint μ2 90 · 96% · best 100, 80");
        assert_eq!(sprint_line(&[]), None);
    }

    #[test]
    fn slowest_is_the_mean_wpm_of_the_tries_and_a_try_left_wrong_is_0() {
        let l = list(&["fast", "slow", "skip", "once", "e", "f", "g", "h", "i", "j"]);
        let mut t = Vec::new();
        for i in 0..LAST_TRIES {
            t.push(("fast".to_string(), 5.0, 500.0)); // 120 wpm
            t.push(("slow".to_string(), 5.0, 750.0)); // 80 wpm
            // as fast as any, but one try in two left with one press of the space bar: 60 wpm
            t.push(if i % 2 == 0 { ("skip".to_string(), 0.0, 50.0) } else { ("skip".to_string(), 5.0, 500.0) });
        }
        t.push(("once".to_string(), 5.0, 1200.0)); // one try at 50 wpm: behind forty at 80
        t.push(("zzz".to_string(), 0.0, 9000.0)); // not of the list
        let s = slowest(&l, &t, 100);
        assert_eq!(s.iter().map(|s| s.word.as_str()).collect::<Vec<_>>(), ["skip", "slow", "once"]); // fast is no slower than the list
        assert_eq!((s[0].tries, s[0].wrong, s[0].wpm.round()), (LAST_TRIES, LAST_TRIES / 2, 60.0));
        assert_eq!(s[1].wpm.round(), 80.0);
        assert_eq!(slowest(&l, &t, 1).len(), 1);
    }

    #[test]
    fn only_the_newest_tries_of_a_word_are_timed() {
        let l = list(&["a", "b"]);
        let mut t: Vec<_> = (0..LAST_TRIES).map(|_| ("a".to_string(), 5.0, 500.0)).collect();
        t.extend((0..LAST_TRIES).map(|_| ("b".to_string(), 5.0, 600.0)));
        t.extend((0..LAST_TRIES).map(|_| ("a".to_string(), 0.0, 500.0))); // older: a was left wrong every time
        let s = slowest(&l, &t, 100);
        assert_eq!(s.iter().map(|s| s.word.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn no_word_twice_running() {
        let l = Arc::new(list(&["a", "b"]));
        let pool = Arc::new(vec![(0, "a".to_string()), (1, "b".to_string())]);
        let t = Weak::new(l, pool, By::Miss, 100, 200).targets();
        assert!(t.windows(2).all(|w| w[0].text != w[1].text));
    }
}
