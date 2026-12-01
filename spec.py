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
