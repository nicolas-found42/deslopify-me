"""The run dashboard (rich renderables). Reads RunState snapshots; never touches the network. `app.py` draws it inside the Textual app.

Wide layout (>=150x44):  header | unit cards (long texts only) | the text (as a word diff)  ||  its parameters | writer lanes, funnel, writers | log
Compact layout:          header | unit cards | text + parameters | writer lanes | log

The text panel draws the best text as a word diff: struck-through words were cut, green words are new, and the words the latest winning
edit wrote glow and fade over GLOW_S seconds. Each try of the round has a lane: its writer, its step (write, gates, meaning, score), how long
it has run, and while the writer streams, the newest words it is writing. `now` is passed in so a render is reproducible.
"""
from __future__ import annotations

import difflib
import functools
import io
import math
import os
import re
import time

from rich import box
from rich.color import Color, blend_rgb
from rich.console import Console, Group
from rich.layout import Layout
from rich.panel import Panel
from rich.style import Style
from rich.table import Table
from rich.text import Text

import providers
from battery import BATTERY, threshold_of
from spec import word_count
from state import Cand, RunState, cost_text, timing_summary

BLOCKS = " ▏▎▍▌▋▊▉█"
SPARK = "▁▂▃▄▅▆▇█"
IN_PROGRESS = {"queued", "generating", "checking", "repairing", "faithful?", "scoring"}
MODEL_COLOURS = ["#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f", "#ff8787", "#afafff", "#5fffaf"]
UNIT_COLOURS = ["#af87ff", "#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f"]
ACCENT = "#E551BA"  # TypeSafe pink
GOOD, WARN, BAD, MUTED = "#87d787", "#ffd75f", "#ff6b6b", "grey50"
INSERTED, DELETED = "#afffaf", "#c27878"  # words the editing added / cut, in the text panel
GLOW_FROM, GLOW_TO = "#ffd75f", "#3a3a3a"  # background of freshly written words: bright when new, dimming as they age
GLOW_S = 12.0  # seconds a new best's words keep glowing
BANNER_S = 8.0  # seconds the header announces a new best
ANIMATE = os.environ.get("TEXTUAL_ANIMATIONS", "full").strip().lower() != "none"  # none: no fading, no blinking
SPIN = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"
DIFF_MODES = ("source", "latest", "clean")
MODE_TITLE = {"source": "changes since the input", "latest": "the latest winning edit", "clean": "clean"}
STEPS = (("write", ("queued", "generating")), ("gates", ("checking", "repairing")), ("meaning", ("faithful?",)), ("score", ("scoring",)))
_MEASURE = Console(file=io.StringIO(), width=400, color_system=None, legacy_windows=False)


def required(st, p):
    return True  # every battery parameter is mandatory in every profile


def valid_score(value) -> bool:
    return isinstance(value, (float, int)) and not isinstance(value, bool) and math.isfinite(value) and 0 <= value <= 1


def diagnostic_mean(scores: dict) -> str:
    values = [scores.get(p.id) for p in BATTERY]
    if not values or not all(valid_score(v) for v in values):
        return "unavailable"
    return f"{sum(values) / len(values):.3f}"


def colour(s: float, thr: float) -> str:
    return "green" if s >= thr else "yellow" if s >= thr - 0.2 else "red"


def bar(s: float, width: int = 10) -> str:
    full = max(0.0, min(1.0, s)) * width
    n = int(full)
    tail = BLOCKS[int((full - n) * 8)] if n < width else ""
    return ("█" * n + tail).ljust(width)


def spark(vals: list[float], lo: float | None = None, hi: float | None = None) -> str:
    if not vals:
        return ""
    lo = min(vals) if lo is None else lo
    hi = max(vals) if hi is None else hi
    span = (hi - lo) or 1.0
    return "".join(SPARK[min(7, max(0, int((v - lo) / span * 7.999)))] for v in vals)


def mmss(t: float) -> str:
    return f"{int(t // 60):02d}:{int(t % 60):02d}"


def _meter(t: Text, frac: float, width: int, on: str, off: str = "grey23") -> None:
    n = max(0, min(width, round(frac * width)))
    t.append("━" * n, style=on)
    t.append("━" * (width - n), style=off)


# ------------------------------------------------------------------------------ word diffs and fades
_TOKEN = re.compile(r"\s+|\S+")


def tokens(text: str) -> list[str]:
    """Words and the whitespace between them; joining the tokens gives the text back exactly."""
    return _TOKEN.findall(text or "")


@functools.lru_cache(maxsize=128)
def word_ops(a: str, b: str) -> tuple[tuple[str, tuple[str, ...], tuple[int, ...]], ...]:
    """The word-level edit from `a` to `b`, matched on words only (whitespace never anchors a match).
    Each step is (op, the words of `a` it covers, the indices in tokens(b) of the words of `b` it covers); op is equal/delete/insert/replace."""
    wa = [t for t in tokens(a) if not t.isspace()]
    tb = tokens(b)
    at = [i for i, t in enumerate(tb) if not t.isspace()]
    sm = difflib.SequenceMatcher(None, wa, [tb[i] for i in at], autojunk=False)
    return tuple((op, tuple(wa[i1:i2]), tuple(at[j1:j2])) for op, i1, i2, j1, j2 in sm.get_opcodes())


def diff_counts(a: str, b: str) -> tuple[int, int]:
    """(words added, words cut) going from `a` to `b`."""
    ops = word_ops(a, b)
    return sum(len(ib) for op, _, ib in ops if op != "equal"), sum(len(wa) for op, wa, _ in ops if op != "equal")


def edited_share(source: str, text: str) -> float:
    """The share of the source's words that the editing cut or replaced (0 = untouched, 1 = rewritten)."""
    n = sum(not t.isspace() for t in tokens(source))
    return min(1.0, diff_counts(source, text)[1] / n) if n else 0.0


