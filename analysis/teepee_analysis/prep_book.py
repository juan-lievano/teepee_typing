"""teepee-book: turn a Project Gutenberg text into one sentence per line.

    teepee-book 2000 --name quijote --lang es --from "En un lugar de la Mancha"
    teepee-book ./book.txt --name pride --from "It is a truth"
    teepee-book 1004 --name dante --verse --from "Midway upon the journey"
    teepee-book 1532 --name lear --play --from "SCENE I. A Room"

Writes <data dir>/books/<name>.txt, one target per line, and <name>.json with
the language, title and origin, which `teepee lit` records in the database's
`sources` table. Prose becomes one sentence per line, and a sentence longer
than --line-chars is cut at its , ; : into lines no longer than that; with
--verse, poetry becomes one verse per line. With --play nothing is dropped, stage
directions included: a speech in verse becomes a few of its lines at a time,
shown as verse, a speech in prose is cut like a book's, the speaker's name is
shown above and not typed, and acts and scenes are the chapters. A chapter heading is a line like
any other, and the .json lists them so `teepee lit` can show the current one. Preparing a book again keeps your place: the .json's `resume` is the new
line holding the first one you had not typed.

The text starts at the first paragraph containing --from and stops before the
first containing --to (Gutenberg's own header and licence are always cut;
prefaces are not, so pass --from). Curly quotes, dashes and «» become ASCII;
accented Latin letters and ¿¡ are kept, except in English (--lang en), where they
become the plain letters nearest them (æ -> ae, é -> e); anything else non-ASCII becomes a
space. Everything else between --from and --to is kept, footnotes and stage
directions included; only a line with no letter in it (* * *) is dropped.
"""
import argparse
import json
import bisect
import re
import sqlite3
import sys
import unicodedata
import urllib.request

from .db import data_dir

ABBREV = {
    "mr", "mrs", "ms", "dr", "st", "mt", "no", "vs", "etc", "jr", "sr", "prof", "capt", "col", "gen", "lt", "hon", "rev",
    # Spanish
    "sra", "srta", "d", "dña", "ud", "uds", "vd", "vds", "excmo", "núm",
}

# Characters a sentence may contain: printable ASCII, accented Latin letters
# (á é í ó ú ü ñ and friends, in their precomposed form) and ¿¡.
KEEP = {chr(c) for c in range(32, 127)} | {"¿", "¡"} | {chr(c) for c in range(0xC0, 0x100) if chr(c).isalpha()}


def fetch(src: str) -> str:
    if src.isdigit():
        url = f"https://www.gutenberg.org/cache/epub/{src}/pg{src}.txt"
        with urllib.request.urlopen(url) as r:
            return r.read().decode("utf-8-sig")
    with open(src, encoding="utf-8-sig") as f:
        return f.read()


def header(text: str, field: str) -> str | None:
    m = re.search(rf"^{field}:\s*(.+?)\s*$", text[:5000], re.M)
    return m.group(1) if m else None


def strip_gutenberg(text: str) -> str:
    start = re.search(r"\*\*\* ?START OF.*?\*\*\*", text)
    end = re.search(r"\*\*\* ?END OF.*?\*\*\*", text)
    return text[start.end() if start else 0 : end.start() if end else len(text)]


def normalise(text: str) -> str:
    text = text.replace("\r\n", "\n")
    for a, b in [("‘", "'"), ("’", "'"), ("“", '"'), ("”", '"'), ("«", '"'), ("»", '"'),
                 ("—", " - "), ("–", "-"), ("…", "..."), (" ", " ")]:
        text = text.replace(a, b)
    text = re.sub(r"\[\d+\]", "", text)  # footnote markers
    text = re.sub(r"\[Illustration[^\]]*\]", "", text)  # a picture's caption is not the author's
    text = text.replace("_", "")  # _italics_: the words stay
    text = unicodedata.normalize("NFC", text)  # what a keyboard produces: á is one char
    return "".join(c if c in KEEP or c == "\n" else " " for c in text)


