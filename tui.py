"""Live terminal UI (rich). Reads RunState snapshots; never touches the network.

Wide layout (>=150x44):  header | unit cards (long texts only) | the best text so far  ||  its parameters | this round, funnel, writers | log | stop
Compact layout:          header | unit cards | best text + parameters | log | stop
Keys: 1-9 show a unit in detail (long texts), 0 follows the leading unit, s stops the run.
"""
from __future__ import annotations

import math
import os
import re
import sys
import textwrap
import time

from rich import box
from rich.console import Console, Group
from rich.layout import Layout
from rich.live import Live
from rich.panel import Panel
from rich.spinner import Spinner
from rich.table import Table
from rich.text import Text

from battery import BATTERY, threshold_of
from spec import word_count
from state import RunState, timing_summary

BLOCKS = " ▏▎▍▌▋▊▉█"
SPARK = "▁▂▃▄▅▆▇█"
IN_PROGRESS = {"queued", "generating", "checking", "repairing", "faithful?", "scoring"}
MODEL_COLOURS = ["#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f", "#ff8787", "#afafff", "#5fffaf"]
UNIT_COLOURS = ["#af87ff", "#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f"]
ACCENT = "#E551BA"  # TypeSafe pink
GOOD, WARN, BAD, MUTED = "#87d787", "#ffd75f", "#ff6b6b", "grey50"


def required(st, p):
    from preservation import ACADEMIC_ADVISORY
    return p.required and not (st.cfg.get('profile') == 'academic' and p.id in ACADEMIC_ADVISORY)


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


# ------------------------------------------------------------------------------ which unit is on screen
def selected(st: RunState) -> tuple[int | None, dict | None]:
    if len(st.units) < 2:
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
    """The score a parameter must reach in this run: the --threshold override, else its own threshold from the battery."""
    t = st.cfg.get("threshold")
    return t if t is not None else threshold_of(p)


def _n_pass(st: RunState, scores: dict[str, float]) -> tuple[int, int]:
    reqs = [p for p in BATTERY if required(st, p)]
    return sum(scores.get(p.id, 0) >= thr_of(st, p) for p in reqs), len(reqs)


# ------------------------------------------------------------------------------ panels
def header(st: RunState) -> Panel:
    colour_status = {"running": ACCENT, "done": "green", "stopped": "yellow", "error": "red"}.get(st.status, "white")
    spent = st.cost_jev + st.cost_gen
    bud = st.cfg.get("budget")
    t = Text()
    t.append(" ◆ DESLOPIFY ", style=f"bold white on {ACCENT}")
    t.append(f"  {st.status.upper()} ", style=f"bold {colour_status}")
    lim = st.cfg.get("max_iters")
    t.append(f"  round {st.iteration}" + (f"/{lim}" if lim else ""), style="bold")
    t.append(f"   ⏱ {mmss(st.elapsed)}", style="white")
    t.append("   $", style="grey62")
    t.append(f"{spent:.3f}", style="bold")
    if bud:
        t.append(f" / ${bud:.2f} ", style="grey62")
        _meter(t, spent / bud, 16, GOOD if spent < 0.7 * bud else WARN if spent < bud else BAD)
    writers = st.cfg.get("writers") or []
    t.append(f"\n {len(writers)} writers", style="bold")
    t.append(" (" + ", ".join(w.split("/")[-1] for w in writers) + ")", style="grey58")
    t.append(f"  ·  graded by {st.cfg.get('jev_model', 'jev')} via typesafe-sdk", style="grey58")
    n_ok, n_req = _n_pass(st, st.scores)
    t.append(f"  ·  {n_ok}/{n_req} required parameters pass", style="bold")
    if len(st.units) > 1:
        n_fin = sum(bool(u.get("done")) for u in st.units)
        t.append(f"  ·  units finished {n_fin}/{len(st.units)}", style="bold " + (GOOD if n_fin == len(st.units) else "white"))
    t.append(f"\n {st.phase}", style="italic grey62")
    return Panel(t, box=box.HEAVY, border_style=ACCENT, padding=(0, 0))


def wrap_text(text: str, width: int) -> list[str]:
    """Wrap to `width` but keep the text's own line breaks and blank lines."""
    out: list[str] = []
    for line in (text or "…").split("\n"):
        out += textwrap.wrap(line, max(10, width)) or [""]
    return out


