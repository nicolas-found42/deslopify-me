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