def fresh_tokens(prev: str, text: str) -> set[int]:
    """Indices in tokens(text) of the words the step prev -> text wrote (inserted or replaced)."""
    if not prev or prev == text:
        return set()
    return {i for op, _, ib in word_ops(prev, text) if op in ("insert", "replace") for i in ib}


def spin(now: float) -> str:
    """The spinner frame for this instant; a still frame when animation is off."""
    return SPIN[int(now * 10) % len(SPIN)] if ANIMATE else "•"


def glow(age: float | None) -> float:
    """How bright a fresh highlight is, 1 when new and 0 after GLOW_S seconds. Without animation it stays on, then ends."""
    if age is None or age < 0 or age >= GLOW_S:
        return 0.0
    return 1.0 if not ANIMATE else (1 - age / GLOW_S) ** 1.5


def _hex(c: str):
    return Color.parse(c).get_truecolor()


def glow_style(level: float, fg: str) -> Style:
    bg = blend_rgb(_hex(GLOW_TO), _hex(GLOW_FROM), level)
    ink = blend_rgb(_hex(fg), _hex("#000000"), min(1.0, level * 1.4))
    return Style(color=Color.from_triplet(ink), bgcolor=Color.from_triplet(bg), bold=True)


def diff_text(base: str, text: str, *, prev: str = "", age: float | None = None, mode: str = "source", plain: str = "bold white") -> Text:
    """`text` drawn against `base`: cut words struck through, new words green, and the words the step prev -> text wrote glowing by age.
    mode "clean" shows `text` alone (with the glow); "latest" and "source" show deletions and insertions against `base`."""
    tb = tokens(text)
    fresh, level = fresh_tokens(prev, text), glow(age)
    new: set[int] = set()
    cuts: dict[int, list[str]] = {}  # token index of `text` -> words of `base` cut just before it (len(tb) = at the end)
    if mode != "clean" and base and base != text:
        pending: list[str] = []
        for op, wa, ib in word_ops(base, text):
            if op in ("delete", "replace"):
                pending.extend(wa)
            if ib and pending:
                cuts.setdefault(ib[0], []).extend(pending)
                pending = []
            if op in ("insert", "replace"):
                new.update(ib)
        if pending:
            cuts.setdefault(len(tb), []).extend(pending)
    out = Text()
    for i, t in enumerate(tb + [""]):
        if i in cuts:
            if out and not out.plain[-1:].isspace():
                out.append(" ")
            out.append(" ".join(cuts[i]), Style(color=DELETED, strike=True))
            if t and not t.isspace():
                out.append(" ")
        if not t:
            continue
        if t.isspace():
            out.append(t)
        elif level and i in fresh:
            out.append(t, glow_style(level, INSERTED if i in new else "#ffffff"))
        else:
            out.append(t, f"bold {INSERTED}" if i in new else plain)
    return out


def clip_lines(body: Text, width: int, max_lines: int | None, note: str) -> Text:
    """Wrap `body` to `width` and keep at most `max_lines` lines, ending with `note` when something was cut."""
    lines = body.wrap(_MEASURE, max(10, width))
    if max_lines is None or len(lines) <= max_lines:
        return Text("\n").join(lines)
    kept = list(lines)[: max(1, max_lines)]
    last = kept[-1]
    tail = " … " + note if note else " …"
    last.rstrip()
    last.truncate(max(0, width - len(tail)))
    last.append(tail, style="grey58 italic")
    return Text("\n").join(kept)


def partial_text(raw: str) -> str:
    """The "text" value of a JSON reply that may still be arriving: decoded up to where the stream has reached (or the end of the string)."""
    m = re.search(r'"text"\s*:\s*"', raw or "")
    if not m:
        return ""
    s, out, i = raw[m.end():], [], 0
    escapes = {"n": "\n", "t": "\t", "r": "", "b": "", "f": "", '"': '"', "\\": "\\", "/": "/"}
    while i < len(s):
        ch = s[i]
        if ch == '"':
            break
        if ch != "\\":
            out.append(ch)
            i += 1
            continue
        if i + 1 >= len(s):
            break
        nxt = s[i + 1]
        if nxt == "u":
            code = s[i + 2 : i + 6]
            if len(code) < 4:
                break
            try:
                out.append(chr(int(code, 16)))
            except ValueError:
                pass
            i += 6
            continue
        out.append(escapes.get(nxt, nxt))
        i += 2
    return "".join(out).encode("utf-16", "surrogatepass").decode("utf-16", "replace")


# ------------------------------------------------------------------------------ which unit is on screen
def selected(st: RunState) -> tuple[int | None, dict | None]:
    if len(st.units) < 2 or (st.status in {"done", "stopped", "error"} and st.view is None):
        return None, None
    i = st.view if st.view is not None and 0 <= st.view < len(st.units) else st.lead
    i = min(max(0, i), len(st.units) - 1)
    return i, st.units[i]


def _view_text_scores(st: RunState) -> tuple[str, dict[str, float]]:
    _, u = selected(st)
    if u is None:
        return st.text, st.scores
    return u["text"], u["scores"]


def _unit_colour(i: int) -> str:
    return UNIT_COLOURS[i % len(UNIT_COLOURS)]


def thr_of(st: RunState, p) -> float:
    """The versioned per-parameter floor; there is no runtime override."""
    return threshold_of(p)


def _n_pass(st: RunState, scores: dict[str, float]) -> tuple[int, int]:
    return sum(valid_score(scores.get(p.id)) and scores[p.id] >= thr_of(st, p) for p in BATTERY), len(BATTERY)


