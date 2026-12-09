//! SQLite storage. Three tables, one view. Keystrokes are the primary record;
//! `drill_summary` derives WPM and accuracy from them.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::mode::{Outcome, Target};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS drills (
  id            INTEGER PRIMARY KEY,
  mode          TEXT    NOT NULL,
  parent_drill  INTEGER REFERENCES drills(id),
  started_at_ms INTEGER NOT NULL,          -- wall clock, unix milliseconds
  ended_at_ns   INTEGER,                   -- monotonic ns since drill start
  outcome       TEXT,                      -- completed | failed | aborted
  failed_word   TEXT,                      -- the word that ended a failed drill
  config        TEXT    NOT NULL,          -- JSON, mode-specific
  tags          TEXT    NOT NULL DEFAULT '[]', -- JSON array, e.g. ["voyager"]
  git_commit    TEXT                       -- commit the binary was built from; +dirty if the code differed from it; NULL before this column
);

CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS targets (
  drill_id        INTEGER NOT NULL REFERENCES drills(id),
  idx             INTEGER NOT NULL,
  text            TEXT    NOT NULL,
  kind            TEXT    NOT NULL,        -- word | sentence
  source_ref      TEXT,                    -- e.g. english_10k#412, pride#1037
  shown_at_ns     INTEGER NOT NULL,        -- when it appeared on screen
  completed_at_ns INTEGER,
  PRIMARY KEY (drill_id, idx)
);

-- One row per word list or book, keyed by the part of targets.source_ref
-- before '#'. Word lists are seeded here; a book is registered by `teepee lit`
-- from its <name>.json sidecar written by teepee-book.
CREATE TABLE IF NOT EXISTS sources (
  name   TEXT PRIMARY KEY,                -- english_10k, pride, quijote
  kind   TEXT NOT NULL,                   -- wordlist | book
  lang   TEXT,                            -- ISO 639-1 (en, es); NULL when unknown
  title  TEXT,
  origin TEXT                             -- monkeytype, gutenberg:2000, a file name
);

CREATE TABLE IF NOT EXISTS keystrokes (
  drill_id   INTEGER NOT NULL REFERENCES drills(id),
  seq        INTEGER NOT NULL,
  t_ns       INTEGER NOT NULL,             -- monotonic ns since drill start
  target_idx INTEGER NOT NULL,
  pos        INTEGER NOT NULL,             -- index into the target's expected sequence
  expected   TEXT,                         -- NULL when typing past the end
  typed      TEXT,                         -- the key; NULL for backspace; a name like ctrl+x for modified/other
  kind       TEXT    NOT NULL,             -- char | backspace | ignored (settle) | modified (ctrl/alt+key) | other (enter, tab, ...)
  correct    INTEGER,                      -- 1 if the kernel accepted the key as progress; the key that ends a failed drill is 0; NULL for backspace
  PRIMARY KEY (drill_id, seq)
);
CREATE INDEX IF NOT EXISTS keystrokes_by_target ON keystrokes(drill_id, target_idx);
"#;

/// Derived per-drill numbers. Recreated on every open so the definition in
/// the binary is the one in the file. WPM and accuracy are NULL for drills
/// shorter than MIN_CHARS characters: two keys in 4 ms is not a speed.
///
/// Monkeytype's definitions. Accuracy counts every character keystroke. WPM
/// counts the characters of words that ended up right, the space after each
/// included, and nothing for a word that ended up wrong. A keystroke stands
/// until a later key lands at or before its position (a backspace, or the
/// character typed in its place); a word is right when no wrong key stands
/// in it, and is then worth its standing keys, so a word still being typed
/// when the drill ended is worth what was typed. The same rule is in
/// teepee-stats.
const SUMMARY_VIEW: &str = r#"
DROP VIEW IF EXISTS drill_summary;
CREATE VIEW drill_summary AS
WITH SCORING
SELECT d.id, d.mode, d.parent_drill, d.started_at_ms, d.outcome,
       COALESCE(s.chars_typed, 0)   AS chars_typed,
       COALESCE(s.chars_correct, 0) AS chars_correct,
       COALESCE(c.chars_scored, 0)  AS chars_scored,
       COALESCE(c.words_wrong, 0)   AS words_wrong,
       s.span_ns / 1e9              AS typing_secs,
       CASE WHEN s.chars_typed >= MIN_CHARS AND s.span_ns > 0 THEN
         c.chars_scored / 5.0 / (s.span_ns / 60e9) END                     AS wpm,
       CASE WHEN s.chars_typed >= MIN_CHARS THEN
         100.0 * s.chars_correct / s.chars_typed END                       AS accuracy
