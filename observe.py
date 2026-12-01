#!/usr/bin/env python3
"""Explain a run from its events.jsonl: whether the result measures the deslopper at all, where every try ended, where the time went,
which parameters moved, why the meaning audit rejected tries, and how each writer behaved.

    uv run python observe.py report runs/<timestamp>              # one run
    uv run python observe.py report bench/<timestamp>-<tag>       # every text of a benchmark, then each text
    uv run python observe.py report <dir> --json                  # the same, as data
    uv run python observe.py watch bench/<timestamp>-<tag>        # live, redrawn every 2 s (open it in its own terminal)

Validity comes first because a run whose writers never got through reports "unchanged", which reads like a deslopping failure but measures
nothing. Runs recorded before the `try` event existed are summarised from their log lines, and say so.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

WRITER_ERRORS = ("writer_transient", "writer_fatal", "writer_other")
# Where a try can end, in pipeline order. "scored" tries reached the battery; the rest stopped earlier.
OUTCOMES = ("skipped", *WRITER_ERRORS, "gates", "duplicate_parent", "duplicate", "semantic", "faithful", "scored", "engine_error", "cancelled", "unknown")
STAGES = ("prepare", "queue", "writer", "repair", "checks", "audit", "score", "recheck", "after")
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
    """A run directory, or the per-text run directories of a benchmark."""
    if (path / "events.jsonl").exists():
        return [path]
    return sorted(p for p in path.iterdir() if p.is_dir() and (p / "events.jsonl").exists())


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
            it = int(re.match(r"round (\d+)", msg).group(1)) if re.match(r"round (\d+)", msg) else it
        m = _LOG_TRY.match(msg)
        if not m:
            continue
        rest = m.group(3)
        if "will retry in the next round" in rest:
            outcome, err = "writer_transient", {"error": rest.split(",")[0].strip()}
        elif rest.startswith("error:"):
            outcome, err = "writer_other", {"error": rest[6:].strip().split(":")[0], "message": rest[6:].strip()}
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
        t = {"iteration": it, "k": int(m.group(1)) - 1, "model": m.group(2), "outcome": outcome, "t": e["t"], "from_log": True}
        if err:
            t["writer_error"] = err
        if outcome == "semantic":
            t["audit_failed"] = {k: float(v) for k, v in re.findall(r"(\w+): (?:not preserved|uncertain; review required) \(([\d.]+)\)", rest)}
        out.append(t)
    return out


def summarize(events: list[dict], finished: bool = False) -> dict:
    """Everything the report shows, as data. `finished`: the run wrote its report (older runs have no run_end event)."""
    start = next((e for e in events if e["kind"] == "run_start"), {})
    end = next((e for e in reversed(events) if e["kind"] == "run_end"), None)
    tries = [e for e in events if e["kind"] == "try"]
    from_log = not tries and not start  # a current run has run_start; only older runs need their log lines
    if from_log:
        tries = _tries_from_logs(events)
    rounds = [e for e in events if e["kind"] == "round"]
    jev = [e for e in events if e["kind"] == "jev_call"]
    logs = [e.get("msg", "") for e in events if e["kind"] == "log"]
    wall = events[-1]["t"] - events[0]["t"] if events else 0.0  # from the run's first event: a benchmark text may wait its turn first

    outcomes = Counter(t["outcome"] for t in tries)
    writer_calls = sum(v for k, v in outcomes.items() if k not in ("skipped", "cancelled", "unknown"))
    writer_ok = writer_calls - sum(outcomes[k] for k in WRITER_ERRORS)

    writers: dict[str, dict] = {}
    for model in sorted({t["model"] for t in tries}):
        mine = [t for t in tries if t["model"] == model]
        timed = [t["writer"] for t in mine if t.get("writer")]
        errs = Counter(f"{t['writer_error'].get('error')}" + (f" {t['writer_error']['status']}" if t["writer_error"].get("status") else "")
                       for t in mine if t.get("writer_error"))
        rate = [t["writer_error"]["rate_headers"] for t in mine if t.get("writer_error", {}).get("rate_headers")]
        limited = [t.get("t") for t in mine if t["outcome"] == "writer_transient" and t.get("t") is not None]
        writers[model] = {
            "calls": sum(t["outcome"] not in ("skipped", "cancelled", "unknown") for t in mine),
            "ok": sum(t["outcome"] not in (*WRITER_ERRORS, "skipped", "cancelled", "unknown") for t in mine),
            "errors": dict(errs.most_common()), "skipped": sum(t["outcome"] == "skipped" for t in mine),
            "latency_p50": _pct([w["latency"] for w in timed], .5), "latency_p95": _pct([w["latency"] for w in timed], .95),
            "ttft_p50": _pct([w["ttft"] for w in timed], .5),
            "tokens_mean": round(sum(w.get("tokens") or 0 for w in timed) / len(timed)) if timed else None,
            "finish": dict(Counter(w.get("finish_reason") for w in timed if w.get("finish_reason"))),
            "unparsable": [{k: t["writer_error"].get(k) for k in ("finish_reason", "raw_chars", "tokens", "latency", "head")}
                           for t in mine if t.get("writer_error", {}).get("error") == "UnparsableReply"][:3],
            "rate_headers_last": rate[-1] if rate else None,
            "rate_limited_window": [min(limited), max(limited)] if limited else None,
        }

    stage_s = {s: round(sum(t.get("stages", {}).get(s, 0.0) for t in tries), 1) for s in STAGES}
    jev_by_op: dict[str, dict] = defaultdict(lambda: {"calls": 0, "seconds": 0.0, "wait": 0.0, "cost": 0.0, "failed": 0})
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
    fail0 = sorted({p for v in (baseline.get("best_failing") or {}).values() for p in v})
    fail1 = sorted({p for v in (last.get("best_failing") or {}).values() for p in v})
    scored = [t for t in tries if t["outcome"] == "scored"]
    params = {}
    for p in sorted(set(fail0) | set(fail1) | {p for t in scored for p in t.get("failing", [])}):
        params[p] = {"input_fails": p in fail0, "best_fails": p in fail1,
                     "targeted": sum(p in t.get("targets", []) for t in tries),
                     "scored_tries_failing": sum(p in t.get("failing", []) for t in scored),
                     "fixed": sum(p in t.get("fixed", []) for t in scored), "broke": sum(p in t.get("broke", []) for t in scored)}

    audit_keys = Counter()
    audit_family = Counter()
    for t in tries:
        for k in (t.get("audit_failed") or {}):
            audit_keys[k] += 1
            audit_family[re.sub(r"_\d+$", "", k)] += 1

    # Validity: does this run measure the deslopper?
    reasons, verdict = [], "valid"
    outcome_text = (end or {}).get("outcome", "") or next((m for m in reversed(logs) if m.startswith(("STOPPED", "PASS", "FAIL"))), "")
    needed_work = bool(fail0) or bool(baseline.get("n_fail"))
    blocked_rounds = [r["iteration"] for r in rounds if r.get("iteration", 0) > 0 and r.get("tries")
                      and not sum(v for k, v in (r.get("outcomes") or {}).items() if k not in (*WRITER_ERRORS, "skipped", "cancelled"))]
    if from_log:
        blocked_rounds = [int(m.group(1)) for m in (re.match(r"no writer call got through in round (\d+)", x) for x in logs) if m]
    tripped = [m for m in logs if "skipping it for the rest of the run" in m]
    skipped_events = [e for e in events if e["kind"] == "writer_skipped"]
    if skipped_events:
        tripped = [f"{e['model']} skipped for the rest of the run ({e['why']}) after {e['error'].get('error')}: {e['error'].get('message', '')[:100]}"
                   for e in skipped_events]
    if needed_work and writer_calls and writer_ok == 0:
        verdict = "invalid"
        reasons.append(f"no writer call succeeded ({writer_calls} attempted): the result does not measure the deslopper")
    if any(s in outcome_text for s in ("could not be reached", "all writers were skipped")):
        verdict = "invalid"
        reasons.append(f"the run ended because the writers were unavailable: {outcome_text[:160]}")
    if verdict == "valid" and writer_calls and (writer_calls - writer_ok) / writer_calls > DEGRADED_ERROR_SHARE:
        verdict = "degraded"
        reasons.append(f"{writer_calls - writer_ok} of {writer_calls} writer calls failed ({(writer_calls - writer_ok) / writer_calls:.0%})")
    if blocked_rounds:
        verdict = "degraded" if verdict == "valid" else verdict
        reasons.append(f"rounds with no writer call through: {blocked_rounds}")
    throttled = [e for e in events if e["kind"] == "writers_throttled"]
    if throttled:
        verdict = "degraded" if verdict == "valid" else verdict
        reasons.append(f"rounds mostly throttled (not counted toward patience): {[e['iteration'] for e in throttled]}, "
                       f"waited {sum(e.get('wait', 0) for e in throttled):.0f}s")
    if tripped:
        verdict = "degraded" if verdict == "valid" else verdict
        reasons += [m.strip() for m in tripped]
    running = end is None and not finished
    if running and events:
        reasons.append("still running")

    return {
        "verdict": verdict, "reasons": reasons, "from_log": from_log, "running": running,
        "outcome": outcome_text, "outcome_code": (end or {}).get("outcome_code"), "success": (end or {}).get("success"),
        "wall_s": round(wall, 1), "rounds": len([r for r in rounds if r.get("iteration", 0) > 0]),
        "cost_jev": (end or {}).get("cost_jev"), "cost_gen": (end or {}).get("cost_gen"),
        "config": {k: start.get(k) for k in ("writers", "k", "patience", "budget", "parameters", "semantic_floor", "words",
                                              "breaker_limit", "dead_rounds", "backoff") if k in start},
        "tries": len(tries), "outcomes": {k: outcomes[k] for k in OUTCOMES if outcomes[k]},
        "writer_calls": writer_calls, "writer_ok": writer_ok, "writers": writers,
        "stage_seconds": stage_s, "jev": dict(jev_by_op),
        # "t" counts from the run state's creation; a benchmark text may wait its turn first, so rounds are shown from the run's first event.
        "round_table": [{**{k: r.get(k) for k in ("iteration", "seconds", "tries", "outcomes", "n_fail", "accepted", "valid")},
                         "t": round(r["t"] - events[0]["t"], 2)} for r in rounds],
        "input_failing": fail0, "best_failing": fail1, "best_n_fail": last.get("n_fail"), "parameters": params,
        "audit_family": dict(audit_family.most_common()), "audit_keys": dict(audit_keys.most_common(8)),
        "slowest_tries": sorted(({k: t.get(k) for k in ("iteration", "k", "outcome", "seconds", "stages")} for t in tries if t.get("seconds")),
                                key=lambda t: -t["seconds"])[:3],
    }


# --------------------------------------------------------------------------- rendering
def _fmt_s(v) -> str:
    return "-" if v is None else f"{v:.0f}s" if v >= 10 else f"{v:.1f}s"


def render(name: str, s: dict):
    from rich import box
    from rich.console import Group
    from rich.panel import Panel
    from rich.table import Table
    from rich.text import Text

    colour = {"valid": "green", "degraded": "yellow", "invalid": "red"}[s["verdict"]]
    head = Text()
    head.append(f"{s['verdict'].upper()}", style=f"bold {colour}")
    head.append(f"  {s['outcome'][:140] or ('running' if s['running'] else '')}\n")
    for r in s["reasons"]:
        head.append(f"  - {r}\n", style=colour)
    cost = (s["cost_jev"] or 0) + (s["cost_gen"] or 0)
    head.append(f"{s['rounds']} rounds, {s['tries']} tries, {s['writer_ok']}/{s['writer_calls']} writer calls ok, "
                f"{_fmt_s(s['wall_s'])} wall" + (f", ${cost:.4f}" if s["cost_jev"] is not None else ""), style="dim")
    if s["from_log"]:
        head.append("\n(older run: tries rebuilt from log lines; no timings)", style="dim italic")
    parts = [head]

    funnel = Table(box=box.SIMPLE_HEAD, title="where tries ended", title_justify="left")
    for k in s["outcomes"]:
        funnel.add_column(k.replace("writer_", "w:"), justify="right")
    if s["outcomes"]:
        funnel.add_row(*[str(v) for v in s["outcomes"].values()])
        parts.append(funnel)

    if any(s["stage_seconds"].values()) or s["jev"]:
        t = Table(box=box.SIMPLE_HEAD, title="where the time went (summed over concurrent tries)", title_justify="left")
        t.add_column("try stage")
        t.add_column("s", justify="right")
        t.add_column("jev op:stage")
        t.add_column("calls", justify="right")
        t.add_column("s", justify="right")
        t.add_column("wait", justify="right")
        t.add_column("$", justify="right")
        stages = [(k, v) for k, v in s["stage_seconds"].items() if v]
        ops = sorted(s["jev"].items(), key=lambda kv: -kv[1]["seconds"])
        for i in range(max(len(stages), len(ops))):
            a = stages[i] if i < len(stages) else ("", "")
            b = ops[i] if i < len(ops) else ("", {})
            t.add_row(a[0], str(a[1]), b[0], str(b[1].get("calls", "")), str(b[1].get("seconds", "")), str(b[1].get("wait", "")),
                      f"{b[1]['cost']:.4f}" if b[1] else "")
        parts.append(t)

    if s["writers"]:
        w = Table(box=box.SIMPLE_HEAD, title="writers", title_justify="left")
        for c in ("writer", "ok/calls", "errors", "lat p50/p95", "ttft p50", "tok", "finish", "rate-limited"):
            w.add_column(c)
        for m, v in s["writers"].items():
            win = v["rate_limited_window"]
            w.add_row(m, f"{v['ok']}/{v['calls']}", ", ".join(f"{k} x{n}" for k, n in v["errors"].items()) or "-",
                      f"{_fmt_s(v['latency_p50'])}/{_fmt_s(v['latency_p95'])}", _fmt_s(v["ttft_p50"]), str(v["tokens_mean"] or "-"),
                      ", ".join(f"{k} {n}" for k, n in v["finish"].items()) or "-",
                      f"t={win[0]:.0f}-{win[1]:.0f}s" if win else "-")
        parts.append(w)
        for m, v in s["writers"].items():
            if v["rate_headers_last"]:
                parts.append(Text(f"  {m} last rate-limit headers: {v['rate_headers_last']}", style="yellow"))
            for u in v["unparsable"]:
                parts.append(Text(f"  {m} unparsable reply: finish={u['finish_reason']} chars={u['raw_chars']} tokens={u['tokens']} "
                                  f"latency={u['latency']}s head={str(u['head'])[:80]!r}", style="yellow"))

    if s["round_table"]:
        r = Table(box=box.SIMPLE_HEAD, title="rounds", title_justify="left")
        for c in ("round", "at", "s", "tries", "outcomes", "best failing", "new best"):
            r.add_column(c)
        for row in s["round_table"]:
            oc = ", ".join(f"{k.replace('writer_', 'w:')} {v}" for k, v in (row.get("outcomes") or {}).items())
            r.add_row(str(row["iteration"]), _fmt_s(row.get("t")), _fmt_s(row.get("seconds")), str(row.get("tries") or ""), oc,
                      str(row["n_fail"]), "yes" if row["accepted"] and row["iteration"] else "")
        parts.append(r)

    if s["parameters"]:
        p = Table(box=box.SIMPLE_HEAD, title="parameters the input or the best failed", title_justify="left")
        for c in ("parameter", "input", "best", "targeted", "scored tries failing", "fixed", "broke"):
            p.add_column(c)
        for pid, v in s["parameters"].items():
            p.add_row(pid, "fail" if v["input_fails"] else "ok", "[red]fail[/]" if v["best_fails"] else "[green]ok[/]",
                      str(v["targeted"]), str(v["scored_tries_failing"]), str(v["fixed"]), str(v["broke"]))
        parts.append(p)

    if s["audit_family"]:
        parts.append(Text("meaning audit rejections by question: " + ", ".join(f"{k} {v}" for k, v in s["audit_family"].items())
                          + "\n  most frequent: " + ", ".join(f"{k} {v}" for k, v in s["audit_keys"].items()), style="magenta"))
    return Panel(Group(*parts), title=name, border_style=colour)


def bench_table(rows: list[tuple[str, dict]]):
    from rich import box
    from rich.table import Table

    t = Table(box=box.SIMPLE_HEAD, title="texts", title_justify="left")
    for c in ("text", "verdict", "result", "rounds", "tries", "writer ok", "scored", "semantic", "dup", "best failing", "wall"):
        t.add_column(c)
    for name, s in rows:
        colour = {"valid": "green", "degraded": "yellow", "invalid": "red"}[s["verdict"]]
        res = "running" if s["running"] else ("PASS" if s["success"] else (s["outcome_code"] or s["outcome"][:20]))
        t.add_row(name, f"[{colour}]{s['verdict']}[/]", res, str(s["rounds"]), str(s["tries"]), f"{s['writer_ok']}/{s['writer_calls']}",
                  str(s["outcomes"].get("scored", 0)), str(s["outcomes"].get("semantic", 0)),
                  str(s["outcomes"].get("duplicate", 0) + s["outcomes"].get("duplicate_parent", 0)),
                  str(s["best_n_fail"] if s["best_n_fail"] is not None else "-"), _fmt_s(s["wall_s"]))
    return t


def build(path: Path):
    from rich.console import Group

    runs = runs_under(path)
    summaries = [(p.name, summarize(load(p), finished=(p / "report.md").exists())) for p in runs]
    results = path / "results.json"
    if results.exists():  # older benchmark runs logged no run_end: take each text's outcome from the benchmark's results
        by_id = {r["id"]: r for r in json.loads(results.read_text()).get("rows", [])}
        for name, s in summaries:
            r = by_id.get(name)
            if r and not s["outcome"]:
                s.update(outcome=r.get("outcome", ""), success=r.get("success"), outcome_code=r.get("outcome_code"))
    if len(runs) == 1 and runs[0] == path:
        return Group(render(path.name, summaries[0][1])), summaries
    return Group(bench_table(summaries), *(render(n, s) for n, s in summaries)), summaries


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="command", required=True)
    r = sub.add_parser("report")
    r.add_argument("path", type=Path)
    r.add_argument("--json", action="store_true")
    w = sub.add_parser("watch")
    w.add_argument("path", type=Path)
    w.add_argument("--every", type=float, default=2.0)
    args = ap.parse_args(argv)
    from rich.console import Console

    if args.command == "report":
        view, summaries = build(args.path)
        if args.json:
            print(json.dumps(dict(summaries), indent=1))
        else:
            Console(width=170).print(view)
        return 0
    from rich.live import Live

    with Live(build(args.path)[0], refresh_per_second=1, screen=True) as live:
        while True:
            time.sleep(args.every)
            live.update(build(args.path)[0])


if __name__ == "__main__":
    raise SystemExit(main())
