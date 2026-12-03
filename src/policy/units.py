"""Lossless prose units with source offsets and section context.

Paragraphs are preferred boundaries. Oversized paragraphs can split at complete
sentences; frozen spans are never cut. ``max_words`` is a soft budget when one
sentence or protected block alone is larger, because truncation loses evidence.
"""

from __future__ import annotations

from dataclasses import dataclass

from policy import preservation

SEGMENTER_VERSION = "2.0"


@dataclass(frozen=True)
class Unit:
    text: str
    sep: str
    frozen: bool
    start: int = 0
    end: int = 0
    section: str = ""


def split_units(text: str, max_words: int = 220) -> list[Unit]:
    if max_words < 1:
        raise ValueError("max_words must be positive")
    from policy import spec

    protected = preservation.protected_spans(text)
    view = spec.analysis_view(text)
    blocks = []
    sep, body = "", ""
    offset, start = 0, 0
    for line in text.splitlines(keepends=True):
        inside = any(s.start < offset < s.end for s in protected)
        line_end = offset + len(line)
        line_frozen = not view[offset:line_end].strip()
        section_start = any(
            s.kind in {"heading", "references"} and s.start == offset for s in protected
        )
        if (
            body
            and not inside
            and (section_start or (not view[start:offset].strip()) != line_frozen)
        ):
            blocks.append(
                Unit(body, sep, not view[start:offset].strip(), start, offset)
            )
            sep, body = "", ""
        if not line.strip() and not inside:
            if body:
                blocks.append(
                    Unit(body, sep, not view[start:offset].strip(), start, offset)
                )
                sep, body = "", ""
            sep += line
        else:
            if not body:
                start = offset
            body += line
        offset += len(line)
    if body:
        blocks.append(Unit(body, sep, not view[start:offset].strip(), start, offset))
    elif sep:
        blocks.append(Unit("", sep, True, len(text), len(text)))

    headings = [s for s in protected if s.kind == "heading"]
    expanded = []
    for unit in blocks:
        section = next(
            (h.text.strip() for h in reversed(headings) if h.start <= unit.start), ""
        )
        if unit.frozen or len(unit.text.split()) <= max_words:
            expanded.append(
                Unit(unit.text, unit.sep, unit.frozen, unit.start, unit.end, section)
            )
            continue
        boundaries = [s.end for s in spec.sentence_spans(unit.text, semantic=True)]
        boundaries = [
            end
            for end in boundaries
            if not any(s.start < unit.start + end < s.end for s in protected)
        ]
        begin, previous, separator = 0, 0, unit.sep
        for boundary in boundaries:
            if previous > begin and len(unit.text[begin:boundary].split()) > max_words:
                expanded.append(
                    Unit(
                        unit.text[begin:previous],
                        separator,
                        False,
                        unit.start + begin,
                        unit.start + previous,
                        section,
                    )
                )
                after = previous
                while after < len(unit.text) and unit.text[after].isspace():
                    after += 1
                separator = unit.text[previous:after]
                begin = after
            previous = boundary
        if begin < len(unit.text):
            expanded.append(
                Unit(
                    unit.text[begin:],
                    separator,
                    False,
                    unit.start + begin,
                    unit.end,
                    section,
                )
            )
        elif separator:
            expanded.append(Unit("", separator, True, unit.end, unit.end, section))

    groups = []
    for unit in expanded:
        if (
            groups
            and not unit.frozen
            and not groups[-1].frozen
            and groups[-1].section == unit.section
            and len((groups[-1].text + unit.sep + unit.text).split()) <= max_words
        ):
            last = groups.pop()
            groups.append(
                Unit(
                    last.text + unit.sep + unit.text,
                    last.sep,
                    False,
                    last.start,
                    unit.end,
                    last.section,
                )
            )
        else:
            groups.append(unit)
    return groups


def join_units(texts: list[str], units: list[Unit]) -> str:
    if len(texts) != len(units):
        raise ValueError("Each unit needs exactly one result")
    return "".join(u.sep + t for u, t in zip(units, texts))