# ------------------------------------------------------------------------------ panels
def header(st: RunState, now: float | None = None) -> Panel:
    now = time.time() if now is None else now
    colour_status = GOOD if st.success else {"running": ACCENT, "done": WARN, "stopped": WARN, "error": BAD}.get(st.status, "white")
    spent = st.cost_jev + st.cost_gen
    bud = st.cfg.get("budget")
    t = Text()
    t.append(" ◆ DESLOPIFY ", style=f"bold white on {ACCENT}")
    status_label = st.outcome_code if st.status in {"done", "stopped", "error"} else st.status.upper()
    t.append(f"  {status_label} ", style=f"bold {colour_status}")
    lim = st.cfg.get("max_iters")
    t.append(f"  round {st.iteration}" + (f"/{lim}" if lim else ""), style="bold")
    elapsed = (st.finished_at or now) - st.started
    t.append(f"   ⏱ {mmss(max(0.0, elapsed))}", style="white")
    limit = st.cfg.get("time_limit")
    if limit:
        t.append(f" / {mmss(limit)}", style=WARN if elapsed > 0.8 * limit else "grey62")
    t.append("   $", style="grey62")
    t.append(f"{spent:.3f}", style="bold")
    if bud:
        t.append(f" / ${bud:.2f} ", style="grey62")
        _meter(t, spent / bud, 16, GOOD if spent < 0.7 * bud else WARN if spent < bud else BAD)
    writers = st.cfg.get("writers") or []
    copies = st.cfg.get("copies") or {}
    lines = [t]
    t = Text()
    lines.append(t)
    t.append(f" {len(writers)} writers", style="bold")
    t.append(" (" + ", ".join(providers.short(w) + (f"×{copies[w]}" if copies.get(w, 1) > 1 else "") for w in writers) + ")", style="grey58")
    t.append(f"  ·  graded by {st.cfg.get('jev_model', 'jev')} via typesafe-sdk", style="grey58")
    n_ok, n_req = _n_pass(st, st.scores)
    t.append(f"  ·  {n_ok}/{n_req} required parameters pass", style="bold")
    if st.scores:
        t.append(f"  ·  diagnostic mean {diagnostic_mean(st.scores)}", style="grey62")
    if len(st.units) > 1:
        n_fin = sum(bool(u.get("done")) for u in st.units)
        t.append(f"  ·  units finished {n_fin}/{len(st.units)}", style="bold " + (GOOD if n_fin == len(st.units) else "white"))
    t = Text(" ")
    lines.append(t)
    fails = [r["n_fail"] for r in st.rounds if isinstance(r.get("n_fail"), (int, float))]
    if len(fails) > 1:
        t.append("failing ", style="grey58")
        t.append(spark([-f for f in fails[-24:]]), style=GOOD if fails[-1] < fails[0] else WARN)
        t.append(f" {fails[0]}→{fails[-1]}", style="bold")
        t.append("  ·  ", style="grey35")
    if st.source_text and st.text and st.text != st.source_text:
        t.append(f"{edited_share(st.source_text, st.text):.0%} of the input edited", style="grey70")
        t.append("  ·  ", style="grey35")
    age = None if st.changed_at is None else now - st.changed_at
    border = ACCENT
    if st.win and age is not None and 0 <= age < BANNER_S:
        level = glow(age * GLOW_S / BANNER_S) if ANIMATE else 1.0
        w = st.win
        t.append(" ★ NEW BEST ", style=glow_style(max(0.35, level), "#000000"))
        t.append(f" {providers.short(w.get('model', ''))}", style=f"bold {_model_colour(st, w.get('model', ''))}")
        t.append(f" [{w.get('label', '')}]" + (f" in {w['unit']}" if w.get("unit") else ""), style="grey70")
        t.append(f"  {w.get('before')} → {w.get('after')} failing", style=f"bold {GOOD}")
        border = GOOD
    else:
        t.append(st.phase, style="italic grey62")
    for line in lines:
        line.no_wrap, line.overflow = True, "ellipsis"
    return Panel(Group(*lines), box=box.HEAVY, border_style=border, padding=(0, 0))


def unit_card(st: RunState, i: int, u: dict, preview_lines: int, width: int, now: float | None = None) -> Panel:
    now = time.time() if now is None else now
    col = _unit_colour(i)
    age = None if u.get("changed_at") is None else now - u["changed_at"]
    n_live = sum(c.unit == u["name"] and c.status in IN_PROGRESS and c.status != "queued" and c.ended is None for c in st.cands)
    sel, _ = selected(st)
    n_ok, n_req = _n_pass(st, u["scores"])
    if u.get("done"):
        state, sstyle = ("✔ finished", GOOD) if u.get("passed") else ("■ stopped", WARN)
    elif u.get("confirmed"):
        state, sstyle = f"◆ polishing {u['stagnant']}/{st.cfg.get('polish', 0)}", GOOD
    else:
        state, sstyle = f"● searching · stale {u['stagnant']}/{st.cfg.get('patience', 6)}", ACCENT
    inner = max(20, width - 4)
    t = Text()
    t.append("req  ", style="bold")
    _meter(t, n_ok / max(1, n_req), max(6, inner - 24), GOOD if n_ok == n_req else col)
    t.append(f" {n_ok:>2}/{n_req}", style="bold " + (GOOD if n_ok == n_req else "white"))
    t.append(f"\nmean {u['mean']:.3f}  ·  wins {u['wins']}  ·  {word_count(u.get('source', ''))} → {u['words']} words", style="white")
    t.append(f"\n{edited_share(u.get('source', ''), u['text']):.0%} edited", style="grey70")
    if glow(age):
        t.append(" · ✎ improved", style=f"bold {GOOD}")
    if n_live:
        t.append(f" · {spin(now)} {n_live} writing on it", style=ACCENT)
    t.no_wrap, t.overflow = True, "ellipsis"  # a card has a fixed height: a wrapped stat line would push its preview and status out
    hist = u.get("history") or []
    if len(hist) > 1:
        t.append("\nfailing ", style="grey50")
        t.append(spark([n_req - h[0] for h in hist[-(inner - 16):]], 0, n_req), style=col)
    body = [t]
    if preview_lines:
        preview = diff_text("", u["text"], prev=u.get("prev_text", ""), age=age, mode="clean", plain="grey70 italic")
        body.append(clip_lines(preview, inner, preview_lines, ""))
    title = Text()
    title.append(f" {i + 1} ", style=f"bold black on {col}")
    title.append(f" {u['name']} ", style=f"bold {col}")
    border = GOOD if glow(age) else col if sel == i else "grey35"
    return Panel(Group(*body), title=title, title_align="left", subtitle=Text(state, style=sstyle), subtitle_align="right",
                 border_style=border, box=box.ROUNDED if sel != i else box.HEAVY, padding=(0, 1))


