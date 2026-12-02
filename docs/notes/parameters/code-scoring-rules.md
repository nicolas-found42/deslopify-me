> **Historical.** This page describes an earlier, pre-mandatory version of the scorer (28 parameters, rubric 2.0 or older). The current 56-parameter rubric is documented in [README.md](README.md).

# Source: the scoring rules

The files that define the parameters and implement the computed, exact-preservation and unit-splitting rules. Line-for-line copies, taken at commit `4eadaaf`. Read-only: edit the originals in the repository root. See [code-index.md](code-index.md) for where each rule lives.

---

## `battery.py`

The `Param` data model, the default threshold (0.80) and the battery loader. Original file: `battery.py`, 64 lines.

`````python
"""The slop battery: the parameters a deslopified text is graded on.

Each `q` is a statement that is true of a text free of the pattern, so a high score is good. Three kinds:
  "jev"       a TypeSafe Noul: the probability that the statement is true of `text`
  "score"     a TypeSafe Score over ordered `levels` (worst first), normalised to 0..1
  "computed"  scored in code from the text (spec.COMPUTED)
  "gate"      scored by the engine against the unit's source text (`faithful`: a Jev question on the pair, engine.FAITHFUL_QUESTION)
`threshold` is the score a text must reach for the parameter to pass; it comes from the screening in lab_slop.py (the 10th percentile of the
scores plain, human-style texts get, clamped to 0.5-0.8). Computed parameters are exact, so they pass at 0.8 (they score 1.0 or below 0.8).
Advisory parameters (`required` False) are scored and shown, but do not block the stop rule.
"""
from __future__ import annotations

import json
from dataclasses import asdict, dataclass
from pathlib import Path

DEFAULT_THRESHOLD = 0.80
BATTERY_FILE = Path(__file__).parent / "battery_deslop.json"


@dataclass(frozen=True)
class Param:
    id: str
    group: str  # "style" | "structure" | "lexical" (a label for the report)
    label: str  # short, for the report and the TUI
    q: str  # the statement: what Jev is asked (Noul) and what the writers are shown when it fails
    source: str  # the GitHub rule set it comes from, and the lab evidence behind the phrasing and threshold
    required: bool = True
    kind: str = "jev"  # "jev" | "score" | "computed" | "gate"
    levels: tuple = ()  # Score only: ordered level descriptions, worst first
    score_q: str = ""  # Score only: the question sent to Jev (q stays the plain statement shown to writers)
    threshold: float | None = None  # None = DEFAULT_THRESHOLD


BATTERY: list[Param] = []
BY_ID: dict[str, Param] = {}


def use(params: list[Param]) -> None:
    """Swap the active battery in place (modules hold references to BATTERY / BY_ID)."""
    BATTERY[:] = params
    BY_ID.clear()
    BY_ID.update({p.id: p for p in params})


def threshold_of(p: Param, default: float = DEFAULT_THRESHOLD) -> float:
    return p.threshold if p.threshold is not None else default


def required() -> list[Param]:
    return [p for p in BATTERY if p.required]


def load(path: str | Path = BATTERY_FILE) -> list[Param]:
    return [Param(**{**d, "levels": tuple(d.get("levels", ()))}) for d in json.loads(Path(path).read_text())["parameters"]]


def dump(path: str | Path, params: list[Param], meta: dict | None = None) -> None:
    Path(path).write_text(json.dumps({"meta": meta or {}, "parameters": [asdict(p) for p in params]}, indent=1, ensure_ascii=False))


if BATTERY_FILE.exists():
    use(load(BATTERY_FILE))
`````

---

## `battery_deslop.json`

The generated battery: all 28 parameters with their questions, kinds, thresholds, sources and lab evidence. Original file: `battery_deslop.json`, 368 lines.

