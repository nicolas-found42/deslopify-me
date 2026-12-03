#!/usr/bin/env python3
"""Watch a run or a benchmark.

    uv run python observe.py watch bench/<timestamp>-<tag>

Use Up and Down to select a text. Press f to follow the active text. Press j or k to scroll its details.
Use `observe.py report` to read the full record after the run.
"""

from __future__ import annotations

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
    if (path / "events.jsonl").is_file() or (path / "input.txt").is_file():
        return [path]
    return sorted(p for p in path.iterdir() if p.is_dir())


def live(
    events: list[dict], now: float | None = None, *, finished: bool = False
) -> dict:
    """What a run is doing right now, from its events: phase, current round progress, wait countdown, patience per unit."""
    now = time.time() if now is None else now
    if not events:
        return {"phase": "queued"}
    start = next((e for e in events if e["kind"] == "run_start"), {})
    end = next((e for e in reversed(events) if e["kind"] == "run_end"), None)
    out = {
        "phase": "scoring the input",
        "round": 0,
        "planned": 0,
        "finished": 0,
        "wait_left": None,
        "wait_total": None,
        "patience": start.get("patience"),
        "parameters": start.get("parameters"),
        "stalls": {},
        "recent": [],
        "units": [u.get("name") or "text" for u in start.get("units", [])] or ["text"],
    }
    for e in events:
        kind = e["kind"]
        if kind == "try" and e.get("iteration") == out["round"]:
            out["finished"] += 1
        if kind != "log":
            continue
        msg = e.get("msg", "")
        out["recent"].append((e.get("t", 0.0), msg.strip()))
        if m := ROUND_RX.match(msg):
            out.update(
                phase="round",
                round=int(m.group(1)),
                planned=int(m.group(2)),
                finished=0,
                wait_left=None,
            )
        elif (m := WAIT_RX.match(msg)) and e.get("ts"):
            total = float(m.group(1))
            out.update(
                phase="waiting",
                wait_total=total,
                wait_left=max(0.0, e["ts"] + total - now),
            )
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
    if end or finished:
        out["phase"] = "done"
        out["status"] = (end or {}).get("status")
    out["recent"] = out["recent"][-10:]
    # From the run's first event: a benchmark text's clock starts when the benchmark creates it, before it waits its turn.
    first, last = events[0].get("t", 0.0), events[-1].get("t", 0.0)
    out["elapsed"] = (
        last
        - first
        + (
            0.0
            if end or finished or "ts" not in events[-1]
            else max(0.0, now - events[-1]["ts"])
        )
    )
    return out


# --------------------------------------------------------------------------- rendering
def status(s: dict, lv: dict) -> tuple[str, str]:
    """Use words for the run state. Keep the recorded outcome code in the detail."""
    if lv["phase"] == "queued":
        return "Waiting to start", "white"
    if lv["phase"] != "done":
        return "In progress", "bright_cyan"
    if lv.get("status") == "error" or s.get("outcome", "").startswith("ERROR"):
        return "Run error", "bright_red"
    if lv.get("status") == "stopped" or s.get("outcome", "").startswith("STOPPED"):
        return "Stopped", "bright_yellow"
    code = observe.recorded_outcome(s)
    return {
        "PASS": ("Passed final validation", "bright_green"),
        "FAIL": ("Failed final validation", "bright_red"),
        "INCOMPLETE": ("Final validation incomplete", "bright_yellow"),
        "NO_EDITABLE_CONTENT": ("No editable content", "white"),
    }.get(code, ("Finished", "white"))


def phase_text(lv: dict) -> str:
    if lv["phase"] == "round":
        return (
            f"Round {lv['round']} · {lv['finished']} of {lv['planned']} tries finished"
        )
    if lv["phase"] == "waiting":
        return (
            f"Writer request limit · {lv['wait_left']:.0f} seconds until the next round"
        )
    return {
        "scoring the input": "Scoring the input",
        "re-checking near-floor parameters": "Re-checking scores near a floor",
        "final document check": "Final validation",
    }[lv["phase"]]


