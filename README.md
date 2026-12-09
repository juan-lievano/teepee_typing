# teepee_typing

Terminal typing trainer that records every keystroke to SQLite. The typing
app is a Rust binary (`teepee`); the stats are a small Python package over
the same database file.

`CHEATSHEET.md` lists every command, flag and key in a line each, and is the
page to keep current: a change to a command updates it in the same commit.
That matters more than keeping this README current; the README explains how
things work and can lag, the cheat sheet is what gets read before typing.

## Use

```sh
teepee                       # the mode played last, with its last settings (at first: master)
teepee master                # master mode with the settings of the last master drill
                             # (at first: 50 random words from english 10k)
teepee master --words 30     # shorter drills
teepee master --list 1k      # english 200 / 1k / 5k / 10k
teepee master --list literary-5k   # words from classic books: literary-200 / 1k / 5k / 10k / 25k
teepee master --keep-case    # keep "February", "I"; --keep-case=false lowercases again, like Monkeytype
teepee sprint                # random words at normal difficulty: wrong keys are let through, nothing
                             # is practised; for personal bests (at first: 50 words from english 200)
teepee sprint --list 1k --words 25
teepee weak                  # sprint's rules on the words that cost you the most time in sprints on one list (at first:
                             # the top 10% of the list last sprinted, 50 words a drill)
teepee weak --list 1k --top 20 --words 25
teepee weak --by miss        # the words missed most in those sprints instead (stays until --by lost)
teepee weak --show           # print those words, with the ms each costs a try (or its misses of tries), and type nothing
teepee lit                   # the book last typed (with none yet, pick from the list);
                             # or teepee lit quijote / qui / 3
                             # (a book, one line at a time, shown alone;
                             # wrong words are let through and the book moves on:
                             # nothing is practised or repeated)
teepee --tag voyager         # tag every drill from now on (sticky); --tag none clears
teepee tags                  # current tags
teepee retag laptop --last 2h        # fix the tags on the last two hours of drills
teepee retag none --ids 120-140 --dry-run
teepee books                 # books you have prepared
teepee data                  # where the database lives (data/ in the repo)
teepee reset                 # delete the database (asks first); books are kept
```

A setting left off the command line is the one the mode's last drill had:
after `teepee sprint --list 1k`, plain `teepee sprint` is on 1k until another
`--list`. Nothing is stored for this; the last drill's row in the record is
read (`Store::last_config`), each setting on its own, with the built-in value
where the record has none.

Tags mark things the data can't know on its own, like which keyboard you
used. A tag set with `--tag` stays on for every later launch until you set a
different one or `--tag none`; the header always shows the current state.
`retag` rewrites past drills picked by `--last 2h` and/or `--ids 12-30`.
Stats take `--tag` to filter.

