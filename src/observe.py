#!/usr/bin/env python3
"""Explain a run from its events.jsonl: whether the result measures the deslopper at all, where every try ended, where the time went,
which parameters moved, why the meaning audit rejected tries, and how each writer behaved.

    uv run python observe.py report runs/<timestamp>              # one run
    uv run python observe.py report bench/<timestamp>-<tag>       # every text of a benchmark, then each text
    uv run python observe.py report <dir> --json                  # the same, as data
    uv run python observe.py watch bench/<timestamp>-<tag>        # live view with progress bars (watch.py)

Validity comes first because a run whose writers never got through reports "unchanged", which reads like a deslopping failure but measures
nothing. Runs recorded before the `try` event existed are summarised from their log lines, and say so.
"""

from __future__ import annotations

import argparse
import json
import re
from collections import Counter, defaultdict
from pathlib import Path

WRITER_ERRORS = ("writer_transient", "writer_fatal", "writer_other")
# Where a try can end, in pipeline order. "scored" tries reached the battery; the rest stopped earlier.
OUTCOMES = (
    "skipped",
    "no_variant",
    *WRITER_ERRORS,
    "gates",
    "duplicate_parent",
    "duplicate",
    "screened",
    "semantic",
    "faithful",
    "scored",
    "engine_error",
    "cancelled",
    "unknown",
)
STAGES = (
    "prepare",
    "queue",
    "writer",
    "repair",
    "checks",
    "screen",
    "audit",
    "lost_clause",
    "score",
    "recheck",
    "after",
)
DEGRADED_ERROR_SHARE = 0.20  # more writer calls failing than this and the run did not get the tries it was configured for


def load(path: Path) -> list[dict]:
    f = path / "events.jsonl" if path.is_dir() else path
    if not f.exists():
        return []
    out = []
    for line in f.read_text().splitlines():
        try:
            out.append(json.loads(line))
        except json.JSONDecodeError:  # a line being written right now
            continue
    return out


def runs_under(path: Path) -> list[Path]:
    """An event file, a run folder, or the text folders of a benchmark."""
    if path.is_file() or (path / "events.jsonl").is_file():
        return [path]
    return sorted(
        p for p in path.iterdir() if p.is_dir() and (p / "events.jsonl").exists()
    )


def _pct(values: list[float], q: float) -> float | None:
    if not values:
        return None
    s = sorted(values)
    return round(s[min(len(s) - 1, int(q * len(s)))], 2)


_LOG_TRY = re.compile(r"^\s*try (\d+) (\S+)(?: part \d+)? (.*)$")


def _tries_from_logs(events: list[dict]) -> list[dict]:
    """Older runs have no `try` event: rebuild the outcome of each try from its log line (no timings)."""
    out, it = [], 0
    for e in events:
        if e["kind"] == "round":
            it = e.get("iteration", it)
            continue
        if e["kind"] != "log":
            continue
        msg = e.get("msg", "")
        if msg.startswith("round "):
            it = (
                int(re.match(r"round (\d+)", msg).group(1))
                if re.match(r"round (\d+)", msg)
                else it
            )
        m = _LOG_TRY.match(msg)
        if not m:
            continue
        rest = m.group(3)
        if "will retry in the next round" in rest:
            outcome, err = "writer_transient", {"error": rest.split(",")[0].strip()}
        elif rest.startswith("error:"):
            outcome, err = (
                "writer_other",
                {"error": rest[6:].strip().split(":")[0], "message": rest[6:].strip()},
            )
        elif "content gates" in rest:
            outcome, err = "gates", None
        elif "needs semantic review" in rest:
            outcome, err = "semantic", None
        elif "rejected:" in rest:
            outcome, err = "faithful", None
        elif re.search(r"\]: \d+ failing", rest):
            outcome, err = "scored", None
        else:
            continue
        t = {
            "iteration": it,
            "k": int(m.group(1)) - 1,
            "model": m.group(2),
            "outcome": outcome,
            "t": e["t"],
            "from_log": True,
        }
        if err:
            t["writer_error"] = err
        if outcome == "semantic":
            t["audit_failed"] = {
                k: float(v)
                for k, v in re.findall(
                    r"(\w+): (?:not preserved|uncertain; review required) \(([\d.]+)\)",
                    rest,
                )
            }
        out.append(t)
    return out


