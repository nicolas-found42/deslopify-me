import asyncio
import threading
import time

import pytest

import engine
import runner
from policy import preservation
from state import RunState

SOURCE = "We leverage robust methods to study the sample."
EDITED = "We use reliable methods to study the sample."


class Scorer:
    """Slop in the text scores low; the edit scores high."""

    def __init__(self, bad=0.2, good=0.99):
        self.bad, self.good = bad, good

    async def score(self, text, shuffle_seed=None):
        return {
            p.id: (self.bad if "leverage" in text else self.good)
            for p in engine.BATTERY
            if p.kind in engine.JEV_KINDS
        }, 0

    async def faithful(self, original, text):
        return 1.0, 0

    async def audit(self, original, text):
        _, questions = preservation.audit_request(original, text)
        return preservation.Audit(dict.fromkeys(questions, 0.99), tuple(questions)), 0


class Writer:
    def __init__(self, delay=0.0):
        self.delay, self.calls = delay, 0

    async def rewrite(self, prompt, temperature):
        self.calls += 1
        await asyncio.sleep(self.delay)
        return EDITED, "Plainer wording.", 0


def go(cfg, writer=None, scorer=None, st=None):
    st = st or RunState(cfg={}, source_text=SOURCE)
    began = time.time()
    result = asyncio.run(
        engine.run(cfg, st, scorer or Scorer(), writer or Writer(), SOURCE)
    )
    return result, st, time.time() - began


def cfg(**kw):
    base = dict(
        k=2,
        repair=False,
        tolerance=0,
        polish=50,
        patience=50,
        contrast_share=0,
        budget=None,
    )
    base.update(kw)
    return engine.Config(**base)


def test_target_grade_only_ends_polishing_after_every_floor_and_final_verifier_pass():
    result, st, _ = go(cfg(target_grade=0.8))
    assert result == EDITED
    assert st.success and st.status == "done"
    assert st.outcome_code == "PASS"
    assert st.final_validation["final_verifier_checked"]
    assert st.iteration == 1  # polish=50 would have kept going; the grade ended it


def test_target_grade_already_met_by_the_input_makes_no_edit():
    writer = Writer()
    result, st, _ = go(cfg(target_grade=0.3), writer, Scorer(bad=0.9))
    assert result == SOURCE and writer.calls == 0
    assert st.success and st.outcome_code == "PASS"


def test_high_mean_cannot_override_one_failed_parameter():
    class OneFailure(Scorer):
        async def score(self, text, shuffle_seed=None):
            scores = {p.id: 0.99 for p in engine.BATTERY if p.kind in engine.JEV_KINDS}
            scores["voice"] = engine.BY_ID["voice"].threshold - 0.01
            return scores, 0

    result, st, _ = go(cfg(target_grade=0.8, max_iters=1), scorer=OneFailure())
    assert engine.mean(st.scores) > 0.95
    assert not st.success
    assert st.scores["voice"] < 0.8


def test_target_grade_never_reached_does_not_stop_the_run_early():
    result, st, _ = go(cfg(target_grade=1.0, max_iters=2))
    assert (
        not st.success and "round limit" in st.outcome
    )  # the turn limit still ends it


def test_turn_limit():
    result, st, _ = go(cfg(max_iters=1))
    assert st.iteration == 1 and "round limit" in st.outcome


def test_time_limit_cuts_a_round_in_progress_and_keeps_the_best_so_far():
    result, st, took = go(cfg(time_limit=0.5), Writer(delay=30))
    assert took < 8
    assert result == SOURCE and not st.success
    assert "time limit" in st.outcome
    assert any("tries dropped" in msg for _, msg, _ in st.logq)


def test_time_limit_counts_tries_that_finished_before_it():
    class Mixed:
        calls = 0

        async def rewrite(self, prompt, temperature):
            Mixed.calls += 1
            if Mixed.calls == 1:
                return EDITED, "Plainer.", 0
            await asyncio.sleep(30)
            return EDITED + " ", "Slow.", 0

    result, st, took = go(cfg(time_limit=1.5, k=2), Mixed())
    assert took < 10
    assert result == EDITED  # the one scored try is kept even though its round was cut


def test_stop_now_drops_in_flight_tries_but_a_plain_stop_waits_for_the_round():
    st = RunState(cfg={}, source_text=SOURCE)
    threading.Timer(0.6, lambda: setattr(st, "abort_requested", True)).start()
    result, st, took = go(cfg(), Writer(delay=30), st=st)
    assert took < 8 and result == SOURCE
    assert "dropped" in st.outcome

    st = RunState(cfg={}, source_text=SOURCE)
    threading.Timer(0.3, lambda: setattr(st, "stop_requested", True)).start()
    result, st, took = go(cfg(), Writer(delay=1.0), st=st)
    assert (
        1.0 <= took < 8 and result == EDITED
    )  # the round finished, its try counted, then it stopped
    assert st.outcome == "Stopped by you."


@pytest.mark.parametrize(
    "text,seconds", [("90", 90), ("90s", 90), ("5m", 300), ("1.5h", 5400), ("0", 0)]
)
def test_parse_duration(text, seconds):
    assert runner.parse_duration(text) == seconds


@pytest.mark.parametrize("text", ["soon", "-5m", "m", ""])
def test_parse_duration_rejects(text):
    with pytest.raises(ValueError):
        runner.parse_duration(text)


def test_limits_are_validated_remembered_and_passed_to_the_engine(
    monkeypatch, tmp_path
):
    monkeypatch.setenv("OPENROUTER_API_KEY", "placeholder")
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    s = runner.Settings(budget=0.0, max_iters=7, time_limit=300.0, target_grade=0.85)
    assert not s.problems()
    c = s.config()
    assert (c.budget, c.max_iters, c.time_limit, c.target_grade) == (
        None,
        7,
        300.0,
        0.85,
    )
    runner.save_settings(s)
    back = runner.load_settings()
    assert (back.budget, back.max_iters, back.time_limit, back.target_grade) == (
        0.0,
        7,
        300.0,
        0.85,
    )
    assert (
        runner.Settings(target_grade=1.5).problems()
        and runner.Settings(target_grade=0.0).problems()
    )
    assert (
        runner.Settings.from_dict({"target_grade": 7, "time_limit": -3}).target_grade
        is None
    )


def test_cli_flags_reach_the_settings():
    import deslop

    parser = deslop.build_parser()
    args = parser.parse_args(
        [
            "x.txt",
            "--time-limit",
            "5m",
            "--target-grade",
            "0.9",
            "--max-rounds",
            "4",
            "--budget",
            "0",
        ]
    )
    s = deslop.settings_from_args(args, runner.Settings(), parser.parse_args([]))
    assert (s.time_limit, s.target_grade, s.max_iters, s.budget) == (300.0, 0.9, 4, 0.0)
