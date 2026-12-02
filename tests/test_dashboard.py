"""The run dashboard: live writer lanes, word diffs of the text, the latest edit's glow, and the run-screen keys that drive them."""
import asyncio
import io
import json
from types import SimpleNamespace

import pytest
from rich.console import Console

import engine
import tui
from battery import BATTERY
from state import Cand, RunState
from test_app import EDITED, SOURCE, Scorer, drive, keys, settle  # noqa: F401  (keys is an autouse fixture)

NOW = 1_800_000_000.0
SRC = "In today's landscape, our robust platform seamlessly empowers teams. Moreover, it leverages AI."
PREV = "Our robust platform helps teams. Moreover, it uses AI."
BEST = "Our platform helps teams. It uses AI."
WRITERS = ["openrouter:deepseek/deepseek-v4-flash", "groq:openai/gpt-oss-20b", "openrouter:qwen/qwen3.7-flash"]


def mid_run(changed_ago: float = 2.0) -> RunState:
    st = RunState(cfg={"writers": WRITERS, "jev_model": "typesafe/jev-1.14", "budget": 1.0, "copies": {}})
    st.started, st.status, st.iteration, st.phase = NOW - 100, "running", 4, "round 4: 9 tries"
    st.source_text, st.text, st.prev_text, st.changed_at = SRC, BEST, PREV, NOW - changed_ago
    st.change = "Cut the stacked buzzwords in the opener."
    st.win = dict(model=WRITERS[0], label="cut filler", unit="", before=8, after=6)
    floor = {p.id: tui.thr_of(st, p) for p in BATTERY}
    st.prev_scores = {pid: f - 0.1 for pid, f in floor.items()}
    st.scores = {pid: min(1.0, f + 0.05) for pid, f in floor.items()}
    st.baseline = dict(st.prev_scores)
    st.init_models(WRITERS)
    st.rounds = [{"iteration": i, "n_fail": n} for i, n in enumerate((14, 11, 8, 6))]
    for k, status in enumerate(["generating", "scored", "faithful?", "rejected", "scoring", "scored", "checking", "error", "queued"]):
        c = Cand(k=k, focus="", model=WRITERS[k % 3], label="cut filler")
        if status != "queued":
            c.started = NOW - 5 - k
        for step in ("generating", "checking", "faithful?") if status == "rejected" else ():
            c.status = step
        c.status = status
        if status == "generating":
            c.raw = '{"text": "Our platform helps teams. It is not just a too'
        if status in ("scored", "faithful?", "scoring", "checking", "rejected"):
            c.text, c.change = BEST.replace("helps", "lets"), "Swapped a verb."
        if status == "scored":
            c.n_fail, c.mean = 4, 0.82
        if status in ("rejected", "error"):
            c.reason, c.ended = "meaning changed", NOW - 1
        st.cands.append(c)
    return st


def screen(st: RunState, width: int = 180, height: int = 50, now: float = NOW) -> str:
    con = Console(width=width, height=height, file=io.StringIO(), color_system=None, legacy_windows=False)
    with con.capture() as cap:
        con.print(tui.render(st, width, height, now=now))
    return cap.get()


# ------------------------------------------------------------------------------ the text panel
@pytest.mark.parametrize("size", [(180, 50), (110, 34)])
def test_the_writers_explanation_of_the_new_best_is_on_screen(size):
    assert "Cut the stacked buzzwords in the opener." in screen(mid_run(), *size)


def test_word_diff_matches_words_not_whitespace():
    assert tui.diff_counts("a robust b", "a b c") == (1, 1)
    assert tui.diff_text("a b c", "a c").plain == "a b c"
    assert tui.edited_share("one two three four", "one two three four") == 0


def test_diff_text_strikes_cut_words_and_marks_new_ones():
    t = tui.diff_text(SRC, BEST, mode="source")
    struck = "".join(t.plain[s.start:s.end] for s in t.spans if getattr(s.style, "strike", False))
    assert "seamlessly" in struck and "leverages" in struck
    inserted = "".join(t.plain[s.start:s.end] for s in t.spans if tui.INSERTED in str(s.style))
    assert "helps" in inserted and "uses" in inserted
    clean = tui.diff_text(SRC, BEST, mode="clean")
    assert clean.plain == BEST


