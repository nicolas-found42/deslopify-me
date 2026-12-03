"""Capture raw saved-run files from the Python engine with synthetic adapters."""

import argparse
import asyncio
import importlib.metadata
import io
import json
import sys
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "src"))

from rich.console import Console  # noqa: E402

import engine  # noqa: E402
import observe  # noqa: E402
import state as run_state  # noqa: E402
from policy import preservation  # noqa: E402
from policy.evaluation import answer_record  # noqa: E402

CLEAN = "The team measured 24 samples at 4 °C.\n"
NEEDS_EDIT = "The team measured 24 samples at 4 °C in total.\n"
MODEL = "fixture/editor"
START = 1_770_000_000.25
JUDGE_COST = 0.015625
WRITER_COST = 0.03125
CASES = {"clean": CLEAN, "winning-edit": NEEDS_EDIT}


class Clock:
    def __init__(self):
        self.ticks = 0

    def now(self):
        return START + self.ticks / 8


class Adapters:
    def __init__(self, clock):
        self.clock = clock
        self.calls = []

    async def score_detailed(
        self, text, *, original, profile, allow, context, stage, shuffle_seed
    ):
        self.calls.append(
            {
                "op": "score",
                "text": text,
                "original": original,
                "profile": profile,
                "allow": sorted(allow),
                "context": context,
                "stage": stage,
                "shuffle_seed": shuffle_seed,
            }
        )
        self.clock.ticks += 1
        request_id = f"fixture-{len(self.calls)}"
        records = {}
        for p in engine.BATTERY:
            if p.kind not in engine.JEV_KINDS:
                continue
            if p.kind == "score":
                last = len(p.levels) - 1
                raw = {
                    "type": "score",
                    "score": float(last),
                    "confidence": 0.95,
                    "legend": {str(i): label for i, label in enumerate(p.levels)},
                    "probabilities": {
                        str(i): float(i == last) for i in range(len(p.levels))
                    },
                }
            else:
                weak = p.id == "voice" and "in total" in text
                raw = {"type": "noul", "noul": 0.2 if weak else 0.99}
            records[p.id] = answer_record(
                p.id,
                raw,
                kind=p.kind,
                levels=p.levels,
                acceptable_levels=p.acceptable_levels,
                candidate=text,
                original=original,
                context=context,
                stage=stage,
                model="synthetic",
                request_id=request_id,
                rubric_version=p.rubric_version,
                calibration_status=p.calibration_status,
            )
        return records, JUDGE_COST

    async def audit(self, original, text):
        self.calls.append(
            {"op": "audit", "original": original, "rewrite": text, "scope": "full"}
        )
        self.clock.ticks += 1
        _, questions = preservation.audit_request(original, text)
        return preservation.Audit(dict.fromkeys(questions, 0.95), tuple(questions)), (
            JUDGE_COST
        )

    async def rewrite(self, prompt, temperature):
        self.calls.append(
            {
                "op": "rewrite",
                "model": MODEL,
                "prompt": prompt,
                "temperature": temperature,
            }
        )
        self.clock.ticks += 2
        return engine.Reply(
            (CLEAN.strip(), "Removed redundant wording.", WRITER_COST),
            engine.Timing(
                ttft=0.125,
                latency=0.25,
                tokens=20,
                prompt_tokens=120,
                finish_reason="stop",
            ),
        )


def absent_sdk(name):
    assert name == "typesafe-sdk"
    raise importlib.metadata.PackageNotFoundError(name)


async def capture(source, out):
    clock = Clock()
    adapters = Adapters(clock)
    cfg = engine.Config(
        k=1,
        max_iters=1,
        writers=[MODEL],
        budget=None,
        chain_share=0.0,
        contrast_share=0.0,
        repair=False,
        writer_concurrency=1,
        jev_concurrency=1,
    )
    metadata = {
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
    }
    state = run_state.RunState(
        cfg=metadata, out_dir=out, source_text=source, started=clock.now()
    )
    (out / "input.txt").write_text(source, encoding="utf-8")
    # The reference asks the installation for SDK metadata even when its
    # adapter is injected. Exercise the original no-SDK fallback branch.
    no_installed_sdk = SimpleNamespace(
        metadata=SimpleNamespace(
            version=absent_sdk,
            PackageNotFoundError=importlib.metadata.PackageNotFoundError,
        )
    )
    fixture_time = SimpleNamespace(time=clock.now)
    with (
        patch.object(engine, "importlib", no_installed_sdk),
        patch.object(engine, "time", fixture_time),
        patch.object(run_state, "time", fixture_time),
    ):
        result = await engine.run(cfg, state, adapters, {MODEL: adapters}, source)
    assert result == CLEAN and state.success and state.outcome_code == "PASS"
    assert state.evaluation_metadata["sdk_version"] == "offline-injected-scorer"
    assert state.evaluation_metadata["evidence_origin"] == "injected"
    assert not (out / "requests").exists()

    (out / "adapter-calls.jsonl").write_text(
        "".join(
            json.dumps(record, ensure_ascii=False) + "\n" for record in adapters.calls
        ),
        encoding="utf-8",
    )
    display, _ = observe.build(out)
    output = io.StringIO()
    Console(file=output, width=100, color_system=None).print(display)
    (out / "observer.txt").write_text(output.getvalue(), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=Path,
        default=ROOT / "rust" / "engine" / "fixtures" / "python-artifacts",
    )
    args = parser.parse_args()
    for name, source in CASES.items():
        out = args.out / name
        out.mkdir(parents=True, exist_ok=True)
        # The original run log is append-only.
        (out / "events.jsonl").unlink(missing_ok=True)
        asyncio.run(capture(source, out))


if __name__ == "__main__":
    main()
