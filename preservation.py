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