def summarize(events: list[dict], finished: bool = False) -> dict:
    """Everything the report shows, as data. `finished`: the run wrote its report (older runs have no run_end event)."""
    start = next((e for e in events if e["kind"] == "run_start"), {})
    end = next((e for e in reversed(events) if e["kind"] == "run_end"), None)
    tries = [e for e in events if e["kind"] == "try"]
    from_log = (
        not tries and not start
    )  # a current run has run_start; only older runs need their log lines
    if from_log:
        tries = _tries_from_logs(events)
    rounds = [e for e in events if e["kind"] == "round"]
    jev = [e for e in events if e["kind"] == "jev_call"]
    logs = [e.get("msg", "") for e in events if e["kind"] == "log"]
    wall = (
        events[-1]["t"] - events[0]["t"] if events else 0.0
    )  # from the run's first event: a benchmark text may wait its turn first

    outcomes = Counter(t["outcome"] for t in tries)
    writer_calls = sum(
        v for k, v in outcomes.items() if k not in ("skipped", "cancelled", "unknown")
    )
    writer_ok = writer_calls - sum(outcomes[k] for k in WRITER_ERRORS)

    writers: dict[str, dict] = {}
    for model in sorted({t["model"] for t in tries}):
        mine = [t for t in tries if t["model"] == model]
        timed = [t["writer"] for t in mine if t.get("writer")]
        errs = Counter(
            f"{t['writer_error'].get('error')}"
            + (
                f" {t['writer_error']['status']}"
                if t["writer_error"].get("status")
                else ""
            )
            for t in mine
            if t.get("writer_error")
        )
        rate = [
            t["writer_error"]["rate_headers"]
            for t in mine
            if t.get("writer_error", {}).get("rate_headers")
        ]
        limited = [
            t.get("t")
            for t in mine
            if t["outcome"] == "writer_transient" and t.get("t") is not None
        ]
        writers[model] = {
            "calls": sum(
                t["outcome"] not in ("skipped", "cancelled", "unknown") for t in mine
            ),
            "ok": sum(
                t["outcome"] not in (*WRITER_ERRORS, "skipped", "cancelled", "unknown")
                for t in mine
            ),
            "errors": dict(errs.most_common()),
            "skipped": sum(t["outcome"] == "skipped" for t in mine),
            "latency_p50": _pct([w["latency"] for w in timed], 0.5),
            "latency_p95": _pct([w["latency"] for w in timed], 0.95),
            "ttft_p50": _pct([w["ttft"] for w in timed], 0.5),
            "tokens_mean": round(sum(w.get("tokens") or 0 for w in timed) / len(timed))
            if timed
            else None,
            "finish": dict(
                Counter(w.get("finish_reason") for w in timed if w.get("finish_reason"))
            ),
            "unparsable": [
                {
                    k: t["writer_error"].get(k)
                    for k in ("finish_reason", "raw_chars", "tokens", "latency", "head")
                }
                for t in mine
                if t.get("writer_error", {}).get("error") == "UnparsableReply"
            ][:3],
            "rate_headers_last": rate[-1] if rate else None,
            "rate_limited_window": [min(limited), max(limited)] if limited else None,
        }

    stage_s = {
        s: round(sum(t.get("stages", {}).get(s, 0.0) for t in tries), 1) for s in STAGES
    }
    jev_by_op: dict[str, dict] = defaultdict(
        lambda: {"calls": 0, "seconds": 0.0, "wait": 0.0, "cost": 0.0, "failed": 0}
    )
    for e in jev:
        d = jev_by_op[f"{e['op']}:{e['stage']}"]
        d["calls"] += 1
        d["seconds"] = round(d["seconds"] + e.get("seconds", 0.0), 1)
        d["wait"] = round(d["wait"] + e.get("wait", 0.0), 1)
        d["cost"] = round(d["cost"] + e.get("cost", 0.0), 5)
        d["failed"] += bool(e.get("failed"))

    # Parameters: what the input failed, what the best still fails, and how scored tries moved each one.
    baseline = next((r for r in rounds if r.get("iteration") == 0), {})
    last = rounds[-1] if rounds else {}
    fail0 = sorted(
        {p for v in (baseline.get("best_failing") or {}).values() for p in v}
    )
    fail1 = sorted({p for v in (last.get("best_failing") or {}).values() for p in v})
    scored = [t for t in tries if t["outcome"] == "scored"]
    params = {}
    for p in sorted(
        set(fail0) | set(fail1) | {p for t in scored for p in t.get("failing", [])}
    ):
        params[p] = {
            "input_fails": p in fail0,
            "best_fails": p in fail1,
            "targeted": sum(p in t.get("targets", []) for t in tries),
            "scored_tries_failing": sum(p in t.get("failing", []) for t in scored),
            "fixed": sum(p in t.get("fixed", []) for t in scored),
            "broke": sum(p in t.get("broke", []) for t in scored),
        }

    audit_keys = Counter()
    audit_family = Counter()
    for t in tries:
        for k in t.get("audit_failed") or {}:
            audit_keys[k] += 1
            audit_family[re.sub(r"_\d+$", "", k)] += 1

    # Validity: does this run measure the deslopper?
    reasons, verdict = [], "valid"
    outcome_text = (end or {}).get("outcome", "") or next(
        (m for m in reversed(logs) if m.startswith(("STOPPED", "PASS", "FAIL"))), ""
    )
    needed_work = bool(fail0) or bool(baseline.get("n_fail"))
    blocked_rounds = [
        r["iteration"]
        for r in rounds
        if r.get("iteration", 0) > 0
        and r.get("tries")
        and not sum(
            v
            for k, v in (r.get("outcomes") or {}).items()
            if k not in (*WRITER_ERRORS, "skipped", "cancelled")
        )
    ]
    if from_log:
        blocked_rounds = [
            int(m.group(1))
            for m in (
                re.match(r"no writer call got through in round (\d+)", x) for x in logs
            )
            if m
        ]
    tripped = [m for m in logs if "skipping it for the rest of the run" in m]
    skipped_events = [e for e in events if e["kind"] == "writer_skipped"]
    if skipped_events:
        tripped = [
            f"{e['model']} skipped for the rest of the run ({e['why']}) after {e['error'].get('error')}: {e['error'].get('message', '')[:100]}"
            for e in skipped_events
        ]
    if needed_work and writer_calls and writer_ok == 0:
        verdict = "invalid"
        reasons.append(
            f"no writer call succeeded ({writer_calls} attempted): the result does not measure the deslopper"
        )
    if any(
        s in outcome_text for s in ("could not be reached", "all writers were skipped")
    ):
        verdict = "invalid"
        reasons.append(
            f"the run ended because the writers were unavailable: {outcome_text[:160]}"
        )
    if (
        verdict == "valid"
        and writer_calls
        and (writer_calls - writer_ok) / writer_calls > DEGRADED_ERROR_SHARE
    ):
        verdict = "degraded"
        reasons.append(
            f"{writer_calls - writer_ok} of {writer_calls} writer calls failed ({(writer_calls - writer_ok) / writer_calls:.0%})"
        )
    if blocked_rounds:
        verdict = "degraded" if verdict == "valid" else verdict
        reasons.append(f"rounds with no writer call through: {blocked_rounds}")
    throttled = [e for e in events if e["kind"] == "writers_throttled"]
    if throttled:
        verdict = "degraded" if verdict == "valid" else verdict
        reasons.append(
            f"rounds mostly throttled (not counted toward patience): {[e['iteration'] for e in throttled]}, "
            f"waited {sum(e.get('wait', 0) for e in throttled):.0f}s"
        )
    if tripped:
        verdict = "degraded" if verdict == "valid" else verdict
        reasons += [m.strip() for m in tripped]
    running = end is None and not finished
    if running and events:
        reasons.append("still running")

    return {
        "verdict": verdict,
        "reasons": reasons,
        "from_log": from_log,
        "running": running,
        "outcome": outcome_text,
        "outcome_code": (end or {}).get("outcome_code"),
        "success": (end or {}).get("success"),
        "wall_s": round(wall, 1),
        "rounds": len([r for r in rounds if r.get("iteration", 0) > 0]),
        "cost_jev": (end or {}).get("cost_jev"),
        "cost_gen": (end or {}).get("cost_gen"),
        "config": {
            k: start.get(k)
            for k in (
                "writers",
                "k",
                "patience",
                "budget",
                "parameters",
                "semantic_floor",
                "words",
                "breaker_limit",
                "dead_rounds",
                "backoff",
            )
            if k in start
        },
        "tries": len(tries),
        "outcomes": {k: outcomes[k] for k in OUTCOMES if outcomes[k]},
        "writer_calls": writer_calls,
        "writer_ok": writer_ok,
        "writers": writers,
        "stage_seconds": stage_s,
        "jev": dict(jev_by_op),
        # "t" counts from the run state's creation; a benchmark text may wait its turn first, so rounds are shown from the run's first event.
        "round_table": [
            {
                **{
                    k: r.get(k)
                    for k in (
                        "iteration",
                        "seconds",
                        "tries",
                        "outcomes",
                        "n_fail",
                        "accepted",
                        "valid",
                    )
                },
                "t": round(r["t"] - events[0]["t"], 2),
            }
            for r in rounds
        ],
        "input_failing": fail0,
        "best_failing": fail1,
        "best_n_fail": last.get("n_fail"),
        "parameters": params,
        "audit_family": dict(audit_family.most_common()),
        "audit_keys": dict(audit_keys.most_common(8)),
        "slowest_tries": sorted(
            (
                {
                    k: t.get(k)
                    for k in ("iteration", "k", "outcome", "seconds", "stages")
                }
                for t in tries
                if t.get("seconds")
            ),
            key=lambda t: -t["seconds"],
        )[:3],
    }


