"""Shared prose analysis, localized screening evidence, and preservation checks.

Counts and regex matches are deterministic observations, not quality judgments.
The eleven historical COMPUTED scores remain diagnostic compatibility helpers;
mandatory hybrid criteria require contextual judgments in the engine. The same
offset-preserving analysis view feeds words, sentences, findings, and Jev.
"""

from __future__ import annotations

import re
from collections import Counter
from dataclasses import dataclass, field

from policy import preservation

NORMALIZER_VERSION = "2.0"
SEGMENTER_VERSION = "2.0"

# --------------------------------------------------------------------------- text structure
_FENCE = re.compile(r"(?ms)^[ \t]*(```|~~~).*?^[ \t]*\1[ \t]*$")
_INLINE = re.compile(r"`[^`\n]+`")
_URL = re.compile(r"https?://[^\s)>\]]+|www\.[^\s)>\]]+|[\w.+-]+@[\w-]+\.[\w.-]+")
_HEADING = re.compile(r"^\s{0,3}#{1,6}\s")
_LIST_ITEM = re.compile(r"^\s*(?:[-*+•]|\d+[.)])\s+")
_TABLE = re.compile(r"^\s*\|.*\|\s*$")
_QUOTE = re.compile(r"^\s*>")
_BOLD = re.compile(r"\*\*[^*\n]+\*\*|__[^_\n]+__")
# Explicit emoji presentation characters/sequences, not the whole dingbat or
# mathematical-symbol blocks. A variation selector by itself is not an emoji.
_EMOJI_BASE = (
    r"[\U0001F300-\U0001FAFF]"
    r"|[⌚⌛⏩⏪⏫⏬⏰⏳☔☕♈-♓♿⚓⚡⚪⚫⚽⚾⛄⛅⛎⛔⛪⛲⛳⛵⛺⛽✅✊✋✨❌❎❓❔❕❗➰➿⬛⬜⭐⭕]"
    r"|[☀☁☂☃☄☎☑☘☝☠☢☣☦☪☮☯☸☹☺♀♂♟♠♣♥♦♨♻⚒⚔⚕⚖⚗⚙⚛⚜⚠⚰⚱⛏⛑⛓⛩⛰⛱⛴⛷⛸⛹✂✈✉✌✍✏✒✔✖✝✡✳✴❄❇❣❤➡]\ufe0f"
)
_EMOJI = re.compile(
    r"(?:[\U0001F1E6-\U0001F1FF]{2}|[0-9#*]\ufe0f?\u20e3|(?:"
    + _EMOJI_BASE
    + r")(?:\ufe0f|[\U0001F3FB-\U0001F3FF])*(?:\u200d(?:"
    + _EMOJI_BASE
    + r")(?:\ufe0f|[\U0001F3FB-\U0001F3FF])*)*)"
)
_DASH = re.compile(r"[–—]|\s-{1,2}\s|--")

_CURLY = str.maketrans({"‘": "'", "’": "'", "“": '"', "”": '"'})


def analysis_view(
    text: str, profile: str = "general", *, semantic: bool = False
) -> str:
    """Offset-preserving prose, with protected material and Markdown syntax masked.

    Both profiles analyze the same characters; their rubrics supply context.
    List contents are visible. Smart apostrophes are normalized only in this
    analysis copy, never in the returned document. Semantic mode retains inline
    evidence for preservation checks while still excluding frozen block content.
    This is a bounded Markdown recognizer, not a complete CommonMark parser.
    """
    if profile not in {"general", "academic"}:
        raise ValueError(f"Unknown profile: {profile}")
    chars = list(text)
    for span in preservation.protected_spans(text):
        is_block = (
            span.kind in {"references", "heading", "table", "footnote"}
            or (span.kind == "code" and "\n" in span.text)
            or (span.kind == "quotation" and span.text.lstrip().startswith(">"))
        )
        if not semantic or is_block:
            chars[span.start : span.end] = [
                "\n" if c == "\n" else "\r" if c == "\r" else " " for c in span.text
            ]
    view = "".join(chars)
    # Mask markers, not the list contents; preserve coordinates into original.
    for m in re.finditer(r"(?m)^\s{0,3}(?:[-*+•]|\d+[.)])[^\S\n]+", view):
        chars[m.start() : m.end()] = ["\n" if c == "\n" else " " for c in m[0]]
    for m in re.finditer(r"(?m)^[ \t]*(?:[-*_][ \t]*){3,}$", view):
        chars[m.start() : m.end()] = [" " for _ in m[0]]
    # Emphasis markup is not a word and is not itself punctuation evidence.
    for m in re.finditer(r"(?<!\w)(\*{1,3}|_{1,3})(?=\S)(.+?)(?<=\S)\1(?!\w)", view):
        for a, b in (
            (m.start(), m.start() + len(m[1])),
            (m.end() - len(m[1]), m.end()),
        ):
            chars[a:b] = [" "] * (b - a)
    return "".join(chars).translate(str.maketrans({"‘": "'", "’": "'"}))


