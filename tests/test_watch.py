import asyncio
import json

import watch


def log(t, msg, ts=None):
    return {"t": t, "kind": "log", "msg": msg, **({"ts": ts} if ts is not None else {})}


START = {"t": 0.0, "ts": 1000.0, "kind": "run_start", "patience": 4, "parameters": 31, "units": [{"key": "u0", "name": ""}]}


def test_a_text_without_events_is_queued():
    assert watch.live([])["phase"] == "queued"


def test_round_progress_counts_the_current_rounds_finished_tries():
    events = [START, log(1, "round 2: best has 3 failing; 10 tries over w"),
              {"t": 2, "kind": "try", "iteration": 2}, {"t": 3, "kind": "try", "iteration": 2},
              {"t": 3, "kind": "try", "iteration": 1}]
    lv = watch.live(events, now=1003)
    assert (lv["phase"], lv["round"], lv["planned"], lv["finished"]) == ("round", 2, 10, 2)


def test_a_rate_limit_wait_counts_down_from_its_wall_clock_start():
    events = [START, log(5, "round 1: best has 3 failing; 10 tries over w"), log(9, "waiting 50s before the next round", ts=1009)]
    lv = watch.live(events, now=1029)
    assert lv["phase"] == "waiting" and lv["wait_total"] == 50 and lv["wait_left"] == 30


def test_patience_per_unit_and_the_finished_state():
    events = [START, log(5, "  part 1: nothing beat the best (2/4)"), log(6, "  part 2: new best from w [voice]: 3 -> 1 failing"),
              {"t": 7, "kind": "run_end", "outcome": "STOPPED"}]
    lv = watch.live(events, now=2000)
    assert lv["stalls"] == {"part 1": (2, 4), "part 2": (0, 4)} and lv["phase"] == "done" and lv["elapsed"] == 7


def test_the_app_lists_every_text_and_follows_the_running_one(tmp_path):
    (tmp_path / "a-done").mkdir()
    (tmp_path / "a-done" / "events.jsonl").write_text(
        "".join(json.dumps(e) + "\n" for e in [START, {"t": 1, "kind": "run_end", "outcome": "PASS", "success": True}]))
    (tmp_path / "a-done" / "report.md").write_text("")
    (tmp_path / "b-running").mkdir()
    (tmp_path / "b-running" / "events.jsonl").write_text(
        "".join(json.dumps(e) + "\n" for e in [START, log(1, "round 1: best has 3 failing; 10 tries over w")]))
    (tmp_path / "c-queued").mkdir()
    app = watch.make_app(tmp_path, every=60)

    async def go():
        async with app.run_test(size=(100, 30)) as pilot:
            await pilot.pause(0.3)
            return app.selected, [lv["phase"] for _, _, lv in app.data]

    selected, phases = asyncio.run(go())
    assert selected == "b-running" and phases == ["done", "round", "queued"]