def unit_card(st: RunState, i: int, u: dict, preview_lines: int, width: int) -> Panel:
    col = _unit_colour(i)
    sel, _ = selected(st)
    n_ok, n_req = _n_pass(st, u["scores"])
    if u.get("done"):
        state, sstyle = ("✔ finished", GOOD) if u.get("passed") else ("■ stopped", WARN)
    elif u.get("confirmed"):
        state, sstyle = f"◆ polishing {u['stagnant']}/{st.cfg.get('polish', 3)}", GOOD
    else:
        state, sstyle = f"● searching · stale {u['stagnant']}/{st.cfg.get('patience', 6)}", ACCENT
    inner = max(20, width - 4)
    t = Text()
    t.append("req  ", style="bold")
    _meter(t, n_ok / max(1, n_req), max(6, inner - 24), GOOD if n_ok == n_req else col)
    t.append(f" {n_ok:>2}/{n_req}", style="bold " + (GOOD if n_ok == n_req else "white"))
    t.append(f"\nmean {u['mean']:.3f}  ·  wins {u['wins']}  ·  {word_count(u.get('source', ''))} → {u['words']} words", style="white")
    hist = u.get("history") or []
    if len(hist) > 1:
        t.append("\nfailing ", style="grey50")
        t.append(spark([n_req - h[0] for h in hist[-(inner - 16):]], 0, n_req), style=col)
    body = [t]
    if preview_lines:
        lines = wrap_text(u["text"], inner)
        shown = lines[:preview_lines]
        if len(lines) > preview_lines:
            shown[-1] = shown[-1][: max(0, inner - 2)].rstrip() + " …"
        body.append(Text("\n".join(shown), style="grey70 italic"))
    title = Text()
    title.append(f" {i + 1} ", style=f"bold black on {col}")
    title.append(f" {u['name']} ", style=f"bold {col}")
    return Panel(Group(*body), title=title, title_align="left", subtitle=Text(state, style=sstyle), subtitle_align="right",
                 border_style=col if sel == i else "grey35", box=box.ROUNDED if sel != i else box.HEAVY, padding=(0, 1))


def units_row(st: RunState, height: int, width: int) -> Table:
    shown = st.units[:6]
    grid = Table.grid(expand=True, padding=(0, 1))
    for _ in shown:
        grid.add_column(ratio=1)
    w = (width - (len(shown) - 1)) // max(1, len(shown))
    grid.add_row(*(unit_card(st, i, u, max(0, height - 6), w) for i, u in enumerate(shown)))
    return grid


def message_panel(st: RunState, width: int, max_lines: int | None = None) -> Panel:
    text, _ = _view_text_scores(st)
    lines = wrap_text(text, width - 4)
    if max_lines is not None and len(lines) > max_lines:
        lines = lines[: max(1, max_lines)]
        lines[-1] = lines[-1].rstrip(" ,.") + " … (enlarge the terminal to read it all)"
    body = Text("\n".join(lines), style="bold white")
    foot = Text(f"\n{word_count(st.source_text)} words in → {word_count(text)} out", style="grey58")
    if st.change and max_lines is None and len(st.units) < 2:
        foot.append("\n↳ ", style=ACCENT)
        foot.append(st.change, style="italic")
    i, u = selected(st)
    if u is None:
        title, border = "[b]best text so far[/b]", "cyan"
    else:
        col = _unit_colour(i)
        title, border = f"[b {col}]{i + 1} · {u['name']}[/b {col}] [grey58]best text · 1-{min(9, len(st.units))} switch[/grey58]", col
    return Panel(Group(body, foot), title=title, title_align="left", border_style=border, box=box.ROUNDED, padding=(0, 1))


def _model_colour(st: RunState, model: str) -> str:
    names = list(st.model_stats) or list(st.cfg.get("writers", []))
    return MODEL_COLOURS[names.index(model) % len(MODEL_COLOURS)] if model in names else "white"