def mask(text: str) -> str:
    """Compatibility name for the shared editable analysis view."""
    return analysis_view(text)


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


_WORD = re.compile(
    r"\d+(?:[,.]\d+)*(?:[eE][+−-]?\d+)?|[^\W_]+(?:'[^\W_]+)*(?:-[^\W_]+(?:'[^\W_]+)*)*",
    re.UNICODE,
)
_ABBREVIATION = re.compile(
    r"(?:\b(?:Dr|Mr|Mrs|Ms|Prof|Sr|Jr|St|Inc|Corp|Ltd|vs|etc|Fig|Figs|Eq|Eqs|No|Nos|Vol|pp|p)|\bet al|\bU\.S|\bU\.K|\be\.g|\bi\.e)\.$",
    re.I,
)


@dataclass(frozen=True)
class Sentence:
    start: int
    end: int
    text: str
    block: int

    @property
    def words(self) -> tuple[str, ...]:
        return tuple(m[0] for m in _WORD.finditer(self.text))


def sentence_spans(
    text: str, profile: str = "general", *, semantic: bool = False
) -> list[Sentence]:
    """Prose sentences with stable source offsets, including prose in list items.

    Soft-wrapped lines are one paragraph. A new list item is a separate block.
    Decimal points, initials, common abbreviations, and inline evidence do not
    create accidental boundaries. The detector is deliberately conservative.
    """
    view = analysis_view(text, profile, semantic=semantic)
    blocks: list[tuple[int, int]] = []
    start: int | None = None
    offset = 0
    for original_line in text.splitlines(keepends=True):
        end = offset + len(original_line)
        line = view[offset:end]
        if not line.strip():
            if start is not None:
                blocks.append((start, offset))
                start = None
        else:
            if _LIST_ITEM.match(original_line) and start is not None:
                blocks.append((start, offset))
                start = None
            if start is None:
                start = offset
        offset = end
    if start is not None:
        blocks.append((start, len(text)))
    out: list[Sentence] = []
    inline = preservation.protected_spans(text) if semantic else []
    for block, (lo, hi) in enumerate(blocks):
        begin = lo
        for m in re.finditer(r"[.!?]+(?=\s|$)", view[lo:hi]):
            end = lo + m.end()
            punctuation = lo + m.start()
            if any(s.start <= punctuation < s.end for s in inline):
                continue
            prefix = view[begin:end]
            if m[0] == "." and (
                _ABBREVIATION.search(prefix) or re.search(r"\b[A-Z]\.$", prefix)
            ):
                continue
            _append_sentence(out, view, begin, end, block)
            begin = end
        _append_sentence(out, view, begin, hi, block)
    return out


def _append_sentence(
    out: list[Sentence], view: str, lo: int, hi: int, block: int
) -> None:
    while lo < hi and view[lo].isspace():
        lo += 1
    while hi > lo and view[hi - 1].isspace():
        hi -= 1
    if hi > lo and _WORD.search(view[lo:hi]):
        out.append(Sentence(lo, hi, view[lo:hi], block))


def prose_sentences(text: str) -> list[str]:
    return [s.text for s in sentence_spans(text)]


def words(text: str) -> list[str]:
    return [m[0] for m in _WORD.finditer(analysis_view(text))]


def word_count(text: str) -> int:
    return len(text.split())


def structure(text: str) -> dict[str, int]:
    """Document counts derived from the same protected-span parser as scoring."""
    protected = preservation.protected_spans(text)
    chars = list(text)
    for span in protected:
        if span.kind in {"code", "table", "quotation", "footnote"}:
            chars[span.start : span.end] = [
                "\n" if c == "\n" else " " for c in span.text
            ]
    kinds = [kind_of(line) for line in "".join(chars).split("\n")]
    return {
        "headings": kinds.count("heading"),
        "list items": kinds.count("list"),
        "table rows": sum(
            len(span.text.strip().splitlines())
            for span in protected
            if span.kind == "table"
        ),
        "code blocks": sum(
            bool(re.match(r"^ {0,3}(?:`{3,}|~{3,})", span.text))
            for span in protected
            if span.kind == "code"
        ),
        "paragraphs": len([p for p in re.split(r"\n[ \t]*\n", text) if p.strip()]),
    }


# --------------------------------------------------------------------------- lexicons (GitHub rule sets: stop-slop, humanizer, anti-ai-slop, slop-guard)
def _rx(*alts: str) -> re.Pattern:
    return re.compile(r"\b(?:" + "|".join(alts) + r")\b", re.I)