`````json
{
 "meta": {
  "from": "lab/slop-20261003-195939/chosen.json",
  "decisions": {
   "filler": "required (AUC 1.0, plain mean 0.894, threshold 0.75)",
   "hedge": "required (AUC 1.0, plain mean 0.808, threshold 0.65)",
   "stock": "required (AUC 1.0, plain mean 0.959, threshold 0.8)",
   "chatbot": "required (AUC 1.0, plain mean 0.927, threshold 0.8)",
   "meta": "required (AUC 1.0, plain mean 0.897, threshold 0.8)",
   "throat": "required (AUC 0.997, plain mean 0.883, threshold 0.8)",
   "pep": "required (AUC 1.0, plain mean 0.918, threshold 0.8)",
   "puffery": "required (AUC 1.0, plain mean 0.919, threshold 0.8)",
   "vague": "advisory (AUC 0.991, plain mean 0.596, threshold 0.5)",
   "padding": "required (AUC 1.0, plain mean 0.836, threshold 0.75)",
   "negpar": "required (AUC 1.0, plain mean 0.963, threshold 0.8)",
   "active": "dropped (AUC 0.761)",
   "voice": "advisory (AUC 0.917, plain mean 0.514, threshold 0.5)",
   "plain": "required (AUC 0.972, plain mean 0.817, threshold 0.5)",
   "rhythm": "dropped: its sentence-length question scores the hand-written sloppy texts ABOVE the plain ones (AUC 0.15 on them): the wrong direction",
   "oneidea": "dropped: plain text scores 0.47 on it, so it could not guide an edit; the computed length, comma and conjunction rules cover run-ons",
   "participle": "required (AUC 1.0, plain mean 0.928, threshold 0.8)",
   "attrib": "required (AUC 1.0, plain mean 0.971, threshold 0.8)",
   "closer": "required (AUC 1.0, plain mean 0.809, threshold 0.5)"
  }
 },
 "parameters": [
  {
   "id": "len_sentence",
   "group": "structure",
   "label": "no sentence over 25 words",
   "q": "No sentence in the text is longer than 25 words.",
   "source": "marketingskills copy-editing; slatedb simple-english; circleci SentenceLength",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "conj",
   "group": "structure",
   "label": "max 3 conjunctions per sentence",
   "q": "No sentence in the text has more than three conjunctions (and, but, or, so, because, while).",
   "source": "marketingskills copy-editing",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "and_chain",
   "group": "structure",
   "label": "no chains of 'and'",
   "q": "The word 'and' appears no more than about four times per 100 words.",
   "source": "run-ons: stop-slop; anti-ai-slop",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "commas",
   "group": "structure",
   "label": "max 3 commas per sentence",
   "q": "No sentence in the text has more than three commas.",
   "source": "circleci-docs Max3Commas",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "staccato",
   "group": "structure",
   "label": "no staccato run",
   "q": "The text never has four or more short sentences (8 words or fewer) in a row.",
   "source": "anti-ai-slop parataxis",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "splice",
   "group": "structure",
   "label": "no comma splice",
   "q": "No two complete sentences in the text are joined by only a comma.",
   "source": "comma splices are run-ons; Jev cannot see them (lab E6, AUC 0.59-0.77)",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "dash",
   "group": "lexical",
   "label": "no em dash",
   "q": "The text has no em dashes, en dashes or spaced hyphens used as dashes.",
   "source": "stop-slop #6; humanizer #14",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "bang",
   "group": "lexical",
   "label": "no ! or emoji",
   "q": "The text has no exclamation marks and no emoji.",
   "source": "anti-ai-slop; humanizer #18",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "lex_stock",
   "group": "lexical",
   "label": "no stock AI words",
   "q": "The text uses none of the stock AI words such as seamless, leverage, unlock, robust, delve or pivotal.",
   "source": "anti-ai-slop banned-words; humanizer #7",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "lex_phrase",
   "group": "lexical",
   "label": "no chatbot or announcing phrases",
   "q": "The text has no chatbot, filler or announcing phrases such as 'let me know', 'it's worth noting' or 'in this article we'.",
   "source": "humanizer #20 #28; stop-slop",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "negpar_rx",
   "group": "lexical",
   "label": "no 'not X but Y'",
   "q": "The text has no 'not just X, but Y' or 'it's not X, it's Y' construction.",
   "source": "stop-slop; humanizer #9",
   "required": true,
   "kind": "computed",
   "levels": [],
   "score_q": "",
   "threshold": null
  },
  {
   "id": "faithful",
   "group": "meaning",
   "label": "keeps all the content",
   "q": "The text keeps every fact, number, name and claim of the original, in plainer words, and adds none.",
   "source": "lab_gate.py: fid3 had AUC 0.97; a dropped sentence is best cut at 0.73, every other corruption below 0.48",
   "required": true,
   "kind": "gate",
   "levels": [],
   "score_q": "",
   "threshold": 0.7
  },
  {
   "id": "attrib",
   "group": "style",
   "label": "no vague attribution",
   "q": "The text attributes no claim to unnamed sources such as 'experts say', 'studies show' or 'many believe'.",
   "source": "humanizer #5 (vague attributions); lab_slop: phrasing attrib#0, AUC 1.0, plain mean 0.971, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "chatbot",
   "group": "style",
   "label": "no chatbot phrases",
   "q": "The text has no chatbot phrases such as 'I hope this helps', 'let me know', 'happy to help' or 'great question'.",
   "source": "humanizer #20; humanize RLHF fingerprint; lab_slop: phrasing chatbot#0, AUC 1.0, plain mean 0.927, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "closer",
   "group": "style",
   "label": "no generic upbeat closer",
   "q": "The text does not end with a generic upbeat conclusion about the future or the bigger picture.",
   "source": "humanizer #25 (generic positive conclusions); slop-guard closing_aphorism; lab_slop: phrasing closer#0, AUC 1.0, plain mean 0.809, threshold 0.5 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.5
  },
  {
   "id": "filler",
   "group": "style",
   "label": "no filler adverbs",
   "q": "The text uses no filler adverbs that only add emphasis, such as really, very, truly, incredibly or absolutely.",
   "source": "stop-slop #1; humanizer filler; lab_slop: phrasing filler#0, AUC 1.0, plain mean 0.894, threshold 0.75 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.75
  },
  {
   "id": "hedge",
   "group": "style",
   "label": "no hedge words",
   "q": "The text has no hedge words such as might, perhaps, potentially, arguably or somewhat.",
   "source": "humanize hedge density; humanizer #24; lab_slop: phrasing hedge#0, AUC 1.0, plain mean 0.808, threshold 0.65 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.65
  },
  {
   "id": "meta",
   "group": "style",
   "label": "no meta-commentary",
   "q": "The text has no meta-commentary about itself, such as 'it's worth noting', 'here's the thing' or 'in this article we'll'.",
   "source": "stop-slop; humanizer #28; lab_slop: phrasing meta#0, AUC 1.0, plain mean 0.897, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "negpar",
   "group": "style",
   "label": "no 'not X but Y'",
   "q": "The text has no 'not X, but Y' or 'it's not just X, it's Y' construction.",
   "source": "stop-slop; humanizer #9; lab_slop: phrasing negpar#0, AUC 1.0, plain mean 0.963, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "padding",
   "group": "style",
   "label": "no padding",
   "q": "Every sentence in the text adds information.",
   "source": "humanizer #23 filler; lab_slop: phrasing padding#0, AUC 1.0, plain mean 0.836, threshold 0.75 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.75
  },
  {
   "id": "participle",
   "group": "style",
   "label": "no tacked-on -ing clause",
   "q": "No sentence in the text ends with a tacked-on phrase that adds shallow commentary, such as ', highlighting its importance' or ', ensuring a seamless experience'.",
   "source": "humanizer #3 (superficial -ing analyses); marketingskills trailing pile-on; lab_slop: phrasing participle#0, AUC 1.0, plain mean 0.928, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "pep",
   "group": "style",
   "label": "no pep-talk tone",
   "q": "The tone of the text is calm and matter-of-fact, not excited.",
   "source": "anti-ai-slop; lab_slop: phrasing pep#2, AUC 1.0, plain mean 0.918, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "plain",
   "group": "style",
   "label": "plain words",
   "q": "The text uses plain words instead of formal ones.",
   "source": "humanize specificity; lab_slop: phrasing plain#0, AUC 0.972, plain mean 0.817, threshold 0.5 (10th percentile of plain texts)",
   "required": true,
   "kind": "score",
   "levels": [
    "Mostly formal or business words (utilize, facilitate, regarding)",
    "A mix of plain and formal words",
    "Plain everyday words throughout"
   ],
   "score_q": "How plain are the words in `text`?",
   "threshold": 0.5
  },
  {
   "id": "puffery",
   "group": "style",
   "label": "no puffery",
   "q": "The text uses no superlatives such as ultimate, game-changing or world-class, and calls nothing a testament, a milestone or pivotal.",
   "source": "humanizer #1 #4 (significance inflation, promotional tone); lab_slop: phrasing puffery#1, AUC 1.0, plain mean 0.919, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "stock",
   "group": "style",
   "label": "no stock AI vocabulary",
   "q": "The text uses none of the stock AI vocabulary such as seamless, leverage, unlock, streamline, robust, delve, tapestry or landscape.",
   "source": "anti-ai-slop banned-words; humanizer #7; lab_slop: phrasing stock#0, AUC 1.0, plain mean 0.959, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "throat",
   "group": "style",
   "label": "no throat-clearing",
   "q": "The first sentence of the text already carries content, not a warm-up.",
   "source": "stop-slop; humanizer #28; lab_slop: phrasing throat#1, AUC 0.997, plain mean 0.883, threshold 0.8 (10th percentile of plain texts)",
   "required": true,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.8
  },
  {
   "id": "vague",
   "group": "style",
   "label": "no vague declaratives",
   "q": "The text names concrete things and avoids generic statements about importance, impact or the future.",
   "source": "stop-slop #4; humanizer #25 generic conclusions; lab_slop: phrasing vague#2, AUC 0.991, plain mean 0.596, threshold 0.5 (10th percentile of plain texts)",
   "required": false,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.5
  },
  {
   "id": "voice",
   "group": "style",
   "label": "a person's voice",
   "q": "The text sounds written by a person, not generated by AI.",
   "source": "humanizer personality; lab_slop: phrasing voice#1, AUC 0.917, plain mean 0.514, threshold 0.5 (10th percentile of plain texts)",
   "required": false,
   "kind": "jev",
   "levels": [],
   "score_q": "",
   "threshold": 0.5
  }
 ]
}
`````

