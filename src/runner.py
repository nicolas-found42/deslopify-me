"""Starting a run: everything between "here is a text and a team" and a thread that edits it. The CLI and the TUI both go through `start`.

`Settings` is what the user chooses (team, judge, budget, search limits). The last choices are kept in ~/.config/deslopify-me/settings.json:
Model choices, writing preferences and search limits only. No key or input document is stored there.
"""

from __future__ import annotations

import asyncio
import json
import math
import os
import threading
from collections import Counter
from dataclasses import dataclass, field
from datetime import datetime
from itertools import count
from pathlib import Path

import engine
import providers
from paths import CLI_COMMAND
from paths import WORKSPACE as HERE
from policy import battery
from state import RunState

DEFAULT_JUDGE = battery.DEFAULT_JUDGE
JUDGE_KEY = providers.PROVIDERS[
    providers.OPENROUTER
]  # TypeSafe Jev is served through OpenRouter's System One endpoint
RUN_RECORD_NAMES = frozenset(
    {
        "input.txt",
        "best.txt",
        "report.md",
        "evaluation.json",
        "history.json",
        "events.jsonl",
        "requests",
    }
)


class StartError(ValueError):
    """The run cannot start; the message says what to fix and never holds a key."""


def default_team() -> list[providers.Member]:
    return [providers.member_from(w) for w in engine.DEFAULT_WRITERS]


def parse_temperature(text: str) -> tuple[float, float]:
    try:
        low, high = (float(value) for value in text.split(","))
        if 0 <= low <= high <= 2:
            return low, high
    except ValueError:
        pass
    raise ValueError(
        "Temperature needs two numbers from 0 to 2, with the lower number first. Example 0.2, 0.5."
    )