def units_row(st: RunState, height: int, width: int, now: float | None = None) -> Table:
    shown = st.units[:6]
    grid = Table.grid(expand=True, padding=(0, 1))
    for _ in shown:
        grid.add_column(ratio=1)
    w = (width - (len(shown) - 1)) // max(1, len(shown))
    grid.add_row(*(unit_card(st, i, u, max(0, height - 7), w, now) for i, u in enumerate(shown)))
    return grid


def _view_prev(st: RunState) -> tuple[str, str, float | None]:
    """(source, text before the latest win, time of that win) for the text on screen."""
    _, u = selected(st)
    if u is None:
        return st.source_text, st.prev_text, st.changed_at
    return u.get("source", ""), u.get("prev_text", ""), u.get("changed_at")


def _base_of(st: RunState, c: Cand) -> str:
    """The text a try was written from; for a try recorded without one, the best text of its unit (or of the whole run)."""
    if c.base:
        return c.base
    if len(st.units) > 1:
        return next((u["text"] for u in st.units if u["name"] == c.unit), st.text)
    return st.text


def spot(st: RunState) -> Cand | None:
    return st.cands[st.spotlight] if st.spotlight is not None and 0 <= st.spotlight < len(st.cands) else None


def message_panel(st: RunState, width: int, max_lines: int | None = None, now: float | None = None) -> Panel:
    now = time.time() if now is None else now
    c = spot(st)
    if c is not None:
        return try_panel(st, c, width, max_lines, now)
    text, _ = _view_text_scores(st)
    source, prev, changed_at = _view_prev(st)
    mode = st.diff_mode if st.diff_mode in DIFF_MODES else "source"
    base = prev if mode == "latest" else source
    age = None if changed_at is None else now - changed_at
    body = diff_text(base, text or "…", prev=prev, age=age, mode=mode)
    added, cut_n = diff_counts(source, text)
    foot = Text(f"{word_count(source)} words in → {word_count(text)} out", style="grey58")
    if source and text != source:
        foot.append("  ·  ", style="grey35")
        foot.append(f"+{added} ", style=INSERTED)
        foot.append(f"−{cut_n} ", style=DELETED)
        foot.append(f"words · {edited_share(source, text):.0%} of the input edited", style="grey58")
    if mode == "latest" and not prev:
        foot.append("\nno new best yet: the latest-edit view fills in after the first win", style="grey58 italic")
    if st.change and (len(st.units) < 2 or selected(st)[1] is None or st.win.get("unit") == selected(st)[1]["name"]):
        foot.append("\n↳ ", style=ACCENT)
        foot.append(st.change, style="italic " + ("bold" if glow(age) else ""))
    foot_h = len(foot.wrap(_MEASURE, max(10, width - 4)))
    body = clip_lines(body, width - 4, None if max_lines is None else max(1, max_lines - foot_h), "enlarge the terminal to read it all")
    i, u = selected(st)
    hint = f"[grey58]{MODE_TITLE[mode]} · v[/grey58]"
    if u is None:
        title, border = f"[b]best text so far[/b] {hint}", "cyan"
    else:
        col = _unit_colour(i)
        title, border = f"[b {col}]{i + 1} · {u['name']}[/b {col}] {hint} [grey58]· 1-{min(9, len(st.units))} switch[/grey58]", col
    if glow(age) and mode != "clean":
        border = GOOD
    return Panel(Group(body, foot), title=title, title_align="left", border_style=border, box=box.ROUNDED, padding=(0, 1))


def try_panel(st: RunState, c: Cand, width: int, max_lines: int | None, now: float) -> Panel:
    """One try in the text panel: its streaming words while the writer works, then its text as a diff against the text it started from."""
    col = _model_colour(st, c.model)
    live = partial_text(c.raw)
    if (c.status == "generating" or (not c.text and live)) and c.ended is None:
        body = Text(live or "", style=col)
        body.append("▌" if not ANIMATE or int(now * 2) % 2 == 0 else " ", style=f"bold {col}")
        if not live:
            body = Text(f"{spin(now)} waiting for the first words…", style="grey58 italic")
    elif c.text:
        body = diff_text(_base_of(st, c), c.text, mode="latest", plain="white")
    elif live:  # cut off mid-stream: what it had written when the run stopped
        body = Text(live, style=f"{col} dim")
    else:
        body = Text("this try has not started writing yet" if c.status == "queued" else "no text from this try", style="grey58 italic")
    foot = Text()
    foot.append_text(_outcome(st, c, now))
    if c.change:
        foot.append("\n↳ ", style=col)
        foot.append(c.change, style="italic")
    foot_h = len(foot.wrap(_MEASURE, max(10, width - 4)))
    body = clip_lines(body, width - 4, None if max_lines is None else max(1, max_lines - foot_h), "")
    unit = f" · {c.unit}" if c.unit else ""
    view = "vs the text it started from" if c.text and c.status != "generating" else "writing live" if c.ended is None else "cut off"
    title = Text(f"try {c.k + 1} · {providers.short(c.model)}", style=f"bold {col}")  # Text, not markup: a model id is user input
    title.append(f" {c.label}{unit} · {view} · ←/→ next · 0 best text", style="grey58")
    return Panel(Group(body, Text(""), foot), title=title, title_align="left", border_style=col, box=box.HEAVY, padding=(0, 1))