---

## `spec.py`

The 11 computed parameters (`COMPUTED`), their word lists, and the exact-preservation gates (`check`). Original file: `spec.py`, 440 lines.

`````python
"""What "deslopified" means, computed in code wherever it is countable.

Three groups, all generic (nothing here knows what the text is about):

  * `COMPUTED`: slop parameters scored 0..1 from the text itself: run-ons, sentence length, "and" chains, comma splices, staccato runs,
    dashes, exclamation marks and emoji, stock AI vocabulary, chatbot and meta phrases, "not X but Y". Exact, so they carry no Jev noise
    (Jev cannot see comma splices: lab E6, AUC 0.59-0.77).
  * `check(text, source)`: hard gates a rewrite must pass before it is scored. They protect the content: every number, URL, code span and
    proper name of the source survives, the document structure (headings, list items, code blocks) is unchanged, the length stays in range.
  * `sentence_report(text)`: the concrete breaches, quoted back to the writer so a repair is a precise edit.

Protected spans (fenced code, inline code, URLs, e-mail addresses) are masked before any prose check, so a URL with a dash or a
code sample with "!" is never counted as slop.
"""
from __future__ import annotations

import re
from collections import Counter
from dataclasses import dataclass, field
import preservation

# --------------------------------------------------------------------------- text structure
_FENCE = re.compile(r"(?ms)^[ \t]*(```|~~~).*?^[ \t]*\1[ \t]*$")
_INLINE = re.compile(r"`[^`\n]+`")
_URL = re.compile(r"https?://[^\s)>\]]+|www\.[^\s)>\]]+|[\w.+-]+@[\w-]+\.[\w.-]+")
_HEADING = re.compile(r"^\s{0,3}#{1,6}\s")
_LIST_ITEM = re.compile(r"^\s*(?:[-*+•]|\d+[.)])\s+")
_TABLE = re.compile(r"^\s*\|.*\|\s*$")
_QUOTE = re.compile(r"^\s*>")
_BOLD = re.compile(r"\*\*[^*\n]+\*\*|__[^_\n]+__")
_EMOJI = re.compile("[\U0001F300-\U0001FAFF☀-➿⭐⭕️]")
_DASH = re.compile(r"[–—]|\s-{1,2}\s|--")

_CURLY = str.maketrans({"‘": "'", "’": "'", "“": '"', "”": '"'})


def mask(text: str) -> str:
    """Editable prose with protected material blanked for style checks."""
    return preservation.editable_view(text)


def kind_of(line: str) -> str:
    """'blank' | 'heading' | 'list' | 'table' | 'quote' | 'prose' for one line."""
    if not line.strip():
        return "blank"
    if _HEADING.match(line):
        return "heading"
    if _LIST_ITEM.match(line):
        return "list"
    if _TABLE.match(line):
        return "table"
    if _QUOTE.match(line):
        return "quote"
    return "prose"


def _strip_inline_md(s: str) -> str:
    s = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", s)
    s = re.sub(r"(?<!\w)(\*{1,3})(?=\S)(.+?)(?<=\S)\1", r"\2", s)
    return re.sub(r"(?<!\w)(_{1,3})(?=\S)([^_\n]+?)(?<=\S)\1(?!\w)", r"\2", s)


def prose_sentences(text: str) -> list[str]:
    """The sentences of the running prose: no headings, list items, tables or code. A short line ending in ':' (a lead-in) and a
    greeting or sign-off line of three words or fewer are not sentences."""
    out = []
    for line in mask(text).split("\n"):
        if kind_of(line) not in ("prose", "quote"):
            continue
        line = _strip_inline_md(line.strip().lstrip(">").strip())
        for s in re.split(r"(?<=[.?!])\s+(?=[A-Z\"'(\[])", line):
            s = s.strip()
            if s and not (s.endswith(":") and len(s.split()) <= 6) and not (len(s.split()) <= 3 and "," in s and s.endswith(",")):
                out.append(s)
    return out


def words(text: str) -> list[str]:
    return re.findall(r"[A-Za-z0-9$%][A-Za-z0-9$%'_.-]*", mask(text))


def word_count(text: str) -> int:
    return len(text.split())


def structure(text: str) -> dict[str, int]:
    """Counts the rewrite has to keep: headings, list items, table rows, fenced code blocks."""
    kinds = [kind_of(line) for line in _FENCE.sub("", text).split("\n")]
    return {"headings": kinds.count("heading"), "list items": kinds.count("list"), "table rows": kinds.count("table"),
            "code blocks": len(_FENCE.findall(text)),
            "paragraphs": len([p for p in re.split(r'\n[ \t]*\n', text) if p.strip()])}


# --------------------------------------------------------------------------- lexicons (GitHub rule sets: stop-slop, humanizer, anti-ai-slop, slop-guard)
def _rx(*alts: str) -> re.Pattern:
    return re.compile(r"\b(?:" + "|".join(alts) + r")\b", re.I)