def test_the_latest_edit_glows_then_fades():
    def glowing(age):
        t = tui.diff_text(SRC, BEST, prev=PREV, age=age, mode="source")
        return {t.plain[s.start:s.end] for s in t.spans if getattr(s.style, "bgcolor", None) is not None}

    assert glowing(1.0) == {"It"}  # PREV -> BEST wrote only "It"; "uses" was already there
    assert glowing(tui.GLOW_S + 1) == set()
    assert tui.glow(1.0) > tui.glow(tui.GLOW_S / 2) > 0


def test_without_animation_the_glow_holds_then_ends(monkeypatch):
    monkeypatch.setattr(tui, "ANIMATE", False)
    assert tui.glow(0.5) == tui.glow(tui.GLOW_S - 0.5) == 1.0
    assert tui.glow(tui.GLOW_S) == 0.0


def test_latest_view_diffs_against_the_text_before_the_win():
    st = mid_run()
    st.diff_mode = "latest"
    out = screen(st)
    assert "the latest winning edit" in out
    assert "Moreover," in out and "In today's" not in out  # against PREV, not the source


def test_latest_view_before_any_win_says_so():
    st = mid_run()
    st.prev_text, st.changed_at, st.diff_mode = "", None, "latest"
    assert "no new best yet" in screen(st)


# ------------------------------------------------------------------------------ writer lanes
def test_partial_text_decodes_a_reply_still_arriving():
    assert tui.partial_text('{"text": "Our pla') == "Our pla"
    assert tui.partial_text('{"text": "a\\nb \\"q\\" \\u00e9", "change": "x"}') == 'a\nb "q" é'
    assert tui.partial_text('{"text": "cut mid escape \\') == "cut mid escape "
    assert tui.partial_text('{"text": "half a code \\u00') == "half a code "
    assert tui.partial_text("thinking out loud") == ""


def test_every_try_of_the_round_has_a_lane_with_its_step_time_and_live_words():
    out = screen(mid_run())
    assert "writers at work" in out and "more ·" not in out  # all nine lanes fit at 180x50
    assert "It is not just a too▌" in out  # the streaming writer's newest words, with a cursor
    assert "Jev: same meaning?" in out and "checking the content gates" in out
    assert "waiting for a writer slot" in out and "✘ meaning changed" in out
    assert "5.0s" in out  # the streaming try has run for five seconds


def test_a_rejected_try_shows_the_step_it_failed_at():
    st = mid_run()
    rejected = st.cands[3]
    assert rejected.reached == "faithful?"
    plain = tui.stepper(rejected, NOW).plain
    assert plain.index("✘") == plain.index("━━ ━━ ") + len("━━ ━━ ")  # write and gates done, failed at meaning


def test_a_try_cut_by_a_stop_is_shown_as_dropped():
    st = mid_run()
    st.cands[0].ended = NOW - 1
    assert "dropped when the run stopped" in screen(st)


def test_compact_layout_keeps_the_writer_lanes():
    out = screen(mid_run(), 110, 34)
    assert "writers at work" in out and "Jev: same meaning?" in out


def test_spotlight_shows_a_try_live_and_then_as_a_diff():
    st = mid_run()
    st.spotlight = 0
    out = screen(st)
    assert "try 1 · deepseek-v4-flash" in out and "writing live" in out and "It is not just a too" in out
    st.spotlight = 1
    out = screen(st)
    assert "try 2" in out and "vs the text it started from" in out and "Swapped a verb." in out


def test_a_model_id_with_markup_characters_is_shown_literally():
    st = mid_run()
    st.cands[0].model = "openrouter:odd/x[red]y"
    st.spotlight = 0
    assert "try 1 · x[red]y" in screen(st)


def test_writers_table_shows_each_writers_tries_this_round():
    st = mid_run()
    marks = tui.round_strip(st, WRITERS[1], NOW).plain  # tries 2, 5, 8: scored, scoring, error
    assert marks[0] == "●" and marks[2] == "!"