FROM drills d LEFT JOIN s ON s.drill_id = d.id LEFT JOIN c ON c.drill_id = d.id;
"#;

/// The reckoning itself, shared by `drill_summary` and `category_scores` so
/// the two cannot drift apart: per drill, `s` (keys typed, time) and `c`
/// (characters scored, words wrong), over the keystrokes in KEYS.
const SCORING: &str = r#"k AS (
  SELECT k.drill_id, k.target_idx, k.kind, k.correct, k.t_ns, k.pos,
         length(substr(t.text, 1, k.pos)) - length(replace(substr(t.text, 1, k.pos), ' ', '')) AS word,
         MIN(k.pos) OVER (PARTITION BY k.drill_id, k.target_idx ORDER BY k.seq
                          ROWS BETWEEN 1 FOLLOWING AND UNBOUNDED FOLLOWING) AS later_pos
  FROM KEYS JOIN targets t ON t.drill_id = k.drill_id AND t.idx = k.target_idx
  WHERE k.kind IN ('char', 'backspace')
),
w AS (
  SELECT drill_id, target_idx, word,
         COALESCE(SUM(correct) FILTER (WHERE kind = 'char' AND (later_pos IS NULL OR later_pos > pos)), 0) AS standing_right,
         COUNT(*) FILTER (WHERE kind = 'char' AND correct = 0 AND (later_pos IS NULL OR later_pos > pos)) AS standing_wrong
  FROM k GROUP BY drill_id, target_idx, word
),
s AS (
  SELECT k.drill_id,
         COUNT(*) FILTER (WHERE kind = 'char')                                     AS chars_typed,
         COALESCE(SUM(correct) FILTER (WHERE kind = 'char'), 0)                    AS chars_correct,
         MAX(t_ns) FILTER (WHERE kind = 'char') - MIN(t_ns) FILTER (WHERE kind = 'char') AS span_ns
  FROM k GROUP BY k.drill_id
),
c AS (
  SELECT drill_id,
         SUM(CASE WHEN standing_wrong = 0 THEN standing_right ELSE 0 END) AS chars_scored,
         COUNT(*) FILTER (WHERE standing_wrong > 0)                      AS words_wrong
  FROM w GROUP BY drill_id
)"#;

/// `sql` with SCORING written out over the keystrokes `keys` (a FROM item
/// that names them `k`), and MIN_CHARS filled in.
fn scored(sql: &str, keys: &str) -> String {
    sql.replace("SCORING", &SCORING.replace("KEYS", keys)).replace("MIN_CHARS", &MIN_CHARS.to_string())
}

/// Only the keystrokes of the completed drills with drill ?1's mode and `no_backspace`
/// whose config has every key of the object ?2 at its value there.
const CATEGORY_SCORES: &str = r#"
WITH ids AS (
  SELECT d.id FROM drills d JOIN drills me ON me.id = ?1
  WHERE d.mode = me.mode AND d.outcome = 'completed'
    AND json_extract(d.config, '$.no_backspace') IS json_extract(me.config, '$.no_backspace')
    AND NOT EXISTS (SELECT 1 FROM json_each(?2) c WHERE json_extract(d.config, '$.' || c.key) IS NOT c.value)
),
SCORING
SELECT s.drill_id, c.chars_scored / 5.0 / (s.span_ns / 60e9) AS wpm, 100.0 * s.chars_correct / s.chars_typed
FROM s JOIN c USING (drill_id)
WHERE s.chars_typed >= MIN_CHARS AND s.span_ns > 0 ORDER BY wpm DESC;
"#;