STOCK_RX = _rx(
    r"delv(?:e|es|ed|ing)", r"tapestry", r"(?:evolving|digital|business|competitive|ever-changing|modern)\s+landscape", r"realm",
    r"leverag(?:e|es|ed|ing)", r"seamless(?:ly)?", r"robust", r"unlock(?:s|ed|ing)?", r"unleash(?:es|ed|ing)?", r"streamlin(?:e|es|ed|ing)",
    r"empower(?:s|ed|ing|ment)?", r"elevat(?:e|es|ed|ing)", r"foster(?:s|ed|ing)?", r"harness(?:es|ed|ing)?", r"pivotal", r"crucial",
    r"testament", r"cornerstone", r"multifaceted", r"intricate", r"vibrant", r"bustling", r"meticulous(?:ly)?", r"commendable",
    r"game-?chang(?:er|ing)", r"cutting-edge", r"state-of-the-art", r"groundbreaking", r"transformative", r"revolutioni[sz](?:e|es|ed|ing)",
    r"holistic", r"synerg(?:y|ies)", r"paradigm", r"dive into", r"deep dive", r"navigate the (?:complexit\w+|landscape)", r"ever-evolving",
    r"fast-paced", r"underscor(?:e|es|ed|ing)", r"showcas(?:e|es|ed|ing)", r"boasts?", r"myriad", r"plethora", r"treasure trove", r"embark(?:s|ed|ing)?",
    r"supercharg(?:e|es|ed|ing)", r"world-class", r"best-in-class", r"next-level", r"unparalleled", r"unwavering", r"profound(?:ly)?",
    r"ultimate", r"endless possibilities", r"brighter tomorrow", r"beacon",
)
# phrases of an assistant or of a writer announcing what they are about to say
PHRASE_RX = _rx(
    r"i hope this (?:email |message |helps|finds)[^.!?\n]*", r"hope that helps", r"let me know if", r"feel free to", r"don't hesitate to", r"do not hesitate to",
    r"happy to help", r"(?:more than )?happy to assist", r"great question", r"as an ai", r"here's the thing", r"let me break (?:this|it) down",
    r"let's dive in", r"in this article,? we", r"without further ado", r"it(?:'s| is) (?:important|worth) (?:to )?(?:note|noting|remember|mention)\w*",
    r"it should be noted", r"you've got this", r"thank you so much for reaching out", r"sincerely apologi[sz]e", r"any inconvenience",
    r"we truly value", r"reach out", r"circle back", r"in today's (?:fast-paced|digital|modern|ever-changing)[^,.]*", r"at the end of the day",
    r"i am writing to express", r"i'm thrilled to", r"we are (?:thrilled|excited|delighted) to", r"i'm excited to",
    r"moving forward", r"in conclusion", r"in summary", r"to sum up", r"the key takeaway",
)
# "not X but Y" and its relatives
NEGPAR_RX = re.compile(r"\b(?:it(?:'s| is| isn't| is not)|this(?:'s| is| isn't| is not)|that(?:'s| is| isn't| is not)|(?:isn't|is not|wasn't|was not|aren't|are not))\s+(?:just|only|merely|simply)?\s*[^.!?\n]{0,60}?(?:,|—|;)?\s*(?:but|it's|it is|rather)\b|\bnot (?:just|only|merely)\b[^.!?\n]{0,70}\b(?:but|it's|also)\b", re.I)
# sentence-opening transitions that pad
TRANSITION_RX = re.compile(r"(?:^|(?<=[.!?]\s))(?:moreover|furthermore|additionally|in addition|notably|importantly|ultimately|overall|indeed|essentially|interestingly),", re.I | re.M)
CONJ_RX = re.compile(r"\b(?:and|but|or|so|yet|nor|because|while|although|though|since)\b", re.I)
AND_RX = re.compile(r"\band\b", re.I)
FILLER_RX = _rx(r"really", r"very", r"truly", r"incredibly", r"extremely", r"absolutely", r"literally", r"totally", r"highly", r"deeply", r"genuinely",
                r"fundamentally", r"remarkably", r"exceptionally", r"effortless(?:ly)?", r"truly", r"profoundly", r"significantly")


def stock_hits(text: str, allow: frozenset[str] = frozenset()) -> list[str]:
    """Stock AI words and phrases in the prose (not in code or links). `allow` holds lower-case words that may stay (the user's own
    words, or proper nouns the source capitalises)."""
    hits = [m.group(0) for m in STOCK_RX.finditer(mask(text))]
    return [h for h in hits if h.lower() not in allow]


def phrase_hits(text: str) -> list[str]:
    t = mask(text)
    return [m.group(0).strip() for m in PHRASE_RX.finditer(t)] + [m.group(0).strip(" ,") for m in TRANSITION_RX.finditer(t)]


def negpar_hits(text: str) -> list[str]:
    return [m.group(0) for m in NEGPAR_RX.finditer(mask(text))]


# --------------------------------------------------------------------------- limits (from GitHub rule sets; each checked against the corpus plain texts in tests)
SENT_MAX_WORDS = 25  # marketingskills copy-editing, slatedb simple-english, testng/circleci SentenceLength
CONJ_MAX = 3  # marketingskills copy-editing caps 3 per sentence
AND_PER_100 = 4.0  # "and" per 100 words (the old absolute cap of 5 only suited a 100-word text)
COMMA_MAX = 3  # circleci-docs Max3Commas
SHORT_WORDS, SHORT_RUN_MAX = 8, 3  # anti-ai-slop parataxis: no run of 4+ sentences of 8 words or fewer


def _shape(excess: float, step: float) -> float:
    """1.0 when the rule holds; otherwise below the 0.80 line and falling with the size of the breach."""
    return 1.0 if excess <= 0 else max(0.0, 0.79 - step * (excess - 1))


def _longest_short_run(sents: list[str]) -> int:
    run = best = 0
    for s in sents:
        run = run + 1 if len(s.split()) <= SHORT_WORDS else 0
        best = max(best, run)
    return best


def _max(xs) -> int:
    return max(xs, default=0)


# Comma splices: two complete sentences joined by only a comma (lab E6: Jev cannot see them). Looks for ", <subject> <verb>" and skips an
# introductory clause ("Since the build failed, we reran it.").
_PRON = r"(?:i|we|it|you|they|he|she|this|that|these|those|there|one|both|nothing|everything|everyone|nobody)(?:'(?:ve|d|ll|s|re|m))?"
_NOT_NOUN = r"(?!(?:that|which|who|whose|of|with|for|in|on|to|and|or|but|from|by|at)\b)"
_DET = r"(?:a|an|the|our|my|your|their|his|her|its|each|every|all)\s+" + _NOT_NOUN + r"[a-z]+(?:\s+" + _NOT_NOUN + r"[a-z]+)?"
_VERB = r"(?:is|are|was|were|can|could|will|would|should|may|might|do|does|did|has|have|had|must|went|saw|took|made|got|gave|came|ran|said|knew|felt|thought|found|told|left|kept|began|wrote|chose|spoke|brought|built|bought|paid|met|sent|lost|won|[a-z]+(?:s|ed))"
SPLICE_RX = re.compile(r",\s+(?:" + _PRON + r"|" + _DET + r")\s+" + _VERB + r"\b", re.I)
INTRO_RX = re.compile(r"^(?:since|if|when|because|although|though|while|once|as|after|before|until|unless|whether|whenever|where|even if|so that|"
                      r"with|in|on|at|by|for|from|to|during|throughout|despite|given|following|under|over|through|among|within|without|upon|according|"
                      r"having|being|using|looking|working|combined)\b", re.I)