def fold(text: str) -> str:
    """Accented letters as the plain ones nearest them, for a language that has none of its own:
    Linnæus, Lacépède -> Linnaeus, Lacepede."""
    for a, b in [("æ", "ae"), ("Æ", "Ae"), ("œ", "oe"), ("Œ", "Oe"), ("ø", "o"), ("Ø", "O"), ("ß", "ss"), ("ð", "d"), ("Ð", "D"), ("þ", "th"), ("Þ", "Th")]:
        text = text.replace(a, b)
    return "".join(c for c in unicodedata.normalize("NFD", text) if not unicodedata.combining(c))


def paragraphs(text: str) -> list[str]:
    return [re.sub(r"\s+", " ", p).strip() for p in re.split(r"\n\s*\n", text) if p.strip()]


# A paragraph that is a chapter heading: CHAPTER 3. The Spouter-Inn. / Capítulo primero. Que trata de ... / Canto I
HEADING = re.compile(r"(chapter|cap[ií]tulo|canto|prologue|pr[oó]logo|epilogue|ep[ií]logo)\b", re.I)
MARK = "\0"  # prefix of a heading among the units: a line to type, and listed in the .json


def is_heading(par: str) -> bool:
    return len(par) <= 200 and bool(HEADING.match(par))


def verse_lines(text: str) -> list[str]:
    """One target per line of verse. A lone line that does not end a sentence
    is a heading: a canto's is kept as one (MARK), any other is dropped."""
    out = []
    for block in re.split(r"\n\s*\n", text):
        lines = [l.strip() for l in block.split("\n") if l.strip()]
        if len(lines) == 1 and not re.search(r"""[.!?;]["')]?$""", lines[0]):
            if is_heading(lines[0]):
                out.append(MARK + lines[0])
            continue
        out.extend(lines)
    return out


# A sentence ends at . ! ? (plus a closing quote) before a capital or ¿¡ and
# gets a line of its own. One longer than `line_chars` is cut at its ; : with
# as many of those parts to a line as fit, and a part still too long at its
# commas the same way. A line shorter than `min_chars` is glued to the next
# one so no words are lost ("Yes," he said, ...).
START = r'["\'(\[]?[¿¡]?["\'(\[]?[A-ZÁÉÍÓÚÜÑ]'
BOUNDARY = re.compile(r'([.!?])["\')\]]?\s+(?=' + START + r')|([,;:])["\')\]]?\s+')


def pack(parts: list[str], line_chars: int) -> list[str]:
    """Consecutive parts joined into lines of at most `line_chars`; a part longer than that stays whole."""
    out: list[str] = []
    for p in parts:
        if out and len(out[-1]) + 1 + len(p) <= line_chars:
            out[-1] += " " + p
        else:
            out.append(p)
    return out


def split_sentences(par: str, min_chars: int, line_chars: int) -> list[str]:
    sentences: list[list[list[str]]] = [[[]]]  # sentence > part ending in ; or : > clause ending in a comma
    prev = 0
    for m in list(BOUNDARY.finditer(par)) + [None]:
        piece = par[prev : m.start() if m else len(par)] + (m.group().rstrip() if m else "")
        prev = m.end() if m else len(par)
        sentences[-1][-1].append(piece)
        word = re.search(r"(\w+)\.$", piece)
        if not m or m.group(2) == ",":
            continue
        if m.group(2):
            sentences[-1].append([])
        elif not (word and word.group(1).lower() in ABBREV):  # "Mr." ends nothing
            sentences.append([[]])
    lines: list[str] = []
    for sentence in sentences:
        parts = [" ".join(clauses) for clauses in sentence if clauses]
        if sum(map(len, parts)) + len(parts) - 1 <= line_chars:
            lines.append(" ".join(parts))
            continue
        run: list[str] = []  # parts that fit a line, waiting to be packed together
        for part, clauses in zip(parts, [c for c in sentence if c]):
            if len(part) <= line_chars:
                run.append(part)
            else:
                lines += pack(run, line_chars) + pack(clauses, line_chars)
                run = []
        lines += pack(run, line_chars)
    out: list[str] = []
    for l in lines:
        if l and out and len(out[-1]) < min_chars:
            out[-1] += " " + l
        elif l:
            out.append(l)
    if len(out) > 1 and len(out[-1]) < min_chars:
        out[-2:] = [out[-2] + " " + out[-1]]
    return [re.sub(r"^- ", "", s) for s in out]  # a dialogue dash is not part of the sentence