/// Only the keystrokes of the completed sprints on list ?1.
const SPRINT_SCORES: &str = r#"
WITH ids AS (
  SELECT d.id FROM drills d
  WHERE d.mode = 'sprint' AND d.outcome = 'completed' AND json_extract(d.config, '$.list') = ?1
),
SCORING
SELECT c.chars_scored / 5.0 / (s.span_ns / 60e9) AS wpm, 100.0 * s.chars_correct / s.chars_typed
FROM s JOIN c USING (drill_id)
WHERE s.chars_typed >= MIN_CHARS AND s.span_ns > 0 ORDER BY s.drill_id DESC;
"#;

/// One row per word of the completed sprints on list ?1 but each drill's first, newest first:
/// its text, the characters it scored and the ms from the last key of the word before it
/// to its own last key (see `Store::sprint_word_times`).
const SPRINT_WORD_TIMES: &str = r#"
WITH ids AS (
  SELECT d.id FROM drills d
  WHERE d.mode = 'sprint' AND d.outcome = 'completed' AND json_extract(d.config, '$.list') = ?1
),
SCORING,
e AS (SELECT drill_id, target_idx, MAX(t_ns) AS last_t FROM k GROUP BY drill_id, target_idx),
x AS (SELECT drill_id, target_idx, last_t, LAG(last_t) OVER (PARTITION BY drill_id ORDER BY target_idx) AS prev_t FROM e),
g AS (
  SELECT drill_id, target_idx,
         SUM(CASE WHEN standing_wrong = 0 THEN standing_right ELSE 0 END) AS scored
  FROM w GROUP BY drill_id, target_idx
)
SELECT t.text, g.scored, (x.last_t - x.prev_t) / 1e6
FROM x JOIN g USING (drill_id, target_idx) JOIN targets t ON t.drill_id = x.drill_id AND t.idx = x.target_idx
WHERE x.last_t > x.prev_t
ORDER BY x.drill_id DESC, x.target_idx DESC;
"#;

/// A drill with fewer character keystrokes than this gets no WPM or
/// accuracy (its keystrokes and outcome still count). teepee-stats applies
/// the same number.
pub const MIN_CHARS: usize = 10;

/// The commit this binary was built from (see `build.rs`), stored on every
/// drill; None outside a git checkout.
pub const COMMIT: Option<&str> = match env!("TEEPEE_COMMIT") {
    c if c.is_empty() => None,
    c => Some(c),
};

/// Columns added after the first release; each is applied once.
fn migrate(conn: &Connection) -> Result<()> {
    let has_failed_word = conn
        .prepare("SELECT 1 FROM pragma_table_info('drills') WHERE name = 'failed_word'")?
        .exists([])?;
    if !has_failed_word {
        conn.execute_batch("ALTER TABLE drills ADD COLUMN failed_word TEXT;")?;
    }
    let has_tags = conn
        .prepare("SELECT 1 FROM pragma_table_info('drills') WHERE name = 'tags'")?
        .exists([])?;
    if !has_tags {
        conn.execute_batch("ALTER TABLE drills ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';")?;
    }
    let has_commit = conn
        .prepare("SELECT 1 FROM pragma_table_info('drills') WHERE name = 'git_commit'")?
        .exists([])?;
    if !has_commit {
        conn.execute_batch("ALTER TABLE drills ADD COLUMN git_commit TEXT;")?;
    }
    for list in crate::words::LIST_NAMES {
        let name = crate::words::full_name(list);
        let origin = crate::words::origin(name);
        let title = if origin == "monkeytype" { format!("Monkeytype {}", name.replace('_', " ")) } else { name.replace('_', " ") };
        conn.execute(
            "INSERT OR IGNORE INTO sources (name, kind, lang, title, origin) VALUES (?1, 'wordlist', 'en', ?2, ?3)",
            params![name, title, origin],
        )?;
    }
    Ok(())
}