OPEN_RX = re.compile(r"^(?:then|overall|however|notably|finally|first|second|third|next|also|still|yes|no|well|now|today|here|there|meanwhile|instead|otherwise|"
                     r"therefore|thus|sadly|luckily|honestly|ultimately|specifically|importantly|additionally|moreover|furthermore|indeed|again|similarly|"
                     r"likewise|besides|anyway|clearly|obviously|generally|basically|typically|usually|often|sometimes|please|hi|hello|dear|okay|ok|"
                     r"for example|for instance|in fact|of course|that said|as a result|in short)\b", re.I)


def comma_splices(text: str) -> list[str]:
    hits = []
    for s in prose_sentences(text):
        for m in SPLICE_RX.finditer(s):
            before = s[: m.start()]
            if before.count(",") == 0 and (INTRO_RX.match(s) or (OPEN_RX.match(s) and len(before.split()) <= 4)):  # an introductory word or clause, not two joined sentences
                continue
            hits.append(s[max(0, m.start() - 30) : m.end()])
    return hits


def n_dashes(text: str) -> int:
    lines = [ln for ln in mask(text).split("\n") if kind_of(ln) != "table" and not re.fullmatch(r"\s*[-=*_]{3,}\s*", ln)]  # table rules and --- are not dashes
    return len(_DASH.findall("\n".join(_LIST_ITEM.sub("", ln, count=1) for ln in lines)))  # a list marker is not a dash


def n_exclaim_emoji(text: str) -> int:
    return mask(text).count("!") + len(_EMOJI.findall(mask(text)))


def _and_excess(text: str) -> float:
    w = max(1, len(prose_words(text)))
    return len(AND_RX.findall(mask(text))) - AND_PER_100 * max(1.0, w / 100)


def prose_words(text: str) -> list[str]:
    return " ".join(prose_sentences(text)).split()


# the computed parameters: id -> score 0..1
COMPUTED: dict = {
    "len_sentence": lambda t: _shape(_max(len(s.split()) for s in prose_sentences(t)) - SENT_MAX_WORDS, 0.03),
    "conj": lambda t: _shape(_max(len(CONJ_RX.findall(s)) for s in prose_sentences(t)) - CONJ_MAX, 0.15),
    "and_chain": lambda t: _shape(_and_excess(t), 0.06),
    "commas": lambda t: _shape(_max(s.count(",") for s in prose_sentences(t)) - COMMA_MAX, 0.15),
    "staccato": lambda t: _shape(_longest_short_run(prose_sentences(t)) - SHORT_RUN_MAX, 0.2),
    "splice": lambda t: _shape(len(comma_splices(t)), 0.2),
    "dash": lambda t: _shape(n_dashes(t), 0.2),
    "bang": lambda t: _shape(n_exclaim_emoji(t), 0.2),
    "lex_stock": lambda t: _shape(len(stock_hits(t)), 0.2),
    "lex_phrase": lambda t: _shape(len(phrase_hits(t)), 0.2),
    "negpar_rx": lambda t: _shape(len(negpar_hits(t)), 0.2),
}


def sentence_report(text: str, allow: frozenset[str] = frozenset()) -> str:
    """The concrete breaches of the computed rules, for the writer's prompt. Empty when there are none."""
    out = []
    for s in prose_sentences(text):
        why = []
        n, c, k = len(s.split()), len(CONJ_RX.findall(s)), s.count(",")
        if n > SENT_MAX_WORDS:
            why.append(f"{n} words (max {SENT_MAX_WORDS})")
        if c > CONJ_MAX:
            why.append(f"{c} conjunctions (max {CONJ_MAX})")
        if k > COMMA_MAX:
            why.append(f"{k} commas (max {COMMA_MAX})")
        if why:
            out.append(f'- "{s[:70]}{"..." if len(s) > 70 else ""}" has ' + ", ".join(why))
    if _and_excess(text) > 0:
        out.append(f'- "and" appears {len(AND_RX.findall(mask(text)))} times (about {AND_PER_100:.0f} per 100 words is the limit)')
    for h in comma_splices(text):
        out.append(f'- comma splice: "...{h}..." joins two sentences with only a comma: use a period or a conjunction')
    run = _longest_short_run(prose_sentences(text))
    if run > SHORT_RUN_MAX:
        out.append(f"- {run} short sentences in a row (max {SHORT_RUN_MAX}): join two of them")
    if n_dashes(text):
        out.append("- dashes (em dash, en dash, spaced hyphen): use a comma, a colon or a new sentence")
    if n_exclaim_emoji(text):
        out.append("- exclamation marks or emoji: remove them")
    if (h := stock_hits(text, allow)):
        out.append("- stock AI words: " + ", ".join(sorted({x.lower() for x in h})) + ": use plain words")
    if (h := phrase_hits(text)):
        out.append("- chatbot, filler or announcing phrases: " + "; ".join(f'"{x[:40]}"' for x in h[:6]) + ": cut or say the point directly")
    if (h := negpar_hits(text)):
        out.append("- 'not X but Y' construction: " + "; ".join(f'"{x[:50]}"' for x in h[:3]) + ": state the point directly")
    return "\n".join(out)


# --------------------------------------------------------------------------- the source: what a rewrite must keep
_NUM = re.compile(r"(?<![\w.])(?:[-+−]\s*)?[$€£¥]?(?:[-+−]\s*)?(?:\d[\d,]*(?:\.\d+)?|\.\d+)(?:[eE][-+−]?\d+)?(?:\s*%)?")
_ALLCAPS = re.compile(r"\b[A-Z][A-Z0-9_]{2,}\b")


def numbers(text: str) -> list[str]:
    """Editable numeric occurrences in source order, preserving signs, currency, and exponents."""
    return [m.group(0).rstrip('.,') for m in _NUM.finditer(mask(text))]


def spans(text: str) -> list[str]:
    """Code spans, fenced blocks and URLs: they must come back unchanged."""
    return sorted([m.group(0) for m in _FENCE.finditer(text)] + [m.group(0) for m in _INLINE.finditer(_FENCE.sub("", text))] + [m.group(0).rstrip(".,;:") for m in _URL.finditer(_FENCE.sub("", text))])