STOCK_RX = _rx(
    r"delv(?:e|es|ed|ing)",
    r"tapestry",
    r"(?:evolving|digital|business|competitive|ever-changing|modern)\s+landscape",
    r"realm",
    r"leverag(?:e|es|ed|ing)",
    r"seamless(?:ly)?",
    r"robust",
    r"unlock(?:s|ed|ing)?",
    r"unleash(?:es|ed|ing)?",
    r"streamlin(?:e|es|ed|ing)",
    r"empower(?:s|ed|ing|ment)?",
    r"elevat(?:e|es|ed|ing)",
    r"foster(?:s|ed|ing)?",
    r"harness(?:es|ed|ing)?",
    r"pivotal",
    r"crucial",
    r"testament",
    r"cornerstone",
    r"multifaceted",
    r"intricate",
    r"vibrant",
    r"bustling",
    r"meticulous(?:ly)?",
    r"commendable",
    r"game-?chang(?:er|ing)",
    r"cutting-edge",
    r"state-of-the-art",
    r"groundbreaking",
    r"transformative",
    r"revolutioni[sz](?:e|es|ed|ing)",
    r"holistic",
    r"synerg(?:y|ies)",
    r"paradigm",
    r"dive into",
    r"deep dive",
    r"navigate the (?:complexit\w+|landscape)",
    r"ever-evolving",
    r"fast-paced",
    r"underscor(?:e|es|ed|ing)",
    r"showcas(?:e|es|ed|ing)",
    r"myriad",
    r"plethora",
    r"treasure trove",
    r"embark(?:s|ed|ing)?",
    r"supercharg(?:e|es|ed|ing)",
    r"world-class",
    r"best-in-class",
    r"next-level",
    r"unparalleled",
    r"unwavering",
    r"profound(?:ly)?",
    r"ultimate",
    r"endless possibilities",
    r"brighter tomorrow",
    r"beacon",
)
# Each parameter owns its own locator; PHRASE_RX is the union kept for filler hints and old lab tools.
CHATBOT_RX = _rx(
    r"i hope this (?:email |message |helps|finds)[^.!?\n]*",
    r"hope that helps",
    r"let me know if",
    r"feel free to",
    r"don't hesitate to",
    r"do not hesitate to",
    r"happy to help",
    r"(?:more than )?happy to assist",
    r"great question",
    r"you've got this",
    r"thank you so much for reaching out",
    r"sincerely apologi[sz]e",
    r"any inconvenience",
    r"we truly value",
    r"(?:i'm|i am|we're|we are) (?:thrilled|excited|delighted|pleased|happy) to(?: (?:say|share|report|announce)(?: that)?)?",
    r"i am writing to express",
    r"what a (?:great|wonderful|fantastic) (?:question|idea)",
    r"you're absolutely right",
)
META_RX = _rx(
    r"let me break (?:this|it) down",
    r"in this (?:article|post|guide|essay|section),? (?:we|i)(?:'ll| will)?",
    r"without further ado",
    r"it(?:'s| is) (?:important|worth|crucial|essential) (?:to )?(?:note|noting|remember|mention|highlight)\w*",
    r"it should be noted",
    r"(?:as )?(?:mentioned|noted|discussed) (?:above|earlier|previously)",
    r"this (?:article|post|guide|section) (?:will )?(?:explore|discuss|examine|cover)s?",
    r"here(?:'s| is) (?:a |an |the |my )?(?:quick |brief |short )?(?:summary|overview|breakdown|rundown|recap)(?: of (?:what i (?:found|learned)|the \w+))?",
)
AI_RX = _rx(
    r"as an ai(?: language model| assistant)?",
    r"as of my (?:last|latest) (?:update|training)",
    r"my (?:knowledge|training) (?:cutoff|data)",
    r"i (?:don't|do not|cannot|can't) (?:browse|access) (?:the internet|real-time)",
    r"i'm (?:just )?an ai",
    r"i am (?:just )?an ai",
)
SUMMARY_RX = re.compile(
    r"(?:^|(?<=[.!?]\s))(?:in summary|in conclusion|to sum (?:it )?up|to summari[sz]e|in short|in a nutshell|the key takeaway(?: here)? is|overall)\b",
    re.I | re.M,
)
CLICHE_RX = _rx(
    r"at the end of the day",
    r"move the needle",
    r"low-hanging fruit",
    r"circle back",
    r"touch base",
    r"think outside the box",
    r"take it to the next level",
    r"hit the ground running",
    r"on the same page",
    r"a perfect storm",
    r"the elephant in the room",
    r"tip of the iceberg",
    r"double-edged sword",
    r"win-win",
    r"moving forward",
    r"going forward",
    r"reach out",
    r"push the envelope",
    r"level the playing field",
    r"a no-brainer",
    r"bang for (?:your|the) buck",
    r"when all is said and done",
)
URGENCY_RX = _rx(
    r"now more than ever",
    r"more (?:important|crucial|critical|essential) than ever",
    r"in (?:today's|this) (?:fast-paced|digital|modern|ever-changing|rapidly (?:changing|evolving))[^,.\n]*",
    r"in an (?:era|age|world) (?:of|where|when)",
    r"in (?:the|this) (?:modern|digital) (?:era|age|world)",
    r"as (?:technology|the world) (?:continues to )?evolv\w*",
    r"of our (?:time|times|era|age|generation)",
)
READER_RX = _rx(
    r"you might (?:be )?(?:wonder|ask)\w*",
    r"you may (?:be )?wonder\w*",
    r"let's (?:explore|dive|delve|take a (?:closer )?look|break (?:it|this) down|unpack)\w*",
    r"let us explore",
    r"imagine (?:a world|this|if)",
    r"picture this",
    r"have you ever wondered",
)
COPULA_RX = _rx(
    r"serv(?:es|ed|ing|e) as",
    r"st(?:ands|ood|anding) as",
    r"acts? as",
    r"acted as",
    r"functions? as",
    r"boast(?:s|ed|ing)?",
)
CHALLENGE_RX = re.compile(
    r"\bdespite (?:its|these|the|their|some|many|all)\b[^.!?\n]{0,50}\bchallenges\b|\bcontinues? to (?:thrive|flourish|evolve|grow|shape|inspire)\b|"
    r"\bfuture (?:looks|remains|is) (?:bright|promising)\b|\bpoised (?:to|for) (?:growth|success|continued)\b",
    re.I,
)
ENUM_RX = re.compile(
    r"(?:^|(?<=[.!?]\s))(?:first(?:ly)?|second(?:ly)?|third(?:ly)?|fourth(?:ly)?|lastly|last but not least|to begin with)\b,?",
    re.I | re.M,
)
PHRASE_RX = re.compile(
    "|".join(
        rx.pattern
        for rx in (CHATBOT_RX, META_RX, SUMMARY_RX, CLICHE_RX, URGENCY_RX, READER_RX)
    ),
    re.I | re.M,
)
# "not X but Y" and its relatives
NEGPAR_RX = re.compile(
    r"\b(?:it(?:'s| is| isn't| is not)|this(?:'s| is| isn't| is not)|that(?:'s| is| isn't| is not)|(?:isn't|is not|wasn't|was not|aren't|are not))\s+(?:just|only|merely|simply)?\s*[^.!?\n]{0,60}?(?:,|—|;)?\s*(?:but|it's|it is|rather)\b|\bnot (?:just|only|merely)\b[^.!?\n]{0,70}\b(?:but|it's|also)\b",
    re.I,
)
# sentence-opening transitions that pad
TRANSITION_RX = re.compile(
    r"(?:^|(?<=[.!?]\s))(?:moreover|furthermore|additionally|in addition|notably|importantly|ultimately|overall|indeed|essentially|interestingly),",
    re.I | re.M,
)
FILLER_RX = _rx(
    r"really",
    r"very",
    r"truly",
    r"incredibly",
    r"extremely",
    r"absolutely",
    r"literally",
    r"totally",
    r"highly",
    r"deeply",
    r"genuinely",
    r"fundamentally",
    r"remarkably",
    r"exceptionally",
    r"effortless(?:ly)?",
    r"truly",
    r"profoundly",
    r"significantly",
)