@dataclass
class Settings:
    team: list[providers.Member] = field(default_factory=default_team)
    profile: str = "general"
    audience: str = "source"
    judge: str = DEFAULT_JUDGE
    budget: float = 1.0  # dollars; 0 = no limit
    k: int = 12
    patience: int = 6
    tolerance: int = 0  # retained for compatibility; nonzero values are rejected
    polish: int = 0
    max_iters: int = 0  # round limit; 0 = none
    time_limit: float = 0.0  # seconds; 0 = none
    target_grade: float | None = (
        None  # optional polishing aim; never waives a mandatory floor
    )
    threshold: float | None = (
        None  # retained to give old callers an explicit migration error
    )
    unit_words: int = 220
    temp: str = "0.2,0.5"
    allow: str = ""
    system: str | None = None
    battery: Path = battery.BATTERY_FILE
    escalate: providers.Member | None = (
        None  # a stronger writer for the one-sentence edits of a stalled unit
    )
    endless: bool = False  # the app's runs: only a stop request ends them (no patience, budget, round or time limit)

    def config(self) -> engine.Config:
        low, high = parse_temperature(self.temp)
        specs = {m.spec: engine.writer_spec(m) for m in self.team}
        escalate = engine.writer_spec(self.escalate) if self.escalate else None
        limited = not self.endless
        return engine.Config(
            profile=self.profile,
            audience=self.audience,
            k=self.k,
            threshold=self.threshold,
            budget=(self.budget or None) if limited else None,
            max_iters=(self.max_iters or None) if limited else None,
            time_limit=(self.time_limit or None) if limited else None,
            endless=self.endless,
            target_grade=self.target_grade,
            patience=self.patience,
            polish=self.polish,
            tolerance=self.tolerance,
            writers=list(specs),
            temp_range=(low, high),
            jev_model=self.judge,
            unit_words=self.unit_words,
            allow=frozenset(
                w.strip().lower() for w in self.allow.split(",") if w.strip()
            ),
            model_concurrency={
                m: s.concurrency
                for m, s in {
                    **specs,
                    **({self.escalate.spec: escalate} if escalate else {}),
                }.items()
                if s.concurrency
            },
            escalate=self.escalate.spec if self.escalate else None,
            copies=dict(Counter(m.spec for m in self.team)),
        )

    def problems(self) -> list[str]:
        """Everything that stops a run from starting, in the order the user should fix it."""
        out: list[str] = []
        if not self.team:
            out.append("The team is empty: add at least one writer model.")
        for m in {
            m.spec: m for m in self.team
        }.values():  # a model on the team twice is checked once
            if m.problem():
                out.append(m.problem() or "")
            elif providers.PROVIDERS[m.provider].key() is None:
                out.append(
                    f"{m.spec}: {providers.PROVIDERS[m.provider].env_hint} is not set."
                )
        if self.escalate is not None:
            if self.escalate.problem():
                out.append(f"Escalation writer: {self.escalate.problem()}")
            elif providers.PROVIDERS[self.escalate.provider].key() is None:
                out.append(
                    f"{self.escalate.spec}: {providers.PROVIDERS[self.escalate.provider].env_hint} is not set."
                )
        if JUDGE_KEY.key() is None:
            out.append(f"The Jev judge needs {JUDGE_KEY.env_hint}, which is not set.")
        try:
            parse_temperature(self.temp)
        except ValueError as error:
            out.append(str(error))
        if self.profile not in ("general", "academic"):
            out.append("Profile must be general or academic.")
        if not isinstance(self.audience, str) or not self.audience.strip():
            out.append(
                'Audience must describe the intended reader, or use "source" to preserve the source audience.'
            )
        if self.tolerance != 0 or isinstance(self.tolerance, bool):
            out.append("Every parameter is mandatory: tolerance must be 0.")
        if self.threshold is not None:
            out.append(
                "A global threshold override is no longer supported. Use the versioned per-parameter floors in the battery."
            )
        if self.target_grade is not None and not 0 < self.target_grade <= 1:
            out.append(
                "The optional polishing target must be above 0 and at most 1, like 0.85; it cannot establish success."
            )
        for name in ("budget", "time_limit"):
            value = getattr(self, name)
            if (
                isinstance(value, bool)
                or not isinstance(value, (int, float))
                or not math.isfinite(value)
                or value < 0
            ):
                out.append(
                    f"{name.replace('_', ' ').capitalize()} must be a finite nonnegative number."
                )
        for name, minimum in (
            ("k", 1),
            ("patience", 1),
            ("polish", 0),
            ("max_iters", 0),
            ("unit_words", 20),
        ):
            value = getattr(self, name)
            if isinstance(value, bool) or not isinstance(value, int) or value < minimum:
                out.append(
                    f"{name.replace('_', ' ').capitalize()} must be an integer of at least {minimum}."
                )
        return out

    # -- saved choices --------------------------------------------------------------------------------------------------------
    def to_dict(self) -> dict:
        return {
            "settings_version": 2,
            "team": [
                {
                    "provider": m.provider,
                    "model": m.model,
                    "price_in": m.price_in,
                    "price_out": m.price_out,
                    "unmetered": m.unmetered,
                }
                for m in self.team
            ],
            "profile": self.profile,
            "audience": self.audience,
            "judge": self.judge,
            "budget": self.budget,
            "k": self.k,
            "patience": self.patience,
            "tolerance": self.tolerance,
            "polish": self.polish,
            "max_iters": self.max_iters,
            "time_limit": self.time_limit,
            "target_grade": self.target_grade,
            "threshold": self.threshold,
            "unit_words": self.unit_words,
            "temp": self.temp,
            "allow": self.allow,
            "escalate": (
                {
                    "provider": self.escalate.provider,
                    "model": self.escalate.model,
                    "price_in": self.escalate.price_in,
                    "price_out": self.escalate.price_out,
                    "unmetered": self.escalate.unmetered,
                }
                if self.escalate
                else None
            ),
        }

    @classmethod
    def from_dict(cls, d: dict) -> "Settings":
        """Load preferences while migrating old tolerance/threshold bypasses to the mandatory policy."""

        def price(value):
            if (
                isinstance(value, (int, float))
                and not isinstance(value, bool)
                and value >= 0
            ):
                return float(value)
            return None

        s = cls()
        team = []
        for row in d.get("team", []) if isinstance(d.get("team"), list) else []:
            if (
                isinstance(row, dict)
                and row.get("provider") in providers.PROVIDERS
                and isinstance(row.get("model"), str)
                and row["model"]
            ):
                team.append(
                    providers.Member(
                        row["provider"],
                        row["model"],
                        price(row.get("price_in")),
                        price(row.get("price_out")),
                        bool(row.get("unmetered")),
                    )
                )
        if team:
            s.team = team
        row = d.get("escalate")
        if (
            isinstance(row, dict)
            and row.get("provider") in providers.PROVIDERS
            and isinstance(row.get("model"), str)
            and row["model"]
        ):
            s.escalate = providers.Member(
                row["provider"],
                row["model"],
                price(row.get("price_in")),
                price(row.get("price_out")),
                bool(row.get("unmetered")),
            )
        for name in ("profile", "audience", "judge", "temp", "allow"):
            if isinstance(d.get(name), str):
                setattr(s, name, d[name])
        if (
            isinstance(d.get("target_grade"), (int, float))
            and not isinstance(d.get("target_grade"), bool)
            and 0 < d["target_grade"] <= 1
        ):
            s.target_grade = float(d["target_grade"])
        for name in ("budget", "time_limit"):
            if (
                isinstance(d.get(name), (int, float))
                and not isinstance(d.get(name), bool)
                and math.isfinite(d[name])
                and d[name] >= 0
            ):
                setattr(s, name, float(d[name]))
        for name in ("k", "patience", "polish", "max_iters", "unit_words"):
            if (
                isinstance(d.get(name), int)
                and not isinstance(d.get(name), bool)
                and d[name] >= 0
            ):
                setattr(s, name, d[name])
        if s.profile not in ("general", "academic"):
            s.profile = "general"
        return s