PLAY_HEADING = re.compile(r"(ACT|SCENE|PROLOGUE|EPILOGUE)\b")
SPEAKER = re.compile(r"[A-Z][A-Z ,&'-]*( and [A-Z][A-Z ,&'-]*)*\.")
ROW_ENDS_CLAUSE = re.compile(r"""[.!?;:]["')\]]?$""")


def play_lines(text: str, min_chars: int, line_chars: int) -> list[str]:
    """The targets of a play, nothing dropped. A speech in verse (every line opens with a capital)
    is cut where a line ends in . ! ? ; : once it has 0.7 of `line_chars`, and before 1.5 of it anyway; its
    lines are the rows of the target, tab-separated. A speech in prose is cut like a book's. The
    speaker's name, alone on the line above, goes before the first tab of each of the speech's
    targets: shown, not typed. An act's or scene's heading is kept as one (MARK)."""
    out = []
    for block in re.split(r"\n\s*\n", text):
        rows = [l.strip() for l in block.split("\n") if l.strip()]
        if len(rows) == 1 and PLAY_HEADING.match(rows[0]):
            out.append(MARK + rows[0])
            continue
        speaker = ""
        if len(rows) > 1 and SPEAKER.fullmatch(rows[0]):
            speaker, rows = rows[0].rstrip("."), rows[1:]
        if all(re.match(r"\W*[A-Z]", r) for r in rows):
            targets, cur = [], []
            for n, row in enumerate(rows):
                cur.append(row)
                size = sum(map(len, cur)) + len(cur) - 1
                full = n + 1 < len(rows) and size + 1 + len(rows[n + 1]) > 1.5 * line_chars
                if full or (size >= 0.7 * line_chars and ROW_ENDS_CLAUSE.search(row)):
                    targets.append("\t".join(cur))
                    cur = []
            if cur:
                targets.append("\t".join(cur))
        else:
            targets = split_sentences(" ".join(rows), min_chars, line_chars)
        out.extend(f"{speaker}\t{t}" if speaker or "\t" in t else t for t in targets)
    return out


def window(pars: list[str], start: str | None, stop: str | None) -> list[str]:
    def find(phrase: str) -> int:
        hits = [i for i, p in enumerate(pars) if phrase in p]
        if not hits:
            sys.exit(f"no paragraph contains {phrase!r}")
        return hits[0]
    lo = find(start) if start else 0
    hi = find(stop) if stop else len(pars)
    if lo and pars[lo - 1].startswith(MARK):
        lo -= 1  # the heading of the chapter --from opens
    return pars[lo:hi]


