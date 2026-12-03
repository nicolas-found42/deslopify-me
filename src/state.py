"""Shared run state: the engine thread writes it, the TUI thread reads it."""

from __future__ import annotations

import copy
import json
import threading
import time
from collections import deque
from dataclasses import dataclass, field
from pathlib import Path

# The steps a try passes through, in order; a try's `reached` is the last of these it entered, so a rejected try still shows where it stopped.
STAGES = ("queued", "generating", "checking", "repairing", "faithful?", "scoring")


@dataclass
class Cand:
    k: int
    focus: str
    status: str = "queued"  # queued|generating|checking|repairing|faithful?|scoring|scored|rejected|error|skipped
    model: str = ""
    label: str = ""  # short name of the focus, for the TUI
    parent: int = 0  # index into the elite archive this try was written from
    text: str = ""
    change: str = ""
    reason: str = ""
    n_fail: int | None = None
    unit: str = ""  # the unit (island) this try belongs to
    mean: float | None = None
    scores: dict[str, float] | None = None
    base: str = ""  # the text this try was written from (its parent), so the dashboard can show what the try changed
    raw: str = ""  # the writer's reply as it streams in (JSON, possibly cut mid-string); the dashboard shows its text live
    started: float | None = None  # wall-clock time the writer call began
    ended: float | None = None  # wall-clock time the try reached its final state
    reached: str = "queued"  # the last in-progress step entered (see STAGES); kept when the try ends

    def __post_init__(self) -> None:
        if self.status in STAGES:  # the constructor assigns `reached` after `status`
            object.__setattr__(self, "reached", self.status)

    def __setattr__(self, name: str, value) -> None:
        if name == "status" and value in STAGES:
            object.__setattr__(self, "reached", value)
        object.__setattr__(self, name, value)