def parse_duration(text: str) -> float:
    """'90', '90s', '5m', '1.5h' -> seconds. Raises ValueError."""
    t = text.strip().lower()
    unit = {"s": 1, "m": 60, "h": 3600}.get(t[-1:], None)
    try:
        seconds = float(t[:-1] if unit else t) * (unit or 1)
    except ValueError:
        raise ValueError(
            f"cannot read {text!r} as a duration; write 90s, 5m or 1h"
        ) from None
    if seconds < 0 or seconds != seconds or seconds == float("inf"):
        raise ValueError("a time limit cannot be negative")
    return seconds


def prefs_path() -> Path:
    base = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    return base / "deslopify-me" / "settings.json"


def load_settings() -> Settings:
    try:
        data = json.loads(prefs_path().read_text())
    except (OSError, ValueError):
        return Settings()
    return Settings.from_dict(data) if isinstance(data, dict) else Settings()


def save_settings(settings: Settings) -> None:
    try:
        path = prefs_path()
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(settings.to_dict(), indent=2))
    except OSError:
        pass  # remembering the last team is a convenience; never fail a run over it


# --------------------------------------------------------------------------- a run in a thread
@dataclass
class Run:
    state: RunState
    thread: threading.Thread
    result: dict
    out_dir: Path
    text: str

    @property
    def alive(self) -> bool:
        return self.thread.is_alive()

    def output(self) -> str:
        return self.result.get("text") or self.state.text


def _new_run_folder(root: Path) -> Path:
    """Reserve a timestamped directory, even when two runs start together."""
    root.mkdir(parents=True, exist_ok=True)
    timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")
    for index in count():
        suffix = f"-{index:04d}" if index else ""
        folder = root / (timestamp + suffix)
        try:
            folder.mkdir()
        except FileExistsError:
            continue
        return folder