def detail(name: str, s: dict, lv: dict):
    """Display the selected run in reading order. Wrap all details to the window."""
    from rich.console import Group
    from rich.text import Text

    state, style = status(s, lv)
    rows = [Text(name, style="bold"), Text(state, style=style)]
    if lv["phase"] == "queued":
        rows.append(
            Text("This text has no run events yet. The watcher checks for new events.")
        )
        return Group(*rows)

    if lv["phase"] == "done":
        code = observe.recorded_outcome(s)
        if code:
            rows.append(Text(f"Outcome {code}", style=style))
        if s.get("outcome"):
            rows.append(Text(s["outcome"]))
    else:
        rows.append(Text(phase_text(lv)))
        if lv["phase"] == "waiting":
            rows.append(Text(f"Wait time {lv['wait_total']:.0f} seconds"))
    rows.append(Text(f"Time since start {observe._fmt_s(lv['elapsed'])}"))
    if s.get("cost_jev") is not None or s.get("cost_gen") is not None:
        cost = (s.get("cost_jev") or 0) + (s.get("cost_gen") or 0)
        rows.append(Text(f"Recorded cost ${cost:.4f}"))

    rows.append(Text(""))
    rows.append(Text("Latest parameter check", style="bold"))
    failing = s.get("best_failing") or []
    total = lv.get("parameters")
    if s.get("best_n_fail") is None:
        rows.append(
            Text(
                "Scores will appear when the judge checks the text."
                if lv["phase"] != "done"
                else "This run has no parameter scores."
            )
        )
    else:
        if total is not None and (failing or s["best_n_fail"] == 0):
            rows.append(
                Text(f"{max(0, total - len(failing))} of {total} meet their floor.")
            )
        elif not failing:
            rows.append(Text(f"{s['best_n_fail']} parameter failures recorded."))
        if failing:
            rows.append(
                Text("Below their floor (the lowest score each parameter accepts)")
            )
        rows.extend(Text(observe.parameter_label(pid)) for pid in failing)

    if lv.get("stalls") and lv["phase"] != "done":
        rows.extend((Text(""), Text("Rounds without a new best text", style="bold")))
        rows.extend(
            Text(f"{unit.capitalize()} · {count} of {limit}")
            for unit, (count, limit) in lv["stalls"].items()
        )

    outcomes = s.get("outcomes", {})
    if outcomes:
        rows.extend((Text(""), Text("Where tries ended", style="bold")))
        rows.extend(
            Text(f"{observe.outcome_label(key)} · {value}")
            for key, value in outcomes.items()
        )

    if s.get("writer_calls"):
        rows.extend(
            (
                Text(""),
                Text("Writer calls", style="bold"),
                Text(f"{s['writer_ok']} of {s['writer_calls']} succeeded"),
            )
        )
        for name, w in s.get("writers", {}).items():
            rows.append(Text(name, style="bold"))
            if w.get("latency_p50") is not None:
                rows.append(
                    Text(f"Median time to finish {observe._fmt_s(w['latency_p50'])}")
                )
            if w.get("errors"):
                rows.extend(
                    Text(f"{error} · {count}") for error, count in w["errors"].items()
                )
            if retry := (w.get("rate_headers_last") or {}).get("retry-after"):
                rows.append(Text(f"Provider retry-after header {retry}"))

    rows.extend((Text(""), Text("Run verdict", style="bold")))
    if lv["phase"] == "done":
        rows.append(Text(observe.verdict_text(s)))
    else:
        rows.append(Text("The run verdict is pending."))
    rows.extend(
        Text(reason) for reason in s.get("reasons", []) if reason != "still running"
    )

    rounds = [r for r in s.get("round_table", []) if r.get("iteration")]
    if rounds:
        rows.extend((Text(""), Text("Parameter results by round", style="bold")))
        for entry in rounds[-14:]:
            outcomes = entry.get("outcomes") or {}
            through = sum(
                v
                for k, v in outcomes.items()
                if k not in (*observe.WRITER_ERRORS, "skipped", "cancelled", "unknown")
            )
            counts = (
                f"{entry['n_fail']} below their floor"
                if entry["n_fail"] is not None
                else "scores unavailable"
            )
            note = " · new best text" if entry.get("accepted") else ""
            if through == 0 and outcomes:
                note += " · all tries stopped before the checks"
            rows.append(Text(f"Round {entry['iteration']} · {counts}{note}"))

    stages = [
        (key, value) for key, value in s.get("stage_seconds", {}).items() if value >= 1
    ]
    if stages:
        rows.extend(
            (
                Text(""),
                Text("Time spent across all tries", style="bold"),
                Text("Tries can run at the same time."),
            )
        )
        rows.extend(
            Text(f"{observe.stage_label(key)} · {observe._fmt_s(value)}")
            for key, value in sorted(stages, key=lambda item: -item[1])
        )

    if lv["recent"]:
        rows.extend((Text(""), Text("Recent log messages", style="bold")))
        rows.extend(
            Text(f"{observe._fmt_s(when)} · {msg}") for when, msg in lv["recent"]
        )
    return Group(*rows)