def stock_hits(text: str, allow: frozenset[str] = frozenset()) -> list[str]:
    """Stock AI words and phrases in the prose (not in code or links). `allow` holds lower-case words that may stay (the user's own
    words, or proper nouns the source capitalises)."""
    allowed = {str(a).translate(_CURLY).casefold() for a in allow}
    return [
        m[0] for m in STOCK_RX.finditer(mask(text)) if m[0].casefold() not in allowed
    ]


def phrase_hits(text: str) -> list[str]:
    t = mask(text)
    return [m.group(0).strip() for m in PHRASE_RX.finditer(t)] + [
        m.group(0).strip(" ,") for m in TRANSITION_RX.finditer(t)
    ]


def negpar_hits(text: str) -> list[str]:
    return [m.group(0) for m in NEGPAR_RX.finditer(mask(text))]


_NEGPAR_HEAD = re.compile(
    r"^.*?\b(?:just|only|merely|simply)\b|^.*?(?:n't|\bnot)\b", re.I
)
_NEGPAR_TAIL = re.compile(r"\b(?:but|it's|it is|rather|also)$", re.I)


def negpar_frame(match: str) -> str:
    """The frame words of a "not just X, but Y" match, with the content between them elided.

    NEGPAR_RX spans up to 70 characters, so the match itself carries the claim X
    ("isn't just a technical upgrade — it's"); only "isn't just … it's" is decoration.
    """
    match = match.strip(" ,")
    head, tail = _NEGPAR_HEAD.match(match), _NEGPAR_TAIL.search(match)
    if not head or not tail or tail.start() <= head.end():
        return match
    return f"{head[0]} … {tail[0]}"


