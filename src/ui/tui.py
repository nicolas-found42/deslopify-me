"""The run dashboard (rich renderables). Reads RunState snapshots; never touches the network. `app.py` draws it inside the Textual app.

Panels use their natural height. Wide terminals have independent columns; narrow terminals stack the same panels vertically.

The text panel shows the current draft, with optional word diffs that strike through cuts and underline additions.
Each try of the round has a lane: its writer, its step (write, gates, meaning, score), how long
it has run, and while the writer streams, the newest words it is writing. `now` is passed in so a render is reproducible.
"""

from __future__ import annotations

import difflib
import functools
import math
import os
import re
import time
from collections import Counter
from collections.abc import Iterable
from dataclasses import dataclass

from rich import box
from rich.cells import cell_len, chop_cells, split_graphemes
from rich.color import Color
from rich.console import Console, ConsoleOptions, Group, RenderableType
from rich.constrain import Constrain
from rich.panel import Panel
from rich.segment import Segment, Segments
from rich.style import Style
from rich.table import Table
from rich.text import Text

import providers
from policy.battery import BATTERY, Param, threshold_of
from policy.spec import sentence_spans, word_count
from state import Cand, RunState, cost_text, timing_summary

BLOCKS = " ▏▎▍▌▋▊▉█"
SPARK = "▁▂▃▄▅▆▇█"
IN_PROGRESS = {"queued", "generating", "checking", "repairing", "faithful?", "scoring"}
MODEL_COLOURS = [
    "#5fd7ff",
    "#ffaf5f",
    "#87d787",
    "#d787d7",
    "#ffd75f",
    "#ff8787",
    "#afafff",
    "#5fffaf",
]
UNIT_COLOURS = ["#af87ff", "#5fd7ff", "#ffaf5f", "#87d787", "#d787d7", "#ffd75f"]
ACCENT = "#E551BA"  # TypeSafe pink
GOOD, WARN, BAD, MUTED = "#87d787", "#ffd75f", "#ff6b6b", "grey50"
INSERTED, DELETED = "#b2dbbe", "#e2a8ac"
ADDED_WORD = Style(color=INSERTED, underline=True, bold=True)
REMOVED_WORD = Style(color=DELETED, strike=True)
RECENT_WORD = Style(color="#151515", bgcolor="#ffd75f", underline=True, bold=True)
GLOW_S = 12.0  # seconds that the latest improvement gets an accent
BANNER_S = 8.0  # seconds the header announces a new best
ANIMATE = (
    os.environ.get("TEXTUAL_ANIMATIONS", "full").strip().lower() != "none"
)  # none: no fading, no blinking
SPIN = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"
DIFF_MODES = ("source", "latest", "clean")
MODE_TITLE = {
    "clean": "Best text",
    "source": "Changes from your input",
    "latest": "Latest edit",
}
READING_WIDTH = 78  # terminal cells, before padding
TRY_STATUS = {
    "queued": "Waiting",
    "generating": "Writing",
    "checking": "Checking content gates",
    "repairing": "Fixing content gate failures",
    "faithful?": "Checking the meaning",
    "scoring": "Scoring parameters",
    "scored": "Scored",
    "rejected": "Rejected",
    "error": "Error",
    "skipped": "Skipped",
}
TRY_STAGE = {
    "generating": "writing",
    "checking": "the content checks",
    "repairing": "a repair",
    "faithful?": "the meaning audit",
    "scoring": "scoring",
}


def required(st, p):
    return True  # every battery parameter is mandatory in every profile


def valid_score(value) -> bool:
    return (
        isinstance(value, (float, int))
        and not isinstance(value, bool)
        and math.isfinite(value)
        and 0 <= value <= 1
    )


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
def word_ops(
    a: str, b: str
) -> tuple[tuple[str, tuple[str, ...], tuple[int, ...]], ...]:
    """The word-level edit from `a` to `b`, matched on words only (whitespace never anchors a match).
    Each step is (op, the words of `a` it covers, the indices in tokens(b) of the words of `b` it covers); op is equal/delete/insert/replace."""
    wa = [t for t in tokens(a) if not t.isspace()]
    tb = tokens(b)
    at = [i for i, t in enumerate(tb) if not t.isspace()]
    sm = difflib.SequenceMatcher(None, wa, [tb[i] for i in at], autojunk=False)
    return tuple(
        (op, tuple(wa[i1:i2]), tuple(at[j1:j2]))
        for op, i1, i2, j1, j2 in sm.get_opcodes()
    )


def diff_counts(a: str, b: str) -> tuple[int, int]:
    """(words added, words cut) going from `a` to `b`."""
    ops = word_ops(a, b)
    return sum(len(ib) for op, _, ib in ops if op != "equal"), sum(
        len(wa) for op, wa, _ in ops if op != "equal"
    )


def edited_share(source: str, text: str) -> float:
    """The share of the source's words that the editing cut or replaced (0 = untouched, 1 = rewritten)."""
    n = sum(not t.isspace() for t in tokens(source))
    return min(1.0, diff_counts(source, text)[1] / n) if n else 0.0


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


def diff_text(
    base: str, text: str, *, mode: str = "source", fresh_from: str = ""
) -> Text:
    """Draw a readable draft or an inline comparison with distinct marks for additions and cuts."""
    if mode == "clean" or not base or base == text:
        return Text(text, style="white", overflow="fold")
    tb = tokens(text)
    fresh = (
        {
            i
            for op, _, indices in word_ops(fresh_from, text)
            if op in ("insert", "replace")
            for i in indices
        }
        if fresh_from
        else set()
    )
    new: set[int] = set()
    cuts: dict[
        int, list[str]
    ] = {}  # token index of `text` -> words of `base` cut just before it (len(tb) = at the end)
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
    out = Text(style="white", overflow="fold")
    for i, t in enumerate(tb + [""]):
        if i in cuts:
            if out and not out.plain[-1:].isspace():
                out.append(" ")
            out.append(" ".join(cuts[i]), REMOVED_WORD)
            if t and not t.isspace():
                out.append(" ")
        if t:
            style = ADDED_WORD if i in new else None
            between_fresh_words = (
                t.isspace() and i - 1 in fresh and i + 1 in fresh and i + 1 not in cuts
            )
            if i in fresh or between_fresh_words:
                style = RECENT_WORD
            out.append(t, style)
    return out


def partial_text(raw: str) -> str:
    """The "text" value of a JSON reply that may still be arriving: decoded up to where the stream has reached (or the end of the string)."""
    m = re.search(r'"text"\s*:\s*"', raw or "")
    if not m:
        return ""
    s, out, i = raw[m.end() :], [], 0
    escapes = {
        "n": "\n",
        "t": "\t",
        "r": "",
        "b": "",
        "f": "",
        '"': '"',
        "\\": "\\",
        "/": "/",
    }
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
    if len(st.units) < 2 or (
        st.status in {"done", "stopped", "error"} and st.view is None
    ):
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
    return sum(
        valid_score(scores.get(p.id)) and scores[p.id] >= thr_of(st, p) for p in BATTERY
    ), len(BATTERY)


# ------------------------------------------------------------------------------ panels
RUN_OUTCOMES = {
    "PASS": "The document passed final validation.",
    "FAIL": "Final validation found a problem.",
    "INCOMPLETE": "Final validation could not confirm a pass.",
    "NO_EDITABLE_CONTENT": "All content was protected. The text stayed the same.",
}
RUN_HELP = "Writers propose edits. The judge checks meaning before it scores an edit."


def _run_status(st: RunState) -> tuple[str, str]:
    if st.status == "error":
        return "Run ended with an error", BAD
    if st.status == "stopped":
        return "Run stopped", WARN
    if st.status == "done":
        return "Run finished", GOOD if st.success else WARN
    if st.abort_requested:
        return "Stopping now", WARN
    if st.stop_requested:
        return "Stopping after this round", WARN
    if st.status == "starting":
        return "Starting the run", "white"
    return "Run in progress", "white"


def _action_link(label: str, action: str) -> Text:
    return Text(
        label,
        style=Style(
            color="#afc7de", underline=True, meta={"@click": f"screen.{action}"}
        ),
    )


def run_result_panel(
    st: RunState, result: str, source: str, width: int
) -> RenderableType:
    """Show the exact document used by Copy, Save and Use result as input."""
    title = Text("Run result", style="bold white")
    color = (
        GOOD
        if st.success
        else "white"
        if st.outcome_code == "NO_EDITABLE_CONTENT"
        else WARN
    )
    if st.status == "error" or st.outcome_code == "FAIL":
        color = BAD
    outcome = Text(st.outcome_code, style=f"bold {color}")
    outcome.append(f"  {_run_outcome(st)}", style="white")
    document = (
        "This is your original text."
        if result == source
        else "This is the full edited document."
    )
    if not result:
        document = "The run has no result text."
    status = []
    if st.status == "error":
        status.append(Text("The run ended with an error.", style=BAD))
    elif st.status == "stopped" and st.stop_requested:
        status.append(Text("You stopped the run."))
    actions = [
        Text("  ·  ").join(
            [
                _action_link("c Copy result", "copy"),
                _action_link("w Save result", "save"),
            ]
        ),
        Text("  ·  ").join(
            [
                _action_link("u Use result as input", "reuse"),
                _action_link("b Back to setup", "back"),
            ]
        ),
        Text("  ·  ").join(
            [
                _action_link("v Compare text", "diff_mode"),
                section_link("header", "Run summary and reason"),
            ]
        ),
    ]
    body = Constrain(
        Group(
            outcome,
            *status,
            Text(document),
            *actions,
            Text(""),
            Text(result, style="white", overflow="fold"),
        ),
        READING_WIDTH,
    )
    return titled_panel(
        body, title, width, border_style=color, box=box.ROUNDED, padding=(0, 1)
    )