def test_funnel_counts_a_step_only_once_a_try_has_passed_it():
    st = mid_run()
    st.cands = [Cand(k=k, focus="", status="generating", model=WRITERS[0]) for k in range(2)]
    st.funnel = dict(tries=2)
    con = Console(width=60, file=io.StringIO(), color_system=None)
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    text = cap.get()
    for label in ("written", "passed content gates", "same meaning (Jev)"):
        line = next(x for x in text.splitlines() if label in x)
        assert line.rstrip(" │").split()[-2:] == ["0", "0%"], line
    for c in st.cands:  # a stop drops both mid-write: they still never passed a step
        c.ended = NOW
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    line = next(x for x in cap.get().splitlines() if "written" in x)
    assert line.rstrip(" │").split()[-2:] == ["0", "0%"], line
    assert "0 writing" in screen(st) and tui.round_strip(st, WRITERS[0], NOW).plain == "––"
    st.funnel = dict(tries=4, semantic=1, faithful=1, scored=2)
    st.cands = []
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    line = next(x for x in cap.get().splitlines() if "same meaning" in x)
    assert line.rstrip(" │").split()[-2:] == ["2", "50%"], line
    assert "2 changed the meaning" in cap.get()


# ------------------------------------------------------------------------------ the whole text
def test_header_draws_the_trajectory_and_announces_a_new_best():
    out = screen(mid_run())
    assert "14→6" in out and "of the input edited" in out
    assert "NEW BEST" in out and "8 → 6 failing" in out
    later = screen(mid_run(changed_ago=tui.BANNER_S + 1))
    assert "NEW BEST" not in later and "round 4: 9 tries" in later


def test_parameters_flipped_by_the_new_best_are_marked():
    out = screen(mid_run())
    assert "★" in out and "★ passed / ▼ broke with the latest best" in out


def test_unit_cards_show_what_each_part_is_doing():
    st = mid_run()
    st.units = [dict(key=f"u{i}", name=f"¶{i + 1}", text=BEST, source=SRC, scores=st.scores, n_fail=0, mean=0.9, done=False, passed=False, why="",
                     stagnant=0, wins=1, words=7, history=[[3, .8], [0, .9]], confirmed=False, archive=[], prev_text=PREV if i == 0 else "",
                     changed_at=NOW - 1 if i == 0 else None) for i in range(2)]
    for c in st.cands:
        c.unit = "¶1"
    out = screen(st)
    assert "writing on it" in out and "improved" in out and "edited" in out


def test_every_unit_card_keeps_its_status_when_a_part_improves():
    st = mid_run()
    st.units = [dict(key=f"u{i}", name=f"part {i + 1}", text=BEST, source=SRC, scores=st.scores, n_fail=1, mean=0.9, done=False, passed=False,
                     why="", stagnant=1, wins=i, words=7, history=[[3, .8], [1, .9]], confirmed=False, archive=[], prev_text=PREV if i == 2 else "",
                     changed_at=NOW - 1 if i == 2 else None) for i in range(9)]
    for c in st.cands:
        c.unit = "part 3"
    out = screen(st)
    assert out.count("searching · stale 1/") == 6  # all six cards on screen keep their status line, the improved one included
    assert "✎ improved" in out


def test_spinners_hold_still_without_animation(monkeypatch):
    monkeypatch.setattr(tui, "ANIMATE", False)
    assert {tui.spin(NOW + n / 10) for n in range(10)} == {"•"}
    assert tui.spin(NOW) == tui.spin(NOW + 0.35)


# ------------------------------------------------------------------------------ the engine feeds it
class StreamingWriter:
    pricing = engine.Pricing("tokens", 1.0, 2.0)

    def __init__(self):
        self.partial_seen: list[str] = []

    async def rewrite(self, prompt, temperature):
        sink = engine.STREAM_SINK.get()
        reply = json.dumps({"text": EDITED, "change": "Plainer wording."})
        for i in range(0, len(reply), 9):
            sink(reply[i:i + 9])
            await asyncio.sleep(0)
        return EDITED, "Plainer wording.", 0.001


def test_engine_streams_each_try_into_its_lane_and_records_the_win():
    st = RunState(cfg={}, source_text=SOURCE)
    cfg = engine.Config(k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0)
    asyncio.run(engine.run(cfg, st, Scorer(), StreamingWriter(), SOURCE))
    c = st.cands[0]
    assert tui.partial_text(c.raw) == EDITED
    assert c.status == "scored" and c.reached == "scoring"
    assert c.started is not None and c.ended is not None and c.ended >= c.started
    assert st.prev_text == SOURCE and st.changed_at is not None
    assert st.win["before"] > st.win["after"] and st.win["label"]
    assert st.units[0]["prev_text"] == SOURCE and st.units[0]["changed_at"] == pytest.approx(st.changed_at, abs=5)
    assert c.base == SOURCE and st.text == EDITED  # the winning try is now the best, yet its lane still counts what it changed
    out = screen(st)
    assert "+2 −2" in out and "★ new best" in out


