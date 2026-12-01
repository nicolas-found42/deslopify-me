"""The run dashboard (rich renderables). Reads RunState snapshots; never touches the network. `app.py` draws it inside the Textual app.

Wide layout (>=150x44):  header | unit cards (long texts only) | the best text so far  ||  its parameters | this round, funnel, writers | log
Compact layout:          header | unit cards | best text + parameters | log
"""
from __future__ import annotations

import math
import textwrap

from rich import box
from rich.console import Console, Group
from rich.layout import Layout
from rich.panel import Panel
from rich.spinner import Spinner
from rich.table import Table
from rich.text import Text

import providers
from battery import BATTERY, threshold_of
from spec import word_count
from state import RunState, cost_text, timing_summary

BLOCKS = " ▏▎▍▌▋▊▉█"
SPARK = "▁▂▃▄▅▆▇█"
IN_PROGRESS = {"queued", "generating", "checking", "repairing", "faithful?", "scoring"}
MODEL_COLOURS = ["#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f", "#ff8787", "#afafff", "#5fffaf"]
UNIT_COLOURS = ["#af87ff", "#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f"]
ACCENT = "#E551BA"  # TypeSafe pink
GOOD, WARN, BAD, MUTED = "#87d787", "#ffd75f", "#ff6b6b", "grey50"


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
def header(st: RunState) -> Panel:
    colour_status = GOOD if st.success else {"running": ACCENT, "done": WARN, "stopped": WARN, "error": BAD}.get(st.status, "white")
    spent = st.cost_jev + st.cost_gen
    bud = st.cfg.get("budget")
    t = Text()
    t.append(" ◆ DESLOPIFY ", style=f"bold white on {ACCENT}")
    status_label = st.outcome_code if st.status in {"done", "stopped", "error"} else st.status.upper()
    t.append(f"  {status_label} ", style=f"bold {colour_status}")
    lim = st.cfg.get("max_iters")
    t.append(f"  round {st.iteration}" + (f"/{lim}" if lim else ""), style="bold")
    t.append(f"   ⏱ {mmss(st.elapsed)}", style="white")
    limit = st.cfg.get("time_limit")
    if limit:
        t.append(f" / {mmss(limit)}", style=WARN if st.elapsed > 0.8 * limit else "grey62")
    t.append("   $", style="grey62")
    t.append(f"{spent:.3f}", style="bold")
    if bud:
        t.append(f" / ${bud:.2f} ", style="grey62")
        _meter(t, spent / bud, 16, GOOD if spent < 0.7 * bud else WARN if spent < bud else BAD)
    writers = st.cfg.get("writers") or []
    copies = st.cfg.get("copies") or {}
    t.append(f"\n {len(writers)} writers", style="bold")
    t.append(" (" + ", ".join(providers.short(w) + (f"×{copies[w]}" if copies.get(w, 1) > 1 else "") for w in writers) + ")", style="grey58")
    t.append(f"  ·  graded by {st.cfg.get('jev_model', 'jev')} via typesafe-sdk", style="grey58")
    n_ok, n_req = _n_pass(st, st.scores)
    t.append(f"  ·  {n_ok}/{n_req} required parameters pass", style="bold")
    if st.scores:
        t.append(f"  ·  diagnostic mean {diagnostic_mean(st.scores)}", style="grey62")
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
        state, sstyle = f"◆ polishing {u['stagnant']}/{st.cfg.get('polish', 0)}", GOOD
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
        row += [Text(providers.short(c.model), style=_model_colour(st, c.model)), c.label or "?", state]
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
        name = Text(providers.short(m) + (" ✘" if v["tripped"] else ""), style=_model_colour(st, m) + (" strike" if v["tripped"] else ""))
        sp = timing_summary(v)
        speed = (_secs(sp["ttft"]), _secs(sp["lat"]), "–" if not sp["tps"] else f"{sp['tps']:.0f}") if sp else ("–", "–", "–")
        t.add_row(name, str(v["tries"]), str(v["valid"]), str(v["wins"]), str(v["errors"]), cost_text(v, 2, compact=True), *speed)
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
    order = list(BATTERY)
    ncols, bar_w, delta_w, label_w = _geometry(len(order), rows_avail, avail_w)
    trimmed = 0
    if label_w < 14 or ncols * rows_avail < len(order):  # still too small: the lowest required ones
        ncols = max(1, min(3, (avail_w + 2) // 34))
        bar_w, delta_w = 6, 0
        label_w = (avail_w - 2 * (ncols - 1)) // ncols - 15
        cap = ncols * max(1, rows_avail - 1)
        keep = sorted(order, key=lambda p: scores[p.id] - thr_of(st, p) if valid_score(scores.get(p.id)) else -math.inf)[:cap]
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
            if not valid_score(s):
                t.add_row(*([Text("?", style=WARN), Text(p.label, style="grey70"), "", Text("—", style=WARN)] + ([""] if delta_w else [])))
                continue
            thr = thr_of(st, p)
            c = colour(s, thr)
            mark = Text("✔", style="green") if s >= thr else Text("✘", style=c)
            lab = Text(p.label, style="grey78")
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
    sub = Text("All parameters mandatory · ? missing/invalid blocks approval · final document audit required", style="grey50")
    if trimmed:
        sub.append(f"\nshowing the {len(order)} furthest from their line; {trimmed} more hidden to fit", style="grey50 italic")
    clipped = ncols * rows_avail < len(order)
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
def render(st: RunState, width: int, height: int) -> Layout:
    h, w = height, width
    wide = w >= 150 and h >= 44
    head_h, log_h = 5, (6 if h >= 50 else 4)
    cards_h = (7 if h >= 50 else 6) if len(st.units) > 1 else 0
    strip_h = 9 if wide else 0
    root = Layout()
    parts = [Layout(name="head", size=head_h)] + ([Layout(name="cards", size=cards_h)] if cards_h else [])
    parts += [Layout(name="main")] + ([Layout(name="strip", size=strip_h)] if strip_h else []) + [Layout(name="log", size=log_h)]
    root.split_column(*parts)
    root["head"].update(header(st))
    root["log"].update(log_panel(st, log_h - 2))
    if cards_h:
        root["cards"].update(units_row(st, cards_h, w))
    main_h = h - head_h - cards_h - strip_h - log_h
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