def _run_activity(st: RunState) -> str:
    if st.status != "running" or st.phase == "running":
        return ""
    if st.phase.startswith(f"round {st.iteration}:"):
        return f"{len(st.cands)} tries this round"
    return {
        "scoring the input": "Scoring the input text",
        "verifying the assembled document": "Running final validation on the full document",
        "searching on after final validation": "Continuing the search after final validation",
    }.get(st.phase, st.phase[:1].upper() + st.phase[1:])


def _run_title(st: RunState) -> Text:
    status, ink = _run_status(st)
    title = Text(status, style=f"bold {ink}")
    if st.iteration:
        title.append(f"  ·  Round {st.iteration}", style="white")
        if st.cfg.get("max_iters"):
            title.append(f" of {st.cfg['max_iters']}", style="grey82")
    return title


def _run_totals(st: RunState, now: float) -> list[tuple[str, str]]:
    elapsed = mmss(max(0, (st.finished_at or now) - st.started))
    spent = st.cost_jev + st.cost_gen
    totals = [("Elapsed", elapsed), ("Spent", f"${spent:.3f}")]
    if st.cfg.get("budget"):
        totals.append(("Budget", f"${st.cfg['budget']:.2f}"))
    return totals


def _run_outcome(st: RunState) -> str:
    if st.status in {"done", "stopped", "error"}:
        return RUN_OUTCOMES.get(st.outcome_code, st.outcome)
    return ""


def header(
    st: RunState, now: float, width: int, *, overview: bool = False
) -> RenderableType:
    title = _run_title(st)
    elapsed, *cost = _run_totals(st, now)
    result = _run_outcome(st)
    activity = _run_activity(st)
    writers = st.cfg.get("writers") or list(st.model_stats)
    winning_model = st.win.get("model")
    models = [*writers, winning_model] if winning_model else writers
    names = _writer_names(models)
    points = []
    if result:
        points.append(Text(result, style="bold"))
    elif activity:
        points.append(Text(activity))
    if not st.iteration and not result and overview:
        points.append(Text(RUN_HELP))
    if st.scores:
        passed, total = _n_pass(st, st.scores)
        points.append(Text(f"{passed} of {total} document parameters pass"))
    if len(st.units) > 1:
        finished = sum(bool(unit.get("done")) for unit in st.units)
        points.append(Text(f"{finished} of {len(st.units)} units finished"))
    age = None if st.changed_at is None else now - st.changed_at
    if st.win and age is not None and 0 <= age < BANNER_S and not result:
        winner = st.win
        unit = f" in {winner['unit']}" if winner.get("unit") else ""
        model = (
            f" from {names[winning_model]}" if winning_model and not overview else ""
        )
        best = f"New best text{unit}{model}."
        before, after = winner.get("before"), winner.get("after")
        if before is not None and after is not None:
            best += f" {before} to {after} parameters below their floors."
        if not overview and (focus := winner.get("label")):
            best += f" Edit focus  {focus}."
        points.append(Text(best, style=GOOD))
    if overview:
        title.stylize(
            Style(underline=True, meta={"@click": "screen.section('header')"})
        )
        totals = "  ·  ".join(f"{label} {value}" for label, value in (elapsed, *cost))
        title.append(f"  ·  {totals}", style="grey82")
        return Group(title, Text("  ·  ").join(points)) if points else title

    details = [
        title,
        Text(f"{elapsed[0]} {elapsed[1]} (minutes and seconds)"),
        Text("  ·  ".join(f"{label} {value}" for label, value in cost)),
    ]
    if st.cfg.get("time_limit"):
        details.append(Text(f"Time limit {mmss(st.cfg['time_limit'])}"))
    details.extend(points)
    if result:
        details.append(Text(f"Outcome code {st.outcome_code}", style="grey82"))
        reason = re.sub(
            r"^(?:PASS|FAIL|INCOMPLETE|NO EDITABLE CONTENT|ERROR|STOPPED):\s*",
            "",
            st.outcome,
        )
        if reason:
            details.append(Text(reason))
    if st.scores:
        details.append(
            Text(
                f"Average parameter score (for reference) {diagnostic_mean(st.scores)}",
                style="grey82",
            )
        )
    failures = [
        r["n_fail"] for r in st.rounds if isinstance(r.get("n_fail"), (int, float))
    ]
    if len(failures) > 1:
        scope = " across all units" if len(st.units) > 1 else ""
        details.append(
            Text(
                f"Parameters below their floors{scope}. First round {failures[0]}. Latest round {failures[-1]}."
            )
        )
    if st.source_text and st.text and st.text != st.source_text:
        details.append(
            Text(f"{edited_share(st.source_text, st.text):.0%} of the input edited")
        )
    copies = st.cfg.get("copies") or {}
    if writers:
        team = ", ".join(
            names[w] + (f" ×{copies[w]}" if copies.get(w, 1) > 1 else "")
            for w in writers
        )
        details.append(Text(f"Writer team  {team}"))
    if model := st.cfg.get("jev_model"):
        details.append(Text(f"Judge  TypeSafe Jev ({model})"))
    details.append(Text(""))
    details.append(Text(RUN_HELP))
    details.append(
        Text("Each try asks one writer for an edit. One batch of tries is a round.")
    )
    if len(st.units) > 1:
        details.append(
            Text("A unit is a part of the document that the app edits on its own.")
        )
    if st.cfg.get("budget"):
        details.append(Text("The app checks the budget after each round."))
    return titled_panel(
        Group(*details),
        Text("Run summary", style="bold"),
        width,
        box=box.ROUNDED,
        border_style="cyan",
        padding=(0, 1),
    )


def unit_status(u: dict) -> tuple[str, str]:
    if u.get("done"):
        return ("Passed", GOOD) if u.get("passed") else ("Stopped", WARN)
    if u.get("confirmed") and u.get("n_fail") == 0:
        return "Polishing after a pass", GOOD
    return "Searching", "white"


def _active_tries_for(st: RunState, unit: dict) -> int:
    return sum(
        c.unit == unit["name"]
        and c.status in IN_PROGRESS
        and c.status != "queued"
        and c.ended is None
        for c in st.cands
    )


def unit_card(
    st: RunState,
    i: int,
    u: dict,
    width: int,
    now: float,
    preview_rows: int | None,
    console: Console,
):
    col = _unit_colour(i)
    age = None if u.get("changed_at") is None else now - u["changed_at"]
    n_live = _active_tries_for(st, u)
    sel, _ = selected(st)
    n_ok, n_req = _n_pass(st, u["scores"])
    state, sstyle = unit_status(u)
    inner = max(1, width - 4)
    t = Text(state, style=sstyle)
    if n_live:
        t.append(
            f" · {n_live} active " + ("try" if n_live == 1 else "tries"), style="white"
        )
    if glow(age):
        t.append(" · Just improved", style=f"bold {GOOD}")
    if u["scores"]:
        t.append(
            f"\n{n_ok} of {n_req} parameters pass",
            style="bold " + (GOOD if n_ok == n_req else "white"),
        )
        t.append(f" · Average score {u['mean']:.3f}", style="white")
    else:
        t.append("\nWaiting for scores", style="white")
    t.append(
        f"\nWords in your input {word_count(u.get('source', ''))} · Words now {u['words']}",
        style="white",
    )
    t.append(
        f"\n{edited_share(u.get('source', ''), u['text']):.0%} of the input edited",
        style="grey78",
    )
    if preview_rows is None:
        t.append(f"\nNew best texts {u['wins']}", style="grey78")
        since = u.get("stagnant", 0)
        if since and not u.get("done"):
            rounds = "round" if since == 1 else "rounds"
            t.append(f" · {since} {rounds} since a new best text", style="grey78")
        if u.get("why") and u.get("done"):
            t.append("\n" + u["why"], style="white")
        hist = u.get("history") or []
        if len(hist) > 1:
            t.append(
                f"\nParameters below their floors went from {hist[0][0]} to {hist[-1][0]}",
                style="grey78",
            )
    preview = Text(u["text"], style="white", overflow="fold")
    if preview_rows is not None:
        lines = preview.wrap(console, inner, overflow="fold")
        if len(lines) > preview_rows:
            visible = lines[:preview_rows]
            visible[-1].truncate(max(0, inner - 1))
            visible[-1].rstrip()
            visible[-1].append("…", style="grey78")
            preview = Text("\n").join(visible)
    title = Text(
        u["name"],
        style=Style(bold=True, color=col, meta={"@click": f"screen.view({i + 1})"}),
    )
    if sel == i:
        title.append(" · Selected")
    border = GOOD if glow(age) else col if sel == i else "grey50"
    return titled_panel(
        Group(t, Text(""), preview),
        title,
        width,
        border_style=border,
        box=box.ROUNDED,
        padding=(0, 1),
    )