# --------------------------------------------------------------------------- rendering
def _fmt_s(v) -> str:
    return "-" if v is None else f"{v:.0f}s" if v >= 10 else f"{v:.1f}s"


OUTCOME_LABELS = {
    "skipped": "Writer skipped",
    "no_variant": "No edit available",
    "writer_transient": "Writer rate limit",
    "writer_fatal": "Writer unavailable",
    "writer_other": "Writer request failed",
    "gates": "Content gates failed",
    "duplicate_parent": "Same as the text before the try",
    "duplicate": "Same as an earlier try",
    "screened": "Sentence check failed",
    "semantic": "Meaning audit rejected the try",
    "faithful": "Meaning score below its floor",
    "scored": "Parameters scored",
    "engine_error": "App error",
    "cancelled": "Try cancelled",
    "unknown": "Unknown",
}
STAGE_LABELS = {
    "prepare": "Prepare the try",
    "queue": "Wait for a free slot",
    "writer": "Write the edit",
    "repair": "Repair the edit",
    "checks": "Check content",
    "screen": "Check the changed sentence",
    "audit": "Check meaning",
    "lost_clause": "Find lost claims",
    "score": "Score parameters",
    "recheck": "Re-check scores near a floor",
    "after": "Finish the try",
}
VERDICT_DETAILS = {
    "valid": "The writers got through.",
    "degraded": "Writer problems limited the run.",
    "invalid": "The run could not measure editing.",
}


