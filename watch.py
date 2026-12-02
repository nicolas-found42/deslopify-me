#!/usr/bin/env python3
"""Live view of a run or a benchmark: what each text is doing right now, with progress bars.

    uv run python observe.py watch bench/<timestamp>-<tag>      # or a single runs/<timestamp>

Left: one row per text (queued, running, passed, failed). Right: the selected text, scrollable: what it is doing now,
the current round's tries, parameters passing, patience left per unit, where tries ended, writer health, the rounds so far
and the latest log lines. Keys: up/down select a text (stops following), f follows the running text, q quits.
`observe.py report` gives the full after-the-fact report.
"""
from __future__ import annotations

import json
import re
import time
from pathlib import Path

import observe

ROUND_RX = re.compile(r"^round (\d+): .*; (\d+) tries over")
WAIT_RX = re.compile(r"^waiting (\d+)s before the next round")
STALL_RX = re.compile(r"^\s*(?:(part \d+): )?nothing beat the best.*\((\d+)/(\d+)\)")
BEST_RX = re.compile(r"^\s*(?:(part \d+): )?new best")


def texts_under(path: Path) -> list[Path]:
    """A run directory, or every text directory of a benchmark, including those still queued (no events yet)."""
    if (path / "events.jsonl").exists():
        return [path]
    return sorted(p for p in path.iterdir() if p.is_dir())


def live(events: list[dict], now: float | None = None) -> dict:
    """What a run is doing right now, from its events: phase, current round progress, wait countdown, patience per unit."""
    now = time.time() if now is None else now
    if not events:
        return {"phase": "queued"}
    start = next((e for e in events if e["kind"] == "run_start"), {})
    end = next((e for e in reversed(events) if e["kind"] == "run_end"), None)
    out = {"phase": "scoring the input", "round": 0, "planned": 0, "finished": 0, "wait_left": None, "wait_total": None,
           "patience": start.get("patience"), "parameters": start.get("parameters"), "stalls": {}, "recent": [],
           "units": [u.get("name") or "text" for u in start.get("units", [])] or ["text"]}
    for e in events:
        kind = e["kind"]
        if kind == "try" and e.get("iteration") == out["round"]:
            out["finished"] += 1
        if kind != "log":
            continue
        msg = e.get("msg", "")
        out["recent"].append((e.get("t", 0.0), msg.strip()))
        if m := ROUND_RX.match(msg):
            out.update(phase="round", round=int(m.group(1)), planned=int(m.group(2)), finished=0, wait_left=None)
        elif (m := WAIT_RX.match(msg)) and e.get("ts"):
            total = float(m.group(1))
            out.update(phase="waiting", wait_total=total, wait_left=max(0.0, e["ts"] + total - now))
        elif "re-checking" in msg:
            out["phase"] = "re-checking near-floor parameters"
        elif msg.startswith("Final document verification"):
            out["phase"] = "final document check"
        elif m := STALL_RX.match(msg):
            out["stalls"][m.group(1) or "text"] = (int(m.group(2)), int(m.group(3)))
        elif m := BEST_RX.match(msg):
            out["stalls"][m.group(1) or "text"] = (0, out["patience"] or 0)
    if out["phase"] == "waiting" and out["wait_left"] == 0.0:
        out["phase"] = "round"  # the wait is over; the next round's log line follows
    if end:
        out["phase"] = "done"
    out["recent"] = out["recent"][-10:]
    # From the run's first event: a benchmark text's clock starts when the benchmark creates it, before it waits its turn.
    first, last = events[0].get("t", 0.0), events[-1].get("t", 0.0)
    out["elapsed"] = last - first + (0.0 if end or "ts" not in events[-1] else max(0.0, now - events[-1]["ts"]))
    return out


# --------------------------------------------------------------------------- rendering helpers
def bar(done: float, total: float, width: int = 20, colour: str = "green"):
    from rich.text import Text

    frac = 0.0 if not total else max(0.0, min(1.0, done / total))
    full = int(round(frac * width))
    t = Text()
    t.append("█" * full, style=colour)
    t.append("░" * (width - full), style="grey35")
    return t