Esc quits; a drill quit before its first letter is typed is not kept. The first wrong key in master mode ends the drill; the missed word
is then practised, repeated until about 25 keystrokes of it have been typed
(an accented letter counts as three: dead key, vowel, and a slow chord)
but at most 10 times (`PRACTICE_CHARS`, `MAX_REPS` in `src/modes/practice.rs`),
and a fresh drill starts, with no menu in between.
A drill typed to its end, in any mode, shows its wpm, accuracy and missed words above the next one, and under them the
mean wpm and mean accuracy of the last 100 (`μ100`; `RECENT` in `src/runner.rs`) and the three best wpm of every completed drill like it, itself
included; a ★ after its wpm when it is one of those three, then the wpm and accuracy of the three drills before it, newest first.
Like it means the same mode, settings and `--no-backspace` (`Mode::category`): list and words for sprint, those and
`--top` for weak, the book for lit (any line of it), the word and reps for practice. A master drill only counts when
it was finished, and one that fails shows the missed word alone. The database is read for this once per kind of drill, at the first one finished.
`teepee weak` reads every completed sprint on the list at launch and takes the words that cost the most time there,
each read on its last 40 tries (`LAST_TRIES` in `src/modes/weak.rs`). A try's time runs from the last key of the word
before it to its own last key, so wrong keys, deletions and going back to mend it are all inside; one longer than 3
times the median of the word's tries counts as that long (`SLOW_CAP`), so a lapse does not make a word costly. The
list's pace is the characters scored in all those tries over the time they took; what a try loses is its time less
the time its characters (its letters and space) take at that pace: what the sprint would
have been shorter by, its characters the same, had the word been typed like any other. A word left wrong or skipped
scored no characters, so all of its time is lost, and the time the whole word takes at that pace is charged on top, as
if it had still to be typed: the sprint's wpm barely minds a hard word skipped with one press of the space bar, and
this must, or skipping would take a word off the list. A word is ranked on the mean
of that, with 10 tries that lost nothing added (`PRIOR_TRIES`) so one slow try does not lead; a drill's first word
has no time and is left out, and a word that loses nothing is never taken. It is not the word's own wpm, which says
how slow a word is and not for how long: a long word a little slow costs more than a short one much slower.
With `--by miss` (it stays until `--by lost`) the words are those missed most instead: a word is missed when a wrong
key landed in it, mended or not (stats' `slip`), over the same 40 tries, with 10 at the list's own miss rate added; a
word not missed in those tries is never taken. On this record lost was the steadier of the two (the list made twice
from two halves of a word's tries shares 16 of 20 words, miss 13) and caught more of the time lost in the tries
after it (79% of what the best 20 words would, miss 53%); on 20 tries both were about half chance.
`--top` is a percent of the whole list. Weak drills are not sprints and never count
as tries, so the words change only as you sprint: sprint measures, weak treats. Its own mean and bests are of weak drills with the same settings, though the
words move under them; under those is the list's sprints to measure it against: the mean wpm and accuracy of the last 100
(`SPRINTS`) and the three best of all (`sprint μ100 99 · 96% · best 122, 117, 114`), whatever their length, read at launch.
A pause longer than `--afk` seconds (default 3) between two keys voids the
drill: it is saved with outcome `afk`, excluded from stats, and the mode
restarts. Waiting before the first key costs nothing.
Keys that arrive in the first moments after a failure, before your hands have
been still for 400 ms, are ignored (and logged as `ignored`), so the tail of
the word you were typing cannot fail the practice drill.

The text sits in a padded navy box (colours from the author's terminal
palette, hardcoded in `src/runner.rs`); the rest of the screen is your
terminal. There is no caret while typing: typed text is bright, untyped text faint, and
the first faint letter is the next one to type. Deleting brings up a
block caret there, until the next character typed. The one ambiguous spot, the
space after a finished word, shows as a faint dot once you have paused on it
for half a second.

## Modes and strictness

A **mode** decides what you type: master (random words), sprint (random words,
nothing is practised), weak (sprint on the words that cost the most time in a list's sprints), practice (one word
repeated), literature (a book's lines in order, one per drill, each shown alone; the book moves on whatever the line looked like: nothing is
practised or repeated. Until 2026-11-30 wrong words were practised and a line
under 95% accuracy was repeated; those drills have `min_accuracy` in their config). **Strictness** decides how mistakes are judged, Monkeytype's
"normal" and "master":

| level   | behaviour |
|---------|-----------|
| lenient | wrong keys show in red; space moves on to the next word, right or wrong, and a missed word stays on screen as typed, in red, with letters never typed left faint. Letters typed past the end of a word (up to 8) show in red after it, before its space, and make it wrong until deleted. Backspace at the start of a word goes back into the word before it (in sprint, the previous word target, which is complete again once resubmitted), as typed, to correct it; a word is judged on what it ends up as. Alt/Ctrl+Backspace and Ctrl+W delete the word; at the start of a word, the one before it. `--no-backspace` (any mode, stays until `--no-backspace=false`) makes plain Backspace do nothing, leaving only the word deletes; such drills have `no_backspace` in their config and each dead press is a keystroke of kind `other` named `backspace`. The mode gets the missed words and each sentence's accuracy when the drill ends |
| master  | the first wrong key fails the drill |

The kernel (`src/runner.rs`) implements both levels once; a mode
(`src/modes/*.rs`) implements the `Mode` trait in `src/mode.rs` and picks one.

## Data

`data/teepee.db` in the repo checkout (gitignored; `teepee data` prints the
path, `TEEPEE_DATA_DIR` overrides it). Every keystroke is written as it
happens, in single-file journal mode, so the file is always consistent and
whatever syncs the checkout syncs the data. At the first launch of a new month
teepee copies the database as it ended the previous month to
`data/snapshots/teepee-YYYY-MM.db`; those are kept forever.

| table        | one row per | notes |
|--------------|-------------|-------|
| `drills`     | drill       | `git_commit` the binary was built from (`+dirty` if the code differed from it, and then every drill's header says so; empty for drills before 2026-11-14), mode, parent drill (for spawned practice), wall-clock start, outcome (completed / failed / afk / aborted), failed word, mode config as JSON, tags as JSON array |
| `sources`    | word list or book | `name` is the part of a `source_ref` before `#`; kind (`wordlist`/`book`), `lang` (`en`, `es`), title, origin. Word lists are seeded; a book is registered by `teepee lit` from its `.json` sidecar |
| `targets`    | word or sentence reached | `shown_at_ns` and `completed_at_ns` since drill start, `source_ref` like `english_10k#412` or `quijote#1037` (a practice word keeps the ref of the target it was missed in); words after a failure get no row |
| `keystrokes` | key press   | `t_ns` since drill start, target index, position, expected char, typed char, kind (`char`, `backspace` with typed `word` for a word delete, `ignored`, `modified` for ctrl/alt combos, `other` for enter/tab/arrows), correct (the key was accepted as progress; the key that ends a failed drill is always 0) |

`drill_summary` is a view deriving WPM and accuracy from keystrokes, with
Monkeytype's definitions: accuracy counts every character keystroke; WPM
counts the characters of the words that ended up right, the space after each
included, and nothing for a word that ended up wrong (a keystroke stands until
a later key lands at or before its position, and a word is right when no wrong
key stands in it). `words_wrong` is the count of the others. Both
are NULL for drills under 10 character keystrokes (`MIN_CHARS` in
`src/store.rs`, same number in `teepee-stats`), since two keys 4 ms apart is
not a speed. Short drills keep their keystrokes and outcome.

`config` holds only what defines a drill: `list`, `words`, `keep_case` for
master; `list`, `words` for sprint; `list`, `words`, `top`, `by` (`lost`, `miss`; `wpm` in the few drills of what lost first was) for weak; `word`, `reps` for practice; `book`, `start` for
literature. Keys are added, never renamed; a reader uses `json_extract`, which
gives NULL for a key an older drill does not have. Drills 2177–2322 were
literature under an earlier rule (expert strictness, several sentences per
drill) and say so in their config.
Timestamps are taken on a dedicated input thread the moment a key is read.

## Stats

```sh
teepee stats                 # one box: the exercise you last played (a mode on a list or a book),
                             # wpm per drill (40 groups once past 40), oldest left, all time
teepee stats sprint          # one exercise, every box on its drills alone: the wpm bars, accuracy bar for bar under them, then by day,
teepee stats master --list english_10k      # the three gaps (into a word, letter to letter, into
teepee stats lit --book quijote             # the space), slow words (clean attempts, ms slower
                             # than a word that long usually takes), messy words (wrong key or backspace;
                             # for master, drill-ending fails) and, but for master, each one's messy % in time
                             # (its attempts in order, cut into up to 8 runs; the older half against the newer),
                             # the slowest words with mistakes counted (a word's wpm: characters scored, none when
                             # left wrong, over the time it took, mending included; older half against newer), the slowest and fastest bigrams and
                             # the gap into each letter, both only between keys off the home row: a
                             # home-row mod is reported when its tap is decided, not when it is pressed
teepee stats --full          # the whole record, sprints only: a row per exercise (drills, minutes, wpm, the three
                             # gaps, wpm over time), then pooled over every exercise: slow and messy
                             # words, bigrams; every word as a dot, times typed
                             # against its pace; the same words in two
                             # exercises; pace by hour and by time into a session; records;
                             # each sprint list's slowest and most mistyped words;
                             # how much of each sprint list (words, trigrams, bigrams) has been typed
                             # per list and for all of them as one, the spread (least, quartiles, most) of how many times each word has been typed
teepee stats --open          # also the master progress graph (wpm per drill, per-word survival over the
                             # last 100) as a PNG in the image viewer
teepee stats --tag voyager --days 7
teepee stats --bars 40       # 40 bars in the wpm diagram instead of one per column, in the same width: fewer are fatter
teepee journal               # the practice wall: a column per week, a cell per day, a dot in it for every
                             # 2 minutes typed (first key to last of every drill, practice reps included)
teepee book 2000 --name quijote --lang es --from "En un lugar de la Mancha"
                             # a Gutenberg text into data/books/<name>.txt (one target per
                             # line: a sentence of prose, one over --line-chars (100) cut
                             # at its ; : and then its commas, or with --verse one verse of
                             # poetry) plus <name>.json (language, title, where each chapter
                             # starts: its heading is a line to type and `teepee lit`
                             # shows the current one); --from skips the
                             # front matter, --to stops before a phrase; preparing a book
                             # again keeps your place; --play for a play (verse a few lines at a time and
                             # shown as verse, the speaker's name shown and not typed)
```

Books prepared so far: `dante` (Longfellow's verse translation, Gutenberg 1004,
one verse per line), `iliad` (Samuel Butler's prose translation, 2199),
`moby` (2701), `pride` (1342), `quijote` (Spanish original, 2000; accented letters
and ¿¡ are kept, typed as the dead-key compositions the terminal sends;
an English book's become the plain letters nearest them, `Linnæus` → `Linnaeus`).
Progress in a book counts from the file's mtime, so re-preparing it starts
over. Every table of the long view is on one exercise's drills alone, so a
word's time is never averaged across modes or lists, and pace tables use the
median of clean attempts: the mean of all attempts ranks error rate disguised
as slowness (see `notes.md`).

Timing caveat: kanata's tap-hold keys (the Colemak-DH home row a r s t n e i o
and the space layer-tap) are reported when the tap is decided, up to a hold
time after the physical press, so a gap ending on one reads too long and a
gap starting on one too short. Words are therefore clocked space to space,
where the delay cancels exactly, and keys, bigrams and trigrams are clocked
from the key before them to the key after them, so their own delays cancel
too; only the two context keys at the window ends get the mean delay taken
out, estimated from the same keystrokes as half the asymmetry between
plain→hold and hold→plain gaps (about 60 to 80 ms). Medians after that
correction are sound; single gaps are not.

Both run the Python package in `analysis/`, set up once with:

```sh
cd analysis && python3 -m venv .venv && .venv/bin/pip install .   # re-run `pip install .` after editing
```

The progress measure for master mode is per-word survival: words completed
divided by words attempted. It predicts finishing odds directly (survival to
the 50th power for a 50-word drill) and doesn't depend on one lucky long run.

## Build

```sh
cargo install --path .
```

Word list: Monkeytype's `english_10k` (see `assets/README.md`).