def round_panel(st: RunState, max_rows: int | None = None) -> Panel:
    """One row per try. With more tries than rows, show the best scored tries and the ones still running, and count the rest."""
    t = Table(box=None, show_header=True, header_style="grey58", pad_edge=False, expand=True)
    names = [u["name"] for u in st.units] if len(st.units) > 1 else []
    t.add_column("#", width=2, style="grey50")
    if names:
        t.add_column(" ", width=2, no_wrap=True)
    t.add_column("writer", ratio=3, no_wrap=True, overflow="ellipsis")
    t.add_column("try", ratio=3, no_wrap=True, overflow="ellipsis")
    t.add_column("state", ratio=6, no_wrap=True, overflow="ellipsis")
    cands = list(st.cands)
    hidden = 0
    if max_rows is not None and len(cands) > max_rows:
        rank = lambda c: (0 if c.status in IN_PROGRESS else 1 if c.status == "scored" else 2, c.n_fail if c.n_fail is not None else 99)  # noqa: E731
        keep = sorted(cands, key=rank)[: max(1, max_rows - 1)]
        hidden = len(cands) - len(keep)
        cands = sorted(keep, key=lambda c: c.k)
    best = {u["name"]: u["n_fail"] for u in st.units}
    cur_fail = (_n_pass(st, st.scores)[1] - _n_pass(st, st.scores)[0]) if st.scores and not names else None
    for c in cands:
        if c.status in IN_PROGRESS:
            state = Spinner("dots", text=Text(c.status, style=ACCENT), style=ACCENT)
        elif c.status == "scored":
            ref = best.get(c.unit) if names else cur_fail
            better = ref is not None and c.n_fail is not None and c.n_fail < ref
            state = Text(f"{'▲ ' if better else ''}{c.n_fail} failing · mean {c.mean:.3f}", style=GOOD if better else "white")
        elif c.status in ("rejected", "skipped"):
            state = Text(f"✘ {c.reason}", style="#c06060")
        else:
            state = Text(f"! {c.reason}", style=BAD)
        row = [str(c.k + 1)]
        if names:
            ui = names.index(c.unit) if c.unit in names else 0
            row.append(Text(str(ui + 1), style=f"bold black on {_unit_colour(ui)}"))
        row += [Text(c.model.split("/")[-1], style=_model_colour(st, c.model)), c.label or "?", state]
        t.add_row(*row)
    pad = [""] * (1 if names else 0)
    if hidden:
        done = sum(c.status not in IN_PROGRESS for c in st.cands)
        t.add_row("", *pad, "", "", Text(f"+{hidden} more · {done}/{len(st.cands)} finished", style="grey50"))
    if not st.cands:
        t.add_row("", *pad, Text("waiting for the first round", style="grey50"), "", "")
    n_scored = sum(c.status == "scored" for c in st.cands)
    n_run = sum(c.status in IN_PROGRESS for c in st.cands)
    title = f"[b]this round[/b] [grey58]{len(st.cands)} tries · {n_run} running · {n_scored} scored[/grey58]"
    return Panel(t, title=title, title_align="left", border_style="magenta", box=box.ROUNDED, padding=(0, 1))


def _secs(x: float | None) -> str:
    return "–" if x is None else f"{x:.1f}s"


def writers_panel(st: RunState) -> Panel:
    t = Table(box=None, show_header=True, header_style="grey58", pad_edge=False, expand=True)
    cols = (("writer", "left"), ("tries", "right"), ("valid", "right"), ("wins", "right"), ("err", "right"), ("$", "right"), ("ttft", "right"), ("lat", "right"), ("tps", "right"))
    for col, just in cols:
        if col == "writer":
            t.add_column(col, justify=just, no_wrap=True, overflow="ellipsis", ratio=1, min_width=10)
        else:
            t.add_column(col, justify=just, no_wrap=True, min_width=max(len(col), 4))
    for m, v in st.model_stats.items():
        name = Text(m.split("/")[-1] + (" ✘" if v["tripped"] else ""), style=_model_colour(st, m) + (" strike" if v["tripped"] else ""))
        sp = timing_summary(v)
        speed = (_secs(sp["ttft"]), _secs(sp["lat"]), "–" if not sp["tps"] else f"{sp['tps']:.0f}") if sp else ("–", "–", "–")
        t.add_row(name, str(v["tries"]), str(v["valid"]), str(v["wins"]), str(v["errors"]), f"{v['cost']:.2f}", *speed)
    return Panel(t, title="[b]writers[/b]", title_align="left", border_style="cyan", box=box.ROUNDED, padding=(0, 1))