def status(s: dict, lv: dict) -> tuple[str, str, str]:
    """(symbol, word, style) for one text."""
    if lv["phase"] == "queued":
        return "○", "queued", "grey50"
    if lv["phase"] != "done":
        return "◐", "running", "cyan"
    if s.get("success"):
        return "●", "PASS", "green"
    return "●", (s.get("outcome_code") or "stopped").lower(), "red" if s.get("outcome_code") == "FAIL" else "yellow"


MODEL_RX = re.compile(r"\s\S+@\S+")  # "deepseek-v4.1-flash@opencode-go" in log lines: the writer column says which model


def line(label: str, *parts):
    """One labelled row: (label, content). detail() lays them out in a grid so wrapped content stays under its own column."""
    from rich.text import Text

    t = Text()
    for p in parts:
        t.append(p) if isinstance(p, Text) else t.append(str(p))
    return (Text(label, style="bold"), t)


def detail(name: str, s: dict, lv: dict):
    """The selected text, compact: one line per fact, bars where there is progress to show."""
    from rich.console import Group
    from rich.text import Text

    from rich.table import Table

    sym, word, style = status(s, lv)
    head = Text()
    head.append(f"{name}  ", style="bold")
    head.append(f"{sym} {word}", style=style)
    if lv["phase"] == "queued":
        return Group(head, Text("waiting for an earlier text to finish (the benchmark runs one text at a time)", style="grey50"))
    cost = (s.get("cost_jev") or 0) + (s.get("cost_gen") or 0)
    head.append(f"   round {lv['round']} · {observe._fmt_s(lv['elapsed'])}" + (f" · ${cost:.4f}" if s.get("cost_jev") is not None else ""),
                style="grey70")
    rows = []

    # NOW: what it is doing at this moment
    if lv["phase"] == "waiting" and lv["wait_left"] is not None:
        rows.append(line("now", Text("waiting for the writers' rate limit  ", style="yellow"),
                         bar(lv["wait_total"] - lv["wait_left"], lv["wait_total"], 20, "yellow"),
                         f"  {lv['wait_left']:.0f}s left of {lv['wait_total']:.0f}s"))
    elif lv["phase"] == "round":
        rows.append(line("now", Text(f"round {lv['round']}: writing and checking tries  ", style="cyan"),
                         bar(lv["finished"], lv["planned"], 20, "cyan"), f"  {lv['finished']}/{lv['planned']} tries finished"))
    elif lv["phase"] == "done":
        rows.append(line("result", Text(s.get("outcome", "")[:160], style=style)))
    else:
        rows.append(line("now", Text(lv["phase"], style="cyan")))

    # PARAMETERS: how close to passing
    n = lv.get("parameters") or 31
    failing = s.get("best_failing") or []
    n_fail = s.get("best_n_fail")
    if n_fail is not None:
        rows.append(line("params", bar(n - len(failing), n, 20, "green" if not failing else "magenta"),
                         f"  {n - len(failing)}/{n} pass" + (f"   failing: {', '.join(failing)}" if failing else "")))
    # PATIENCE: rounds without a new best, per unit
    if lv["stalls"] and lv["phase"] != "done":
        t = Text()
        for unit, (k, of) in lv["stalls"].items():
            t.append(f"{unit} ")
            t.append(bar(k, of or 1, 6, "yellow"))
            t.append(f" {k}/{of}   ")
        rows.append(line("patience", t, Text("rounds without a new best", style="grey50")))

    # TRIES: where they ended
    oc = s.get("outcomes", {})
    if oc:
        names = {"scored": "scored", "semantic": "meaning", "duplicate": "duplicate", "duplicate_parent": "unchanged",
                 "gates": "gates", "writer_transient": "rate-limited", "writer_other": "writer error", "writer_fatal": "writer dead",
                 "faithful": "meaning", "engine_error": "engine error", "skipped": "skipped", "cancelled": "cancelled"}
        t = Text()
        for k, v in oc.items():
            t.append(f"{names.get(k, k)} ", style="grey70")
            t.append(f"{v}", style="bold red" if k.startswith("writer") or k == "engine_error" else "bold")
            t.append("  ")
        rows.append(line("tries", t))

    # WRITERS
    calls, ok = s.get("writer_calls", 0), s.get("writer_ok", 0)
    if calls:
        w = next(iter(s.get("writers", {}).values()), {})
        extra = []
        if w.get("latency_p50") is not None:
            extra.append(f"p50 {w['latency_p50']:.1f}s")
        if w.get("errors"):
            extra.append(", ".join(f"{k} x{v}" for k, v in w["errors"].items()))
        if (w.get("rate_headers_last") or {}).get("retry-after"):
            extra.append(f"last retry-after {w['rate_headers_last']['retry-after']}s")
        rows.append(line("writers", bar(ok, calls, 12, "green" if ok / calls > .8 else "yellow"), f"  {ok}/{calls} ok   " + " · ".join(extra)))

    # VERDICT
    vstyle = {"valid": "green", "degraded": "yellow", "invalid": "red"}[s["verdict"]]
    reasons = [r for r in s.get("reasons", []) if r != "still running"]
    rows.append(line("verdict", Text(s["verdict"], style=vstyle), Text(("  " + "; ".join(reasons))[:220] if reasons else "", style=vstyle)))

    # ROUNDS
    rt = [r for r in s.get("round_table", []) if r.get("iteration")]
    if rt:
        t = Text()
        for r in rt[-14:]:
            o = r.get("outcomes") or {}
            through = sum(v for k, v in o.items() if not k.startswith("writer"))
            t.append(f"r{r['iteration']} ", style="grey70")
            t.append(str(r["n_fail"]), style="bold green" if r.get("accepted") else "bold")
            if through == 0 and o:
                t.append("✗", style="red")
            t.append("  ")
        rows.append(line("rounds", t))
        rows.append(line("", Text("failing parameters after each round · green: new best · ✗: no writer call got through", style="grey50")))

    # TIME
    st = {k: v for k, v in s.get("stage_seconds", {}).items() if v >= 1}
    if st:
        rows.append(line("time", Text("  ".join(f"{k} {v:.0f}s" for k, v in sorted(st.items(), key=lambda kv: -kv[1])), style="grey70"),
                         Text("  (summed over parallel tries)", style="grey50")))

    grid = Table.grid(padding=(0, 2))
    grid.add_column(width=8, no_wrap=True)
    grid.add_column(ratio=1)
    for label, content in rows:
        grid.add_row(label, content)

    # RECENT LOG: newest last, the time column kept apart from the message so wrapped lines stay aligned
    log = Table.grid(padding=(0, 2))
    log.add_column(width=8, justify="right", no_wrap=True)
    log.add_column(ratio=1)
    for t_, msg in lv["recent"]:
        msg = MODEL_RX.sub("", msg)
        style_ = "red" if "error" in msg.lower() else "yellow" if ("RateLimit" in msg or "waiting" in msg or "throttled" in msg) \
            else "green" if "new best" in msg or "PASS" in msg else "grey70"
        log.add_row(Text(observe._fmt_s(t_), style="grey50"), Text(msg, style=style_))
    parts = [head, grid]
    if lv["recent"]:
        parts += [Text(""), Text("latest", style="bold"), log]
    return Group(*parts)