def old_place(txt, meta: dict) -> str | None:
    """The first line not yet typed of the book as it was last prepared, None
    when nothing was typed. Same rule as `teepee lit`: drills since the file
    was written count, and before any, the place carried over last time."""
    if not txt.exists():
        return None
    lines = [l.strip() for l in txt.read_text().replace("\t", " ").splitlines() if l.strip()]
    nxt = meta.get("resume") or 0
    db = data_dir() / "teepee.db"
    if db.exists():
        con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
        prefix = f"{txt.stem}#"
        (done,) = con.execute(
            "SELECT MAX(CAST(substr(t.source_ref, ?2) AS INTEGER)) FROM targets t JOIN drills d ON d.id = t.drill_id"
            " WHERE t.kind = 'sentence' AND t.completed_at_ns IS NOT NULL"
            " AND substr(t.source_ref, 1, ?3) = ?1 AND d.started_at_ms >= ?4",
            (prefix, len(prefix) + 1, len(prefix), txt.stat().st_mtime_ns // 1_000_000),
        ).fetchone()
        con.close()
        if done is not None:
            nxt = done + 1
    if nxt == 0:
        return None
    return "\n".join(lines[:nxt]) + "\n" + (lines[nxt] if nxt < len(lines) else "")


def new_place(place: str, kept: list[str]) -> int:
    """The line of `kept` holding the start of the old first untyped line:
    the occurrence of its opening words nearest to as much text as was typed."""
    typed, _, needle = place.rpartition("\n")
    if not needle:
        return len(kept)
    starts, n = [], 0
    kept = [s.replace("\t", " ").strip() for s in kept]
    for s in kept:
        starts.append(n)
        n += len(s) + 1
    text = " ".join(kept)
    hits = [m.start() for m in re.finditer(re.escape(needle[:30]), text)]
    at = min(hits, key=lambda h: abs(h - len(typed))) if hits else min(len(typed), n - 1)
    return bisect.bisect_right(starts, at) - 1


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("source", help="Gutenberg id or path to a .txt")
    ap.add_argument("--name", required=True, help="book name used by `teepee lit <name>`")
    ap.add_argument("--lang", default="en", help="ISO 639-1 code stored with the keystrokes (default en)")
    ap.add_argument("--from", dest="start", metavar="TEXT", help="begin at the first paragraph containing TEXT")
    ap.add_argument("--to", dest="stop", metavar="TEXT", help="stop before the first paragraph containing TEXT")
    ap.add_argument("--verse", action="store_true", help="poetry: one verse per line instead of one sentence")
    ap.add_argument("--play", action="store_true", help="a play: speeches a few lines at a time, speakers shown and not typed, acts and scenes as chapters")
    ap.add_argument("--min-chars", type=int, default=20, help="glue a shorter piece to the next one of its paragraph (default 20)")
    ap.add_argument("--line-chars", type=int, default=100, help="cut a longer sentence at its , ; : into lines up to this long (default 100)")
    a = ap.parse_args()

    raw = fetch(a.source)
    out = data_dir() / "books" / f"{a.name}.txt"
    old = json.loads(out.with_suffix(".json").read_text()) if out.with_suffix(".json").exists() else {}
    title = header(raw, "Title") or old.get("title")  # a mirror's copy has no header
    if translator := header(raw, "Translator"):
        title = f"{title} ({translator})"
    text = strip_gutenberg(raw)
    if a.lang == "en":
        text = fold(text)   # a name or loan word's accent is not worth a dead key; other languages keep theirs
    text = normalise(text)
    verse = a.verse or a.play
    if verse:
        units = window(play_lines(text, a.min_chars, a.line_chars) if a.play else verse_lines(text), a.start, a.stop)
    else:
        pars = [MARK + p if is_heading(p) else p for p in paragraphs(text)]
        units = [s for p in window(pars, a.start, a.stop)
                 for s in ([p] if p.startswith(MARK) else split_sentences(p, a.min_chars, a.line_chars))]
    kept: list[str] = []
    chapters: list[tuple[int, str]] = []  # (line it starts at, heading)
    act = ""
    for s in units:
        if s.startswith(MARK):
            name = s[1:].rstrip(".")
            if a.play and name.startswith("ACT"):
                act = name
            elif a.play and act:
                name = f"{act}, {name}"  # a scene's number means nothing without its act
            chapters.append((len(kept), name))
            kept.append(s[1:])
        elif any(c.isalpha() for c in s):
            kept.append(s)
    if not kept:
        sys.exit("nothing kept")
    out.parent.mkdir(parents=True, exist_ok=True)
    place = old_place(out, old)
    resume = new_place(place, kept) if place is not None else 0
    out.write_text("\n".join(kept) + "\n")
    meta = {
        "name": a.name,
        "lang": a.lang,
        "title": title,
        "origin": f"gutenberg:{a.source}" if a.source.isdigit() else a.source,
        "from": a.start,
        "to": a.stop,
        "unit": "line" if verse else "sentence",
        "sentences": len(kept),
        "chapters": chapters,
        "resume": resume,
    }
    out.with_suffix(".json").write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n")
    print(f"{out}: {len(kept)} {meta['unit']}s kept of {len(units)}, {len(chapters)} chapters ({a.lang}, {title})", file=sys.stderr)
    if resume:
        print(f"you were at line {resume + 1}:", file=sys.stderr)
    for s in kept[resume : resume + 3]:
        print("  " + s.replace("\t", " / "), file=sys.stderr)


if __name__ == "__main__":
    main()