def without_filler(text: str) -> str:
    """The text with every listed filler span (stock words and phrases, contrast frames, padding transitions, intensifiers) blanked.

    Used to decide which meaning checks a passage needs: a negation or condition word that only occurs inside removable
    filler ("don't hesitate to", "not just X, but") is not a claim the rewrite must keep.
    """
    t = mask(text)
    for rx in (STOCK_RX, PHRASE_RX, NEGPAR_RX, TRANSITION_RX, FILLER_RX):
        t = rx.sub(lambda m: " " * len(m.group(0)), t)
    return t


def filler_hits(text: str) -> list[str]:
    """Stock words, stock phrases, "not merely X; rather Y" frames, padding transitions and intensifiers, in order of appearance.
    The meaning check may treat these as removable decoration; the judge still decides whether one carries a claim.
    A contrast frame is listed by its frame words only: the content inside it is never offered as filler."""
    t = mask(text)
    found = {
        (m.start(), m.group(0).strip(" ,"))
        for rx in (STOCK_RX, PHRASE_RX, TRANSITION_RX, FILLER_RX)
        for m in rx.finditer(t)
    }
    found |= {(m.start(), negpar_frame(m.group(0))) for m in NEGPAR_RX.finditer(t)}
    return list(dict.fromkeys(phrase for _, phrase in sorted(found)))


def _shape(excess: float, step: float) -> float:
    """1.0 when the rule holds; otherwise below the 0.80 line and falling with the size of the breach."""
    return 1.0 if excess <= 0 else max(0.0, 0.79 - step * max(0.0, excess - 1))


def _dash_matches(view: str):
    for match in _DASH.finditer(view):
        # Numeric ranges and signs are content, not rhetorical punctuation.
        before, after = view[: match.start()].rstrip(), view[match.end() :].lstrip()
        if before and after and before[-1].isdigit() and after[0].isdigit():
            continue
        yield match


def n_dashes(text: str) -> int:
    return sum(1 for _ in _dash_matches(analysis_view(text)))


def n_exclaim_emoji(text: str) -> int:
    view = analysis_view(text)
    return len(list(re.finditer(r"!(?!=)", view))) + len(list(_EMOJI.finditer(view)))


def prose_words(text: str) -> list[str]:
    return words(text)


def findings(text: str, allow=(), profile: str = "general") -> list[dict]:
    """Localized candidates for contextual review, never acceptance decisions.

    ``start``/``end`` are Unicode character offsets into the unmodified input,
    so ``text[start:end]`` always equals each record's ``text``. Counts and
    screening limits only explain why a span was selected. Absence of findings
    never supplies a passing model answer. Every hybrid rule is judged.
    """
    view = analysis_view(text, profile)
    allowed = {str(a).translate(_CURLY).casefold() for a in allow}
    out: list[dict] = []

    def add(pid, start, end, reason, observed, limit, *, scope="sentence"):
        out.append(
            {
                "parameter_id": pid,
                "start": start,
                "end": end,
                "text": text[start:end],
                "reason": reason,
                "observed": observed,
                "screening_limit": limit,
                "scope": scope,
            }
        )

    sentences = sentence_spans(text, profile)
    for pid, rx, reason in (
        (
            "stock",
            STOCK_RX,
            "Stock wording candidate; preserve allowed terminology and judge its actual use.",
        ),
        (
            "chatbot",
            CHATBOT_RX,
            "Assistant phrase candidate; keep a real apology, thanks, greeting or request.",
        ),
        (
            "meta",
            META_RX,
            "Announcing phrase candidate; keep signposting the reader needs.",
        ),
        (
            "transition_overuse",
            TRANSITION_RX,
            "Sentence-opening transition candidate; assess whether it marks a real logical relation.",
        ),
        (
            "copula_avoid",
            COPULA_RX,
            "Copula substitute candidate; a literal role or function is fine.",
        ),
        ("ai_disclosure", AI_RX, "AI self-reference candidate; text about AI is fine."),
        (
            "section_summary",
            SUMMARY_RX,
            "Recap candidate; a conclusion of a long document may be needed.",
        ),
        (
            "urgency_frame",
            URGENCY_RX,
            "Urgency or era frame candidate; a specific time statement is fine.",
        ),
        (
            "reader_address",
            READER_RX,
            "Scripted reader address candidate; direct instructions are fine.",
        ),
        (
            "challenges_formula",
            CHALLENGE_RX,
            "Challenges-and-prospects formula candidate.",
        ),
        (
            "enumeration_scaffold",
            ENUM_RX,
            "Ordinal scaffolding candidate; real ordered steps are fine.",
        ),
    ):
        for match in rx.finditer(view):
            if pid == "stock" and match[0].casefold() in allowed:
                continue
            lo, hi = match.start(), match.end()
            while lo < hi and view[lo] in " ,":
                lo += 1
            while hi > lo and view[hi - 1] in " ,":
                hi -= 1
            add(pid, lo, hi, reason, 1, 0, scope="occurrence")
    run: list[Sentence] = []
    for sentence in sentences + [None]:
        first = sentence.words[0].casefold() if sentence and sentence.words else None
        if run and (first is None or first != run[0].words[0].casefold()):
            if len(run) >= OPENER_RUN_MIN:
                add(
                    "opener_repetition",
                    run[0].start,
                    run[-1].end,
                    f'{len(run)} consecutive sentences open with "{run[0].words[0]}".',
                    len(run),
                    OPENER_RUN_MIN - 1,
                    scope="paragraph",
                )
            run = []
        if first is not None:
            run.append(sentence)
    out.extend(_format_findings(text))
    return sorted(out, key=lambda f: (f["start"], f["end"], f["parameter_id"]))