@dataclass
class RunState:
    cfg: dict
    out_dir: Path | None = None
    lock: threading.RLock = field(default_factory=threading.RLock)
    started: float = field(default_factory=time.time)
    status: str = "starting"  # starting|running|done|stopped|error
    phase: str = "starting"
    outcome: str = ""
    success: bool = False
    outcome_code: str = "INCOMPLETE"
    evaluation: dict = field(default_factory=dict)
    evaluation_metadata: dict = field(default_factory=dict)
    final_validation: dict = field(default_factory=dict)
    iteration: int = 0
    text: str = ""
    change: str = ""
    scores: dict[str, float] = field(default_factory=dict)
    prev_scores: dict[str, float] = field(default_factory=dict)
    baseline: dict[str, float] = field(default_factory=dict)
    best_seen: dict[str, float] = field(default_factory=dict)
    cands: list[Cand] = field(default_factory=list)
    rounds: list[dict] = field(default_factory=list)
    cost_jev: float = 0.0
    cost_gen: float = 0.0
    calls_jev: int = 0
    calls_gen: int = 0
    model_stats: dict[str, dict] = field(
        default_factory=dict
    )  # model -> tries/valid/elite/wins/errors/tripped/cost
    archive: list[dict] = field(
        default_factory=list
    )  # the elite texts of the leading unit: text, n_fail, mean, origin
    units: list[dict] = field(
        default_factory=list
    )  # one dict per unit (island): best text, scores, counts, history, archive
    lead: int = 0  # index into units of the unit with the best objective
    view: int | None = (
        None  # the unit the TUI shows in detail (None = follow the lead); digit keys set it
    )
    spotlight: int | None = (
        None  # the try (index into cands) the TUI shows in the text panel; None = the best text
    )
    diff_mode: str = (
        "source"  # current draft, changes since input, or the latest winning edit
    )
    prev_text: str = ""  # the whole text before the latest new best
    changed_at: float | None = None  # wall-clock time of the latest new best
    win: dict = field(
        default_factory=dict
    )  # the latest new best: model, label, unit, before, after (failing counts)
    n_units: int = 1
    n_frozen: int = 0  # units with nothing to deslopify (code, headings, tables)
    n_params: int = 0
    source_text: str = ""  # the input, as read
    funnel: dict[str, int] = field(
        default_factory=dict
    )  # where tries ended: tries, gates, duplicate, recall, faithful, scored, elite, ...
    logq: deque = field(default_factory=lambda: deque(maxlen=300))
    stop_requested: bool = False  # finish the round in progress, then stop
    abort_requested: bool = (
        False  # stop now: drop the tries in flight (implies stop_requested)
    )
    finished_at: float | None = None

    # -- writers (engine thread) -------------------------------------------------
    def set(self, **kw) -> None:
        with self.lock:
            for k, v in kw.items():
                setattr(self, k, v)

    def log(self, msg: str, style: str = "") -> None:
        with self.lock:
            self.logq.append((time.time() - self.started, msg, style))
        self.event("log", msg=msg)

    def event(self, kind: str, **data) -> None:
        if not self.out_dir:
            return
        now = time.time()
        rec = {
            "t": round(now - self.started, 2),
            "ts": round(now, 2),
            "kind": kind,
            **data,
        }  # ts: wall clock, for live countdowns
        with self.lock, (self.out_dir / "events.jsonl").open("a") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")

    def add_cost(self, kind: str, cost: float, model: str | None = None) -> None:
        """kind is 'jev' (TypeSafe Jev via the SDK) or 'gen' (a rewriting model, named by `model`)."""
        with self.lock:
            if kind == "jev":
                self.cost_jev += cost
                self.calls_jev += 1
            else:
                self.cost_gen += cost
                self.calls_gen += 1
                if model in self.model_stats:
                    self.model_stats[model]["cost"] += cost

    def count(self, key: str, n: int = 1) -> None:
        with self.lock:
            self.funnel[key] = self.funnel.get(key, 0) + n

    def init_models(self, models: list[str]) -> None:
        with self.lock:
            for m in models:
                self.model_stats.setdefault(
                    m,
                    dict(
                        tries=0,
                        valid=0,
                        elite=0,
                        wins=0,
                        errors=0,
                        tripped=False,
                        cost=0.0,
                        repaired=0,
                        timed=0,
                        ttft_s=0.0,
                        lat_s=0.0,
                        lat_max=0.0,
                        tok=0,
                        gen_s=0.0,
                    ),
                )

    def set_billing(self, model: str, kind: str) -> None:
        with self.lock:
            if model in self.model_stats:
                self.model_stats[model]["billing"] = kind

    def bump(self, model: str, key: str, n: int = 1) -> None:
        with self.lock:
            self.model_stats[model][key] += n

    def record_timing(self, model: str, t) -> None:
        """One finished writer call (an engine.Timing): time to first token, latency, tokens and generating time."""
        with self.lock:
            v = self.model_stats.get(model)
            if v is None:
                return
            v["timed"] += 1
            v["ttft_s"] += t.ttft
            v["lat_s"] += t.latency
            v["lat_max"] = max(v["lat_max"], t.latency)
            if t.tokens:  # tps is total tokens over total generating time, so calls without a token count are left out of it
                v["tok"] += t.tokens
                v["gen_s"] += max(0.0, t.latency - t.ttft)

    def trip(self, model: str) -> None:
        with self.lock:
            self.model_stats[model]["tripped"] = True

    # -- reader (TUI thread) -------------------------------------------------------
    def snapshot(self) -> "RunState":
        with self.lock:
            snap = copy.copy(self)
            snap.scores = dict(self.scores)
            snap.prev_scores = dict(self.prev_scores)
            snap.baseline = dict(self.baseline)
            snap.best_seen = dict(self.best_seen)
            snap.evaluation = copy.deepcopy(self.evaluation)
            snap.evaluation_metadata = copy.deepcopy(self.evaluation_metadata)
            snap.final_validation = copy.deepcopy(self.final_validation)
            snap.cands = [copy.copy(c) for c in self.cands]
            snap.model_stats = {m: dict(v) for m, v in self.model_stats.items()}
            snap.archive = [dict(a) for a in self.archive]
            snap.units = [dict(a) for a in self.units]
            snap.funnel = dict(self.funnel)
            snap.win = dict(self.win)
            snap.rounds = list(self.rounds)
            snap.logq = self.logq.copy()
            return snap

    @property
    def elapsed(self) -> float:
        return (self.finished_at or time.time()) - self.started


def cost_text(v: dict, digits: int = 4, compact: bool = False) -> str:
    """One writer's spend as text. A plan has no per-call price and an unmetered model was left out of the count on purpose: neither reads as $0.00.
    `compact` is for a narrow table column that already says "$": no dollar sign, and "n/a" for a model whose spend is not counted."""
    kind = v.get("billing", "reported")
    if kind == "flat":
        return "plan"
    if kind == "unmetered":
        return "n/a" if compact else "not counted"
    return f"{v['cost']:.{digits}f}" if compact else f"${v['cost']:.{digits}f}"


def timing_summary(v: dict) -> dict | None:
    """Mean time to first token, mean and slowest latency (seconds) and tokens per second for one writer's stats; None if unmeasured."""
    n = v.get("timed", 0)
    if not n:
        return None
    return dict(
        ttft=v["ttft_s"] / n,
        lat=v["lat_s"] / n,
        lat_max=v["lat_max"],
        tps=v["tok"] / v["gen_s"] if v["tok"] and v["gen_s"] > 0 else None,
    )