def _model_colour(st: RunState, model: str) -> str:
    names = list(st.model_stats) or list(st.cfg.get("writers", []))
    return MODEL_COLOURS[names.index(model) % len(MODEL_COLOURS)] if model in names else "white"


def _elapsed(c: Cand, now: float) -> str:
    if c.started is None:
        return ""
    t = (c.ended or now) - c.started
    return f"{t:4.1f}s" if t < 100 else f"{t:4.0f}s"


def stepper(c: Cand, now: float) -> Text:
    """write · gates · meaning · score: done steps lit, the current one pulsing, a failed one crossed out."""
    reached = next((n for n, (_, sts) in enumerate(STEPS) if c.reached in sts), 0)
    failed = c.status in ("rejected", "error", "skipped") or (c.status in IN_PROGRESS and c.ended is not None)
    t = Text()
    for n in range(len(STEPS)):
        if c.status == "scored" or n < reached:
            t.append("━━", style=GOOD)
        elif n == reached and failed:
            t.append("✘ ", style=BAD)
        elif n == reached and c.status != "queued":
            beat = 0.5 + 0.5 * math.sin(now * 6) if ANIMATE else 1
            t.append("▶ ", style=Style(color=Color.from_triplet(blend_rgb(_hex("#5f3a55"), _hex(ACCENT), beat)), bold=True))
        else:
            t.append("··", style="grey35")
        if n < len(STEPS) - 1:
            t.append(" ", style="")
    return t


def _outcome(st: RunState, c: Cand, now: float) -> Text:
    """What the try is doing or how it ended, in one line."""
    col = _model_colour(st, c.model)
    if c.status in IN_PROGRESS and c.ended is not None:
        return Text("– dropped when the run stopped", style="grey50")
    if c.status == "queued":
        return Text("waiting for a writer slot", style="grey50")
    if c.status == "generating":
        live = partial_text(c.raw)
        if not live:
            return Text(f"{spin(now)} thinking…", style=f"italic {col}")
        return Text(f"writing · {word_count(live)} words so far", style=col)
    added, cut_n = diff_counts(_base_of(st, c), c.text) if c.text else (0, 0)
    delta = Text(f"  +{added}", style=INSERTED)
    delta.append(f" −{cut_n}", style=DELETED)
    if c.status in IN_PROGRESS:
        verb = {"checking": "checking the content gates", "repairing": "repairing what the gates caught", "faithful?": "Jev: same meaning?",
                "scoring": f"Jev: scoring {len(BATTERY)} parameters"}.get(c.status, c.status)
        out = Text(f"{spin(now)} {verb}", style=ACCENT)
        return out.append_text(delta) if c.text else out
    if c.status == "scored":
        best = {u["name"]: u["n_fail"] for u in st.units}
        ref = best.get(c.unit) if len(st.units) > 1 else (_n_pass(st, st.scores)[1] - _n_pass(st, st.scores)[0]) if st.scores else None
        won = c.text == (next((u["text"] for u in st.units if u["name"] == c.unit), None) if len(st.units) > 1 else st.text)
        better = won or (ref is not None and c.n_fail is not None and c.n_fail < ref)
        mark = "★ new best · " if won else "▲ " if better else ""
        out = Text(f"{mark}{c.n_fail} failing · mean {c.mean:.3f}", style=f"bold {GOOD}" if better else "white")
        return out.append_text(delta)
    if c.status in ("rejected", "skipped"):
        return Text(f"✘ {c.reason}", style="#c06060")
    return Text(f"! {c.reason}", style=BAD)


def _tail(text: str, width: int) -> str:
    """The last `width` characters of a text on one line: the words a writer has just written."""
    flat = " ".join(text.split())
    return flat if len(flat) <= width else "…" + flat[-(width - 1):]


def lanes_panel(st: RunState, max_rows: int | None = None, width: int = 120, now: float | None = None) -> Panel:
    """One lane per try: who writes it, which step it is on, how long it has run, and the words it is writing right now."""
    now = time.time() if now is None else now
    t = Table(box=None, show_header=True, header_style="grey58", pad_edge=False, expand=True)
    names = [u["name"] for u in st.units] if len(st.units) > 1 else []
    t.add_column(" ", width=3, no_wrap=True)
    if names:
        t.add_column(" ", width=2, no_wrap=True)
    writer_w = 20 if width >= 140 else 14
    t.add_column("writer", width=writer_w, no_wrap=True, overflow="ellipsis")
    t.add_column("focus", width=12, no_wrap=True, overflow="ellipsis")
    t.add_column("steps", width=11, no_wrap=True)
    t.add_column("time", width=6, justify="right", no_wrap=True)
    t.add_column("what it is doing", ratio=1, no_wrap=True, overflow="ellipsis")
    act_w = max(10, width - 4 - 3 - (2 if names else 0) - writer_w - 12 - 11 - 6 - 2 * (5 + bool(names)))  # borders, columns, cell padding
    cands = list(enumerate(st.cands))
    hidden = 0
    if max_rows is not None and len(cands) > max_rows:
        rank = lambda kc: (kc[0] != st.spotlight, 0 if kc[1].status in IN_PROGRESS else 1 if kc[1].status == "scored" else 2,  # noqa: E731
                           kc[1].n_fail if kc[1].n_fail is not None else 99)
        keep = sorted(cands, key=rank)[: max(1, max_rows - 1)]
        hidden = len(cands) - len(keep)
        cands = sorted(keep, key=lambda kc: kc[0])
    for idx, c in cands:
        col = _model_colour(st, c.model)
        on = idx == st.spotlight
        mark = Text(("▶" if on else " ") + f"{c.k + 1:>2}", style=f"bold {col}" if on else "grey50")
        row = [mark]
        if names:
            ui = names.index(c.unit) if c.unit in names else 0
            row.append(Text(str(ui + 1), style=f"bold black on {_unit_colour(ui)}"))
        what = _outcome(st, c, now)
        live = partial_text(c.raw) if c.status == "generating" and c.ended is None else ""
        if live:
            room = max(8, act_w - 6)  # leave room for the cursor and the word count
            what = Text(_tail(live, room), style=f"italic {col}")
            what.append("▌" if not ANIMATE or int(now * 2) % 2 == 0 else " ", style=f"bold {col}")
            what.append(f" {word_count(live)}w", style="grey50")
        row += [Text(providers.short(c.model), style=f"bold {col}" if c.status in IN_PROGRESS else col), Text(c.label or "?", style="grey70"),
                stepper(c, now), Text(_elapsed(c, now), style="grey58"), what]
        t.add_row(*row, style="on #262630" if on else None)
    pad = [""] * (1 if names else 0)
    if hidden:
        done = sum(c.status not in IN_PROGRESS for c in st.cands)
        t.add_row("", *pad, "", "", "", "", Text(f"+{hidden} more · {done}/{len(st.cands)} finished", style="grey50"))
    if not st.cands:
        t.add_row("", *pad, Text("waiting for the first round", style="grey50"), "", "", "", "")
    n_scored = sum(c.status == "scored" for c in st.cands)
    n_run = sum(c.status in IN_PROGRESS and c.status != "queued" and c.ended is None for c in st.cands)
    n_live = sum(c.status == "generating" and c.ended is None for c in st.cands)
    title = f"[b]writers at work[/b] [grey58]round {st.iteration} · {len(st.cands)} tries · {n_live} writing · {n_run} running · {n_scored} scored[/grey58]"
    sub = "[grey50]steps: write ━ gates ━ meaning ━ score · ←/→ spotlight a try[/grey50]"
    return Panel(t, title=title, title_align="left", subtitle=sub, subtitle_align="right", border_style="magenta", box=box.ROUNDED, padding=(0, 1))