pub struct KeyRow {
    pub seq: i64,
    pub t_ns: i64,
    pub target_idx: i64,
    pub pos: i64,
    pub expected: Option<char>,
    pub typed: Option<char>,
    /// For non-character keys: the key's name, stored in the `typed` column.
    pub typed_name: Option<String>,
    pub kind: &'static str,
    pub correct: Option<bool>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;",
        )?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(&scored(SUMMARY_VIEW, "keystrokes k"))?;
        migrate(&conn)?;
        Ok(Store { conn })
    }

    pub fn begin_drill(
        &self,
        mode: &str,
        parent: Option<i64>,
        config: &Value,
        tags: &[String],
    ) -> Result<i64> {
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
        self.conn.execute(
            "INSERT INTO drills (mode, parent_drill, started_at_ms, config, tags, git_commit)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![mode, parent, now_ms, config.to_string(), Value::from(tags).to_string(), COMMIT],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Config of the newest drill of `mode`, whatever its outcome: a drill's row is written when
    /// its text appears (and dropped only if quit before a letter), so this is what the mode was
    /// last launched with. None when the mode
    /// has no drill yet or the config does not parse.
    pub fn last_config(&self, mode: &str) -> Result<Option<Value>> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT config FROM drills WHERE mode = ?1 ORDER BY id DESC LIMIT 1", params![mode], |r| r.get(0))
            .optional()?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }

    /// The id, wpm and accuracy (percent of character keys accepted) of every completed drill of `drill`'s mode in its `category` (`Mode::category`;
    /// itself included), fastest first: `drill_summary`'s reckoning (SCORING) on those drills'
    /// keystrokes alone, which is what keeps it quick.
    pub fn category_scores(&self, drill: i64, category: &Value) -> Result<Vec<(i64, f64, f64)>> {
        let mut q = self.conn.prepare_cached(&scored(CATEGORY_SCORES, "ids JOIN keystrokes k ON k.drill_id = ids.id"))?;
        let rows = q.query_map(params![drill, category.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The mode of the newest drill that is not a practice rep, which belongs to the drill that spawned it.
    pub fn last_mode(&self) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT mode FROM drills WHERE mode <> 'practice' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))
            .optional()?)
    }

    /// Every word reached in the completed sprints on `list` (its stored name), newest first, and
    /// whether a wrong key landed in it, mended or not: stats' `slip`.
    pub fn sprint_tries(&self, list: &str) -> Result<Vec<(String, bool)>> {
        let mut q = self.conn.prepare(
            "SELECT t.text, EXISTS (SELECT 1 FROM keystrokes k WHERE k.drill_id = t.drill_id AND k.target_idx = t.idx
                                    AND k.kind = 'char' AND k.correct = 0)
             FROM drills d JOIN targets t ON t.drill_id = d.id
             WHERE d.mode = 'sprint' AND d.outcome = 'completed' AND json_extract(d.config, '$.list') = ?1
             ORDER BY d.id DESC, t.idx DESC",
        )?;
        let rows = q.query_map(params![list], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every word of the completed sprints on `list` (its stored name) but each drill's first,
    /// newest first: the characters it scored (wpm's reckoning: its standing keys, its space
    /// among them, and none when it was left wrong) and the ms it took, from the last key of
    /// the word before it to its own last key. Wrong keys, deletions and a trip back to mend
    /// it are all inside that time; both ends are a space, so what the keyboard's tap-hold
    /// adds to a key's report cancels, as far as it is the same at each space.
    pub fn sprint_word_times(&self, list: &str) -> Result<Vec<(String, f64, f64)>> {
        let mut q = self.conn.prepare(&scored(SPRINT_WORD_TIMES, "ids JOIN keystrokes k ON k.drill_id = ids.id"))?;
        let rows = q.query_map(params![list], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The wpm and accuracy of every completed sprint on `list` (its stored name), whatever its length, newest first.
    pub fn sprint_scores(&self, list: &str) -> Result<Vec<(f64, f64)>> {
        let mut q = self.conn.prepare(&scored(SPRINT_SCORES, "ids JOIN keystrokes k ON k.drill_id = ids.id"))?;
        let rows = q.query_map(params![list], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Stored names of the lists with a completed sprint, most sprinted first.
    pub fn sprinted_lists(&self) -> Result<Vec<String>> {
        let mut q = self.conn.prepare(
            "SELECT json_extract(config, '$.list') l FROM drills WHERE mode = 'sprint' AND outcome = 'completed'
             AND l IS NOT NULL GROUP BY l ORDER BY count(*) DESC",
        )?;
        let rows = q.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn end_drill(&self, drill: i64, outcome: &Outcome, ended_at_ns: i64) -> Result<()> {
        let failed_word = match outcome {
            Outcome::Failed { word, .. } => Some(word.as_str()),
            _ => None,
        };
        self.conn.execute(
            "UPDATE drills SET outcome = ?2, ended_at_ns = ?3, failed_word = ?4 WHERE id = ?1",
            params![drill, outcome.as_str(), ended_at_ns, failed_word],
        )?;
        Ok(())
    }

    /// Remove a drill and everything recorded under it.
    pub fn discard_drill(&self, drill: i64) -> Result<()> {
        for table in ["keystrokes", "targets"] {
            self.conn.execute(&format!("DELETE FROM {table} WHERE drill_id = ?1"), params![drill])?;
        }
        self.conn.execute("DELETE FROM drills WHERE id = ?1", params![drill])?;
        Ok(())
    }

    pub fn add_target(&self, drill: i64, idx: usize, t: &Target, shown_at_ns: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO targets (drill_id, idx, text, kind, source_ref, shown_at_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![drill, idx as i64, t.text, t.kind.as_str(), t.source_ref, shown_at_ns],
        )?;
        Ok(())
    }

    pub fn complete_target(&self, drill: i64, idx: usize, completed_at_ns: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE targets SET completed_at_ns = ?3 WHERE drill_id = ?1 AND idx = ?2",
            params![drill, idx as i64, completed_at_ns],
        )?;
        Ok(())
    }

    /// A backspace went back into a finished word target: it will complete
    /// again, and its completion time is the later one.
    pub fn uncomplete_target(&self, drill: i64, idx: usize) -> Result<()> {
        self.conn.execute(
            "UPDATE targets SET completed_at_ns = NULL WHERE drill_id = ?1 AND idx = ?2",
            params![drill, idx as i64],
        )?;
        Ok(())
    }

    pub fn add_key(&self, drill: i64, k: &KeyRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO keystrokes (drill_id, seq, t_ns, target_idx, pos, expected, typed, kind, correct)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                drill,
                k.seq,
                k.t_ns,
                k.target_idx,
                k.pos,
                k.expected.map(String::from),
                k.typed.map(String::from).or_else(|| k.typed_name.clone()),
                k.kind,
                k.correct.map(|b| b as i64),
            ],
        )?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Tags set by the last `--tag`; they stay until changed.
    pub fn current_tags(&self) -> Result<Vec<String>> {
        Ok(self.setting("tags")?.map(|j| serde_json::from_str(&j)).transpose()?.unwrap_or_default())
    }

    pub fn set_current_tags(&self, tags: &[String]) -> Result<()> {
        self.set_setting("tags", &Value::from(tags).to_string())
    }

    /// Drills started in `[from_ms, to_ms]` and/or with ids in `[id_lo, id_hi]`
    /// (either bound may be None), as (id, mode, started_at_ms, tags).
    pub fn drills_in(
        &self,
        from_ms: Option<i64>,
        to_ms: Option<i64>,
        id_lo: Option<i64>,
        id_hi: Option<i64>,
    ) -> Result<Vec<(i64, String, i64, String)>> {
        let mut st = self.conn.prepare(
            "SELECT id, mode, started_at_ms, tags FROM drills
             WHERE (?1 IS NULL OR started_at_ms >= ?1) AND (?2 IS NULL OR started_at_ms <= ?2)
               AND (?3 IS NULL OR id >= ?3) AND (?4 IS NULL OR id <= ?4)
             ORDER BY id",
        )?;
        let rows = st
            .query_map(params![from_ms, to_ms, id_lo, id_hi], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_drill_tags(&self, ids: &[i64], tags: &[String]) -> Result<usize> {
        let json = Value::from(tags).to_string();
        let mut n = 0;
        for id in ids {
            n += self.conn.execute("UPDATE drills SET tags = ?2 WHERE id = ?1", params![id, json])?;
        }
        Ok(n)
    }

    /// Month-end snapshots, kept forever in `<data>/snapshots/teepee-YYYY-MM.db`.
    /// When the newest drill belongs to an earlier month than today and that
    /// month has no snapshot yet, copy the database as it stands (nothing from
    /// this month has been written yet), so the copy is how that month ended.
    pub fn monthly_snapshot(&self, snapshots: &Path) -> Result<Option<std::path::PathBuf>> {
        let last: Option<String> = self
            .conn
            .query_row(
                "SELECT strftime('%Y-%m', max(started_at_ms) / 1000, 'unixepoch', 'localtime') FROM drills",
                [],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let now: String = self.conn.query_row("SELECT strftime('%Y-%m', 'now', 'localtime')", [], |r| r.get(0))?;
        let Some(last) = last else { return Ok(None) };
        if last >= now {
            return Ok(None);
        }
        let dest = snapshots.join(format!("teepee-{last}.db"));
        if dest.exists() {
            return Ok(None);
        }
        std::fs::create_dir_all(snapshots)?;
        let tmp = snapshots.join(format!("teepee-{last}.db.part"));
        let mut out = Connection::open(&tmp)?;
        {
            let backup = rusqlite::backup::Backup::new(&self.conn, &mut out)?;
            backup.run_to_completion(256, std::time::Duration::from_millis(5), None)?;
        }
        drop(out);
        std::fs::rename(&tmp, &dest)?;
        Ok(Some(dest))
    }

    /// Record (or update) what a source ref prefix stands for. NULL fields
    /// never overwrite known values.
    pub fn register_source(
        &self,
        name: &str,
        kind: &str,
        lang: Option<&str>,
        title: Option<&str>,
        origin: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sources (name, kind, lang, title, origin) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(name) DO UPDATE SET kind = excluded.kind,
               lang = coalesce(excluded.lang, lang), title = coalesce(excluded.title, title),
               origin = coalesce(excluded.origin, origin)",
            params![name, kind, lang, title, origin],
        )?;
        Ok(())
    }

    /// Highest sentence number of `book` typed to completion in a drill
    /// started at or after `since_ms` (the book file's mtime: re-preparing a
    /// book renumbers its sentences, so older progress no longer applies).
    pub fn last_completed_sentence(&self, book: &str, since_ms: i64) -> Result<Option<usize>> {
        let prefix = format!("{book}#");
        let v: Option<i64> = self
            .conn
            .query_row(
                "SELECT MAX(CAST(substr(t.source_ref, ?2) AS INTEGER))
                 FROM targets t JOIN drills d ON d.id = t.drill_id
                 WHERE t.kind = 'sentence' AND t.completed_at_ns IS NOT NULL
                   AND substr(t.source_ref, 1, ?3) = ?1 AND d.started_at_ms >= ?4",
                params![prefix, prefix.len() as i64 + 1, prefix.len() as i64, since_ms],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(v.map(|n| n as usize))
    }
}