def test_chat_generator_hands_out_partial_text_before_the_reply_ends(monkeypatch):
    import openai

    reply = json.dumps({"text": "Short plain text.", "change": "Cut filler."})
    pieces = [reply[i:i + 6] for i in range(0, len(reply), 6)]
    seen_mid_stream: list[str] = []
    c = Cand(k=0, focus="")

    async def create(**kw):
        async def chunks():
            for n, piece in enumerate(pieces):
                if n == 4:
                    seen_mid_stream.append(tui.partial_text(c.raw))
                yield SimpleNamespace(usage=None, choices=[SimpleNamespace(delta=SimpleNamespace(content=piece))])
        return chunks()

    client = SimpleNamespace(chat=SimpleNamespace(completions=SimpleNamespace(create=create)))
    monkeypatch.setattr(openai, "AsyncOpenAI", lambda **kw: client)
    writer = engine.ChatGenerator("offline", "offline", pricing=engine.Pricing("flat"))
    text, change, cost = asyncio.run(engine._streamed(c, writer.rewrite("prompt", 0.2)))
    assert text == "Short plain text." and change == "Cut filler."
    assert seen_mid_stream and seen_mid_stream[0] and "Short plain text.".startswith(seen_mid_stream[0])
    assert seen_mid_stream[0] != "Short plain text."  # observed before the reply was complete
    assert engine.STREAM_SINK.get() is None  # the sink is reset after the call


# ------------------------------------------------------------------------------ run-screen keys
def test_run_screen_keys_change_the_view_and_spotlight_tries(tmp_path):
    async def scenario(app, pilot, calls):
        app.screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot, 1.5)
        st = app.last_run.state
        assert st.diff_mode == "source"
        await pilot.press("v")
        assert st.diff_mode == "latest"
        await pilot.press("v", "v")
        assert st.diff_mode == "source"
        await pilot.press("right")
        assert st.spotlight == 0
        await pilot.pause(0.3)
        assert "try&#160;1" in app.export_screenshot()
        await pilot.press("right")  # one try in this round: past the end returns to the best text
        assert st.spotlight is None
        await pilot.press("left")
        assert st.spotlight == 0
        await pilot.press("0")
        assert st.spotlight is None

    drive(scenario, tmp_path)


class SlowWriter:
    pricing = engine.Pricing("tokens", 1.0, 2.0)

    async def rewrite(self, prompt, temperature):
        sink = engine.STREAM_SINK.get()
        reply = json.dumps({"text": EDITED + " Each word arrives slowly.", "change": "Plainer wording."})
        for i in range(0, len(reply), 4):
            sink(reply[i:i + 4])
            await asyncio.sleep(0.1)
        return EDITED, "Plainer wording.", 0.001


def test_the_running_app_shows_a_writers_words_while_it_streams(tmp_path):
    import threading

    from runner import Run

    def launch(text, settings, out_dir):
        st = RunState(cfg={"writers": [m.spec for m in settings.team], "jev_model": settings.judge, "budget": None}, source_text=text)

        def work():
            cfg = engine.Config(k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0)
            asyncio.run(engine.run(cfg, st, Scorer(), {m.spec: SlowWriter() for m in settings.team}, text))

        thread = threading.Thread(target=work, daemon=True)
        thread.start()
        return Run(st, thread, {}, tmp_path, text)

    async def scenario(app, pilot, calls):
        app.launcher = launch
        app.screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot, 1.5)
        # The lane shows a long run of the newest words. The screen may lag the stream by a refresh, so any
        # 26-character run counts, and a loaded machine gets a few more refreshes before the check fails.
        for _ in range(10):
            st = app.last_run.state
            assert st.cands and st.cands[0].status == "generating"  # still streaming
            live = " ".join(tui.partial_text(st.cands[0].raw).split())
            first = app.export_screenshot().replace("&#160;", " ")
            if "▌" in first and any(live[i:i + 26] in first for i in range(len(live) - 25)):
                break
            await settle(pilot, 0.25)
        assert "▌" in first and any(live[i:i + 26] in first for i in range(len(live) - 25))
        await settle(pilot, 1.0)
        later = app.export_screenshot().replace("&#160;", " ")
        assert tui.partial_text(st.cands[0].raw) != "" and later != first  # the 5 Hz refresh moved the lane on
        app.last_run.state.abort_requested = True

    drive(scenario, tmp_path)