_FUNCTION = {"the", "a", "an", "and", "or", "but", "if", "so", "we", "you", "they", "he", "she", "it", "this", "that", "these", "those", "there", "here",
             "when", "while", "as", "at", "in", "on", "of", "to", "for", "with", "from", "by", "our", "my", "your", "their", "his", "her", "its", "i", "is",
             "are", "was", "be", "can", "will", "not", "no", "yes", "please", "thanks", "thank", "hi", "hello", "dear", "best", "regards", "what", "why",
             "how", "who", "which", "then", "also", "now", "just", "let", "let's", "get", "don't", "i'm", "i've", "i'd", "i'll", "it's", "we're", "we've",
             "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "march", "april", "may", "june",
             "july", "august", "september", "october", "november", "december", "mr", "mrs", "ms", "dr"}


def names(text: str) -> set[str]:
    """Capitalised words that do not open a sentence or a clause (names, products, places) and ALL_CAPS identifiers, from the prose."""
    out = set()
    for line in mask(text).split("\n"):
        if kind_of(line) in ("heading", "table", "blank"):
            continue
        toks = re.findall(r"[A-Za-z][A-Za-z0-9_']*|[.!?:]", _strip_inline_md(line))
        short_line = 0 < len([t for t in toks if t not in ".!?:"]) <= 3 and not re.search(r"[.!?:]", line.strip())  # a sign-off or a name on its own line: "Tom", "Best,"
        for i, tok in enumerate(toks):
            if short_line and tok[0].isupper() and tok.lower() not in _FUNCTION:
                out.add(tok)
                continue
            if tok in ".!?:":
                continue
            if _ALLCAPS.fullmatch(tok):
                out.add(tok)
            elif i and tok[0].isupper() and toks[i - 1] not in ".!?:" and tok.lower() not in _FUNCTION:
                out.add(tok)
    return out


@dataclass(frozen=True)
class Source:
    """What is known about the text being deslopified. Built once; every try is checked against it."""

    text: str
    numbers: tuple = ()
    spans: tuple = ()
    names: frozenset = frozenset()
    structure: dict = field(default_factory=dict)
    words: int = 0
    profile: str = 'general'

    @classmethod
    def of(cls, text: str, profile: str = 'general') -> "Source":
        return cls(text, tuple(numbers(text)), tuple(spans(text)), frozenset(names(text)), structure(text), word_count(text), profile)

    @property
    def allow(self) -> frozenset[str]:
        """Slop words the source itself capitalises mid-sentence (a company called Harness, a product called Unlock): not slop there."""
        return frozenset(n.lower() for n in self.names)


# --------------------------------------------------------------------------- content recall: how much of the source's substance survives
_STOP = frozenset("""about above after again against all also although always among and another any are around because been before being below between both but
by can could did does doing done down during each either else even ever every few for from further had has have having her here hers him his how however
into its itself just least less like made make many may might more most much must myself neither never nor not now off often once only other our ours
out over own same shall she should since some such than that the their theirs them then there these they this those though through thus too under until
upon very was were what when where whether which while who whom whose why will with within without would yet you your yours""".split())


def _stem(w: str) -> str:
    for suf in ("ing", "ed", "es", "s", "ly"):
        if w.endswith(suf) and len(w) - len(suf) >= 4:
            return w[: -len(suf)]
    return w


def content_words(text: str) -> set[str]:
    """Stems of the substantive words in the text, leaving out the slop words themselves (a rewrite is meant to lose those)."""
    t = mask(text)
    for rx in (STOCK_RX, PHRASE_RX, NEGPAR_RX, TRANSITION_RX, FILLER_RX):
        t = rx.sub(" ", t)
    return {_stem(w) for w in re.findall(r"[a-z][a-z'-]{3,}", t.lower()) if w not in _STOP}


def content_recall(source: str, new: str) -> float:
    """Share of the source's substantive words (stemmed, slop words left out) that the rewrite still uses."""
    a = content_words(source)
    return len(a & content_words(new)) / len(a) if a else 1.0


# --------------------------------------------------------------------------- hard gates
LEN_MIN, LEN_MAX = 0.20, 1.30  # the rewrite's word count over the source's
DEGENERATE_WORDS = 6000




def _tidy(p: str) -> str:
    p = p.translate(_CURLY)
    p = re.sub(r"(?<=\d)\u2013(?=\d)", "-", p)  # a numeric range keeps its hyphen
    p = re.sub(r"(?<=[\w\"')\]])[ \t]*[\u2013\u2014][ \t]*(?=\S)|[ \t]+--?[ \t]+(?=\w)", ", ", p)
    p = re.sub(r"[ \t]+\n", "\n", p)
    return re.sub(r",(?:[ \t]*,)+", ",", p)


def normalize(text: str, profile: str = 'general') -> str:
    """Quotes straightened and dashes turned into commas. A formatting repair, not a content change, so not worth a rejected try.
    Paragraph breaks and list lines are kept; fenced code, inline code and links are left exactly as they are."""
    if profile == 'academic':
        return text
    out, last = [], 0
    for s in preservation.protected_spans(text):
        out += [_tidy(text[last:s.start]), s.text]
        last = s.end
    out.append(_tidy(text[last:]))
    return ''.join(out)


def restore_edges(text: str, original: str) -> str:
    """Keep a unit's original whitespace separators, even when a writer trims JSON text."""
    if not text.strip():
        return text
    prefix = re.match(r'\s*', original)[0]
    suffix = re.search(r'\s*$', original)[0]
    return prefix + text.strip() + suffix