OPENER_RUN_MIN = 3
_TITLE_MINOR = frozenset(
    "a an the and but or nor for so yet of in on at to by up as via vs per with from into onto over than".split()
)
_BOLD_LEADIN = re.compile(
    r"(?m)^[ \t]*(?:[-*+•][ \t]+|\d+[.)][ \t]+)?(\*\*|__)[^*_\n]{1,60}?:?\1:?"
)
_EMPHASIS = re.compile(
    r"(?<![\w*_])(\*\*|__|\*|_)(?=\S)([^*_\n]{1,80}?)(?<=\S)\1(?![\w*_])"
)


def format_view(text: str) -> str:
    """Offset-preserving copy with frozen material masked but headings and emphasis markers kept, for format locators."""
    chars = list(text)
    for span in preservation.protected_spans(text):
        if span.kind != "heading":
            chars[span.start : span.end] = [
                "\n" if c == "\n" else " " for c in span.text
            ]
    return "".join(chars)


def _format_findings(text: str) -> list[dict]:
    view, out = format_view(text), []

    def add(pid, start, end, reason, scope="occurrence"):
        out.append(
            {
                "parameter_id": pid,
                "start": start,
                "end": end,
                "text": text[start:end],
                "reason": reason,
                "observed": 1,
                "screening_limit": 0,
                "scope": scope,
            }
        )

    leadins = [(m.start(1), m.end()) for m in _BOLD_LEADIN.finditer(view)]
    for lo, hi in leadins:
        add(
            "bold_leadin",
            lo,
            hi,
            "Bold lead-in label candidate; keep labels the original had.",
        )
    for m in _EMPHASIS.finditer(view):
        if (
            not any(lo <= m.start() < hi for lo, hi in leadins)
            and kind_of(view[view.rfind("\n", 0, m.start()) + 1 : m.start() + 1])
            != "heading"
        ):
            add(
                "bold_emphasis",
                m.start(),
                m.end(),
                "Emphasis candidate; keep emphasis the original had.",
            )
    for m in re.finditer(r"(?m)^ {0,3}#{1,6}[ \t]+(.+?)[ \t#]*$", view):
        words_ = re.findall(r"[A-Za-z][\w'’-]*", m[1])
        major = [w for w in words_[1:] if w.casefold() not in _TITLE_MINOR]
        if (
            len(words_) >= 3
            and len(major) >= 2
            and all(w[0].isupper() for w in major)
            and not all(w.isupper() for w in major)
        ):
            add(
                "heading_style",
                m.start(1),
                m.end(1),
                "Title Case heading candidate; original headings are protected and only reported.",
            )
    return out


def capped(rows: list[dict], limit: int = 6) -> list[dict]:
    """At most `limit` candidates per parameter, in document order; the parameter's own question covers the rest."""
    seen: dict[str, int] = {}
    kept = []
    for row in rows:
        n = seen.get(row["parameter_id"], 0)
        if n < limit:
            kept.append(row)
        seen[row["parameter_id"]] = n + 1
    return kept


HYBRID_IDS = (
    "ai_disclosure",
    "bold_emphasis",
    "bold_leadin",
    "challenges_formula",
    "chatbot",
    "copula_avoid",
    "enumeration_scaffold",
    "heading_style",
    "meta",
    "opener_repetition",
    "reader_address",
    "section_summary",
    "stock",
    "transition_overuse",
    "urgency_frame",
)


def computed_scores(text: str, allow=(), profile: str = "general") -> dict[str, float]:
    """Historical count-based diagnostic scores; never a contextual pass gate."""
    rows = findings(text, allow, profile)
    groups = {pid: [f for f in rows if f["parameter_id"] == pid] for pid in COMPUTED}
    steps = {"opener_repetition": 0.20}
    result = {}
    for pid, candidates in groups.items():
        if pid in steps:
            excess = max(
                (f["observed"] - f["screening_limit"] for f in candidates), default=0
            )
        else:
            excess = len(candidates)
        result[pid] = _shape(excess, steps.get(pid, 0.2))
    return result


# Diagnostic helpers for lab tools and old records. The battery marks these IDs
# as hybrid, so their numeric proxies cannot approve text.
COMPUTED: dict = {
    pid: (lambda text, _pid=pid: computed_scores(text)[_pid]) for pid in HYBRID_IDS
}