def _written(f: dict) -> int:
    return f.get("tries", 0) - f.get("errors", 0)


FUNNEL = [  # (label, how many tries got past this step)
    ("written", _written),
    ("passed content gates", lambda f: _written(f) - f.get("gates", 0)),
    ("new, keeps its words", lambda f: _written(f) - f.get("gates", 0) - f.get("duplicate", 0) - f.get("recall", 0)),
    ("same meaning (Jev)", lambda f: _written(f) - f.get("gates", 0) - f.get("duplicate", 0) - f.get("recall", 0) - f.get("faithful", 0)),
    ("scored by Jev", lambda f: f.get("scored", 0)),
    ("entered an archive", lambda f: f.get("elite", 0)),
]


def funnel_panel(st: RunState, width: int) -> Panel:
    f = st.funnel
    total = max(1, f.get("tries", 0))
    t = Table.grid(padding=(0, 1))
    t.add_column(width=20, style="grey70", no_wrap=True)
    t.add_column(no_wrap=True)
    t.add_column(justify="right", no_wrap=True)
    bw = max(6, width - 38)
    for label, fn in FUNNEL:
        n = max(0, fn(f))
        row = Text()
        _meter(row, n / total, bw, ACCENT if label != "entered an archive" else GOOD)
        t.add_row(label, row, Text(f"{n:>5}  {n / total:>4.0%}", style="white"))
    note = Text(f"{f.get('repaired', 0)} saved by the repair · {f.get('faithful', 0)} changed the meaning · {f.get('errors', 0)} errors", style="grey50")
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


