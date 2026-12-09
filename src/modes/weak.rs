//! Sprint's rules on the words of one list that cost the most time in sprints on it, or the most missed there: for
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

/// A try that took longer than this many times the word's median try counts as that long:
/// mending a word takes two or three times a clean try, a lapse of attention more.
pub const SLOW_CAP: f64 = 3.0;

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
    /// The time it costs: what a try takes over what its characters take at the list's pace.
    Lost,
    /// A wrong key landed in it, mended or not.
    Miss,
}

impl By {
    /// As stored in the config.
    pub fn name(self) -> &'static str {
        match self {
            By::Lost => "lost",
            By::Miss => "miss",
        }
    }
}

pub struct Costly {
    /// Place in the list (0 = most frequent).
    pub rank: usize,
    pub word: String,
    /// Its last `LAST_TRIES` tries in sprints.
    pub tries: usize,
    /// The ms a try of it takes over what the characters it scored take at the list's pace.
    pub lost: f64,
    /// Its own wpm over those tries: characters scored over time taken.
    pub wpm: f64,
    steadied: f64,
}

/// Characters a ms to words a minute: 5 characters a word, 60000 ms a minute.
pub const WPM: f64 = 12000.0;

/// The `top` percent of `list` (at least one word) that cost the most time, costliest first, and
/// the list's pace in wpm. `times` is `Store::sprint_word_times`: every word of the list's
/// completed sprints, newest first, the characters it scored and the ms it took. Each word is
/// read on its last `LAST_TRIES` tries, none longer than `SLOW_CAP` times the median of them.
/// The list's pace is the characters scored in all of those over the time they took; what a try
/// loses is its time less the time its characters take at that pace, which is what the sprint
/// would have been shorter by, the characters the same, had the word been typed like any other.
/// A word left wrong scored none, so all of its time is lost, and it is charged the time the
/// whole word takes at that pace on top, as if it had still to be typed: without that, a hard
/// word skipped with one press of the space bar would lose next to nothing, which is true of
/// the sprint's wpm and no reason to call the word learnt. A word is ranked on the mean of
/// that with `PRIOR_TRIES` tries that lost nothing added, so that one slow try does not lead. A
/// word that loses nothing is left out however short the result.
pub fn costliest(list: &WordList, times: &[(String, f64, f64)], top: usize) -> (Vec<Costly>, f64) {
    let mut rank_of: HashMap<&str, usize> = HashMap::new();
    for (i, w) in list.words.iter().enumerate() {
        rank_of.entry(w).or_insert(i);
    }
    let mut seen: HashMap<usize, Vec<(f64, f64)>> = HashMap::new();
    for (word, chars, ms) in times {
        let Some(&rank) = rank_of.get(word.as_str()) else { continue };
        let e = seen.entry(rank).or_default();
        if e.len() < LAST_TRIES {
            e.push((*chars, *ms));
        }
    }
    // (rank, tries, characters, ms, tries left wrong) of each word, its long tries cut down.
    let sums: Vec<(usize, usize, f64, f64, usize)> = seen
        .into_iter()
        .map(|(rank, each)| {
            let mut by_ms: Vec<f64> = each.iter().map(|t| t.1).collect();
            by_ms.sort_by(f64::total_cmp);
            let cap = SLOW_CAP * by_ms[by_ms.len() / 2];
            let (chars, ms) = each.iter().fold((0.0, 0.0), |a, t| (a.0 + t.0, a.1 + t.1.min(cap)));
            (rank, each.len(), chars, ms, each.iter().filter(|t| t.0 == 0.0).count())
        })
        .collect();
    let (all_chars, all_ms) = sums.iter().fold((0.0, 0.0), |a, s| (a.0 + s.2, a.1 + s.3));
    if all_chars <= 0.0 || all_ms <= 0.0 {
        return (Vec::new(), 0.0);
    }
    let pace = all_chars / all_ms;
    let mut out: Vec<Costly> = sums
        .into_iter()
        .map(|(rank, tries, chars, ms, wrong)| {
            let whole = (list.words[rank].chars().count() + 1) as f64; // the word and its space
            let lost = (ms - chars / pace + wrong as f64 * whole / pace) / tries as f64;
            Costly {
                rank,
                word: list.words[rank].clone(),
                tries,
                lost,
                wpm: WPM * chars / ms,
                steadied: lost * tries as f64 / (tries as f64 + PRIOR_TRIES),
            }
        })
        .filter(|c| c.lost > 0.0)
        .collect();
    out.sort_by(|a, b| b.steadied.total_cmp(&a.steadied).then(a.rank.cmp(&b.rank)));
    out.truncate((list.words.len() * top).div_ceil(100).max(1));
    (out, WPM * pace)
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
    /// `pool` is the rank and word of each of `costliest(list, …, top)` or `most_missed(list, …, top)`,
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
        let what = if self.by == By::Miss { "most missed" } else { "costliest" };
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
    fn costliest_goes_by_time_lost_and_not_by_wpm() {
        let l = list(&["fast", "up", "interest", "wrong", "once", "f", "g", "h", "i", "j"]);
        let mut t = Vec::new();
        for _ in 0..LAST_TRIES {
            for w in ["fast", "f", "g", "h"] {
                t.push((w.to_string(), 5.0, 500.0)); // most of what is typed
            }
            t.push(("up".to_string(), 3.0, 450.0)); // the slower by wpm, and the less time over
            t.push(("interest".to_string(), 9.0, 1260.0));
            t.push(("wrong".to_string(), 0.0, 500.0)); // left wrong: all of its time is lost
        }
        t.push(("once".to_string(), 5.0, 900.0)); // one slow try: behind forty of them
        t.push(("zzz".to_string(), 0.0, 9000.0)); // not of the list
        let (c, pace) = costliest(&l, &t, 100);
        assert_eq!(c.iter().map(|c| c.word.as_str()).collect::<Vec<_>>(), ["wrong", "interest", "up", "once"]); // fast loses nothing
        assert!(c[2].wpm < c[1].wpm && c[2].lost < c[1].lost);
        assert_eq!(c[0].tries, LAST_TRIES);
        assert!((c[0].lost - (500.0 + 6.0 * 12000.0 / pace)).abs() < 1e-6); // its time, and the time the word takes
        assert!((85.0..95.0).contains(&pace)); // 32 characters in 4210 ms a round
        assert_eq!(costliest(&l, &t, 1).0.len(), 1);
    }

    #[test]
    fn a_skipped_word_costs_more_than_one_typed_slowly() {
        let l = list(&["skip", "slow", "fast"]);
        let mut t = Vec::new();
        for i in 0..LAST_TRIES {
            t.push(("fast".to_string(), 5.0, 500.0));
            t.push(("slow".to_string(), 5.0, 700.0)); // right, 200 ms slow every time
            // one try in four left with one press of the space bar, the others as fast as any
            t.push(if i % 4 == 0 { ("skip".to_string(), 0.0, 100.0) } else { ("skip".to_string(), 5.0, 500.0) });
        }
        let (c, _) = costliest(&l, &t, 100);
        assert_eq!(c[0].word, "slow");
        assert_eq!(c[1].word, "skip"); // 100 ms and nothing scored: without the charge it would lose nothing
        assert!(c[1].lost > 100.0);
    }

    #[test]
    fn one_long_pause_counts_as_three_tries_at_most() {
        let l = list(&["a", "b"]);
        let mut t = vec![("a".to_string(), 5.0, 3000.0)];
        t.extend((1..LAST_TRIES).map(|_| ("a".to_string(), 5.0, 500.0)));
        t.extend((0..LAST_TRIES).map(|_| ("b".to_string(), 5.0, 400.0)));
        let (c, _) = costliest(&l, &t, 100);
        let n = LAST_TRIES as f64;
        assert_eq!(c[0].word, "a");
        assert_eq!(c[0].wpm.round(), (WPM * 5.0 * n / ((n - 1.0) * 500.0 + 1500.0)).round());
    }

    #[test]
    fn no_word_twice_running() {
        let l = Arc::new(list(&["a", "b"]));
        let pool = Arc::new(vec![(0, "a".to_string()), (1, "b".to_string())]);
        let t = Weak::new(l, pool, By::Miss, 100, 200).targets();
        assert!(t.windows(2).all(|w| w[0].text != w[1].text));
    }
}
