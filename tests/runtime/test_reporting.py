import io
import json
import math
from types import SimpleNamespace

import pytest
from rich.console import Console

import deslop
import runner
from policy import battery
from state import RunState
from ui import tui


@pytest.mark.parametrize("profile", ["general", "academic"])
@pytest.mark.parametrize("invalid", [None, math.nan, math.inf, -0.1, 1.1, True, "0.99"])
def test_missing_or_invalid_results_never_display_as_passing(profile, invalid):
    state = RunState(cfg={"profile": profile})
    state.scores = {p.id: 0.99 for p in battery.BATTERY}
    if invalid is None:
        del state.scores["voice"]
    else:
        state.scores["voice"] = invalid
    assert tui._n_pass(state, state.scores) == (
        len(battery.BATTERY) - 1,
        len(battery.BATTERY),
    )
    assert tui.diagnostic_mean(state.scores) == "unavailable"
    output = io.StringIO()
    console = Console(file=output, width=130, color_system=None)
    tui.final_summary(state, console)
    assert "missing/invalid" in output.getvalue()
    assert (
        f"{len(battery.BATTERY) - 1}/{len(battery.BATTERY)} mandatory"
        in output.getvalue()
    )


def test_finished_dashboard_defaults_to_returned_document_evidence():
    state = RunState(
        cfg={}, status="stopped", text="source fallback", scores={"faithful": 1}
    )
    state.units = [{"text": "unit candidate", "scores": {"faithful": 0.99}}] * 2
    assert tui._view_text_scores(state) == ("source fallback", {"faithful": 1})
    state.view = 1
    assert tui._view_text_scores(state)[0] == "unit candidate"


def test_snapshot_isolates_nested_validation_evidence():
    state = RunState(cfg={})
    state.final_validation = {"result": {"failures": ["voice"]}}
    state.evaluation = {
        "records": [{"id": "plain", "probabilities": {"0": 0.2, "1": 0.8}}]
    }
    snapshot = state.snapshot()
    snapshot.final_validation["result"]["failures"].append("hedge")
    snapshot.evaluation["records"][0]["probabilities"]["0"] = 0.9
    assert state.final_validation["result"]["failures"] == ["voice"]
    assert state.evaluation["records"][0]["probabilities"]["0"] == 0.2


def test_old_preferences_cannot_reintroduce_tolerance_or_global_floor():
    settings = runner.Settings.from_dict(
        {"tolerance": 4, "threshold": 0.3, "budget": 2}
    )
    assert (settings.tolerance, settings.threshold, settings.budget) == (0, None, 2)
    assert settings.to_dict()["settings_version"] == 2


def test_cli_defaults_are_strict_and_polishing_is_opt_in():
    args = deslop.parse([])
    assert (args.tolerance, args.threshold, args.polish, args.target_grade) == (
        0,
        None,
        0,
        None,
    )
    assert args.jev_model == battery.DEFAULT_JUDGE
    assert args.audience == "source"


def test_audience_reaches_engine_and_survives_preferences_round_trip():
    settings = runner.Settings(audience="statistics researchers")
    restored = runner.Settings.from_dict(settings.to_dict())
    assert restored.config().audience == "statistics researchers"
    assert deslop.parse(["--audience", "students"]).audience == "students"


def test_explicit_escape_hatches_are_rejected_before_start():
    settings = runner.Settings(tolerance=1, threshold=0.4)
    problems = settings.problems()
    assert any("tolerance must be 0" in p for p in problems)
    assert any("global threshold override" in p for p in problems)


@pytest.mark.parametrize(
    "alive,status",
    [(True, "running"), (True, "done"), (False, "running"), (False, "error")],
)
def test_delivery_cannot_publish_an_in_flight_or_failed_result(tmp_path, alive, status):
    target = tmp_path / "output.txt"
    target.write_text("Existing output.")
    state = RunState(cfg={}, status=status, text="An unverified candidate.")
    run = SimpleNamespace(state=state, alive=alive, output=lambda: state.text)
    done = set()
    assert not deslop.deliver(run, SimpleNamespace(output=target, copy=False), done)
    assert target.read_text() == "Existing output."
    assert not done


def test_client_close_error_cannot_leave_a_passing_ui_or_saved_report(
    tmp_path, monkeypatch
):
    import engine

    class ClosingFailure:
        def __init__(self, *args, **kwargs):
            pass

        async def __aenter__(self):
            return self

        async def __aexit__(self, *args):
            raise RuntimeError("Synthetic close failure")

    async def completed_run(cfg, state, scorer, writers, text):
        state.set(
            text=text,
            status="done",
            success=True,
            outcome_code="PASS",
            evaluation={"passed": True, "status": "PASS"},
            final_validation={"passed": True, "status": "PASS"},
        )
        engine.write_report(state, cfg.bar())
        return text

    monkeypatch.setenv("OPENROUTER_API_KEY", "offline-placeholder")
    monkeypatch.setattr(engine, "make_generator", lambda *args, **kwargs: object())
    monkeypatch.setattr(engine, "JevScorer", ClosingFailure)
    monkeypatch.setattr(engine, "run", completed_run)
    run = runner.start("An original statement.", runner.Settings(), tmp_path / "run")
    run.thread.join(timeout=2)
    assert not run.alive
    assert run.state.status == "error" and run.state.outcome_code == "INCOMPLETE"
    assert not run.state.success and run.state.final_validation["passed"] is False
    saved = json.loads((run.out_dir / "evaluation.json").read_text())
    assert saved["returned_text"]["status"] == "INCOMPLETE"
    assert saved["final_verification"]["passed"] is False


@pytest.mark.parametrize("name", ["budget", "time_limit"])
@pytest.mark.parametrize("value", [math.nan, math.inf, -1])
def test_nonfinite_search_limits_are_rejected(name, value):
    settings = runner.Settings(**{name: value})
    assert any("finite nonnegative" in p for p in settings.problems())