def params_panel(st: RunState, rows_avail: int, avail_w: int) -> Panel:
    _, scores = _view_text_scores(st)
    order = sorted(BATTERY, key=lambda p: not required(st, p))
    hidden_adv: list = []
    ncols, bar_w, delta_w, label_w = _geometry(len(order), rows_avail, avail_w)
    if (ncols * rows_avail < len(order) or label_w < 18) and any(not required(st, p) for p in order):
        hidden_adv = [p for p in order if not required(st, p)]  # advisory ones do not block anything: drop them before cutting labels
        order = [p for p in order if required(st, p)]
        ncols, bar_w, delta_w, label_w = _geometry(len(order), rows_avail, avail_w)
    trimmed = 0
    if label_w < 14 or ncols * rows_avail < len(order):  # still too small: the lowest required ones
        ncols = max(1, min(3, (avail_w + 2) // 34))
        bar_w, delta_w = 6, 0
        label_w = (avail_w - 2 * (ncols - 1)) // ncols - 15
        cap = ncols * max(1, rows_avail - 1)
        keep = sorted(order, key=lambda p: scores.get(p.id, 1.0) - thr_of(st, p))[:cap]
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
            s = scores.get(p.id)
            if s is None:
                t.add_row(*(["·", Text(p.label, style="grey50"), "", ""] + ([""] if delta_w else [])))
                continue
            thr = thr_of(st, p)
            c = colour(s, thr)
            if required(st, p):
                mark = Text("✔", style="green") if s >= thr else Text("✘", style=c)
                lab = Text(p.label, style="grey78")
            else:  # advisory: scored and shown, not required
                mark = Text("◇", style="grey50")
                lab = Text(p.label, style="grey50 italic")
            cells = [mark, lab, Text(bar(s, bar_w), style=c), Text(f"{s:.2f}", style=c)]
            if delta_w:
                d = s - ref.get(p.id, s)
                show = abs(d) >= 0.015 and st.prev_scores and len(st.units) < 2
                cells.append(Text(f"{'▲' if d > 0 else '▼'}{abs(d):.2f}", style="green" if d > 0 else "red") if show else Text(""))
            t.add_row(*cells)
        tables.append(t)
    grid = Table.grid(padding=(0, 2))
    for _ in tables:
        grid.add_column()
    grid.add_row(*tables)
    sub = Text("✔/✘ required (each has its own pass line) · ◇ advisory (scored, not required)", style="grey50")
    if trimmed:
        sub.append(f"\nshowing the {len(order)} furthest from their line; {trimmed} more hidden to fit", style="grey50 italic")
    if hidden_adv:
        sub.append(f"\n◇ {len(hidden_adv)} advisory hidden to fit; enlarge the terminal to see them", style="grey50 italic")
    clipped = ncols * rows_avail < len(order)
    i, u = selected(st)
    who = f" · [{_unit_colour(i)}]{u['name']}[/{_unit_colour(i)}]" if u else ""
    n_ok, n_req = _n_pass(st, scores)
    title = f"[b]{len(BATTERY)} parameters[/b]{who}  [grey58]{n_ok}/{n_req} required pass[/grey58]"
    if clipped:
        title += "  [b yellow]⚠ terminal too small: not all parameters are visible[/b yellow]"
    return Panel(Group(grid, sub), title=title, title_align="left", border_style=ACCENT, box=box.ROUNDED, padding=(0, 1))


def log_panel(st: RunState, lines: int) -> Panel:
    out = Text()
    for t, msg, style in list(st.logq)[-lines:]:  # type: ignore[arg-type]
        out.append(f"{mmss(t)} ", style="grey50")
        out.append(msg + "\n", style=style or "white")
    if st.status in ("done", "stopped", "error"):
        out.append("\n" + st.outcome + "   (click Close or press q to exit)", style="bold green" if st.success else "bold yellow")
    return Panel(out, title="[b]log[/b]", title_align="left", border_style="grey35", box=box.ROUNDED, padding=(0, 1))


# ------------------------------------------------------------------------------ input: stop button and unit keys
STOP_KEYS = {"s", "S", "q", "Q"}
_MOUSE = re.compile(r"\x1b\[<(\d+);(\d+);(\d+)([Mm])")


def stop_button(st: RunState) -> Text:
    """The last screen row. Clicking anywhere on it, or pressing s, ends the run after the current round."""
    t = Text()
    if st.status == "running" and not st.stop_requested:
        t.append(" ■ Stop run & write report ", style="bold white on red")
        t.append("  click here or press s", style="grey50")
        if len(st.units) > 1:
            t.append(f"   ·   1-{min(9, len(st.units))} show a unit · 0 follows the lead", style="grey50")
    elif st.stop_requested and st.status == "running":
        t.append(" ■ Stopping after this round… ", style="bold black on yellow")
    else:
        t.append(" ✕ Close ", style="bold white on grey35")
        t.append("  click here or press q", style="grey50")
    return t


def stop_pressed(data: str, rows: int) -> bool:
    """True for the s/q keys, or a left-button press (SGR mouse report) on the last row, where the button is drawn."""
    if any(ch in STOP_KEYS for ch in _MOUSE.sub("", data)):
        return True
    return any(m.group(4) == "M" and int(m.group(1)) & 3 == 0 and int(m.group(3)) >= rows for m in _MOUSE.finditer(data))


def view_pressed(data: str, n_units: int) -> int | None | bool:
    """A digit key: 1..n picks that unit, 0 follows the lead (None). False when no view key was pressed."""
    for ch in reversed(_MOUSE.sub("", data or "")):
        if ch == "0":
            return None
        if ch.isdigit() and 1 <= int(ch) <= min(9, n_units):
            return int(ch) - 1
    return False


# ------------------------------------------------------------------------------ layout
def render(st: RunState, console: Console) -> Layout:
    h, w = console.size.height, console.size.width
    wide = w >= 150 and h >= 44
    head_h, log_h = 5, (6 if h >= 50 else 4)
    cards_h = (7 if h >= 50 else 6) if len(st.units) > 1 else 0
    strip_h = 9 if wide else 0
    root = Layout()
    parts = [Layout(name="head", size=head_h)] + ([Layout(name="cards", size=cards_h)] if cards_h else [])
    parts += [Layout(name="main")] + ([Layout(name="strip", size=strip_h)] if strip_h else []) + [Layout(name="log", size=log_h), Layout(name="foot", size=1)]
    root.split_column(*parts)
    root["head"].update(header(st))
    root["foot"].update(stop_button(st))
    root["log"].update(log_panel(st, log_h - 2))
    if cards_h:
        root["cards"].update(units_row(st, cards_h, w))
    main_h = h - head_h - cards_h - strip_h - log_h - 1
    msg_w = max(44, min(84, int(w * 0.40)))
    root["main"].split_row(Layout(message_panel(st, msg_w, max_lines=max(3, main_h - 5)), name="msg", size=msg_w),
                           Layout(params_panel(st, main_h - 4, w - msg_w - 4), name="params"))
    if strip_h:
        fw = max(50, int(w * 0.27))
        ww = max(64, int(w * 0.36))
        root["strip"].split_row(Layout(round_panel(st, strip_h - 3), name="rnd"), Layout(funnel_panel(st, fw), name="funnel", size=fw),
                                Layout(writers_panel(st), name="wr", size=ww))
    return root


def final_summary(st: RunState, console: Console) -> None:
    console.print(Panel(Text(st.outcome or st.status, style="bold green" if st.success else "bold yellow"), title="deslopify", border_style=ACCENT))
    console.print(Panel(Text(st.text, style="bold"), title=f"result · {word_count(st.source_text)} → {word_count(st.text)} words", border_style="cyan"))
    n_ok, n_req = _n_pass(st, st.scores)
    console.print(f"{n_ok}/{n_req} required parameters pass · mean {sum(st.scores.values()) / max(1, len(st.scores)):.3f} · rounds {st.iteration} · {mmss(st.elapsed)} · ${st.cost_jev + st.cost_gen:.4f}")
    low = sorted(((st.scores.get(p.id, 1) - thr_of(st, p), p) for p in BATTERY if required(st, p) and st.scores.get(p.id, 1) < thr_of(st, p)), key=lambda x: x[0])
    if low:
        t = Table(title="still below their line", box=box.SIMPLE_HEAD)
        t.add_column("score", justify="right")
        t.add_column("needs", justify="right")
        t.add_column("best any candidate")
        t.add_column("parameter")
        for _, p in low:
            t.add_row(f"{st.scores.get(p.id, 0):.2f}", f"{thr_of(st, p):.2f}", f"{st.best_seen.get(p.id, 0):.2f}", p.q)
        console.print(t)
    if st.out_dir:
        console.print(f"[dim]report: {st.out_dir}/report.md[/dim]")


# ------------------------------------------------------------------------------ the loop that drives the screen
class Keys:
    """Raw key and mouse input for the stop button: cbreak mode plus SGR mouse reports, restored on exit."""

    def __init__(self):
        self.fd = sys.stdin.fileno() if sys.stdin.isatty() else None
        self.saved = None

    def __enter__(self):
        if self.fd is not None:
            import termios
            import tty

            self.saved = termios.tcgetattr(self.fd)
            tty.setcbreak(self.fd)
            sys.stdout.write("\x1b[?1000h\x1b[?1006h")  # report mouse clicks, SGR format
            sys.stdout.flush()
        return self

    def read(self, timeout: float) -> str:
        if self.fd is None:
            time.sleep(timeout)
            return ""
        import select

        r, _, _ = select.select([self.fd], [], [], timeout)
        return os.read(self.fd, 1024).decode(errors="ignore") if r else ""

    def __exit__(self, *a):
        if self.fd is not None and self.saved is not None:
            import termios

            sys.stdout.write("\x1b[?1006l\x1b[?1000l")
            sys.stdout.flush()
            termios.tcsetattr(self.fd, termios.TCSADRAIN, self.saved)


def watch(st: RunState, th, hold: bool = True) -> None:
    """Show the live screen until the run thread ends (and, with `hold`, until the user closes it), then print the summary."""
    console = Console()
    keys = Keys()
    try:
        with keys, Live(render(st.snapshot(), console), console=console, screen=True, refresh_per_second=10, auto_refresh=False) as live:
            while th.is_alive() or hold:
                try:
                    live.update(render(st.snapshot(), console), refresh=True)
                    data = keys.read(0.1)
                    pick = view_pressed(data, len(st.units))
                    if pick is not False:
                        st.view = pick
                    if data and stop_pressed(data, console.size.height):
                        if th.is_alive() and not st.stop_requested:
                            st.stop_requested = True
                            st.log("stop pressed: finishing this round, then writing the report", "yellow")
                        elif not th.is_alive():
                            break
                except KeyboardInterrupt:
                    if th.is_alive() and not st.stop_requested:
                        st.stop_requested = True
                        st.log("stop requested: finishing this round, then writing the report (Ctrl-C again to quit now)", "yellow")
                        continue
                    break
    except KeyboardInterrupt:
        pass
    th.join(timeout=5)
    final_summary(st.snapshot(), console)