def check(text: str, src: Source) -> list[str]:
    """The reasons a rewrite may not be scored (empty = fine): lost or invented numbers, links, code and names; a changed structure; a length
    outside the range. Each reason reads as an instruction, because it goes back to the writer in the repair."""
    problems: list[str] = preservation.exact_problems(src.text, text)
    n = word_count(text)
    if n > DEGENERATE_WORDS:
        problems.append(f"degenerate output: {n} words")
    if src.words:
        ratio = n / src.words
        if ratio < LEN_MIN:
            problems.append(f"too short: {n} words for a {src.words}-word text. Keep every fact, only shorten the wording")
        elif ratio > LEN_MAX:
            problems.append(f"too long: {n} words for a {src.words}-word text. Deslopifying removes words, it does not add them")
    a, b = list(src.numbers), numbers(text)
    lost = list((Counter(a) - Counter(b)).elements())
    new = list((Counter(b) - Counter(a)).elements())
    if lost:
        problems.append("missing numbers from the original: " + ", ".join(lost[:5]) + ". Keep every number")
    if new:
        problems.append("numbers that are not in the original: " + ", ".join(new[:5]) + ". Add no numbers")
    if not lost and not new and a != b:
        problems.append('numeric occurrences reordered. Keep figures attached to the same claims and in the same order')
    got = spans(text)
    miss = [s for s in dict.fromkeys(src.spans) if s not in got]
    if miss:
        problems.append("code or links changed or missing (they must stay character for character): " + ", ".join(s[:40] for s in miss[:3]))
    extra = [s for s in dict.fromkeys(got) if s not in src.spans]
    if extra:
        problems.append("code or links that are not in the original: " + ", ".join(s[:40] for s in extra[:3]))
    lost_names = sorted(x for x in src.names if not re.search(r"\b" + re.escape(x) + r"\b", text))
    if lost_names:
        problems.append("names missing from the original: " + ", ".join(lost_names[:5]) + ". Keep every name")
    original_words = {w.casefold() for w in re.findall(r"[A-Za-z][A-Za-z0-9_']*", src.text)}
    added_names = sorted(n for n in names(text) if n.casefold() not in original_words)
    if added_names:
        problems.append('new detected names: ' + ', '.join(added_names[:5]) + '. Add no names')
    st = structure(text)
    for k, v in src.structure.items():
        if st.get(k, 0) != v:
            problems.append(f"the original has {v} {k}, the rewrite has {st.get(k, 0)}. Keep the structure")
    if len(_BOLD.findall(text)) > len(_BOLD.findall(src.text)):
        problems.append("bold text added: keep the original's formatting")
    return problems
`````

---

## `preservation.py`

Protected spans, exact-problem detection, and the academic semantic audit. Original file: `preservation.py`, 177 lines.

`````python
"""Conservative Markdown protection and typed, bidirectional claim checks.

Exact checks protect syntax and occurrences. Semantic checks address relationships,
units, qualifications, and omissions that string matching cannot establish.
"""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass
import math
import re


@dataclass(frozen=True)
class Span:
    start: int
    end: int
    kind: str
    text: str


_HEADING = re.compile(r"(?m)^ {0,3}(#{1,6})\s+(.+?)\s*$")
_REFERENCES = re.compile(r"^(?:\d+[.)]?\s+)?(?:references|sources|bibliography|works cited)\s*$", re.I)
_PATTERNS = (
    ("code", re.compile(r"(?m)^ {0,3}(`{3,}|~{3,})[^\n]*\n[\s\S]*?^ {0,3}\1[ \t]*(?=\n|$)")),
    ("code", re.compile(r"(`+)([^`\n]+)\1")),
    ("table", re.compile(r"(?m)^[ \t]*\|[^\n]*\|[ \t]*$")),
    ("quotation", re.compile(r"(?m)^[ \t]*>[^\n]*(?:\n[ \t]*>[^\n]*)*")),
    ("footnote", re.compile(r"(?m)^ {0,3}\[\^[^\]\n]+\]:[^\n]*(?:\n(?:[ \t]{4}|\t)[^\n]*)*")),
    ("link", re.compile(r"!?\[[^\]\n]*\]\((?:[^()\n]|\([^()\n]*\))*\)")),
    ("url", re.compile(r"https?://[^\s)>\]]+|www\.[^\s)>\]]+|[\w.+-]+@[\w-]+\.[\w.-]+")),
    ("quotation", re.compile(r'“[^”]*”|(?<!\w)‘[^’\n]+’(?!\w)|"[^"\n]+"|(?<!\w)\x27[^\x27\n]+\x27(?!\w)')),
    ("citation", re.compile(r"\([^()\n]*(?:\b(?:18|19|20|21)\d{2}[a-z]?\b|\bn\.d\.|\bin press\b)[^()\n]*\)", re.I)),
    ("citation", re.compile(r"\[(?:\d+(?:\s*[-–,;]\s*\d+)*|\^[^\]\n]+)\]")),
    ("citation", re.compile(r"\\cite[a-zA-Z]*\*?(?:\[[^\]\n]*\]){0,2}\{[^}\n]+\}")),
)


def protected_spans(text: str) -> list[Span]:
    """Non-overlapping exact spans, outer blocks taking precedence over inline syntax.

Reference sections end at the next heading of the same or higher level. This is
deliberately a bounded Markdown recognizer, not an APA parser or a DOCX reader.
"""
    candidates = []
    headings = list(_HEADING.finditer(text))
    for i, h in enumerate(headings):
        if _REFERENCES.fullmatch(h[2].strip().strip('*_')):
            end = next((n.start() for n in headings[i + 1:] if len(n[1]) <= len(h[1])), len(text))
            candidates.append(Span(h.start(), end, 'references', text[h.start():end]))
        else:
            candidates.append(Span(h.start(), h.end(), 'heading', h[0]))
    for kind, pattern in _PATTERNS:
        candidates.extend(Span(m.start(), m.end(), kind, m[0]) for m in pattern.finditer(text))
    # Prefer outer blocks. Ignore any inline match crossing an already protected block.
    chosen = []
    for span in sorted(candidates, key=lambda s: (-(s.end - s.start), s.start)):
        if not any(span.start < old.end and old.start < span.end for old in chosen):
            chosen.append(span)
    return sorted(chosen, key=lambda s: s.start)


def editable_view(text: str) -> str:
    """Mask protected material without changing offsets or newlines."""
    chars = list(text)
    for span in protected_spans(text):
        chars[span.start:span.end] = ['\n' if c == '\n' else '\r' if c == '\r' else ' ' for c in span.text]
    return ''.join(chars)


def exact_problems(original: str, rewrite: str) -> list[str]:
    """Reject lost, duplicated, invented, changed, or reordered protected spans."""
    before, after = protected_spans(original), protected_spans(rewrite)
    a, b = Counter((s.kind, s.text) for s in before), Counter((s.kind, s.text) for s in after)
    errors = []
    for label, diff in [('missing or changed', a - b), ('added or duplicated', b - a)]:
        if diff:
            kinds = ', '.join(sorted({kind for kind, _ in diff}))
            errors.append(f'{label} protected material ({kinds}). Preserve it character for character and keep every occurrence')
    if a == b and [(s.kind, s.text) for s in before] != [(s.kind, s.text) for s in after]:
        errors.append('protected material reordered. Keep quotations, citations, and tables in their original order')
    return errors