def sentence_report(
    text: str, allow: frozenset[str] = frozenset(), profile: str = "general"
) -> str:
    """Concrete candidates for writers; avoid instructing deletion on a count alone."""
    return "\n".join(
        f"- {row['parameter_id']} [{row['start']}:{row['end']}]: {row['text'][:180]!r}. {row['reason']} "
        f"(observed {row['observed']}; screening reference {row['screening_limit']})"
        for row in findings(text, allow, profile)
    )


# --------------------------------------------------------------------------- the source: what a rewrite must keep
_NUM = re.compile(
    r"(?<![\w.])(?:[-+−]\s*)?[$€£¥]?(?:[-+−]\s*)?(?:\d[\d,]*(?:\.\d+)?|\.\d+)(?:[eE][-+−]?\d+)?(?:\s*%)?"
)
_ALLCAPS = re.compile(r"\b[A-Z][A-Z0-9_]{2,}\b")


def numbers(text: str) -> list[str]:
    """Editable numeric occurrences in source order, preserving signs, currency, and exponents."""
    return [m.group(0).rstrip(".,") for m in _NUM.finditer(mask(text))]


def spans(text: str) -> list[str]:
    """Code and link occurrences from the shared exact-preservation parser."""
    return sorted(
        span.text
        for span in preservation.protected_spans(text)
        if span.kind in {"code", "link", "url"}
    )


_FUNCTION = {
    "the",
    "a",
    "an",
    "and",
    "or",
    "but",
    "if",
    "so",
    "we",
    "you",
    "they",
    "he",
    "she",
    "it",
    "this",
    "that",
    "these",
    "those",
    "there",
    "here",
    "when",
    "while",
    "as",
    "at",
    "in",
    "on",
    "of",
    "to",
    "for",
    "with",
    "from",
    "by",
    "our",
    "my",
    "your",
    "their",
    "his",
    "her",
    "its",
    "i",
    "is",
    "are",
    "was",
    "be",
    "can",
    "will",
    "not",
    "no",
    "yes",
    "please",
    "thanks",
    "thank",
    "hi",
    "hello",
    "dear",
    "best",
    "regards",
    "what",
    "why",
    "how",
    "who",
    "which",
    "then",
    "also",
    "now",
    "just",
    "let",
    "let's",
    "get",
    "don't",
    "i'm",
    "i've",
    "i'd",
    "i'll",
    "it's",
    "we're",
    "we've",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "mr",
    "mrs",
    "ms",
    "dr",
}


def names(text: str) -> set[str]:
    """Capitalised words that do not open a sentence or a clause (names, products, places) and ALL_CAPS identifiers, from the prose."""
    out = set()
    for line in mask(text).split("\n"):
        if kind_of(line) in ("heading", "table", "blank"):
            continue
        toks = re.findall(r"[A-Za-z][A-Za-z0-9_']*|[.!?:]", _strip_inline_md(line))
        short_line = 0 < len(
            [t for t in toks if t not in ".!?:"]
        ) <= 3 and not re.search(
            r"[.!?:]", line.strip()
        )  # a sign-off or a name on its own line: "Tom", "Best,"
        for i, tok in enumerate(toks):
            if short_line and tok[0].isupper() and tok.lower() not in _FUNCTION:
                out.add(tok)
                continue
            if tok in ".!?:":
                continue
            if _ALLCAPS.fullmatch(tok):
                out.add(tok)
            elif (
                i
                and tok[0].isupper()
                and toks[i - 1] not in ".!?:"
                and tok.lower() not in _FUNCTION
            ):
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
    profile: str = "general"
    # Names the rest of the document still carries. A unit may drop one of these: "Q3" in a memo's sign-off when the plan
    # above it names Q3. The assembled document is checked against the whole source before it is returned, so a name
    # every unit drops is still caught.
    elsewhere: frozenset = frozenset()

    @classmethod
    def of(cls, text: str, profile: str = "general") -> "Source":
        return cls(
            text,
            tuple(numbers(text)),
            tuple(spans(text)),
            frozenset(names(text)),
            structure(text),
            word_count(text),
            profile,
        )

    @property
    def allow(self) -> frozenset[str]:
        """Slop words the source itself capitalises mid-sentence (a company called Harness, a product called Unlock): not slop there."""
        return frozenset(n.lower() for n in self.names)


# --------------------------------------------------------------------------- content recall: how much of the source's substance survives
_STOP = frozenset(
    """about above after again against all also although always among and another any are around because been before being below between both but
by can could did does doing done down during each either else even ever every few for from further had has have having her here hers him his how however
into its itself just least less like made make many may might more most much must myself neither never nor not now off often once only other our ours
out over own same shall she should since some such than that the their theirs them then there these they this those though through thus too under until
upon very was were what when where whether which while who whom whose why will with within without would yet you your yours""".split()
)