def outcome_label(key: str) -> str:
    return f"{OUTCOME_LABELS[key]} ({key})" if key in OUTCOME_LABELS else key


def stage_label(key: str) -> str:
    return f"{STAGE_LABELS[key]} ({key})" if key in STAGE_LABELS else key


def parameter_label(key: str) -> str:
    from policy import battery

    return next((f"{p.label} ({key})" for p in battery.BATTERY if p.id == key), key)


def recorded_outcome(summary: dict) -> str | None:
    if summary.get("outcome_code"):
        return summary["outcome_code"]
    if summary.get("success"):
        return "PASS"
    # Older completed runs have an outcome log and a report instead of a run_end event.
    if not summary.get("running"):
        code = re.match(
            r"^(PASS|FAIL|INCOMPLETE|NO_EDITABLE_CONTENT)\b", summary.get("outcome", "")
        )
        if code:
            return code[0]
    return None


def verdict_text(summary: dict) -> str:
    verdict = summary["verdict"]
    if verdict == "valid" and not summary.get("writer_calls"):
        return "VALID · No writer calls were recorded."
    return f"{verdict.upper()} · {VERDICT_DETAILS[verdict]}"


def render(name: str, s: dict):
    from rich.console import Group
    from rich.text import Text

    colour = {"valid": "green", "degraded": "yellow", "invalid": "red"}[s["verdict"]]
    rows = [Text(name, style="bold")]
    if s["running"]:
        rows.append(Text("Run in progress. The verdict is pending."))
    else:
        rows.append(Text(f"Run verdict · {verdict_text(s)}", style=f"bold {colour}"))
    rows.extend(Text(reason) for reason in s["reasons"] if reason != "still running")
    code = recorded_outcome(s)
    if code:
        rows.append(Text(f"Outcome {code}", style="bold"))
    if s["outcome"]:
        rows.append(Text(s["outcome"]))
    rows.append(
        Text(
            f"{s['rounds']} rounds · {s['tries']} tries · "
            f"{s['writer_ok']} of {s['writer_calls']} writer calls succeeded"
        )
    )
    rows.append(Text(f"Time since start {_fmt_s(s['wall_s'])}"))
    if s["cost_jev"] is not None or s["cost_gen"] is not None:
        cost = (s["cost_jev"] or 0) + (s["cost_gen"] or 0)
        rows.append(Text(f"Recorded cost ${cost:.4f}"))
    if s["from_log"]:
        rows.append(
            Text(
                "This older run records tries as log messages. Detailed timings are unavailable."
            )
        )

    def heading(label):
        rows.extend((Text(""), Text(label, style="bold")))

    if s["outcomes"]:
        heading("Where tries ended")
        rows.extend(
            Text(f"{outcome_label(key)} · {value}")
            for key, value in s["outcomes"].items()
        )

    stages = [(key, elapsed) for key, elapsed in s["stage_seconds"].items() if elapsed]
    if stages:
        heading("Time spent across all tries")
        rows.append(Text("Tries can run at the same time."))
        rows.extend(
            Text(f"{stage_label(key)} · {_fmt_s(elapsed)}") for key, elapsed in stages
        )

    if s["jev"]:
        heading("Judge requests by operation")
        for operation, stats in sorted(
            s["jev"].items(), key=lambda item: -item[1]["seconds"]
        ):
            rows.append(Text(operation, style="bold"))
            rows.append(
                Text(
                    f"{stats['calls']} requests · {stats['failed']} failed · {_fmt_s(stats['seconds'])} active · "
                    f"{_fmt_s(stats['wait'])} waiting · recorded cost ${stats['cost']:.4f}"
                )
            )

    if s["writers"]:
        heading("Writer statistics")
        for writer, stats in s["writers"].items():
            rows.append(Text(writer, style="bold"))
            rows.append(Text(f"{stats['ok']} of {stats['calls']} calls succeeded"))
            if stats["errors"]:
                rows.append(
                    Text(
                        "Errors · "
                        + ", ".join(
                            f"{error} ×{count}"
                            for error, count in stats["errors"].items()
                        )
                    )
                )
            if stats["latency_p50"] is not None:
                rows.append(
                    Text(
                        f"Median time to finish {_fmt_s(stats['latency_p50'])} · "
                        f"95th percentile {_fmt_s(stats['latency_p95'])}"
                    )
                )
            if stats["ttft_p50"] is not None:
                rows.append(
                    Text(f"Median time to first token {_fmt_s(stats['ttft_p50'])}")
                )
            if stats["tokens_mean"] is not None:
                rows.append(Text(f"Average tokens per reply {stats['tokens_mean']}"))
            if stats["finish"]:
                reasons = ", ".join(
                    f"{reason} ×{count}" for reason, count in stats["finish"].items()
                )
                rows.append(Text(f"Why replies finished · {reasons}"))
            if window := stats["rate_limited_window"]:
                rows.append(
                    Text(
                        f"Requests limited between {_fmt_s(window[0])} and {_fmt_s(window[1])} from start"
                    )
                )
            if stats["rate_headers_last"]:
                rows.append(
                    Text(
                        f"Latest provider rate-limit headers · {stats['rate_headers_last']}"
                    )
                )
            for reply in stats["unparsable"]:
                rows.append(
                    Text(
                        f"Unreadable reply · finished as {reply['finish_reason']} · "
                        f"{reply['raw_chars']} characters · {reply['tokens']} tokens · "
                        f"{_fmt_s(reply['latency'])} · opening {reply['head']!r}"
                    )
                )

    if s["round_table"]:
        heading("Rounds")
        for entry in s["round_table"]:
            iteration = entry["iteration"]
            label = f"Round {iteration}" if iteration else "Input check"
            rows.append(
                Text(
                    f"{label} · started at {_fmt_s(entry.get('t'))} · took {_fmt_s(entry.get('seconds'))}",
                    style="bold",
                )
            )
            if entry.get("tries") is not None:
                rows.append(Text(f"{entry['tries']} tries"))
            if entry["n_fail"] is not None:
                rows.append(
                    Text(
                        f"{entry['n_fail']} parameter failures"
                        + (
                            " · new best text"
                            if entry["accepted"] and iteration
                            else ""
                        )
                    )
                )
            rows.extend(
                Text(f"{outcome_label(key)} · {value}")
                for key, value in (entry.get("outcomes") or {}).items()
            )

    if s["parameters"]:
        heading("Parameter results")
        for pid, values in s["parameters"].items():
            rows.append(Text(parameter_label(pid), style="bold"))
            input_state = (
                "Input below its floor"
                if values["input_fails"]
                else "Input did not fail"
            )
            best_state = (
                "Best text below its floor"
                if values["best_fails"]
                else "Best text did not fail"
            )
            rows.append(Text(f"{input_state} · {best_state}"))
            rows.append(
                Text(
                    f"{values['targeted']} tries targeted it · {values['scored_tries_failing']} scored tries failed "
                    f"· {values['fixed']} fixed it · {values['broke']} broke it"
                )
            )

    if s["audit_family"]:
        heading("Meaning audit rejections")
        rows.extend(
            Text(f"{key} · {count}") for key, count in s["audit_family"].items()
        )
        heading("Questions that failed most often")
        rows.extend(Text(f"{key} · {count}") for key, count in s["audit_keys"].items())
    return Group(*rows)