@dataclass
class UnitCards:
    state: RunState
    width: int
    now: float
    preview_rows: int | None = None

    @property
    def columns(self) -> int:
        return min(len(self.state.units), max(1, self.width // 48))

    def __rich_console__(self, console: Console, options: ConsoleOptions):
        if self.preview_rows is None:
            yield Text(
                "A unit is a part of your text. Select a unit or press [ or ] to switch.",
                style="grey78",
            )
        columns = self.columns
        grid = Table.grid(expand=True)
        for _ in range(columns):
            grid.add_column(ratio=1, overflow="fold")
        for start in range(0, len(self.state.units), columns):
            grid.add_row(
                *(
                    unit_card(
                        self.state,
                        i,
                        self.state.units[i],
                        self.width // columns,
                        self.now,
                        self.preview_rows,
                        console,
                    )
                    for i in range(start, min(start + columns, len(self.state.units)))
                )
            )
        yield grid


@dataclass
class PartsOverview:
    summary: RenderableType
    cards: UnitCards
    details: RenderableType
    height: int

    def __rich_console__(self, console: Console, options: ConsoleOptions):
        summary = list(console.render(self.summary, options))
        details = list(console.render(self.details, options))
        yield from summary
        yield Text("")
        # Keep the reading and activity panels first. Spend spare rows on complete part previews.
        used = (
            sum(s.text.count("\n") for section in (summary, details) for s in section)
            + 2
        )
        space = self.height - used
        cards = self.cards
        if space >= 7:
            compact = list(console.render(cards, options))
            rows = sum(s.text.count("\n") for s in compact)
            if rows <= space:
                yield from details
                yield Text("")
                extra = (space - rows) // math.ceil(
                    len(cards.state.units) / cards.columns
                )
                if extra:
                    yield UnitCards(cards.state, cards.width, cards.now, 1 + extra)
                else:
                    yield from compact
                return
        register = part_register(cards.state, cards.width, cards.now)
        if self.height >= 36 and len(cards.state.units) <= 4:
            yield register
            yield Text("")
            yield from details
        else:
            yield from details
            yield Text("")
            yield register


def titled_panel(body, title: Text, width: int, **style):
    """Rich border titles occupy a single line. Long headings belong inside the panel so they can wrap."""
    if width < 28:
        subtitle = style.get("subtitle")
        return Group(title, body, *([subtitle] if subtitle else []))
    if title.cell_len <= width - 6:
        return Panel(body, title=title, title_align="left", **style)
    return Panel(Group(title, body), **style)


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
    return (
        st.cands[st.spotlight]
        if st.spotlight is not None and 0 <= st.spotlight < len(st.cands)
        else None
    )


def _edit_explanation(st: RunState, unit: dict | None) -> str:
    if unit is None:
        return st.change
    if "change" in unit:
        return unit["change"]
    # Snapshots from older runs only recorded the latest winner globally.
    return st.change if st.win.get("unit") == unit["name"] else ""


def _comparison_legend(*, recent: bool = False) -> Text:
    legend = Text("Added words are ", style="grey82").append("underlined", ADDED_WORD)
    legend.append(". Removed words are ").append("crossed out", REMOVED_WORD).append(
        "."
    )
    if recent:
        legend.append(" Highlight shows the ").append(
            "latest edit", RECENT_WORD
        ).append(".")
    return legend


def _read_best_link(st: RunState) -> Text:
    label = (
        "t View result"
        if st.status in {"done", "stopped", "error"}
        else "t Read best text"
    )
    return _action_link(label, "best_text")


def message_panel(st: RunState, width: int, now: float | None = None):
    now = time.time() if now is None else now
    c = spot(st)
    if c is not None:
        return try_panel(st, c, width, now)
    text, _ = _view_text_scores(st)
    source, prev, changed_at = _view_prev(st)
    mode = st.diff_mode if st.diff_mode in DIFF_MODES else DIFF_MODES[0]
    base = prev if mode == "latest" else source
    age = None if changed_at is None else now - changed_at
    fresh = bool(glow(age) and prev)
    body = diff_text(base, text, mode=mode, fresh_from=prev if fresh else "")
    if not text:
        body = Text("The best text will appear here.", style="grey82")
    foot = Text(
        f"Words in your input {word_count(source)} · Words now {word_count(text)}",
        style="grey82",
    )
    if source and text and text != source:
        added, cut_n = diff_counts(source, text)
        foot.append(f"\nAdded {added} words", style=INSERTED)
        foot.append(f" · Removed {cut_n} words", style=DELETED)
        foot.append(f" · {edited_share(source, text):.0%} of the input edited")
    i, u = selected(st)
    explanation = _edit_explanation(st, u)
    controls = Text("v Change text view", style="grey82")
    if mode != "clean" or st.status in {"done", "stopped", "error"}:
        controls.append(" · ").append_text(_read_best_link(st))
    if u:
        controls.append(" · [ or ] Switch unit")
    reading = [controls]
    if mode == "latest" and not prev:
        reading.append(Text("There is no new best text yet.", style="grey82"))
    if mode != "clean" and base and text and base != text:
        reading.append(_comparison_legend(recent=fresh))
    if explanation and (text != source or prev and text != prev):
        scope = f" for {st.win['unit']}" if u is None and st.win.get("unit") else ""
        why = Text(f"Why the writer edited this{scope}  ", style=f"bold {ACCENT}")
        why.append(explanation, style="white")
        reading.append(why)
    reading.extend((Text(""), body))
    if text:
        reading.extend((Text(""), foot))
    border = _unit_colour(i) if u else "cyan"
    title = Text(f"{u['name']} · " if u else "", style=f"bold {border}")
    title.append(MODE_TITLE[mode], style="bold white")
    if fresh and mode != "clean":
        border = GOOD
    return titled_panel(
        Constrain(Group(*reading), READING_WIDTH),
        title,
        width,
        border_style=border,
        box=box.ROUNDED,
        padding=(0, 1),
    )


def try_panel(st: RunState, c: Cand, width: int, now: float):
    col = _model_colour(st, c.model)
    live = partial_text(c.raw)
    is_writing = c.ended is None and c.status == "generating"
    controls = Text.assemble(_read_best_link(st), (" · ← Previous · → Next", "grey82"))
    reading = [controls, _outcome(st, c)]
    if c.label or c.unit:
        details = [f"Edit focus  {c.label}"] if c.label else []
        if c.unit:
            details.append(c.unit)
        reading.append(Text(" · ".join(details), style="grey82"))
    if c.change:
        reading.append(Text("What the writer changed  ", style="bold").append(c.change))
    if is_writing and live:
        body = Text(live, style="white", overflow="fold")
        body.append(
            "▌" if not ANIMATE or int(now * 2) % 2 == 0 else " ", style=f"bold {col}"
        )
        reading.extend((Text(""), body))
    elif c.text and not is_writing:
        base = _base_of(st, c)
        if base and base != c.text:
            reading.append(Text("Changes from the text this try used", style="bold"))
            reading.append(_comparison_legend())
        reading.extend((Text(""), diff_text(base, c.text, mode="latest")))
    elif live:
        reading.extend(
            (Text("Partial text", style="bold"), Text(live, overflow="fold"))
        )
    elif not is_writing and c.status != "queued":
        reading.append(Text("This try has no text.", style="grey82"))
    names = _writer_names(
        [*(st.cfg.get("writers") or []), *(cand.model for cand in st.cands), c.model]
    )
    title = Text(
        f"try {c.k + 1} · {names[c.model]} · round {st.iteration}", style=f"bold {col}"
    )
    return titled_panel(
        Constrain(Group(*reading), READING_WIDTH),
        title,
        width,
        border_style=col,
        box=box.ROUNDED,
        padding=(0, 1),
    )


def _model_colour(st: RunState, model: str) -> str:
    names = list(st.model_stats) or list(st.cfg.get("writers", []))
    return (
        MODEL_COLOURS[names.index(model) % len(MODEL_COLOURS)]
        if model in names
        else "white"
    )


def _elapsed(c: Cand, now: float) -> str:
    if c.started is None:
        return ""
    t = (c.ended or now) - c.started
    return f"{t:4.1f}s" if t < 100 else f"{t:4.0f}s"


def try_status(c: Cand) -> str:
    if c.status in IN_PROGRESS and c.ended is not None:
        return "Stopped"
    return TRY_STATUS.get(c.status, "Unknown status")


def _writing_status(live: str, color: str) -> Text:
    words = word_count(live)
    progress = (
        f"{words} {'word' if words == 1 else 'words'} so far"
        if live
        else "waiting for the first words"
    )
    return Text(f"Writing · {progress}", style=color)


def _outcome(st: RunState, c: Cand, *, show_changes: bool = True) -> Text:
    """Say what the try is doing or how it ended."""
    col = _model_colour(st, c.model)
    status = try_status(c)
    if status == "Stopped":
        return Text("Stopped before it could finish", style="grey82")
    if c.status == "queued":
        return Text("Waiting to start", style="grey82")
    if c.status == "generating":
        return _writing_status(partial_text(c.raw), col)
    if c.status in IN_PROGRESS:
        out = Text(status, style=ACCENT)
    elif c.status == "scored":
        best = next((u["text"] for u in st.units if u["name"] == c.unit), st.text)
        if c.text and c.text == best:
            status = "Current best text"
        out = Text(status, style=f"bold {GOOD}" if status != "Scored" else "white")
        if c.n_fail is not None:
            out.append(f" · {c.n_fail} below floor")
        if show_changes and c.mean is not None:
            out.append(f" · Average score {c.mean:.3f}")
    else:
        stage = TRY_STAGE.get(c.reached)
        if stage and c.status in {"rejected", "error"}:
            status += f" during {stage}"
        out = Text(status, style=f"bold {BAD}")
        if c.reason:
            out.append(" · " + c.reason, style="white")
    if show_changes and c.text and c.status in {*IN_PROGRESS, "scored"}:
        added, removed = diff_counts(_base_of(st, c), c.text)
        out.append("\n")
        out.append(f"{added} words added", style=INSERTED)
        out.append(" · ")
        out.append(f"{removed} words removed", style=DELETED)
    return out


def _lane_activity(
    st: RunState, c: Cand, width: int, now: float, *, overview: bool
) -> Text:
    live = partial_text(c.raw) if c.status == "generating" and c.ended is None else ""
    if not live:
        return _outcome(st, c, show_changes=not overview)
    colour = _model_colour(st, c.model)
    cursor = "▌" if not ANIMATE or int(now * 2) % 2 == 0 else " "
    preview = _ending_excerpt(" ".join(live.split()), max(1, width - 1))
    return (
        _writing_status(live, colour)
        .append("\n")
        .append(preview, style=f"italic {colour}")
        .append(cursor, style=f"bold {colour}")
    )


def _try_ranges(tries: list[int]) -> str:
    """Display only IDs in this set, coalescing adjacent IDs into ranges."""
    ranges = []
    for number in sorted(set(tries)):
        if ranges and ranges[-1][1] + 1 == number:
            ranges[-1][1] = number
        else:
            ranges.append([number, number])
    return ", ".join(
        str(start) if start == end else f"{start}–{end}" for start, end in ranges
    )


def _writer_names(models: Iterable[str]) -> dict[str, str]:
    short_names = {model: providers.short(model) for model in models}
    counts = Counter(short_names.values())
    return {
        model: name if counts[name] == 1 else model
        for model, name in short_names.items()
    }


def _queued_overview(
    queued: list[Cand], names: list[str], writers_by_id: dict[str, str], width: int
) -> Text:
    ids = _try_ranges([c.k + 1 for c in queued])
    summary = Text(f"{len(queued)} waiting to start", style="bold grey82")
    summary.append(f" · tries {ids}", style="grey70")
    groups: dict[tuple[str, str, str], list[int]] = {}
    writers: dict[str, int] = {}
    for c in queued:
        groups.setdefault((c.model, c.unit, c.label), []).append(c.k + 1)
        writers[c.model] = writers.get(c.model, 0) + 1
    if len(groups) <= len(queued) // 2:
        details = []
        for (model, unit, focus), ids in groups.items():
            part = f"part {names.index(unit) + 1}" if unit in names else unit
            identity = " ".join(filter(None, (writers_by_id[model], part, focus)))
            details.append(f"{identity} [{_try_ranges(ids)}]")
        details_text = " · ".join(details)
        if cell_len(details_text) <= width * 3:
            return summary.append("\n" + details_text, style="grey70")
    distribution = " · ".join(
        f"{writers_by_id[model]} ×{count}" for model, count in writers.items()
    )
    return summary.append("\n" + distribution, style="grey70")


def lanes_panel(
    st: RunState, width: int = 120, now: float | None = None, *, overview: bool = False
) -> Panel:
    """Keep active and finished tries visible. The overview can group waiting tries."""
    now = time.time() if now is None else now
    names = [u["name"] for u in st.units] if len(st.units) > 1 else []
    writers_by_id = _writer_names(
        [*st.cfg.get("writers", []), *st.model_stats, *(c.model for c in st.cands)]
    )
    cands = list(enumerate(st.cands))
    queued = [
        (idx, c)
        for idx, c in cands
        if c.status == "queued" and c.ended is None and idx != st.spotlight
    ]
    inner = max(1, width - 4)
    if overview and len(queued) >= 3:
        queued_ids = {idx for idx, _ in queued}
        cands = [(idx, c) for idx, c in cands if idx not in queued_ids]
    else:
        queued = []
    writer_width = max(
        6,
        max(
            (cell_len(writers_by_id[c.model] or "Unknown writer") for _, c in cands),
            default=0,
        ),
    )
    focus_width = max(10, max((cell_len(c.label) for _, c in cands), default=0))
    columns = [("Try", max((len(str(c.k + 1)) + 1 for _, c in cands), default=3))]
    if names:
        columns.append(
            ("Unit", max(4, max((cell_len(c.unit) for _, c in cands), default=0)))
        )
    columns.append(("Writer", writer_width))
    time_width = max((cell_len(_elapsed(c, now).strip()) for _, c in cands), default=0)
    activity_width = (
        inner
        - sum(max(len(title), size) + 1 for title, size in columns)
        - max(7, time_width)
        - 1
    )
    show_focus = not overview or activity_width - focus_width - 1 >= 32
    if show_focus:
        columns.append(("Edit focus", focus_width))
        activity_width -= focus_width + 1
    columns.append(("Elapsed", time_width))
    tabular = activity_width >= 25
    table = Table(
        box=None,
        header_style="bold grey82",
        collapse_padding=True,
        pad_edge=False,
        expand=True,
    )
    if tabular:
        for label, size in columns:
            table.add_column(
                label,
                width=max(len(label), size),
                no_wrap=True,
                justify="right" if label == "Elapsed" else "left",
            )
        table.add_column("Status", ratio=1, overflow="fold")

    entries = []
    for idx, c in cands:
        col = _model_colour(st, c.model)
        on = idx == st.spotlight
        mark = Text(
            ("▶" if on else " ") + str(c.k + 1), style=f"bold {col}" if on else "white"
        )
        writer_name = writers_by_id[c.model] or "Unknown writer"
        writer = Text(writer_name, style=f"bold {col}")
        elapsed = Text(_elapsed(c, now).strip(), style="grey82")
        activity = _lane_activity(
            st, c, activity_width if tabular else inner, now, overview=overview
        )
        selection = "on #262630" if on else ""
        if tabular:
            row = [mark]
            if names:
                row.append(
                    Text(
                        c.unit or "—",
                        style=_unit_colour(names.index(c.unit))
                        if c.unit in names
                        else "grey82",
                    )
                )
            details = [Text(c.label or "—", style="grey82")] if show_focus else []
            details.append(elapsed)
            table.add_row(*row, writer, *details, activity, style=selection)
        else:
            identity = Text(f"{'▶ ' if on else ''}Try {c.k + 1}", style="bold white")
            if c.unit:
                identity.append(f" · {c.unit}", style="grey82")
            identity.append(" · ").append_text(writer)
            metadata = [identity]
            details = []
            if show_focus and c.label:
                details.append(f"Edit focus {c.label}")
            if elapsed:
                details.append(f"Elapsed {elapsed.plain}")
            if details:
                joined = " · ".join(details)
                metadata.append(
                    Text(
                        joined if cell_len(joined) <= inner else "\n".join(details),
                        style="grey82",
                    )
                )
            entries.append(Text("\n", style=selection).join((*metadata, activity)))

    if tabular and cands:
        entries.append(table)
    if queued:
        entries.append(
            _queued_overview([c for _, c in queued], names, writers_by_id, inner)
        )
    if not st.cands:
        message = (
            "No tries in this run"
            if st.status in {"done", "stopped", "error"}
            else "Waiting for the first round"
        )
        entries.append(Text(message, style="grey82"))

    n_scored = sum(c.status == "scored" for c in st.cands)
    n_run = sum(
        c.status in IN_PROGRESS and c.status != "queued" and c.ended is None
        for c in st.cands
    )
    title = Text("Writers at work", style="bold white")
    if st.cands:
        title.append(f" · Round {st.iteration}", style="grey82")
        summary = Text(
            f"{len(st.cands)} tries · {n_run} active · {n_scored} scored",
            style="grey82",
        )
        arrows = "← / → Read tries"
        if summary.cell_len + 3 + cell_len(arrows) <= inner:
            summary.append(" · " + arrows)
        elif not overview:
            entries.insert(0, Text(arrows, style="grey82"))
        entries.insert(0, summary)
    if overview and st.cands:
        link = Style(
            color="#b7bbff", underline=True, meta={"@click": "screen.section('lanes')"}
        )
        entries.append(Text().append("All tries and stages", style=link))
    return titled_panel(
        Group(*entries),
        title,
        width,
        border_style=ACCENT,
        box=box.ROUNDED,
        padding=(0, 1),
    )


def _writer_cost(v: dict) -> str:
    billing = v.get("billing")
    if billing == "flat":
        return "Covered by a plan"
    if billing == "unmetered":
        return "Cost not counted"
    if 0 < v["cost"] < 0.0001:
        return "Under $0.0001"
    return cost_text(v, 4)


def writers_panel(st: RunState, width: int = 100, *, overview: bool = False) -> Panel:
    models = _writer_names(st.model_stats)
    this_round = {m: Counter() for m in models}
    for c in st.cands:
        if c.model in this_round:
            this_round[c.model][try_status(c)] += 1

    entries = []
    for model, label in models.items():
        v = st.model_stats[model]
        if entries and not overview:
            entries.append(Text())
        name = Text(label, style=f"bold {_model_colour(st, model)}")
        if v["tripped"]:
            name.append(" · Skipped after errors", style=f"bold {BAD}")
        name.append(f" · {_writer_cost(v)}", style="white")
        entries.append(name)
        stats = f"Calls {v['tries']} · Scored edits {v['valid']} · New best {v['wins']} · Errors {v['errors']}"
        entries.append(Text(stats, style="white"))
        if overview:
            continue
        if sp := timing_summary(v):
            timing = f"Average reply start {sp['ttft']:.1f}s · Average full reply {sp['lat']:.1f}s"
            if sp["tps"]:
                timing += f" · {sp['tps']:.0f} tokens per second"
        else:
            timing = "No reply times recorded yet"
        entries.append(Text(timing, style="grey82"))
        if counts := this_round[model]:
            statuses = " · ".join(f"{status} {n}" for status, n in counts.items())
            entries.append(Text(f"This round · {statuses}", style="grey82"))
    if entries and overview:
        entries.append(section_link("writers", "Full writer statistics"))
    elif entries:
        entries.insert(
            0, Text("Totals for this run. Costs cover writer calls.", style="grey82")
        )
    else:
        entries.append(Text("No writer statistics yet", style="grey82"))
    return titled_panel(
        Group(*entries),
        Text("Writer statistics", style="bold white"),
        width,
        border_style="cyan",
        box=box.ROUNDED,
        padding=(0, 1),
    )


FUNNEL = (
    ("Tries planned", "planned"),
    ("Edits prepared", "written"),
    ("Passed content gates", "content_passed"),
    ("Passed meaning audit", "meaning_passed"),
    ("Scored by the judge", "scored"),
    ("Added to an archive", "elite"),
)


def funnel_panel(st: RunState, width: int, *, overview: bool = False) -> Panel:
    f = st.funnel
    total = f.get("planned")
    inner = max(1, width - 4)
    entries = []
    no_tries = total == 0 or not (f or st.cands)
    if not overview and no_tries:
        message = (
            "No tries in this run"
            if st.status in {"done", "stopped", "error"}
            else "No tries planned yet"
        )
        entries.append(Text(message, style="grey82"))
    counts = []
    for label, key in FUNNEL:
        n = f.get(
            key,
            0 if no_tries or total is not None or key in {"scored", "elite"} else None,
        )
        if n is None:
            value = "Unknown"
        elif total and key != "planned":
            value = f"{n} of {total}"
        else:
            value = str(n)
        counts.append((label, n, value))

    label_width = max(len(label) for label, _, _ in counts)
    count_width = max(len(value) for _, _, value in counts)
    bar_width = min(28, inner - label_width - count_width - 2)
    if bar_width >= 4:
        table = Table.grid(padding=(0, 1))
        table.add_column(width=label_width, style="white", no_wrap=True)
        table.add_column(width=bar_width, no_wrap=True)
        table.add_column(width=count_width, justify="right", no_wrap=True)
        for label, n, value in counts:
            bar = Text()
            if total and n is not None:
                filled = min(bar_width, round(n / total * bar_width))
                bar.append("━" * filled, style=GOOD)
                bar.append("·" * (bar_width - filled), style="grey70")
            table.add_row(label, bar, Text(value, style="bold white"))
        entries.append(table)
    else:
        entries.extend(
            Text.assemble((label + " ", "white"), (value, "bold white"))
            for label, _, value in counts
        )

    outcomes = [
        ("repaired", "passed the content gates after a repair"),
        ("gates", "failed the content gates"),
        ("duplicate", "matched earlier text"),
        ("screened", "failed the first check of one sentence"),
        ("semantic", "failed the meaning audit"),
        ("faithful", "scored below the meaning floor"),
        ("errors", "ended with an error"),
    ]
    for key, label in outcomes:
        if f.get(key) and not overview:
            entries.append(Text(f"{f[key]} {label}", style="grey82"))
    if overview and any(f.get(key) for key, _ in outcomes):
        entries.append(section_link("funnel", "All try outcomes"))
    if not overview:
        entries.append(
            Text(
                "Content gates check rules such as keeping numbers. The meaning audit checks that the edit keeps the source's meaning.",
                style="grey82",
            )
        )
        entries.append(
            Text("An archive holds a unit's five best texts.", style="grey82")
        )
    return titled_panel(
        Group(*entries),
        Text("Try progress", style="bold white"),
        width,
        border_style=ACCENT,
        box=box.ROUNDED,
        padding=(0, 1),
    )


def _ranked_params(st: RunState, scores: dict):
    return sorted(
        BATTERY,
        key=lambda p: (
            scores[p.id] - thr_of(st, p) if valid_score(scores.get(p.id)) else -math.inf
        ),
    )


PARAMETER_NAMES = {
    "rule_of_three": "No filler to make groups of three",
    "list_overuse": "Keep connected ideas together",
    "paragraph_uniformity": "Varied paragraph structure",
    "bold_leadin": "No added bold labels",
    "bold_emphasis": "Bold and italics serve a purpose",
    "heading_style": "Simple headings where needed",
    "format_mismatch": "Formatting fits the type of text",
    "stock": "Specific words that fit the text",
    "plain": "Clear and precise words",
    "copula_avoid": "Use simple words like is, are or has",
    "participle": "Sentence endings add useful information",
    "both_sides": "No invented counterpoints",
    "challenges_formula": "No filler about overcoming challenges",
    "enumeration_scaffold": "Sequence words mark a real sequence",
    "transition_overuse": "Transitions connect ideas",
    "urgency_frame": "No invented urgency",
    "reader_address": "No scripted comments to readers",
    "positive_skew": "Keep the original risks and limits",
    "generic_content": "Keep specific details",
    "chatbot": "No chatbot filler",
    "meta": "Guide the reader when needed",
    "throat": "Start with the point",
    "closer": "End with useful information",
    "section_summary": "No repeated points within the text",
    "paragraph_wrapup": "No repeated points at paragraph ends",
    "puffery": "Support claims of importance",
    "pep": "Tone fits the reader and the text",
    "voice": "Keep a consistent voice",
    "faithful": "Keep the original meaning",
}


def parameter_name(param: Param) -> str:
    """Use short display names without changing the battery's stored labels."""
    return PARAMETER_NAMES.get(param.id, param.label[:1].upper() + param.label[1:])


def parameter_scores(value: float | None, floor: float) -> tuple[str, str]:
    """Keep a below-floor reading from appearing to equal its floor."""
    if not valid_score(value):
        return "—", f"{floor:.2f}"
    for places in (2, 3, 4):
        score, target = f"{value:.{places}f}", f"{floor:.{places}f}"
        if value >= floor or score != target:
            return score, target
    return f"≈{score}", target


def _parameter_row(
    st: RunState, param: Param, value, previous
) -> tuple[Text, Text, Text, Text, Text]:
    floor = thr_of(st, param)
    known = valid_score(value)
    compared = known and valid_score(previous)
    if not known:
        result, ink = "No score", WARN
    elif value >= floor:
        result, ink = ("Now passes" if compared and previous < floor else "Pass"), GOOD
    else:
        result, ink = ("Now fails" if compared and previous >= floor else "Fail"), BAD
    score, target = parameter_scores(value, floor)
    delta = value - previous if compared else 0
    return (
        Text(parameter_name(param), style="grey78"),
        Text(score, style="#e4e4e4"),
        Text(target, style="grey74"),
        Text(result, style=f"bold {ink}"),
        Text(
            f"{delta:+.2f}" if abs(delta) >= 0.015 else "",
            style=GOOD if delta > 0 else BAD,
        ),
    )


def params_panel(
    st: RunState, width: int, now: float, *, only_exceptions: bool = False
):
    _, scores = _view_text_scores(st)
    _, unit = selected(st)
    order = _ranked_params(st, scores)
    passed, total = _n_pass(st, scores)
    ref = st.prev_scores if len(st.units) < 2 else {}
    title = Text("Parameters" + (f" · {unit['name']}" if unit else ""), style="bold")
    has_scores = any(valid_score(scores.get(p.id)) for p in BATTERY)
    if has_scores:
        title.append(
            f"   {passed} of {total} pass", style=GOOD if passed == total else "grey82"
        )
    if only_exceptions and not has_scores:
        state = (
            "No scores are available"
            if st.status in {"done", "stopped", "error"}
            else "Scores are pending"
        )
        return titled_panel(
            Group(
                Text(state, style="grey82"),
                section_link("params", f"View all {total} parameters ↗"),
            ),
            title,
            width,
            box=box.ROUNDED,
        )
    if only_exceptions:
        order = [
            p
            for p in order
            if not valid_score(scores.get(p.id))
            or scores[p.id] < thr_of(st, p)
            or (valid_score(ref.get(p.id)) and ref[p.id] < thr_of(st, p))
        ]

    body = [
        Text(
            "The floor is the lowest passing score."
            if only_exceptions
            else "A parameter is a check on the text. The floor is the lowest passing score.",
            style="grey82",
        )
    ]
    if ref:
        body.append(Text("Change is from the previous best text.", style="grey78"))
    inner = max(1, width - 4)
    columns = min(max(1, inner // (70 if ref else 63)), max(1, len(order)))
    per = max(1, math.ceil(len(order) / columns))
    tables = Table.grid(padding=(0, 2), expand=True)
    entries = []
    for start in range(0, len(order), per):
        stacked = inner < 56
        table = Table(
            box=None,
            pad_edge=False,
            collapse_padding=True,
            expand=True,
            show_header=not stacked,
            header_style="#e4e4e4",
        )
        table.add_column("Parameter", ratio=1, overflow="fold")
        if not stacked:
            for name, size in (("Score", 7), ("Floor", 6), ("Result", 10)):
                table.add_column(name, width=size, justify="right", no_wrap=True)
            if ref:
                table.add_column("Change", width=6, justify="right", no_wrap=True)
        for p in order[start : start + per]:
            label, score, target, result, change = _parameter_row(
                st, p, scores.get(p.id), ref.get(p.id)
            )
            if stacked:
                row = Text().append_text(label).append("\n").append_text(result)
                row.append(" · Score ").append_text(score).append(
                    " · Floor "
                ).append_text(target)
                if change:
                    row.append(" · Change ").append_text(change)
                table.add_row(row)
            else:
                table.add_row(label, score, target, result, *([change] if ref else []))
        entries.append(table)
        tables.add_column(ratio=1)
    if entries:
        tables.add_row(*entries)
        body.append(tables)
    if len(order) < total:
        folded = total - len(order)
        body.append(
            section_link(
                "params", f"{folded} more pass · View all {total} parameters ↗"
            )
        )
    return titled_panel(
        Group(*body),
        title,
        width,
        border_style="grey50",
        box=box.ROUNDED,
        padding=(0, 1),
    )


LOG_COLORS = {
    "red": BAD,
    "green": GOOD,
    "yellow": WARN,
    "cyan": "#8dd8f8",
    "dim": "grey74",
}


@dataclass
class LogRows:
    rows: list[tuple[Text, Text]]

    def __rich_console__(self, console: Console, options: ConsoleOptions):
        width = min(READING_WIDTH + 12, options.max_width)
        if width < 24:
            yield from (Text("\n").join(row) for row in self.rows)
            return
        gutter = max(stamp.cell_len for stamp, _ in self.rows) + 2
        segments = []
        for stamp, message in self.rows:
            style = console.get_style(message.style)
            lines = message.wrap(console, width - gutter, overflow="fold") or [Text()]
            for index, line in enumerate(lines):
                padding = gutter
                if index == 0:
                    segments.append(
                        Segment(stamp.plain, console.get_style(stamp.style))
                    )
                    padding -= stamp.cell_len
                segments.append(Segment(" " * padding))
                segments.append(Segment(line.plain, style))
                segments.append(Segment.line())
        yield Segments(segments)


def log_panel(st: RunState, width: int, *, overview: bool = False):
    entries = []
    if st.status in ("done", "stopped", "error") and st.outcome:
        entries.append(Text(st.outcome, style=f"bold {GOOD if st.success else WARN}"))
    events = list(reversed(st.logq))
    rows = []
    index = 0
    folded = False
    while index < len(events):
        t, msg, style = events[index]
        msg = msg.strip()
        match = re.fullmatch(r"try (\d+) (.+)", msg) if overview else None
        end = index + 1
        ink = LOG_COLORS.get(style, "#e4e4e4")
        if match:
            ids = [int(match[1])]
            while end < len(events):
                _, other, other_style = events[end]
                following = re.fullmatch(r"try (\d+) (.+)", other.strip())
                if not following or following[2] != match[2] or other_style != style:
                    break
                ids.append(int(following[1]))
                end += 1
            if len(ids) >= 3:
                first, last = mmss(events[end - 1][0]), mmss(t)
                stamp = first if first == last else f"{first}–{last}"
                rows.append(
                    (
                        Text(stamp, style="grey74"),
                        Text(f"Tries {_try_ranges(ids)} · {match[2]}", style=ink),
                    )
                )
                index = end
                folded = True
                continue
        marker = {} if overview else {"log_event": id(events[index])}
        stamp = Text(mmss(t), style=Style(color="grey74", meta=marker))
        event = Text(msg, style=Style(color=ink, meta=marker))
        rows.append((stamp, event))
        index += 1
    if rows:
        entries.append(
            Text("Time since the run started · newest first", style="grey82")
        )
        entries.append(LogRows(rows))
    else:
        entries.append(Text("The run has no log messages.", style="grey82"))
    if folded:
        entries.append(section_link("log", f"View all {len(events)} recent messages ↗"))
    elif not overview and st.out_dir and len(events) == st.logq.maxlen:
        entries.append(
            Text(
                "See events.jsonl in the run folder for earlier messages.",
                style="grey82",
            )
        )
    return titled_panel(
        Group(*entries),
        Text("Run log", style="bold"),
        width,
        border_style="grey50",
        box=box.ROUNDED,
        padding=(0, 1),
    )


# ------------------------------------------------------------------------------ layout
SECTIONS = {
    "header": "Run summary",
    "units": "Units",
    "text": "Text and changes",
    "params": "Parameters",
    "lanes": "Writers at work",
    "funnel": "Try progress",
    "writers": "Writer statistics",
    "log": "Log",
}


def section_link(key: str, label: str) -> Text:
    return Text().append(
        label,
        style=Style(
            color="#afc7de", underline=True, meta={"@click": f"screen.section('{key}')"}
        ),
    )


def _excerpt(value: str, limit: int) -> str:
    line = Text(" ".join(value.split()))
    if line.cell_len <= limit:
        return line.plain
    line.truncate(max(1, limit), overflow="ellipsis")
    prefix = line.plain.removesuffix("…")
    head, space, tail = prefix.rpartition(" ")
    return (head if space and len(tail) < 14 else prefix).rstrip() + "…"


@functools.lru_cache(maxsize=32)
def _draft_edges(draft: str) -> tuple[str, str]:
    blocks = re.split(r"\n\s*\n", draft.strip())
    first, last = blocks[0], blocks[-1]

    # Retain the original punctuation and markup rather than the analysis view.
    def spans(block):
        # A lower-case continuation after a dotted abbreviation ("8 a.m. and")
        # belongs to the same excerpt. The substitute preserves source offsets.
        view = re.sub(
            r"\b(?:[A-Za-z]\.){2,}(?=\s+[a-z])", lambda m: m[0].replace(".", "·"), block
        )
        return sentence_spans(view, semantic=True)

    starts = spans(first)
    ends = starts if first == last else spans(last)
    if len(starts) > 1:
        first = first[: starts[1].start].rstrip()
    if ends and ends[-1].end == len(last):
        last = last[ends[-1].start :]
    boundary = r"(?<=[。！？])\s*(?=[^。！？」「』”’\s])"
    return (
        " ".join(re.split(boundary, first, maxsplit=1)[0].split()),
        " ".join(re.split(boundary, last)[-1].split()),
    )


def _ending_excerpt(ending: str, budget: int) -> str:
    if cell_len(ending) <= budget:
        return ending
    spans, _ = split_graphemes(ending)
    remaining = budget - 1  # reserve a visible ellipsis for the omitted prefix
    offset = len(ending)
    for lo, _, size in reversed(spans):
        if size > remaining:
            break
        remaining -= size
        offset = lo
    tail = ending[offset:]
    if offset and not ending[offset - 1].isspace() and " " in tail:
        tail = tail.partition(" ")[2]
    return "…" + tail.lstrip()


@dataclass
class OverviewFact:
    key: str
    label: str
    value: str
    color: str = "#b4d6e7"
    # Fixed numeric facts remain intact. Prose may show its head, tail, or both.
    excerpt: str = ""

    def line(self, value: str, width: int) -> Text:
        text = Text(style=Style(meta={"@click": f"screen.section('{self.key}')"}))
        text.append(self.label, style=f"bold underline {self.color}")
        text.append("  ")
        # Rich moves a long unspaced word onto a fresh line. For unspaced
        # wide-script prose, use the cells alongside the label as well.
        if (
            value
            and " " not in value
            and cell_len(value) > len(value)
            and width > text.cell_len + 2
        ):
            first = chop_cells(value, width - text.cell_len)[0]
            if len(first) < len(value):
                value = first + "\n" + value[len(first) :]
        return text.append(value)

    def clipped(self, console: Console, width: int, rows: int) -> Text:
        message = self.value
        if self.excerpt == "both":
            # Keep trace metadata in the full record, but don't spend the last
            # visible line on a long machine-generated identifier.
            message = re.sub(
                r"(?i)\b(?:trace|request|correlation)[ _-]?id\s*[:=]\s*[\w./:-]{16,}",
                "…",
                message,
            )
        budget = width * rows - cell_len(self.label) - 2
        while budget > 0:
            if self.excerpt == "head":
                value = _excerpt(message, budget)
            elif self.excerpt == "tail":
                value = _ending_excerpt(message, budget)
            elif cell_len(message) <= budget:
                value = message
            else:
                # Keep the identity at the start and give the cause/disposition
                # at the end most of the space. Never synthesize a diagnosis.
                prefix = (
                    _excerpt(message, max(1, budget // 3)).removesuffix("…").rstrip()
                )
                suffix = _ending_excerpt(message, max(1, budget - cell_len(prefix) - 1))
                value = prefix + " " + suffix
            line = self.line(value, width)
            wrapped = line.wrap(console, width)
            if len(wrapped) <= rows:
                return line
            budget -= max(1, wrapped[-1].cell_len)
        return self.line("…", width)


@dataclass
class CompactOverview:
    title: Text
    facts: list[OverviewFact]
    extra: list[OverviewFact]
    width: int
    height: int

    def __rich_console__(self, console: Console, options: ConsoleOptions):
        title = self.title
        facts = list(self.facts)
        available = max(1, self.height - len(title.wrap(console, self.width)))

        def heights(width):
            return [len(f.line(f.value, width).wrap(console, width)) for f in facts]

        needed = heights(self.width)
        if sum(needed) > available:
            stage = next(f for f in facts if f.key == "funnel")
            stage_link = stage.line(stage.value, self.width)
            if title.cell_len + 3 + stage_link.cell_len <= self.width:
                title = Text("   ").join([title, stage_link])
                needed.pop(facts.index(stage))
                facts.remove(stage)
        yield title

        # Two reading columns on a wide, short terminal. Choose their split by
        # wrapped height, so a long review can use its own column.
        span = self.width
        tracks = [list(range(len(facts)))]
        if self.width >= 124 and len(facts) > 1:
            half = (self.width - 3) // 2
            sizes = heights(half)
            split = min(
                range(1, len(facts)), key=lambda i: max(sum(sizes[:i]), sum(sizes[i:]))
            )
            balanced_height = max(sum(sizes[:split]), sum(sizes[split:]))
            if balanced_height <= available or balanced_height < sum(needed):
                span, needed = half, sizes
                tracks = [tracks[0][:split], tracks[0][split:]]

        def fit(indices):
            # Reserve all score and stage rows plus one line per prose record.
            # Give each prose record a second line before completing the
            # shortest remaining records with the spare rows.
            allocated = {i: 1 if facts[i].excerpt else needed[i] for i in indices}
            spare = available - sum(allocated.values())
            pending = sorted(
                (i for i in indices if allocated[i] < needed[i]),
                key=lambda i: needed[i],
            )
            for i in pending:
                if spare > 0:
                    allocated[i] += 1
                    spare -= 1
            for i in pending:
                grant = min(max(0, spare), needed[i] - allocated[i])
                allocated[i] += grant
                spare -= grant
            return Group(
                *(
                    facts[i].line(facts[i].value, span)
                    if needed[i] <= allocated[i]
                    else facts[i].clipped(console, span, allocated[i])
                    for i in indices
                )
            )

        if len(tracks) == 1:
            yield fit(tracks[0])
        else:
            table = Table.grid(padding=(0, 3))
            table.add_column(width=span, overflow="fold")
            table.add_column(width=self.width - span - 3, overflow="fold")
            table.add_row(*(fit(track) for track in tracks))
            yield table

        row = Text()
        for fact in self.extra:
            line = fact.line(
                _excerpt(fact.value, max(1, self.width - cell_len(fact.label) - 2)),
                self.width,
            )
            if row and row.cell_len + 3 + line.cell_len > self.width:
                yield row
                row = Text()
            if row:
                row.append("   ")
            row.append(line)
        if row:
            yield row


def compact_overview(st: RunState, width: int, height: int, now: float):
    """Make each shortcut answer a reading question even when the full panels are below the fold."""
    _, u = selected(st)
    draft, scores = _view_text_scores(st)
    passed, total = _n_pass(st, scores)
    title = _run_title(st)
    title.stylize(Style(underline=True, meta={"@click": "screen.section('header')"}))
    totals_by_label = _run_totals(st, now)
    totals = "  ·  ".join(f"{label} {value}" for label, value in totals_by_label)
    totals_fit = title.cell_len + 5 + cell_len(totals) <= width
    if totals_fit:
        title.append(f"  ·  {totals}", style="grey82")
    outcome = _run_outcome(st)
    activity = _run_activity(st)
    facts = []
    if outcome:
        facts.append(OverviewFact("header", "Outcome", outcome))
    elif activity and not st.phase.startswith(f"round {st.iteration}:"):
        facts.append(OverviewFact("header", "Now", activity))
    if not st.iteration and not outcome:
        facts.append(OverviewFact("header", "How it works", RUN_HELP, excerpt="head"))
    active = sum(
        c.status in IN_PROGRESS and c.status != "queued" and c.ended is None
        for c in st.cands
    )
    queued = sum(c.status == "queued" and c.ended is None for c in st.cands)
    problem = max(
        (c for c in st.cands if c.status in ("error", "rejected") and c.reason),
        key=lambda c: (c.status == "error", c.ended or 0, c.k),
        default=None,
    )
    worst = _ranked_params(st, scores)[0]
    value = scores.get(worst.id)
    if not scores:
        check = "No parameter scores" if outcome else "Waiting for scores"
    elif not valid_score(value):
        check = f"{passed} of {total} pass · {parameter_name(worst)} has no score"
    elif passed < total:
        score, floor = parameter_scores(value, thr_of(st, worst))
        check = f"{passed} of {total} pass · {parameter_name(worst)} · score {score} (floor {floor})"
    else:
        check = f"All {total} pass"
    opening, ending = _draft_edges(draft)
    text_label = f"Best text in {u['name']}" if u else "Best text"
    facts.append(
        OverviewFact("text", text_label, opening or "No draft yet", excerpt="head")
    )
    if ending and (opening != " ".join(draft.split()) or cell_len(opening) > width * 2):
        facts.append(OverviewFact("text", "Last words", ending, excerpt="tail"))
    facts.append(OverviewFact("params", "Parameters", check))
    if problem:
        label = "Error in try" if problem.status == "error" else "Rejected try"
        reason = " ".join(problem.reason.split())
        facts.append(
            OverviewFact("lanes", f"{label} {problem.k + 1}", reason, BAD, "both")
        )
    else:
        facts.append(
            OverviewFact(
                "lanes", "Tries", f"{active} in progress · {queued} waiting to start"
            )
        )
    planned = st.funnel.get("planned", 0)
    if planned:
        meaning = st.funnel.get("meaning_passed", 0)
        tries = "try" if planned == 1 else "tries"
        facts.append(
            OverviewFact(
                "funnel",
                "Meaning check",
                f"{meaning} passed · {planned} {tries} planned",
            )
        )
    elif st.cands or st.funnel.get("tries"):
        scored = st.funnel.get("scored", 0)
        tries = "try" if scored == 1 else "tries"
        facts.append(OverviewFact("funnel", "Try progress", f"{scored} {tries} scored"))
    else:
        facts.append(OverviewFact("funnel", "Try progress", "No tries yet"))
    review = None
    for event in reversed(st.logq):
        if match := re.match(
            r"\s*try (\d+)\b.*?\bneeds (?:semantic )?review:\s*", event[1], re.I
        ):
            review = event
            reason = " ".join(event[1][match.end() :].split())
            facts.append(
                OverviewFact("log", f"Try {match[1]} review", reason, WARN, "tail")
            )
            break
    writers = st.cfg.get("writers") or st.model_stats
    copies = st.cfg.get("copies") or {}
    team_size = sum(copies.get(writer, 1) for writer in writers)
    extra = [
        OverviewFact(
            "writers",
            "Writer team",
            f"{team_size} {'writer' if team_size == 1 else 'writers'}",
        )
    ]
    if not totals_fit:
        extra.extend(
            OverviewFact("header", label, value) for label, value in totals_by_label
        )
    explanation = _edit_explanation(st, u)
    if explanation and draft != (u.get("source") if u else st.source_text):
        extra.insert(0, OverviewFact("text", "Why this edit", explanation, ACCENT))
    if len(st.units) > 1:
        name = u["name"] + " · " if u else ""
        finished = sum(bool(unit.get("done")) for unit in st.units)
        extra.append(
            OverviewFact(
                "units", "Units", f"{name}{finished} of {len(st.units)} finished"
            )
        )
    if st.logq and st.logq[-1] != review:
        t, msg, _ = st.logq[-1]
        extra.append(
            OverviewFact(
                "log", "Latest" if review else "Log", f"{mmss(t)}  {msg.strip()}"
            )
        )
    elif not st.logq:
        extra.append(OverviewFact("log", "Log", "No events yet"))
    return CompactOverview(title, facts, extra, width, height)


def part_register(st: RunState, width: int, now: float):
    """One selectable line per part, grouped side by side only when their status fits."""
    groups = max(1, min(len(st.units), width // 78))
    table = Table.grid(expand=True, padding=(0, 1))
    for _ in range(groups):
        table.add_column(ratio=1, overflow="fold")
    rows = []
    current, _ = selected(st)
    for i, unit in enumerate(st.units):
        passed, total = _n_pass(st, unit["scores"])
        row = Text(style=Style(meta={"@click": f"screen.view({i + 1})"}))
        row.append(
            ("▸ " if i == current else "  ") + unit["name"],
            style="bold white" if i == current else "grey78",
        )
        if unit["scores"]:
            row.append(f" · {passed}/{total} parameters pass", style="grey78")
        else:
            row.append(" · Waiting for scores", style="grey78")
        row.append(f" · {unit['words']} words", style="grey78")
        status, ink = unit_status(unit)
        row.append(f" · {status}", style=ink)
        if unit.get("changed_at") is not None and glow(now - unit["changed_at"]):
            row.append(" · Just improved", style=GOOD)
        n_live = _active_tries_for(st, unit)
        if n_live:
            row.append(
                f" · {n_live} active " + ("try" if n_live == 1 else "tries"),
                style="grey78",
            )
        rows.append(row)
    for start in range(0, len(rows), groups):
        table.add_row(*rows[start : start + groups])
    return table


def overview_section(content, key: str, width: int):
    """Use a single shared gutter between columns and one heading per section."""
    if isinstance(content, Panel):
        title, body = content.title, [content.renderable]
        if content.subtitle:
            body.append(
                content.subtitle
                if isinstance(content.subtitle, Text)
                else Text.from_markup(content.subtitle)
            )
        if not title and isinstance(content.renderable, Group):
            # titled_panel puts a long heading inside the border so that it wraps.
            title, *wrapped = content.renderable.renderables
            body = [*wrapped, *body[1:]]
    elif isinstance(content, Group):
        title, *body = content.renderables
    else:
        return content
    if title:
        heading = title.copy() if isinstance(title, Text) else Text.from_markup(title)
        heading.stylize_before(
            Style(underline=True, meta={"@click": f"screen.section('{key}')"})
        )
        space = width - heading.cell_len - 2
        if space > 3:
            heading.append("  ").append("─" * space, style="#414a51")
        body.insert(0, heading)
    return Group(*body)


def _activity_statuses(st: RunState) -> Group:
    by_status: dict[str, list[int]] = {}
    for cand in st.cands:
        by_status.setdefault(try_status(cand), []).append(cand.k + 1)
    rows = [
        Text(
            f"Writers at work · Round {st.iteration} · {len(st.cands)} tries",
            style="bold white",
        )
    ]
    for status, ids in by_status.items():
        color = (
            BAD
            if status in {"Rejected", "Error"}
            else GOOD
            if status == "Scored"
            else "#b4d6e7"
        )
        row = Text(f"{len(ids):>2} {status.lower()}", style=f"bold {color}")
        row.append(" · tries " + _try_ranges(ids), style="grey82")
        rows.append(row)
    rows.append(section_link("lanes", "All tries and writer activity ↗"))
    return Group(*rows)


@dataclass
class FittedDashboard:
    state: RunState
    width: int
    height: int
    now: float
    header: RenderableType
    columns: list
    natural: RenderableType

    def __rich_console__(self, console: Console, options: ConsoleOptions):
        def lines(body, width):
            return console.render_lines(
                body, options.update(width=width, height=None), pad=False
            )

        def emit(rows):
            return Segments(
                (segment for row in rows for segment in (*row, Segment.line()))
            )

        # Keep a fixed bottom row for outcomes on short three-column screens.
        # At larger sizes the natural layout can spend spare rows on part previews.
        anchor_outcomes = len(self.columns) == 3 and self.height < 48
        if not anchor_outcomes:
            original = list(console.render(self.natural, options))
            if sum(seg.text.count("\n") for seg in original) <= self.height:
                yield from original
                return
        st = self.state
        top = lines(self.header, self.width)
        if len(st.units) > 1:
            parts = lines(part_register(st, self.width, self.now), self.width)
            if len(parts) > self.height // 5:
                parts = parts[: self.height // 5 - 1] + lines(
                    section_link("units", f"All {len(st.units)} parts ↗"), self.width
                )
            top.extend(parts)
        yield emit(top)
        yield Text("")
        available = max(1, self.height - len(top) - 2)
        grid = Table.grid(padding=(0, 2))
        columns = []
        totals = {
            "params": f"All {len(BATTERY)} scores",
            "lanes": f"All {len(st.cands)} tries",
            "log": f"All {len(st.logq)} events",
            "writers": f"All {len(st.model_stats)} writers",
            "text": "Full text and changes",
            "funnel": "Full try progress",
        }
        for width, blocks in self.columns:
            grid.add_column(width=width, overflow="fold")
            rendered = [(key, lines(body, width)) for key, body in blocks]
            room = available - len(blocks) + 1  # one separating row between panels
            if sum(len(rows) for _, rows in rendered) > room:
                rendered = [
                    (
                        key,
                        lines(_activity_statuses(st), width)
                        if key == "lanes" and len(rows) > room // 2
                        else rows,
                    )
                    for key, rows in rendered
                ]
            # Finish shorter panels first. Reserve multiple visible rows for
            # every other section, even if the run has hundreds of log entries.
            sizes = [min(4, len(rows)) for _, rows in rendered]
            left = room - sum(sizes)
            for i in sorted(
                range(len(sizes)), key=lambda n: len(rendered[n][1]) - sizes[n]
            ):
                grant = min(max(0, left), len(rendered[i][1]) - sizes[i])
                sizes[i] += grant
                left -= grant
            column = []
            for (key, rows), size in zip(rendered, sizes):
                if column:
                    column.append(Text(""))
                if anchor_outcomes and key == "funnel" and left > 0:
                    column.extend(Text("") for _ in range(left))
                if len(rows) > size:
                    rows = rows[: size - 1] + lines(
                        section_link(key, totals[key] + " ↗"), width
                    )
                column.append(emit(rows))
            columns.append(Group(*column))
        grid.add_row(*columns)
        yield grid


def render(
    st: RunState,
    width: int,
    height: int,
    now: float | None = None,
    section: str | None = None,
):
    now = time.time() if now is None else now
    multipart = len(st.units) > 1
    roomy = width >= 200 and height >= 48

    # With its own column the full scorecard fits beside activity at normal dashboard heights.
    full_scorecard = (
        200 <= width < 335 and height >= 36 and bool(_view_text_scores(st)[1])
    )

    def panel(key, w, overview=False):
        if key == "header":
            return header(st, now, w)
        if key == "units":
            return UnitCards(st, w, now)
        if key == "text":
            return message_panel(st, w, now)
        if key == "params":
            return params_panel(
                st,
                w,
                now,
                only_exceptions=overview and not roomy and not full_scorecard,
            )
        if key == "lanes":
            return lanes_panel(st, width=w, now=now, overview=overview)
        if key == "funnel":
            return funnel_panel(st, w, overview=overview)
        if key == "writers":
            return writers_panel(st, width=w, overview=overview)
        return log_panel(st, w, overview=overview)

    if section in SECTIONS and (section != "units" or multipart):
        return panel(section, width)
    if width < 28 or height < 6:
        return compact_overview(st, width, height, now)

    short = height < 36 or width < 110
    summary = (
        compact_overview(st, width, height, now)
        if short
        else header(st, now, width, overview=True)
    )
    # Keep the draft at a prose reading width. Extra columns buy simultaneous views of other records.
    if width >= 335:
        usable = width - 6
        read = READING_WIDTH
        checks = min(114, (usable - read) // 3)
        events = min(100, (usable - read - checks) // 2)
        tracks = [
            (read, ("text",)),
            (checks, ("params",)),
            (usable - read - checks - events, ("lanes", "writers")),
            (events, ("funnel", "log")),
        ]
    elif width >= 200:
        usable = width - 4
        read = min(READING_WIDTH, usable // 3)
        checks = min(108, (usable - read) // 2)
        tracks = [
            (read, ("text", "log")),
            (checks, ("params",)),
            (usable - read - checks, ("lanes", "writers", "funnel")),
        ]
    elif width >= 102:
        usable = width - 2
        read = min(READING_WIDTH, usable // 2)
        tracks = [
            (read, ("text", "funnel", "log")),
            (usable - read, ("params", "lanes", "writers")),
        ]
    else:
        tracks = [(width, ("text", "params", "lanes", "funnel", "writers", "log"))]
    grid = Table.grid(padding=(0, 2), expand=True)
    for w, _ in tracks:
        grid.add_column(width=w, overflow="fold")
    columns = []
    measured = []
    for w, keys in tracks:
        blocks = []
        sections = []
        for key in keys:
            if blocks:
                blocks.append(Text(""))
            body = overview_section(panel(key, w, True), key, w)
            sections.append((key, body))
            blocks.append(body)
        columns.append(Group(*blocks))
        measured.append((w, sections))
    grid.add_row(*columns)
    if multipart:
        cards = UnitCards(st, width, now, preview_rows=1)
        natural = PartsOverview(summary, cards, grid, height)
    else:
        natural = Group(summary, Text(""), grid)
    if height >= 36 and (width >= 190 or (multipart and width >= 160)):
        return FittedDashboard(st, width, height, now, summary, measured, natural)
    return natural


def final_summary(st: RunState, console: Console) -> None:
    console.print(
        Panel(
            Text(
                st.outcome or st.status,
                style="bold green" if st.success else "bold yellow",
            ),
            title="deslopify",
            border_style=ACCENT,
        )
    )
    console.print(
        Panel(
            Text(st.text, style="bold"),
            title=f"result · {word_count(st.source_text)} → {word_count(st.text)} words",
            border_style="cyan",
        )
    )
    n_ok, n_req = _n_pass(st, st.scores)
    console.print(
        f"{st.outcome_code} · {n_ok}/{n_req} mandatory parameters pass · diagnostic mean {diagnostic_mean(st.scores)} · rounds {st.iteration} · {mmss(st.elapsed)} · ${st.cost_jev + st.cost_gen:.4f}"
    )
    low = sorted(
        (
            (
                st.scores[p.id] - thr_of(st, p)
                if valid_score(st.scores.get(p.id))
                else -math.inf,
                p,
            )
            for p in BATTERY
            if not valid_score(st.scores.get(p.id)) or st.scores[p.id] < thr_of(st, p)
        ),
        key=lambda x: x[0],
    )
    if low:
        t = Table(title="below floor or unresolved", box=box.SIMPLE_HEAD)
        t.add_column("score", justify="right")
        t.add_column("needs", justify="right")
        t.add_column("best any candidate")
        t.add_column("parameter")
        for _, p in low:
            s = st.scores.get(p.id)
            best = st.best_seen.get(p.id)
            t.add_row(
                f"{s:.2f}" if valid_score(s) else "missing/invalid",
                f"{thr_of(st, p):.2f}",
                f"{best:.2f}" if valid_score(best) else "—",
                p.q,
            )
        console.print(t)
    if st.final_validation:
        status = st.final_validation.get("status", st.outcome_code)
        console.print(
            Text(
                f"Final document validation: {status}. The mean is diagnostic and cannot establish approval.",
                style="dim",
            )
        )
    if st.evaluation_metadata:
        evidence = st.evaluation_metadata.get("calibration", {})
        calibration = (
            "validated for this scoring configuration"
            if evidence and all(v.get("matches") for v in evidence.values())
            else "provisional or unmatched scoring configuration"
        )
        console.print(Text(f"Threshold calibration: {calibration}.", style="dim"))
    if st.out_dir:
        console.print(f"[dim]report: {st.out_dir}/report.md[/dim]")