def _stem(w: str) -> str:
    for suf in ("ing", "ed", "es", "s", "ly"):
        if w.endswith(suf) and len(w) - len(suf) >= 4:
            return w[: -len(suf)]
    return w


def content_words(text: str) -> set[str]:
    """Stems of the substantive words in the text, leaving out the slop words themselves (a rewrite is meant to lose those)."""
    t = mask(text)
    # NEGPAR_RX is left out: its matches span the claim inside the contrast, which a rewrite must keep.
    for rx in (STOCK_RX, PHRASE_RX, TRANSITION_RX, FILLER_RX):
        t = rx.sub(" ", t)
    return {
        _stem(w) for w in re.findall(r"[a-z][a-z'-]{3,}", t.lower()) if w not in _STOP
    }


def content_recall(source: str, new: str) -> float:
    """Share of the source's substantive words (stemmed, slop words left out) that the rewrite still uses."""
    a = content_words(source)
    return len(a & content_words(new)) / len(a) if a else 1.0


# --------------------------------------------------------------------------- hard gates
# Resource safeguards are deliberately separate from style/meaning criteria.
# Expansion and compression do not establish whether meaning was preserved.
DEGENERATE_WORDS = 6000


_LOOKALIKES = str.maketrans(
    {
        "\u2010": "-",
        "\u2011": "-",
        "\u00a0": " ",
        "\u202f": " ",
        "\u2018": "'",
        "\u2019": "'",
        "\u201c": '"',
        "\u201d": '"',
    }
)


def edit_key(text: str) -> str:
    """Fold look-alike hyphens, spaces and quotes, so a try that only swaps them counts as no edit."""
    return text.translate(_LOOKALIKES)


def normalize(text: str, profile: str = "general") -> str:
    """Return source bytes unchanged; punctuation edits need contextual review.

    Analysis normalizes apostrophes on an offset-preserving copy. Previously
    replacing every prose dash with a comma could introduce comma splices or
    change numeric ranges before either the writer or the judge saw the text.
    """
    return text


def restore_edges(text: str, original: str) -> str:
    """Keep a unit's original whitespace separators, even when a writer trims JSON text."""
    if not text.strip():
        return text
    prefix = re.match(r"\s*", original)[0]
    suffix = re.search(r"\s*$", original)[0]
    return prefix + text.strip() + suffix


def check(text: str, src: Source) -> list[str]:
    """Exact preservation and output-resource failures, before semantic review.

    Word-retention and length-ratio heuristics do not prove faithfulness and are
    not acceptance gates. Every candidate still needs the bidirectional audit.
    """
    problems: list[str] = preservation.exact_problems(src.text, text)
    n = word_count(text)
    if src.text.strip() and not text.strip():
        problems.append("empty output: retain the source content")
    if n > max(DEGENERATE_WORDS, 4 * src.words):
        problems.append(
            f"output resource limit exceeded: {n} words for a {src.words}-word source"
        )
    a, b = list(src.numbers), numbers(text)
    lost = list((Counter(a) - Counter(b)).elements())
    new = list((Counter(b) - Counter(a)).elements())
    if lost:
        problems.append(
            "missing numbers from the original: "
            + ", ".join(lost[:5])
            + ". Keep every number"
        )
    if new:
        problems.append(
            "numbers that are not in the original: "
            + ", ".join(new[:5])
            + ". Add no numbers"
        )
    if not lost and not new and a != b:
        problems.append(
            "numeric occurrences reordered. Keep figures attached to the same claims and in the same order"
        )
    got = spans(text)
    miss = [s for s in dict.fromkeys(src.spans) if s not in got]
    if miss:
        problems.append(
            "code or links changed or missing (they must stay character for character): "
            + ", ".join(s[:40] for s in miss[:3])
        )
    extra = [s for s in dict.fromkeys(got) if s not in src.spans]
    if extra:
        problems.append(
            "code or links that are not in the original: "
            + ", ".join(s[:40] for s in extra[:3])
        )
    lost_names = sorted(
        x
        for x in src.names - src.elsewhere
        if not re.search(r"\b" + re.escape(x) + r"\b", text)
    )
    if lost_names:
        problems.append(
            "names missing from the original: "
            + ", ".join(lost_names[:5])
            + ". Keep every name"
        )
    original_words = {
        w.casefold() for w in re.findall(r"[A-Za-z][A-Za-z0-9_']*", src.text)
    }
    added_names = sorted(n for n in names(text) if n.casefold() not in original_words)
    if added_names:
        problems.append(
            "new detected names: " + ", ".join(added_names[:5]) + ". Add no names"
        )
    st = structure(text)
    for k, v in src.structure.items():
        if st.get(k, 0) != v:
            problems.append(
                f"the original has {v} {k}, the rewrite has {st.get(k, 0)}. Keep the structure"
            )
    if len(_BOLD.findall(text)) > len(_BOLD.findall(src.text)):
        problems.append("bold text added: keep the original's formatting")
    return problems