def bench_table(rows: list[tuple[str, dict]]):
    from rich.console import Group
    from rich.text import Text

    if not rows:
        return Text(
            "No run records found. Open a run folder or a benchmark folder with an events.jsonl file."
        )
    summary = [Text("Benchmark results", style="bold")]
    for name, record in rows:
        result = (
            "In progress"
            if record["running"]
            else recorded_outcome(record) or "Finished"
        )
        verdict = "" if record["running"] else f" · {record['verdict'].upper()}"
        summary.append(Text(f"{name} · {result}{verdict}", style="bold"))
        summary.append(
            Text(
                f"{record['rounds']} rounds · {record['tries']} tries · "
                f"{record['writer_ok']} of {record['writer_calls']} writer calls succeeded · "
                f"time {_fmt_s(record['wall_s'])}"
            )
        )
    return Group(*summary, Text(""))


def build(path: Path):
    from rich.console import Group

    runs = runs_under(path)
    summaries = []
    for entry in runs:
        folder = entry.parent if entry.is_file() else entry
        summaries.append(
            (
                folder.absolute().name,
                summarize(load(entry), finished=(folder / "report.md").is_file()),
            )
        )
    results = path / "results.json"
    if results.exists():  # older benchmark runs logged no run_end: take each text's outcome from the benchmark's results
        by_id = {r["id"]: r for r in json.loads(results.read_text()).get("rows", [])}
        for name, s in summaries:
            r = by_id.get(name)
            if r and not s["outcome"]:
                s.update(
                    outcome=r.get("outcome", ""),
                    success=r.get("success"),
                    outcome_code=r.get("outcome_code"),
                )
    if len(runs) == 1 and runs[0] == path:
        return Group(render(*summaries[0])), summaries
    return Group(
        bench_table(summaries), *(render(n, s) for n, s in summaries)
    ), summaries


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    sub = ap.add_subparsers(dest="command", required=True)
    r = sub.add_parser("report")
    r.add_argument("path", type=Path)
    r.add_argument("--json", action="store_true")
    w = sub.add_parser("watch")
    w.add_argument("path", type=Path)
    w.add_argument("--every", type=float, default=1.0)
    args = ap.parse_args(argv)
    from rich.console import Console

    if not args.path.exists():
        ap.error(
            f"Cannot find {args.path}. Use the path to a run folder or a benchmark folder."
        )
    if args.command == "watch" and not args.path.is_dir():
        ap.error("The watcher needs a run folder or a benchmark folder.")
    if args.command == "report":
        view, summaries = build(args.path)
        if args.json:
            print(json.dumps(dict(summaries), indent=1))
        else:
            Console().print(view)
        return 0
    from ui import watch  # the live view: a scrollable Textual app with progress bars

    watch.run_app(args.path, args.every)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