def _write_run_input(folder: Path, text: str) -> None:
    in_use = f"The folder {folder} already has run files. Use --out-dir with a different folder to keep the earlier run."
    if any(path.name.casefold() in RUN_RECORD_NAMES for path in folder.iterdir()):
        raise StartError(in_use)
    try:
        with (folder / "input.txt").open("x", encoding="utf-8") as input_file:
            input_file.write(text)
    except FileExistsError as e:
        # Another start can reserve this folder after the directory check.
        raise StartError(in_use) from e


def start(text: str, settings: Settings, out_dir: Path | None = None) -> Run:
    """Check the settings, then run the editing loop in a daemon thread. Raises StartError if the run cannot start. Progress is in `run.state`."""
    problems = settings.problems()
    if problems:
        raise StartError(" ".join(problems))
    if not text.strip():
        raise StartError("The input is empty.")
    try:
        battery.use(battery.load(settings.battery))
        cfg = settings.config()
    except (OSError, TypeError, ValueError) as e:
        raise StartError(f"Invalid acceptance policy: {e}") from e
    root = HERE / "runs"
    try:
        if out_dir is None:
            out_dir = _new_run_folder(root)
        else:
            out_dir.mkdir(parents=True, exist_ok=True)
        _write_run_input(out_dir, text)
    except OSError as e:
        reason = e.strerror or type(e).__name__
        folder = out_dir or root
        raise StartError(
            f"Cannot write run files in {folder}. {reason}. Run {CLI_COMMAND} again with --out-dir followed by a folder you can write to."
        ) from e
    members = {
        m.spec: m
        for m in [*settings.team, *([settings.escalate] if settings.escalate else [])]
    }
    st = RunState(
        cfg={
            "profile": cfg.profile,
            "audience": cfg.audience,
            "writers": cfg.writers,
            "copies": cfg.copies,
            "jev_model": cfg.jev_model,
            "k": cfg.k,
            "budget": cfg.budget,
            "patience": cfg.patience,
            "threshold": cfg.threshold,
            "polish": cfg.polish,
            "max_iters": cfg.max_iters,
            "time_limit": cfg.time_limit,
            "target_grade": cfg.target_grade,
            "tolerance": 0,
        },
        out_dir=out_dir,
        source_text=text,
    )
    judge_key = JUDGE_KEY.key() or ""
    result: dict[str, str] = {}

    def worker() -> None:
        async def go() -> None:
            gens: dict[str, engine.Generator] = {
                spec: engine.make_generator(
                    member,
                    providers.PROVIDERS[member.provider].key() or "",
                    settings.system,
                    cfg.profile,
                )
                for spec, member in members.items()
            }
            async with engine.JevScorer(
                judge_key, cfg.jev_model, request_dir=out_dir / "requests"
            ) as scorer:
                result["text"] = await engine.run(cfg, st, scorer, gens, text)

        try:
            asyncio.run(go())
        except Exception as e:
            if st.status != "error":
                message = f"ERROR: {type(e).__name__}: {str(e)[:200]}"
                evaluation = {
                    **st.evaluation,
                    "passed": False,
                    "status": "INCOMPLETE",
                    "errors": [*st.evaluation.get("errors", []), message],
                }
                final = {
                    **st.final_validation,
                    "passed": False,
                    "status": "INCOMPLETE",
                    "runtime_error": message,
                }
                st.set(
                    status="error",
                    phase="error",
                    success=False,
                    outcome_code="INCOMPLETE",
                    outcome=message,
                    text=st.text or text,
                    evaluation=evaluation,
                    final_validation=final,
                )
                try:
                    engine.write_report(st, cfg.bar())
                except OSError as report_error:
                    st.set(
                        outcome=message
                        + f" Report update also failed: {type(report_error).__name__}."
                    )

    thread = threading.Thread(target=worker, daemon=True)
    thread.start()
    return Run(st, thread, result, out_dir, text)