def assertions(text: str) -> list[str]:
    """Review prose sentences in both directions, retaining inline evidence.

    A sentence can contain several assertions. These are bounded source passages,
    not a purported exhaustive set of machine-extracted facts.
    """
    spans = protected_spans(text)
    block_kinds = {'references', 'heading', 'table', 'code', 'footnote', 'quotation'}
    chars = list(text)
    for s in spans:
        # Inline quotations belong to the surrounding assertion. Whole quotes are
        # exact-protected and do not need a separate paraphrase judgment.
        if s.kind in block_kinds and (s.kind != 'quotation' or s.text.lstrip().startswith('>')):
            chars[s.start:s.end] = ['\n' if c == '\n' else ' ' for c in s.text]
    sentences = []
    abbreviations = re.compile(r'(?:\b(?:Dr|Mr|Mrs|Ms|Prof|Inc|Corp|p|pp)|\bet al|\bU\.S|\be\.g|\bi\.e)\.$', re.I)
    for paragraph in re.split(r'\n\s*\n', ''.join(chars)):
        paragraph = paragraph.strip()
        if not paragraph:
            continue
        inline = protected_spans(paragraph)
        start = 0
        for boundary in re.finditer(r'(?<=[.!?])\s+(?=[A-Z“"‘\x27])', paragraph):
            punctuation = boundary.start() - 1
            if any(s.start <= punctuation < s.end for s in inline) or abbreviations.search(paragraph[:boundary.start()]):
                continue
            sentences.append(paragraph[start:boundary.start()].strip())
            start = boundary.end()
        sentences.append(paragraph[start:].strip())
    return sentences


AUTO_ACCEPT = 0.85
REJECT_BELOW = 0.30
ACADEMIC_ADVISORY = frozenset({'len_sentence', 'conj', 'and_chain', 'commas', 'staccato', 'dash', 'hedge'})
ACADEMIC_INSTRUCTIONS = """ACADEMIC EDITING
Preserve every assertion, attribution, qualification, unit, date, and proposed or completed status.
Keep necessary uncertainty such as may, approximately, and suggests. Technical terms may stay.
Sentence length, conjunction counts, and punctuation are advisory; clarity does not require a fixed limit.
Do not edit quotations, citations, reference entries, headings, tables, links, footnotes, or code.
Keep citations attached to the same claims. Never invent a source or repair a source's factual content.
Do not remove an assertion simply to improve a style score. Leave clear passages unchanged.
"""


def audit_request(original: str, rewrite: str) -> tuple[dict, dict]:
    """Question wording and criteria live here so they can be audited together."""
    state = {'original': original, 'rewrite': rewrite,
             'original_passages': assertions(original), 'rewritten_passages': assertions(rewrite)}
    questions = {}
    for i, _ in enumerate(state['original_passages']):
        questions[f'preserved_{i}'] = {
            'instructions': f'Does `rewrite` retain every substantive assertion in `original_passages[{i}]`?',
            'criteria': {'true': 'Each assertion is present with the same relationships, units, conditions, qualifications, attribution, and certainty.',
                         'false': 'An assertion is missing or its meaning, relationship, condition, qualification, attribution, or certainty has changed.'}}
    for i, _ in enumerate(state['rewritten_passages']):
        questions[f'supported_{i}'] = {
            'instructions': f'Is every substantive assertion in `rewritten_passages[{i}]` supported by `original`?',
            'criteria': {'true': 'Every assertion is stated in the original or is a meaning-equivalent paraphrase.',
                         'false': 'A factual detail, explanation, inference, causal claim, or commitment goes beyond the original.'}}
    citations = [s for s in protected_spans(original) if s.kind == 'citation']
    state['original_citations'] = []
    occurrences = Counter()
    for i, span in enumerate(citations):
        occurrences[span.text] += 1
        state['original_citations'].append({'text': span.text, 'occurrence': occurrences[span.text]})
        questions[f'citation_{i}'] = {
            'instructions': f'Is occurrence {occurrences[span.text]} of `original_citations[{i}].text` attached to the same assertion in `rewrite` as in `original`?',
            'criteria': {'true': 'This citation occurrence remains attached to the same assertion, with the same attribution and scope.',
                         'false': 'This citation occurrence was reassigned to a different assertion or its attribution or scope changed.'}}
    return state, questions


@dataclass(frozen=True)
class Audit:
    probabilities: dict[str, float]
    expected: tuple[str, ...]

    @property
    def problems(self) -> list[str]:
        errors = []
        for key in self.expected:
            p = self.probabilities.get(key)
            if isinstance(p, bool) or not isinstance(p, (int, float)) or not math.isfinite(p) or not 0 <= p <= 1:
                errors.append(f'{key}: missing or invalid semantic answer; review required')
            elif p < AUTO_ACCEPT:
                status = 'not preserved' if p < REJECT_BELOW else 'uncertain; review required'
                errors.append(f'{key}: {status} ({p:.3f})')
        return errors

    @property
    def accepted(self) -> bool:
        return bool(self.expected) and not self.problems
`````

---

## `units.py`

Splits a long text into units of about 220 words and joins them back. Original file: `units.py`, 52 lines.

`````python
"""Lossless paragraph units; never cut a protected quotation or reference section."""
from __future__ import annotations

from dataclasses import dataclass
import preservation


@dataclass(frozen=True)
class Unit:
    text: str
    sep: str
    frozen: bool


def split_units(text: str, max_words: int = 220) -> list[Unit]:
    if max_words < 1:
        raise ValueError('max_words must be positive')
    protected = preservation.protected_spans(text)
    view = preservation.editable_view(text)
    blocks = []
    sep, body = '', ''
    offset, start = 0, 0
    for line in text.splitlines(keepends=True):
        inside = any(s.start < offset < s.end for s in protected)
        if not line.strip() and not inside:
            if body:
                blocks.append((sep, body, not view[start:offset].strip()))
                sep, body = '', ''
            sep += line
        else:
            if not body:
                start = offset
            body += line
        offset += len(line)
    if body:
        blocks.append((sep, body, not view[start:offset].strip()))
    elif sep:
        blocks.append((sep, '', True))
    groups = []
    for sep, body, frozen in blocks:
        if groups and not frozen and not groups[-1].frozen and len((groups[-1].text + body).split()) <= max_words:
            last = groups.pop()
            groups.append(Unit(last.text + sep + body, last.sep, False))
        else:
            groups.append(Unit(body, sep, frozen))
    return groups


def join_units(texts: list[str], units: list[Unit]) -> str:
    if len(texts) != len(units):
        raise ValueError('Each unit needs exactly one result')
    return ''.join(u.sep + t for u, t in zip(units, texts))
`````