# --------------------------------------------------------------------------- the app
def run_app(path: Path, every: float = 1.0) -> None:
    make_app(path, every).run()


def make_app(path: Path, every: float = 1.0):
    from textual.app import App, ComposeResult
    from textual.containers import VerticalScroll
    from textual.widgets import DataTable, Footer, Static

    class WatchApp(App):
        TITLE = "deslopify watch"
        CSS = """
        #top { height: auto; padding: 0 1; background: $panel; }
        #texts { height: auto; max-height: 45%; }
        #detail { height: 1fr; padding: 0 1; border-top: solid $panel-lighten-2; }
        """
        BINDINGS = [("q", "quit", "quit"), ("f", "follow", "follow running"), ("j", "scroll(1)", "scroll down"), ("k", "scroll(-1)", "scroll up")]

        def __init__(self):
            super().__init__()
            self.follow, self.selected, self._updating, self.data = True, None, False, []

        def compose(self) -> ComposeResult:
            yield Static(id="top")
            yield DataTable(id="texts", cursor_type="row")
            with VerticalScroll(id="detail"):
                yield Static(id="detail-body")
            yield Footer()

        def on_mount(self) -> None:
            table = self.query_one(DataTable)
            table.add_columns(" ", "text", "state", "round", "parameters passing", "writer calls ok", "wall")
            self.refresh_data()
            self.set_interval(every, self.refresh_data)

        def action_follow(self) -> None:
            self.follow = True
            self.refresh_data()

        def action_scroll(self, step: int) -> None:
            self.query_one("#detail", VerticalScroll).scroll_relative(y=step * 3, animate=False)

        def on_data_table_row_highlighted(self, event: DataTable.RowHighlighted) -> None:
            if self._updating:
                return
            self.selected, self.follow = event.row_key.value, False
            self.show_detail()

        def refresh_data(self) -> None:
            from rich.text import Text

            now, data = time.time(), []
            for d in texts_under(path):
                events = observe.load(d)
                s = observe.summarize(events, finished=(d / "report.md").exists()) if events else None
                data.append((d.name, s, live(events, now)))
            self.data = data
            running = [n for n, _, lv in data if lv["phase"] not in ("queued", "done")]
            if self.follow and running:
                self.selected = running[0]
            if self.selected not in {n for n, _, _ in data}:
                self.selected = data[0][0] if data else None

            # top: overall progress
            done = [x for x in data if x[2]["phase"] == "done"]
            passed = sum(bool(s and s.get("success")) for _, s, lv in done)
            cost = sum((s.get("cost_jev") or 0) + (s.get("cost_gen") or 0) for _, s, _ in data if s)
            calls = sum(s.get("writer_calls", 0) for _, s, _ in data if s)
            ok = sum(s.get("writer_ok", 0) for _, s, _ in data if s)
            top = Text()
            top.append(f"{path.name}   ", style="bold")
            top.append("texts ")
            top.append(bar(len(done), len(data), 24, "green"))
            top.append(f"  {len(done)}/{len(data)} done, {passed} passed")
            if running:
                top.append(f"   running: {running[0]}", style="cyan")
            top.append(f"   ${cost:.3f}   writer calls ok {ok}/{calls}" + (f" ({ok / calls:.0%})" if calls else ""), style="grey70")
            top.append("   following the running text" if self.follow and running else "", style="grey50")
            self.query_one("#top", Static).update(top)

            # list
            table = self.query_one(DataTable)
            self._updating = True
            try:
                table.clear()
                for name, s, lv in data:
                    sym, word, style = status(s or {}, lv)
                    if lv["phase"] == "queued" or not s:
                        table.add_row(Text(sym, style=style), name, Text(word, style=style), "", "", "", "", key=name)
                        continue
                    n = lv.get("parameters") or 31
                    passing = n - len(s.get("best_failing") or [])
                    params = bar(passing, n, 16, "green" if passing == n else "magenta")
                    params.append(f" {passing}/{n}")
                    calls_, ok_ = s.get("writer_calls", 0), s.get("writer_ok", 0)
                    writers = bar(ok_, calls_, 10, "green" if not calls_ or ok_ / calls_ > .8 else "yellow") if calls_ else Text("")
                    if calls_:
                        writers.append(f" {ok_}/{calls_}")
                    state = Text(word if lv["phase"] == "done" else lv["phase"].replace("re-checking near-floor parameters", "re-check")
                                 .replace("final document check", "final check"), style=style)
                    table.add_row(Text(sym, style=style), name, state, str(lv.get("round") or ""), params, writers,
                                  observe._fmt_s(lv.get("elapsed")), key=name)
                names = [n for n, _, _ in data]
                if self.selected in names:
                    table.move_cursor(row=names.index(self.selected), animate=False)
            finally:
                self._updating = False
            self.show_detail()

        def show_detail(self) -> None:
            from rich.text import Text

            row = next((x for x in self.data if x[0] == self.selected), None)
            body = self.query_one("#detail-body", Static)
            if not row:
                body.update(Text("no texts yet", style="grey50"))
                return
            name, s, lv = row
            body.update(detail(name, s or {}, lv) if s else detail(name, {"verdict": "valid"}, lv))

    return WatchApp()