# --------------------------------------------------------------------------- the app
def run_app(path: Path, every: float = 1.0) -> None:
    make_app(path, every).run()


def make_app(path: Path, every: float = 1.0):
    from rich.text import Text
    from textual.app import App, ComposeResult
    from textual.containers import VerticalScroll
    from textual.widgets import OptionList, Static
    from textual.widgets.option_list import Option

    class WatchApp(App):
        TITLE = "Deslopify run watcher"
        CSS = """
        #top, #watch-keys { height: auto; padding: 0 1; background: $panel; }
        #texts { height: auto; max-height: 35%; }
        #detail { height: 1fr; padding: 0 1; border-top: solid $panel-lighten-2; overflow-x: hidden; }
        #detail-body { height: auto; }
        """
        BINDINGS = [
            ("q", "quit", "Close watcher"),
            ("f", "follow", "Follow active text"),
            ("j", "scroll(1)", "Scroll down"),
            ("k", "scroll(-1)", "Scroll up"),
        ]

        def __init__(self):
            super().__init__()
            self.follow, self.selected, self.data = True, None, []
            self._list_rows = []
            self._shown_text = None

        def compose(self) -> ComposeResult:
            yield Static(id="top")
            yield OptionList(id="texts", compact=True)
            with VerticalScroll(id="detail"):
                yield Static(id="detail-body")
            yield Static(
                "↑/↓ Select text · f Follow active text · j/k Scroll details · q Close watcher",
                id="watch-keys",
            )

        def on_mount(self) -> None:
            self.query_one(OptionList).focus()
            self.refresh_data()
            self.set_interval(every, self.refresh_data)

        def action_follow(self) -> None:
            self.follow = True
            self.refresh_data()

        def action_scroll(self, step: int) -> None:
            self.query_one("#detail", VerticalScroll).scroll_relative(
                y=step * 3, animate=False
            )

        def select_text(self, key: str | None) -> None:
            self.selected, self.follow = key, False
            self.show_status()
            self.show_detail()

        def on_option_list_option_highlighted(
            self, event: OptionList.OptionHighlighted
        ) -> None:
            self.select_text(event.option.id)

        def on_option_list_option_selected(
            self, event: OptionList.OptionSelected
        ) -> None:
            self.select_text(event.option.id)

        def refresh_data(self) -> None:
            now, data = time.time(), []
            for folder in texts_under(path):
                events = observe.load(folder)
                written_report = (folder / "report.md").is_file()
                summary = (
                    observe.summarize(events, finished=written_report) if events else {}
                )
                data.append(
                    (
                        folder.absolute().name,
                        summary,
                        live(events, now, finished=written_report),
                    )
                )
            self.data = data
            active = [
                name for name, _, lv in data if lv["phase"] not in ("queued", "done")
            ]
            if self.follow and active:
                self.selected = active[0]
            names = [row[0] for row in data]
            if self.selected not in names:
                self.selected = names[0] if names else None

            options = self.query_one(OptionList)
            rows = [(name, *status(summary, lv)) for name, summary, lv in data]
            with options.prevent(OptionList.OptionHighlighted):
                if rows != self._list_rows:
                    options.set_options(
                        Option(Text(name).append(f" · {label}", style=style), id=name)
                        for name, label, style in rows
                    )
                    self._list_rows = rows
                options.highlighted = (
                    names.index(self.selected) if self.selected is not None else None
                )
            self.show_status()
            self.show_detail()

        def show_status(self) -> None:
            finished = [
                summary for _, summary, lv in self.data if lv["phase"] == "done"
            ]
            if self.data:
                passed = sum(
                    observe.recorded_outcome(summary) == "PASS" for summary in finished
                )
                top = Text(
                    f"{len(finished)} of {len(self.data)} finished · {passed} passed",
                    style="bold",
                )
            else:
                top = Text("Run watcher", style="bold")
            top.append(
                "\nFollow is on" if self.follow else "\nFollow off. Press f to follow."
            )
            self.query_one("#top", Static).update(top)

        def show_detail(self) -> None:
            row = next((item for item in self.data if item[0] == self.selected), None)
            body = self.query_one("#detail-body", Static)
            if row is None:
                body.update(
                    Text(
                        f"No texts found in {path}.\nOpen a run folder or a benchmark folder."
                    )
                )
                return
            body.update(detail(*row))
            if self._shown_text != row[0]:
                self.query_one("#detail", VerticalScroll).scroll_home(
                    animate=False, immediate=True
                )
                self._shown_text = row[0]

    return WatchApp()