def _secs(x: float | None) -> str:
    return "–" if x is None else f"{x:.1f}s"


def round_strip(st: RunState, model: str, now: float) -> Text:
    """One mark per try this writer has in the round: pulsing while it works, green when scored (bold if it beats the best), red when rejected."""
    t = Text()
    for c in st.cands:
        if c.model != model:
            continue
        if c.status in IN_PROGRESS and c.ended is not None:
            t.append("–", style="grey50")  # dropped by a stop
        elif c.status in IN_PROGRESS and c.status != "queued":
            beat = 0.5 + 0.5 * math.sin(now * 6 + c.k) if ANIMATE else 1
            t.append("◆", style=Style(color=Color.from_triplet(blend_rgb(_hex("#5f3a55"), _hex(ACCENT), beat))))
        elif c.status == "queued":
            t.append("·", style="grey50")
        elif c.status == "scored":
            t.append("●", style=f"bold {GOOD}")
        elif c.status in ("rejected", "skipped"):
            t.append("✕", style="#c06060")
        else:
            t.append("!", style=BAD)
    return t


def writers_panel(st: RunState, now: float | None = None) -> Panel:
    now = time.time() if now is None else now
    t = Table(box=None, show_header=True, header_style="grey58", pad_edge=False, expand=True)
    t.add_column("this round", no_wrap=True, overflow="crop", width=10)
    cols = (("writer", "left"), ("tries", "right"), ("valid", "right"), ("wins", "right"), ("err", "right"), ("$", "right"), ("ttft", "right"), ("lat", "right"), ("tps", "right"))
    for col, just in cols:
        if col == "writer":
            t.add_column(col, justify=just, no_wrap=True, overflow="ellipsis", ratio=1, min_width=10)
        else:
            t.add_column(col, justify=just, no_wrap=True, min_width=max(len(col), 4))
    for m, v in st.model_stats.items():
        name = Text(providers.short(m) + (" ✘" if v["tripped"] else ""), style=_model_colour(st, m) + (" strike" if v["tripped"] else ""))
        sp = timing_summary(v)
        speed = (_secs(sp["ttft"]), _secs(sp["lat"]), "–" if not sp["tps"] else f"{sp['tps']:.0f}") if sp else ("–", "–", "–")
        t.add_row(round_strip(st, m, now), name, str(v["tries"]), str(v["valid"]), str(v["wins"]), str(v["errors"]), cost_text(v, 2, compact=True), *speed)
    return Panel(t, title="[b]writers[/b]", title_align="left", border_style="cyan", box=box.ROUNDED, padding=(0, 1))


def _written(f: dict) -> int:
    return f.get("tries", 0) - f.get("errors", 0)


def _meaning_lost(f: dict) -> int:
    return f.get("semantic", 0) + f.get("faithful", 0)


FUNNEL = [  # (label, how many tries got past this step, the try states that have not got past it yet)
    ("written", _written, ("generating",)),
    ("passed content gates", lambda f: _written(f) - f.get("gates", 0), ("generating", "checking", "repairing")),
    ("new, keeps its words", lambda f: _written(f) - f.get("gates", 0) - f.get("duplicate", 0) - f.get("recall", 0), ("generating", "checking", "repairing")),
    ("same meaning (Jev)", lambda f: _written(f) - f.get("gates", 0) - f.get("duplicate", 0) - f.get("recall", 0) - _meaning_lost(f),
     ("generating", "checking", "repairing", "faithful?")),
    ("scored by Jev", lambda f: f.get("scored", 0), ()),
    ("entered an archive", lambda f: f.get("elite", 0), ()),
]


