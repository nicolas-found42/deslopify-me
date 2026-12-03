import asyncio
import json
from pathlib import Path
from types import SimpleNamespace

import pytest

from calibration_tools import cli as calibration
from calibration_tools import plan as cp
from policy import battery

FIXTURE = (
    Path(__file__).resolve().parents[1] / "fixtures" / "calibration-diagnostic.jsonl"
)


def test_sidak_budget_reproduces_the_target_joint_pass_rate():
    alpha = cp.sidak_per_parameter(0.90, 56)
    assert alpha == pytest.approx(0.00188, abs=1e-5)
    assert cp.clean_pass_rate(alpha, 56) == pytest.approx(0.90)
    assert cp.clean_pass_rate(0.02, 56) == pytest.approx(0.323, abs=1e-3)


def test_passages_needed_matches_the_exact_binomial_bound():
    alpha = cp.sidak_per_parameter(0.90, 56)
    n0 = cp.passages_needed(alpha)
    assert (
        calibration.binomial_upper(0, n0)
        <= alpha
        < calibration.binomial_upper(0, n0 - 1)
    )
    n1 = cp.passages_needed(alpha, failures=1)
    assert (
        calibration.binomial_upper(1, n1)
        <= alpha
        < calibration.binomial_upper(1, n1 - 1)
    )
    assert n1 > n0


def test_plan_reports_the_installed_battery_and_the_promotion_family(capsys):
    assert calibration.main(["plan"]) == 0
    out = capsys.readouterr().out
    assert f"{len(battery.BATTERY)} mandatory parameters" in out and "promotion" in out


def test_template_keeps_each_family_in_one_split_and_covers_every_genre(tmp_path):
    out = tmp_path / "cases.jsonl"
    assert calibration.main(["template", "--out", str(out), "--per-genre", "5"]) == 0
    rows = [json.loads(line) for line in out.read_text().splitlines()]
    assert len(rows) == 5 * len(cp.GENRES)
    assert {r["genre"] for r in rows} == set(cp.GENRES)
    assert {r["split"] for r in rows} == {"development", "calibration", "frozen_test"}
    assert len({r["family_id"] for r in rows}) == len(rows) and all(
        r["run_dir"] == "" for r in rows
    )


def test_compare_framing_counts_errors_per_framing_against_labels(monkeypatch):
    import engine

    class Fake:
        def __init__(self, key, framing="defect"):
            self.framing = framing

        async def __aenter__(self):
            return self

        async def __aexit__(self, *a):
            return None

        async def score_detailed(self, text, *, original, profile, stage):
            # the defect framing passes everything, the clean framing fails everything
            value = 0.95 if self.framing == "defect" else 0.5
            return {
                pid: SimpleNamespace(score=value)
                for pid in battery.EXPECTED_IDS
                if pid != "faithful"
            }, 0.001

    monkeypatch.setattr(engine, "JevScorer", Fake)
    monkeypatch.setenv("OPENROUTER_API_KEY", "offline")
    report = asyncio.run(cp.compare_framing(FIXTURE, diagnostic=True))
    defect, clean = report["summary"]["defect"], report["summary"]["clean"]
    assert defect["false_reject"] == 0 and defect["false_accept"] == defect["bad"]
    assert clean["false_accept"] == 0 and clean["false_reject"] == clean["good"]
    assert report["records"] == 16
