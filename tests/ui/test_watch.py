import asyncio
import json

from ui import watch


def log(t, msg, ts=None):
    return {"t": t, "kind": "log", "msg": msg, **({"ts": ts} if ts is not None else {})}


START = {
    "t": 0.0,
    "ts": 1000.0,
    "kind": "run_start",
    "patience": 4,
    "parameters": 31,
    "units": [{"key": "u0", "name": ""}],
}


def test_a_text_without_events_is_queued():
    assert watch.live([])["phase"] == "queued"


def test_round_progress_counts_the_current_rounds_finished_tries():
    events = [
        START,
        log(1, "round 2: best has 3 failing; 10 tries over w"),
        {"t": 2, "kind": "try", "iteration": 2},
        {"t": 3, "kind": "try", "iteration": 2},
        {"t": 3, "kind": "try", "iteration": 1},
    ]
    lv = watch.live(events, now=1003)
    assert (lv["phase"], lv["round"], lv["planned"], lv["finished"]) == (
        "round",
        2,
        10,
        2,
    )


def test_a_rate_limit_wait_counts_down_from_its_wall_clock_start():
    events = [
        START,
        log(5, "round 1: best has 3 failing; 10 tries over w"),
        log(9, "waiting 50s before the next round", ts=1009),
    ]
    lv = watch.live(events, now=1029)
    assert lv["phase"] == "waiting" and lv["wait_total"] == 50 and lv["wait_left"] == 30


def test_patience_per_unit_and_the_finished_state():
    events = [
        START,
        log(5, "  part 1: nothing beat the best (2/4)"),
        log(6, "  part 2: new best from w [voice]: 3 -> 1 failing"),
        {"t": 7, "kind": "run_end", "outcome": "STOPPED"},
    ]
    lv = watch.live(events, now=2000)
    assert (
        lv["stalls"] == {"part 1": (2, 4), "part 2": (0, 4)}
        and lv["phase"] == "done"
        and lv["elapsed"] == 7
    )


def test_the_app_lists_every_text_and_follows_the_running_one(tmp_path):
    (tmp_path / "a-done").mkdir()
    (tmp_path / "a-done" / "events.jsonl").write_text(
        "".join(
            json.dumps(e) + "\n"
            for e in [
                START,
                {"t": 1, "kind": "run_end", "outcome": "PASS", "success": True},
            ]
        )
    )
    (tmp_path / "a-done" / "report.md").write_text("")
    (tmp_path / "b-running").mkdir()
    (tmp_path / "b-running" / "events.jsonl").write_text(
        "".join(
            json.dumps(e) + "\n"
            for e in [START, log(1, "round 1: best has 3 failing; 10 tries over w")]
        )
    )
    (tmp_path / "c-queued").mkdir()
    app = watch.make_app(tmp_path, every=60)

    async def go():
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause(0.3)
            return app.selected, [lv["phase"] for _, _, lv in app.data]

    selected, phases = asyncio.run(go())
    assert selected == "b-running" and phases == ["done", "round", "queued"]


def test_follow_survives_refresh_until_the_user_selects_a_text(tmp_path):
    from textual.widgets import OptionList

    def write_run(name, last=None):
        folder = tmp_path / name
        folder.mkdir(exist_ok=True)
        events = [] if last is None else [START, last]
        (folder / "events.jsonl").write_text(
            "".join(json.dumps(e) + "\n" for e in events)
        )

    first = "a first text with a long name 東京"
    second = "b next text with a long name Αθήνα"
    write_run(first, log(1, "round 1: best has 3 failing; 10 tries over w"))
    write_run(second)
    app = watch.make_app(tmp_path, every=60)

    async def go():
        async with app.run_test(size=(38, 14)) as pilot:
            await pilot.pause()
            assert app.follow and app.selected == first
            assert app.query_one(OptionList).max_scroll_x == 0
            await pilot.press("down")
            assert not app.follow and app.selected == second
            await pilot.press("f")
            assert app.follow and app.selected == first
            write_run(
                first, {"t": 2, "kind": "run_end", "outcome": "PASS", "success": True}
            )
            write_run(second, log(1, "Scoring the input"))
            app.refresh_data()
            await pilot.pause()
            assert app.follow and app.selected == second

    asyncio.run(go())


def test_details_keep_pending_scores_and_full_finished_diagnostics_readable():
    from io import StringIO

    from rich.console import Console

    import observe

    domain = "someone@example.org"
    cause = "The final cause was a missing score"
    reason = "Run could not finish. " + "The writer timed out. " * 30 + cause

    def render(events, finished=False):
        out = StringIO()
        console = Console(width=38, file=out, color_system=None)
        summary = observe.summarize(events, finished=finished)
        console.print(
            watch.detail(
                "Café 東京", summary, watch.live(events, now=1004, finished=finished)
            )
        )
        return " ".join(out.getvalue().split())

    pending = render([START])
    assert "Scores will appear when the judge checks the text." in pending
    assert "31 of 31" not in pending
    assert "The run verdict is pending." in pending
    actual = render(
        [
            START,
            log(1, f"Provider rejected {domain}"),
            {
                "t": 4,
                "kind": "run_end",
                "status": "error",
                "outcome_code": "INCOMPLETE",
                "outcome": reason,
                "success": False,
            },
        ]
    )
    assert all(
        phrase in actual
        for phrase in ("Run error", "Outcome INCOMPLETE", cause, domain)
    ), actual

    legacy = render([START, log(4, "PASS. This older run completed.")], finished=True)
    assert "Passed final validation" in legacy and "Outcome PASS" in legacy