def funnel_panel(st: RunState, width: int) -> Panel:
    f = st.funnel
    total = max(1, f.get("tries", 0))
    t = Table.grid(padding=(0, 1))
    t.add_column(width=20, style="grey70", no_wrap=True)
    t.add_column(no_wrap=True)
    t.add_column(justify="right", no_wrap=True)
    bw = max(6, width - 38)
    for label, fn, pending in FUNNEL:  # a try still on a step (or cut off there by a stop) was counted as tried but never passed that step
        n = max(0, fn(f) - sum(c.status in pending for c in st.cands))
        row = Text()
        _meter(row, n / total, bw, ACCENT if label != "entered an archive" else GOOD)
        t.add_row(label, row, Text(f"{n:>5}  {n / total:>4.0%}", style="white"))
    note = Text(f"{f.get('repaired', 0)} saved by the repair · {_meaning_lost(f)} changed the meaning · {f.get('errors', 0)} errors", style="grey50")
    return Panel(Group(t, note), title="[b]where tries end up[/b]", title_align="left", border_style="blue", box=box.ROUNDED, padding=(0, 1))


def _geometry(n_items: int, rows_avail: int, avail_w: int) -> tuple[int, int, int, int]:
    """Pick (columns, bar width, delta width, label width) so every row fits the space we have."""
    need = max(1, math.ceil(n_items / max(6, rows_avail)))
    for ncols in range(need, 5):
        colw = (avail_w - 2 * (ncols - 1)) // ncols
        for bar_w, delta_w in ((10, 5), (8, 0), (6, 0), (4, 0)):
            label_w = colw - (9 + bar_w + (delta_w + 1 if delta_w else 0))  # mark, pads, bar, 4-wide score
            if label_w >= 14:
                return ncols, bar_w, delta_w, label_w
    return 4, 4, 0, max(6, (avail_w - 6) // 4 - 13)


def param_rows(st: RunState, scores: dict) -> list:
    """Failing, unresolved and just-changed parameters one per row, worst first; settled passing ones folded into one row per group."""
    changed = set()
    if st.prev_scores and len(st.units) < 2:
        for p in BATTERY:
            was, now_ = st.prev_scores.get(p.id), scores.get(p.id)
            if valid_score(was) and valid_score(now_) and (was < thr_of(st, p)) != (now_ < thr_of(st, p)):
                changed.add(p.id)
    shown, folded = [], {}
    for p in BATTERY:
        s = scores.get(p.id)
        if valid_score(s) and s >= thr_of(st, p) and p.id not in changed:
            folded.setdefault(p.group, []).append(p)
        else:
            shown.append(p)
    shown.sort(key=lambda p: scores[p.id] - thr_of(st, p) if valid_score(scores.get(p.id)) else -math.inf)
    totals = {}
    for p in BATTERY:
        totals[p.group] = totals.get(p.group, 0) + 1
    return shown + [("group", g, len(ps), totals[g]) for g, ps in folded.items()]


def params_panel(st: RunState, rows_avail: int, avail_w: int, now: float | None = None) -> Panel:
    now = time.time() if now is None else now
    level = glow(None if st.changed_at is None else now - st.changed_at)
    _, scores = _view_text_scores(st)
    order = param_rows(st, scores)
    ncols, bar_w, delta_w, label_w = _geometry(len(order), rows_avail, avail_w)
    trimmed = 0
    if label_w < 14 or ncols * rows_avail < len(order):  # still too small: the lowest required ones
        ncols = max(1, min(3, (avail_w + 2) // 34))
        bar_w, delta_w = 6, 0
        label_w = (avail_w - 2 * (ncols - 1)) // ncols - 15
        cap = ncols * max(1, rows_avail - 1)
        keep = order[:cap]  # already worst first, folded groups last
        trimmed = len(order) - len(keep)
        order = keep
    per = math.ceil(len(order) / ncols)
    tables = []
    ref = st.prev_scores or st.baseline
    for i in range(ncols):
        t = Table(box=None, show_header=False, pad_edge=False, expand=False, padding=(0, 1, 0, 0))
        t.add_column(width=1)
        t.add_column(width=label_w, no_wrap=True, overflow="ellipsis")
        t.add_column(width=bar_w, no_wrap=True)
        t.add_column(width=4, justify="right")
        if delta_w:
            t.add_column(width=delta_w, no_wrap=True)
        for p in order[i * per : (i + 1) * per]:
            if isinstance(p, tuple):
                _, group, n_ok, n_all = p
                t.add_row(*([Text("✔", style="green"), Text(f"{group}: {n_ok}/{n_all} pass", style="grey62"), "", ""] + ([""] if delta_w else [])))
                continue
            s = scores.get(p.id)
            if not valid_score(s):
                t.add_row(*([Text("?", style=WARN), Text(p.label, style="grey70"), "", Text("—", style=WARN)] + ([""] if delta_w else [])))
                continue
            thr = thr_of(st, p)
            c = colour(s, thr)
            was = st.prev_scores.get(p.id) if st.prev_scores and len(st.units) < 2 else None
            up, down = valid_score(was) and was < thr <= s, valid_score(was) and s < thr <= was
            mark = Text("★", style=f"bold {GOOD}") if up else Text("▼", style=f"bold {BAD}") if down else Text("✔", style="green") if s >= thr else Text("✘", style=c)
            lab = Text()
            lab.append(p.label, glow_style(level, GOOD) if up and level else f"bold {GOOD}" if up else f"bold {BAD}" if down else "grey78")
            cells = [mark, lab, Text(bar(s, bar_w), style=c), Text(f"{s:.2f}", style=c)]
            if delta_w:
                previous = ref.get(p.id, s)
                d = s - previous if valid_score(previous) else 0
                show = abs(d) >= 0.015 and st.prev_scores and len(st.units) < 2
                cells.append(Text(f"{'▲' if d > 0 else '▼'}{abs(d):.2f}", style="green" if d > 0 else "red") if show else Text(""))
            t.add_row(*cells)
        tables.append(t)
    grid = Table.grid(padding=(0, 2))
    for _ in tables:
        grid.add_column()
    grid.add_row(*tables)
    sub = Text("passing folded by group · ? blocks · ★ passed / ▼ broke with the latest best", style="grey50")
    if trimmed:
        sub.append(f"\nshowing the {len(order)} furthest from their line; {trimmed} more hidden to fit", style="grey50 italic")
    clipped = trimmed > 0
    i, u = selected(st)
    who = f" · [{_unit_colour(i)}]{u['name']}[/{_unit_colour(i)}]" if u else ""
    n_ok, n_req = _n_pass(st, scores)
    title = f"[b]{len(BATTERY)} parameters[/b]{who}  [grey58]{n_ok}/{n_req} required pass[/grey58]"
    if clipped:
        title += "  [b yellow]⚠ terminal too small: not all parameters are visible[/b yellow]"
    return Panel(Group(grid, sub), title=title, title_align="left", border_style=ACCENT, box=box.ROUNDED, padding=(0, 1))


def log_panel(st: RunState, lines: int, hint: str = "press q to go back") -> Panel:
    out = Text()
    for t, msg, style in list(st.logq)[-lines:]:  # type: ignore[arg-type]
        out.append(f"{mmss(t)} ", style="grey50")
        out.append(msg + "\n", style=style or "white")
    if st.status in ("done", "stopped", "error"):
        out.append("\n" + st.outcome + f"   ({hint})", style="bold green" if st.success else "bold yellow")
    return Panel(out, title="[b]log[/b]", title_align="left", border_style="grey35", box=box.ROUNDED, padding=(0, 1))


# ------------------------------------------------------------------------------ layout
def render(st: RunState, width: int, height: int, now: float | None = None) -> Layout:
    now = time.time() if now is None else now
    h, w = height, width
    wide = w >= 150 and h >= 44
    head_h, log_h = 5, (6 if h >= 50 else 4)
    cards_h = (8 if h >= 50 else 7) if len(st.units) > 1 else 0
    n_lanes = max(1, len(st.cands))
    if wide:
        strip_h = max(10, min(n_lanes + 3, (h - head_h - cards_h - log_h) // 2))
    else:
        strip_h = max(4, min(n_lanes + 3, 9)) if h - head_h - cards_h - log_h >= 16 else 0
    if wide:
        log_h = max(log_h, min(len(st.model_stats) + 3, 8))
    root = Layout()
    parts = [Layout(name="head", size=head_h)] + ([Layout(name="cards", size=cards_h)] if cards_h else [])
    parts += [Layout(name="main")] + ([Layout(name="strip", size=strip_h)] if strip_h else []) + [Layout(name="log", size=log_h)]
    root.split_column(*parts)
    root["head"].update(header(st, now))
    if wide:
        ww = max(76, int(w * 0.44))
        root["log"].split_row(Layout(log_panel(st, log_h - 2), name="logp"), Layout(writers_panel(st, now), name="wr", size=ww))
    else:
        root["log"].update(log_panel(st, log_h - 2))
    if cards_h:
        root["cards"].update(units_row(st, cards_h, w, now))
    main_h = h - head_h - cards_h - strip_h - log_h
    msg_w = max(44, min(96, int(w * 0.45)))
    root["main"].split_row(Layout(message_panel(st, msg_w, max_lines=max(3, main_h - 2), now=now), name="msg", size=msg_w),
                           Layout(params_panel(st, main_h - 4, w - msg_w - 4, now), name="params"))
    if strip_h and wide:
        fw = max(50, int(w * 0.27))
        root["strip"].split_row(Layout(lanes_panel(st, strip_h - 3, w - fw, now), name="rnd"), Layout(funnel_panel(st, fw), name="funnel", size=fw))
    elif strip_h:
        root["strip"].update(lanes_panel(st, strip_h - 3, w, now))
    return root


def final_summary(st: RunState, console: Console) -> None:
    console.print(Panel(Text(st.outcome or st.status, style="bold green" if st.success else "bold yellow"), title="deslopify", border_style=ACCENT))
    console.print(Panel(Text(st.text, style="bold"), title=f"result · {word_count(st.source_text)} → {word_count(st.text)} words", border_style="cyan"))
    n_ok, n_req = _n_pass(st, st.scores)
    console.print(f"{st.outcome_code} · {n_ok}/{n_req} mandatory parameters pass · diagnostic mean {diagnostic_mean(st.scores)} · rounds {st.iteration} · {mmss(st.elapsed)} · ${st.cost_jev + st.cost_gen:.4f}")
    low = sorted(((st.scores[p.id] - thr_of(st, p) if valid_score(st.scores.get(p.id)) else -math.inf, p)
                  for p in BATTERY if not valid_score(st.scores.get(p.id)) or st.scores[p.id] < thr_of(st, p)), key=lambda x: x[0])
    if low:
        t = Table(title="below floor or unresolved", box=box.SIMPLE_HEAD)
        t.add_column("score", justify="right")
        t.add_column("needs", justify="right")
        t.add_column("best any candidate")
        t.add_column("parameter")
        for _, p in low:
            s = st.scores.get(p.id)
            best = st.best_seen.get(p.id)
            t.add_row(f"{s:.2f}" if valid_score(s) else "missing/invalid", f"{thr_of(st, p):.2f}",
                      f"{best:.2f}" if valid_score(best) else "—", p.q)
        console.print(t)
    if st.final_validation:
        status = st.final_validation.get("status", st.outcome_code)
        console.print(Text(f"Final document validation: {status}. The mean is diagnostic and cannot establish approval.", style="dim"))
    if st.evaluation_metadata:
        evidence = st.evaluation_metadata.get("calibration", {})
        calibration = ("validated for this scoring configuration" if evidence and all(v.get("matches") for v in evidence.values())
                       else "provisional or unmatched scoring configuration")
        console.print(Text(f"Threshold calibration: {calibration}.", style="dim"))
    if st.out_dir:
        console.print(f"[dim]report: {st.out_dir}/report.md[/dim]")
