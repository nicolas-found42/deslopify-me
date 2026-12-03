"""The run dashboard: live writer lanes, word diffs of the text, the latest edit's glow, and the run-screen keys that drive them."""

import asyncio
import io
import json
from collections import Counter
from types import SimpleNamespace

import pytest
from rich.color import Color
from rich.console import Console

import engine
from policy.battery import BATTERY
from state import Cand, RunState
from tests.support.app import EDITED, SOURCE, Scorer, drive, settle
from ui import tui

pytestmark = pytest.mark.usefixtures("keys")

NOW = 1_800_000_000.0
SRC = "In today's landscape, our robust platform seamlessly empowers teams. Moreover, it leverages AI."
PREV = "Our robust platform helps teams. Moreover, it uses AI."
BEST = "Our platform helps teams. It uses AI."
WRITERS = [
    "openrouter:deepseek/deepseek-v4-flash",
    "groq:openai/gpt-oss-20b",
    "openrouter:qwen/qwen3.7-flash",
]


def mid_run(changed_ago: float = 2.0) -> RunState:
    st = RunState(
        cfg={
            "writers": WRITERS,
            "jev_model": "typesafe/jev-1.14",
            "budget": 1.0,
            "copies": {},
        }
    )
    st.started, st.status, st.iteration, st.phase = (
        NOW - 100,
        "running",
        4,
        "round 4: 9 tries",
    )
    st.source_text, st.text, st.prev_text, st.changed_at = (
        SRC,
        BEST,
        PREV,
        NOW - changed_ago,
    )
    st.change = "Cut the stacked buzzwords in the opener."
    st.win = dict(model=WRITERS[0], label="cut filler", unit="", before=8, after=6)
    floor = {p.id: tui.thr_of(st, p) for p in BATTERY}
    st.prev_scores = {pid: f - 0.1 for pid, f in floor.items()}
    st.scores = {pid: min(1.0, f + 0.05) for pid, f in floor.items()}
    st.baseline = dict(st.prev_scores)
    st.init_models(WRITERS)
    st.rounds = [{"iteration": i, "n_fail": n} for i, n in enumerate((14, 11, 8, 6))]
    for k, status in enumerate(
        [
            "generating",
            "scored",
            "faithful?",
            "rejected",
            "scoring",
            "scored",
            "checking",
            "error",
            "queued",
        ]
    ):
        c = Cand(k=k, focus="", model=WRITERS[k % 3], label="cut filler")
        if status != "queued":
            c.started = NOW - 5 - k
        for step in (
            ("generating", "checking", "faithful?") if status == "rejected" else ()
        ):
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
    con = Console(
        width=width,
        height=height,
        file=io.StringIO(),
        color_system=None,
        legacy_windows=False,
    )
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
    struck = "".join(
        t.plain[s.start : s.end] for s in t.spans if getattr(s.style, "strike", False)
    )
    assert "seamlessly" in struck and "leverages" in struck
    inserted = "".join(
        t.plain[s.start : s.end]
        for s in t.spans
        if getattr(s.style, "underline", False)
    )
    assert "helps" in inserted and "uses" in inserted
    clean = tui.diff_text(SRC, BEST, mode="clean")
    assert clean.plain == BEST and not clean.spans


def test_draft_at_wide_width_keeps_a_short_line_measure_and_unchanged_prose():
    st = mid_run()
    st.diff_mode = "clean"
    phrase = "One sentence should flow into another so people can read the draft."
    st.text = " ".join([phrase] * 4)
    con = Console(width=200, color_system="truecolor", file=io.StringIO())
    rows = []
    for line in con.render_lines(tui.message_panel(st, 200, now=NOW), pad=False):
        prose = "".join(
            segment.text
            for segment in line
            if segment.style and segment.style.color == Color.parse("white")
        )
        if prose and "Best text" not in prose and st.change not in prose:
            rows.append(prose.strip())
    assert len(rows) >= 4
    assert all(len(row) <= tui.READING_WIDTH for row in rows)
    assert " ".join(" ".join(rows).split()) == st.text


def test_without_animation_the_glow_holds_then_ends(monkeypatch):
    monkeypatch.setattr(tui, "ANIMATE", False)
    assert tui.glow(0.5) == tui.glow(tui.GLOW_S - 0.5) == 1.0
    assert tui.glow(tui.GLOW_S) == 0.0


def test_latest_view_diffs_against_the_text_before_the_win():
    st = mid_run()
    st.diff_mode = "latest"
    out = screen(st)
    assert "Latest edit" in out
    assert (
        "Moreover," in out and "In today's" not in out
    )  # against PREV, not the source


def test_latest_view_before_any_win_says_so():
    st = mid_run()
    st.prev_text, st.changed_at, st.diff_mode = "", None, "latest"
    assert "There is no new best text yet." in screen(st)


def test_comparison_explains_visible_marks_and_offers_the_best_text():
    st = mid_run()
    con = Console(width=48, color_system="truecolor")
    lines = con.render_lines(tui.message_panel(st, 48, now=NOW), pad=False)
    segments = [seg for line in lines for seg in line]
    assert any("underlined" in seg.text and seg.style.underline for seg in segments)
    assert any("crossed out" in seg.text and seg.style.strike for seg in segments)
    highlighted = " ".join(
        seg.text.strip() for seg in segments if seg.style and seg.style.bgcolor
    )
    assert "latest edit" in highlighted
    assert any(
        seg.text == "t Read best text"
        and seg.style.meta["@click"] == "screen.best_text"
        for seg in segments
    )
    diff = tui.diff_text("old words", "entirely new", fresh_from="old words")
    space = diff.plain.index("entirely new") + len("entirely")
    assert any(
        span.start <= space < span.end and span.style == tui.RECENT_WORD
        for span in diff.spans
    )


# ------------------------------------------------------------------------------ writer lanes
def test_partial_text_decodes_a_reply_still_arriving():
    assert tui.partial_text('{"text": "Our pla') == "Our pla"
    assert (
        tui.partial_text('{"text": "a\\nb \\"q\\" \\u00e9", "change": "x"}')
        == 'a\nb "q" é'
    )
    assert tui.partial_text('{"text": "cut mid escape \\') == "cut mid escape "
    assert tui.partial_text('{"text": "half a code \\u00') == "half a code "
    assert tui.partial_text("thinking out loud") == ""


def test_every_try_of_the_round_has_a_lane_with_its_step_time_and_live_words():
    out = screen(mid_run())
    assert (
        "Writers at work" in out and "more ·" not in out
    )  # all nine lanes fit at 180x50
    assert (
        "It is not just a too▌" in out
    )  # the streaming writer's newest words, with a cursor
    assert "Writing · 10 words so far" in out
    assert "Checking the meaning" in out and "Checking content gates" in out
    assert (
        "Waiting to start" in out
        and "Rejected during the meaning audit · meaning changed" in out
    )
    assert "5.0s" in out  # the streaming try has run for five seconds


def test_a_rejected_try_shows_the_step_it_failed_at():
    st = mid_run()
    rejected = st.cands[3]
    assert rejected.reached == "faithful?"
    assert (
        tui._outcome(st, rejected).plain
        == "Rejected during the meaning audit · meaning changed"
    )


def test_a_try_cut_by_a_stop_is_shown_as_dropped():
    st = mid_run()
    st.cands[0].ended = NOW - 1
    assert "Stopped before it could finish" in screen(st)


def test_compact_layout_keeps_the_writer_lanes():
    out = screen(mid_run(), 110, 34)
    assert "Writers at work" in out and "Checking the meaning" in out


def test_spotlight_shows_a_try_live_and_then_as_a_diff():
    st = mid_run()
    st.spotlight = 0
    out = screen(st)
    assert (
        "try 1 · deepseek-v4-flash · round 4" in out
        and "Writing" in out
        and "It is not just a too" in out
    )
    st.spotlight = 1
    out = screen(st)
    assert (
        "try 2" in out
        and "Changes from the text this try used" in out
        and "Swapped a verb." in out
    )


def test_try_detail_shows_the_status_before_the_proposed_text():
    st = mid_run()
    st.spotlight = 3
    c = st.cands[st.spotlight]
    c.reason = "The dates changed."
    c.text = "This is the proposed text. " * 20
    con = Console(width=48, color_system=None)
    lines = con.render_lines(tui.message_panel(st, 48, now=NOW), pad=False)
    detail = " ".join("".join(seg.text for seg in line).strip("│ ") for line in lines)
    assert detail.index("The dates changed.") < detail.index(
        "This is the proposed text."
    )
    st.spotlight = 8
    queued = con.render_lines(tui.message_panel(st, 48, now=NOW), pad=False)
    detail = "\n".join("".join(seg.text for seg in line) for line in queued)
    assert "Waiting to start" in detail and "Writing" not in detail


def test_a_model_id_with_markup_characters_is_shown_literally():
    st = mid_run()
    st.cands[0].model = "openrouter:odd/x[red]y"
    st.spotlight = 0
    assert "try 1 · x[red]y" in screen(st)


def test_writer_statistics_names_each_writers_try_statuses_this_round():
    st = mid_run()
    con = Console(width=100, file=io.StringIO(), color_system=None)
    with con.capture() as cap:
        con.print(tui.writers_panel(st))
    assert "This round · Scored 1 · Scoring parameters 1 · Error 1" in cap.get()


def test_funnel_counts_a_step_only_once_a_try_has_passed_it():
    st = mid_run()
    st.cands = [
        Cand(k=k, focus="", status="generating", model=WRITERS[0]) for k in range(2)
    ]
    st.funnel = dict(planned=2, tries=2)
    con = Console(width=60, file=io.StringIO(), color_system=None)
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    text = cap.get()
    for label in ("Edits prepared", "Passed content gates", "Passed meaning audit"):
        line = next(x for x in text.splitlines() if label in x)
        assert line.rstrip(" │").endswith("0 of 2") and "·" in line, line
    for c in st.cands:  # a stop drops both mid-write: they still never passed a step
        c.ended = NOW
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    line = next(x for x in cap.get().splitlines() if "Edits prepared" in x)
    assert line.rstrip(" │").endswith("0 of 2"), line
    assert "0 active" in screen(st)
    with con.capture() as cap:
        con.print(tui._activity_statuses(st))
    assert "2 stopped · tries 1–2" in cap.get()
    st.funnel = dict(
        planned=4, tries=4, meaning_passed=2, semantic=1, faithful=1, scored=2
    )
    st.cands = []
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    line = next(x for x in cap.get().splitlines() if "Passed meaning audit" in x)
    assert line.rstrip(" │").endswith("2 of 4") and "━" in line and "·" in line, line
    assert (
        "1 failed the meaning audit" in cap.get()
        and "1 scored below the meaning floor" in cap.get()
    )
    del st.funnel["planned"], st.funnel["meaning_passed"]
    with con.capture() as cap:
        con.print(tui.funnel_panel(st, 60))
    line = next(x for x in cap.get().splitlines() if "Passed meaning audit" in x)
    assert line.rstrip(" │").endswith("Unknown")


# ------------------------------------------------------------------------------ the whole text
def test_header_draws_the_trajectory_and_announces_a_new_best():
    st = mid_run()
    out = screen(st)
    assert "New best text." in out
    assert "8 to 6 parameters below their floors" in out
    assert "9 tries this round" in out
    assert "Elapsed 01:40" in out and "Spent $0.000" in out and "Budget $1.00" in out
    console = Console(width=90, file=io.StringIO(), color_system=None)
    with console.capture() as cap:
        console.print(tui.header(st, NOW, 90))
    detail = cap.get()
    assert "First round 14. Latest round 6." in detail
    assert "New best text from deepseek-v4-flash" in detail
    assert "of the input edited" in detail
    assert (
        "Each try asks one writer for an edit. One batch of tries is a round." in detail
    )
    later = screen(mid_run(changed_ago=tui.BANNER_S + 1))
    assert "New best text." not in later and "9 tries this round" in later


@pytest.mark.parametrize("width,height", [(48, 20), (160, 48)])
@pytest.mark.parametrize(
    "status,code,label,explanation",
    [
        ("done", "PASS", "Run finished", "The document passed final validation."),
        ("stopped", "FAIL", "Run stopped", "Final validation found a problem."),
        (
            "error",
            "INCOMPLETE",
            "Run ended with an error",
            "Final validation could not confirm a pass.",
        ),
        (
            "done",
            "NO_EDITABLE_CONTENT",
            "Run finished",
            "All content was protected. The text stayed the same.",
        ),
    ],
)
def test_run_summary_explains_final_outcome_separately_from_status(
    width, height, status, code, label, explanation
):
    st = mid_run()
    st.status, st.outcome_code, st.finished_at = status, code, NOW
    st.success = code == "PASS"
    overview = " ".join(screen(st, width, height).split())
    assert label in overview and explanation in overview
    assert "New best text" not in overview


@pytest.mark.parametrize("width,height", [(48, 20), (160, 48)])
def test_run_summary_explains_startup_and_both_stop_requests(width, height):
    st = RunState(cfg={}, started=NOW)
    assert "Writers propose edits." in " ".join(screen(st, width, height).split())
    st.status, st.stop_requested = "running", True
    assert "Stopping after this round" in screen(st, width, height)
    st.abort_requested = True
    assert "Stopping now" in screen(st, width, height)


def test_run_summary_counts_writer_copies_and_keeps_distinct_names():
    alpha, beta = "openrouter:alpha/shared", "openrouter:beta/shared"
    st = RunState(cfg={"writers": [alpha, beta], "copies": {alpha: 2}}, started=NOW)
    overview = screen(st, 78, 25)
    assert "3 writers" in overview
    console = Console(width=90, file=io.StringIO(), color_system=None)
    with console.capture() as cap:
        console.print(tui.header(st, NOW, 90))
    detail = cap.get()
    assert f"{alpha} ×2" in detail and beta in detail


def test_parameters_flipped_by_the_new_best_are_marked():
    out = screen(mid_run())
    assert "Now passes" in out and "Change is from the previous best text." in out


def test_unit_cards_show_what_each_part_is_doing():
    st = mid_run()
    st.units = [
        dict(
            key=f"u{i}",
            name=f"¶{i + 1}",
            text=BEST,
            source=SRC,
            scores=st.scores,
            n_fail=0,
            mean=0.9,
            done=False,
            passed=False,
            why="",
            stagnant=0,
            wins=1,
            words=7,
            history=[[3, 0.8], [0, 0.9]],
            confirmed=False,
            archive=[],
            prev_text=PREV if i == 0 else "",
            changed_at=NOW - 1 if i == 0 else None,
        )
        for i in range(2)
    ]
    for c in st.cands:
        c.unit = "¶1"
    out = screen(st)
    assert "active tries" in out and "Just improved" in out and "edited" in out


def test_every_unit_card_keeps_its_status_when_a_part_improves():
    st = mid_run()
    st.units = [
        dict(
            key=f"u{i}",
            name=f"part {i + 1}",
            text=BEST,
            source=SRC,
            scores=st.scores,
            n_fail=1,
            mean=0.9,
            done=False,
            passed=False,
            why="",
            stagnant=1,
            wins=i,
            words=7,
            history=[[3, 0.8], [1, 0.9]],
            confirmed=False,
            archive=[],
            prev_text=PREV if i == 2 else "",
            changed_at=NOW - 1 if i == 2 else None,
        )
        for i in range(9)
    ]
    for c in st.cands:
        c.unit = "part 3"
    out = screen(st)
    assert out.count("Searching") == len(st.units)
    assert "Just improved" in out


def test_part_previews_grow_into_spare_rows_without_displacing_details():
    st = mid_run()
    st.units = [
        dict(
            name=f"part {i}",
            text=(BEST + " ") * 9 + f"Part {i} ending.",
            source=SRC,
            scores=st.scores,
            mean=0.8,
            wins=1,
            words=65,
            stagnant=0,
            n_fail=0,
        )
        for i in (1, 2)
    ]
    short = screen(st, 180, 30)
    tall = screen(st, 180, 100)
    assert "Part 2 ending." not in short
    assert "Part 2 ending." in tall
    assert tui.SECTIONS["funnel"] in tall and len(tall.splitlines()) <= 100


def test_short_overview_uses_current_scores_and_latest_ended_try():
    st = mid_run()
    st.cands = [
        Cand(
            k=1,
            model=WRITERS[0],
            focus="",
            status="error",
            reason="new timeout",
            ended=NOW,
        ),
        Cand(
            k=7,
            model=WRITERS[1],
            focus="",
            status="rejected",
            reason="older rejection",
            ended=NOW - 2,
        ),
    ]
    st.logq.append((1, "earlier round: missing the budget", "yellow"))
    worst = BATTERY[0]
    st.scores[worst.id] = 0.01
    out = screen(st, 58, 11).splitlines()[:11]
    overview = " ".join(" ".join(out).split())
    assert f"{tui.parameter_name(worst)} · score 0.01 (floor" in overview
    assert "Error in try 2 new timeout" in overview
    st.scores.clear()
    st.cands.clear()
    out = screen(st, 58, 11).splitlines()[:11]
    assert any("Waiting for scores" in line for line in out)
    assert all("floor" not in line and "new timeout" not in line for line in out)


def test_first_screen_at_high_zoom_keeps_draft_ends_and_the_recent_review():
    st = mid_run()
    st.text = (
        "The first buses arrive at dawn. "
        + "Several stops follow. " * 18
        + "The last bus leaves at dusk."
    )
    worst = BATTERY[0]
    st.scores[worst.id] = 0.03
    st.cands = [
        Cand(k=2, focus="", status="error", reason="writer timed out", ended=NOW - 6),
        Cand(k=3, focus="", status="rejected", reason="later rejection", ended=NOW),
    ]
    st.funnel = dict(planned=15, meaning_passed=12, tries=15, errors=1, faithful=2)
    review = "try 4 model part 2 needs semantic review: the edit loses which bus arrived first"
    st.logq.extend(
        [
            (1, "try 1 needs review: earlier concern", "yellow"),
            (2, "  " + review, "yellow"),
            (3, "part 2: a new best", "green"),
        ]
    )
    # The 58 × 13 terminal reserves one column for scrolling and two rows for chrome.
    visible = " ".join(" ".join(screen(st, 57, 11).splitlines()[:11]).split())
    for detail in (
        "The first buses arrive at dawn.",
        "The last bus leaves at dusk.",
        f"{tui.parameter_name(worst)} · score 0.03 (floor",
        "Meaning check 12 passed · 15 tries planned",
        "writer timed out",
        "Try 4 review the edit loses which bus arrived first",
    ):
        assert detail in visible
    assert "earlier concern" not in visible
    st.text = "Only one line."
    st.logq.clear()
    compact = screen(st, 57, 11).splitlines()[:11]
    assert not any(line.startswith("Last words ") for line in compact)
    assert "No events yet" in " ".join(compact)


def test_ending_excerpt_keeps_final_words_and_graphemes_within_the_cell_budget():
    assert (
        tui._draft_edges("Opening. Dr. Jones arrives next.")[1]
        == "Dr. Jones arrives next."
    )
    assert tui._draft_edges("最初の文。最後の文。")[1] == "最後の文。"
    ends = tui._ending_excerpt(
        "unusually long sentence " * 70 + "at the last stop.", 25
    )
    assert ends.startswith("…") and ends.endswith("at the last stop.")
    assert tui.cell_len(ends) <= 25
    emoji = "👩‍🔬"
    assert tui._ending_excerpt(emoji * 15, 7) == "…" + emoji * 3


def test_log_overview_groups_only_adjacent_matching_messages():
    st = mid_run()
    for idx in [1, 2, 4]:
        st.logq.append((idx, f"try {idx} passed content gates", "green"))
    st.logq.extend(
        [
            (5, "try 5 needs meaning review", "yellow"),
            (6, "try 6 passed content gates", "green"),
        ]
    )
    con = Console(width=80, file=io.StringIO(), color_system=None)
    with con.capture() as capture:
        con.print(tui.log_panel(st, 80, overview=True))
    overview = capture.get()
    assert "Tries 1–2, 4 · passed content gates" in overview
    assert (
        overview.index("try 6 passed")
        < overview.index("needs meaning review")
        < overview.index("Tries 1–2, 4")
    )
    with con.capture() as capture:
        con.print(tui.log_panel(st, 80))
    details = capture.get()
    for idx in [1, 2, 4, 6]:
        assert f"try {idx} passed content gates" in details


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
            sink(reply[i : i + 9])
            await asyncio.sleep(0)
        return EDITED, "Plainer wording.", 0.001


def test_engine_streams_each_try_into_its_lane_and_records_the_win():
    st = RunState(cfg={}, source_text=SOURCE)
    cfg = engine.Config(
        k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0
    )
    asyncio.run(engine.run(cfg, st, Scorer(), StreamingWriter(), SOURCE))
    c = st.cands[0]
    assert tui.partial_text(c.raw) == EDITED
    assert c.status == "scored" and c.reached == "scoring"
    assert c.started is not None and c.ended is not None and c.ended >= c.started
    assert st.prev_text == SOURCE and st.changed_at is not None
    assert st.win["before"] > st.win["after"] and st.win["label"]
    assert st.units[0]["prev_text"] == SOURCE and st.units[0][
        "changed_at"
    ] == pytest.approx(st.changed_at, abs=5)
    assert (
        c.base == SOURCE and st.text == EDITED
    )  # the winning try is now the best, yet its lane still counts what it changed
    out = screen(st)
    assert "Added 2 words" in out and "Removed 2 words" in out
    assert "Current best text" in out
    con = Console(width=100, file=io.StringIO(), color_system=None)
    with con.capture() as cap:
        con.print(tui.lanes_panel(st, 100, NOW))
    assert "2 words added · 2 words removed" in cap.get()


def test_chat_generator_hands_out_partial_text_before_the_reply_ends(monkeypatch):
    import openai

    reply = json.dumps({"text": "Short plain text.", "change": "Cut filler."})
    pieces = [reply[i : i + 6] for i in range(0, len(reply), 6)]
    seen_mid_stream: list[str] = []
    c = Cand(k=0, focus="")

    async def create(**kw):
        async def chunks():
            for n, piece in enumerate(pieces):
                if n == 4:
                    seen_mid_stream.append(tui.partial_text(c.raw))
                yield SimpleNamespace(
                    usage=None,
                    choices=[SimpleNamespace(delta=SimpleNamespace(content=piece))],
                )

        return chunks()

    client = SimpleNamespace(
        chat=SimpleNamespace(completions=SimpleNamespace(create=create))
    )
    monkeypatch.setattr(openai, "AsyncOpenAI", lambda **kw: client)
    writer = engine.ChatGenerator("offline", "offline", pricing=engine.Pricing("flat"))
    text, change, cost = asyncio.run(engine._streamed(c, writer.rewrite("prompt", 0.2)))
    assert text == "Short plain text." and change == "Cut filler."
    assert (
        seen_mid_stream
        and seen_mid_stream[0]
        and "Short plain text.".startswith(seen_mid_stream[0])
    )
    assert (
        seen_mid_stream[0] != "Short plain text."
    )  # observed before the reply was complete
    assert engine.STREAM_SINK.get() is None  # the sink is reset after the call


# ------------------------------------------------------------------------------ run-screen keys
def test_run_screen_keys_change_the_view_and_spotlight_tries(tmp_path):
    async def scenario(app, pilot, calls):
        from ui.app import Dashboard

        app.screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot, 1.5)
        st = app.last_run.state
        dashboard = app.screen.query_one(Dashboard)
        assert not app.last_run.alive and dashboard.section == "result"
        assert st.diff_mode == "source"
        await pilot.press("v")
        assert st.diff_mode == "latest" and dashboard.section == "text"
        await pilot.press("v")
        assert st.diff_mode == "clean"
        await pilot.press("v")
        assert st.diff_mode == "source"
        await pilot.press("right")
        assert st.spotlight == 0
        await pilot.pause(0.3)
        assert "try&#160;1" in app.export_screenshot()
        await pilot.press(
            "right"
        )  # one try in this round: past the end returns to the best text
        assert st.spotlight is None
        await pilot.press("left")
        assert st.spotlight == 0
        await pilot.press("t")
        assert dashboard.section == "result"
        await pilot.press("v")
        assert dashboard.section == "text"
        assert st.spotlight is None and st.diff_mode == "latest"
        await pilot.press("t", "v")
        assert dashboard.section == "text" and st.diff_mode == "source"
        await pilot.press("0")
        assert st.spotlight is None

    drive(scenario, tmp_path)


@pytest.mark.parametrize("width", [16, 33, 34, 58, 109, 110, 235, 236, 294])
def test_parameter_detail_keeps_every_label_on_resize(width):
    st = mid_run()
    st.prev_scores = {}
    con = Console(width=width, file=io.StringIO(), color_system="truecolor")
    panel = tui.render(st, width, 13, now=NOW, section="params")
    lines = con.render_lines(panel, pad=False)
    assert all(sum(s.cell_length for s in line) <= width for line in lines)
    # Reflow may split a label across lines and place several scores on the same line.
    # Check the actual rendered label cells independently of their reading order.
    labels = "".join(
        s.text
        for line in lines
        for s in line
        if s.style and s.style.color == Color.parse("grey78")
    )
    expected = "".join(tui.parameter_name(p) for p in BATTERY)
    assert Counter("".join(labels.split())) == Counter("".join(expected.split()))


def test_small_dashboard_navigation_reaches_full_text_and_final_try(tmp_path):
    import threading

    from textual.widgets import OptionList

    from runner import Run, Settings
    from ui.app import Dashboard, DeslopApp, RunMenu, RunScreen

    st = mid_run()
    st.units = [
        dict(
            name=f"part {i}",
            text=(BEST + " ") * 80 + f"End of part {i}.",
            source=SRC,
            scores=st.scores,
            mean=0.8,
            wins=1,
            words=560,
            stagnant=0,
            n_fail=0,
        )
        for i in range(1, 12)
    ]
    st.cands.extend(
        Cand(
            k=k,
            model=WRITERS[0],
            label="last-focus" if k == 39 else "plain words",
            focus="",
        )
        for k in range(len(st.cands), 40)
    )
    app = DeslopApp(Settings(team=[]), SRC, launcher=lambda *args: None)
    done = threading.Event()
    thread = threading.Thread(target=done.wait, daemon=True)
    thread.start()

    async def scenario():
        async with app.run_test(size=(58, 13)) as pilot:
            await app.push_screen(RunScreen(Run(st, thread, {}, tmp_path, SRC)))
            await pilot.pause()
            dashboard = app.screen.query_one(Dashboard)
            assert all(
                section in app.export_screenshot()
                for section in ("Units", "Parameters", "progress", "Log")
            )
            text_row = next(
                y
                for y in range(dashboard.size.height)
                if dashboard.render_line(y).text.startswith("Best text")
            )
            await pilot.click(Dashboard, offset=(2, text_row))
            await pilot.pause()
            assert dashboard.section == "text"
            await pilot.press(
                "9", "right_square_bracket", "right_square_bracket", "end"
            )
            await pilot.pause()
            assert st.view == 10
            visible = " ".join(
                dashboard.render_line(y).text.strip("│ ")
                for y in range(dashboard.size.height)
            )
            assert "End of part 11." in " ".join(visible.split())
            await pilot.resize_terminal(16, 3)
            await pilot.press("g")
            assert isinstance(app.screen, RunMenu)
            options = app.screen.query_one(OptionList)
            index = options.get_option_index("lanes")
            await pilot.press("home", *(["down"] * index), "enter", "end")
            await pilot.pause()
            assert dashboard.section == "lanes"
            assert dashboard.scroll_y == dashboard.max_scroll_y > 0
            assert dashboard.max_scroll_x == 0
            await pilot.resize_terminal(294, 67)
            await pilot.press("end")
            await pilot.pause()
            assert "last-focus" in app.export_screenshot()
            assert dashboard.max_scroll_y == 0
            await pilot.press("right")
            assert dashboard.section == "text" and st.spotlight == 0

    try:
        asyncio.run(scenario())
    finally:
        done.set()
        thread.join()


class SlowWriter:
    pricing = engine.Pricing("tokens", 1.0, 2.0)

    async def rewrite(self, prompt, temperature):
        sink = engine.STREAM_SINK.get()
        reply = json.dumps(
            {
                "text": EDITED + " Each word arrives slowly.",
                "change": "Plainer wording.",
            }
        )
        for i in range(0, len(reply), 4):
            sink(reply[i : i + 4])
            await asyncio.sleep(0.1)
        return EDITED, "Plainer wording.", 0.001


def test_the_running_app_shows_a_writers_words_while_it_streams(tmp_path):
    import threading

    from runner import Run

    def launch(text, settings, out_dir):
        st = RunState(
            cfg={
                "writers": [m.spec for m in settings.team],
                "jev_model": settings.judge,
                "budget": None,
            },
            source_text=text,
        )

        def work():
            cfg = engine.Config(
                k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0
            )
            asyncio.run(
                engine.run(
                    cfg,
                    st,
                    Scorer(),
                    {m.spec: SlowWriter() for m in settings.team},
                    text,
                )
            )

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
            if "▌" in first and any(
                live[i : i + 26] in first for i in range(len(live) - 25)
            ):
                break
            await settle(pilot, 0.25)
        assert "▌" in first and any(
            live[i : i + 26] in first for i in range(len(live) - 25)
        )
        await settle(pilot, 1.0)
        later = app.export_screenshot().replace("&#160;", " ")
        assert (
            tui.partial_text(st.cands[0].raw) != "" and later != first
        )  # the 5 Hz refresh moved the lane on
        app.last_run.state.abort_requested = True

    drive(scenario, tmp_path)


def test_long_review_and_writer_error_share_first_screen_with_draft_and_scores():
    st = mid_run()
    st.text = (
        "At dawn the crew "
        + "checked every crossing " * 14
        + "before departure.\n\n"
        + "The return route " * 14
        + "ends at the north pier."
    )
    reason = "The writer received the job. " * 10 + "Certificate expired."
    st.cands = [Cand(k=3, focus="", status="error", reason=reason, ended=NOW)]
    st.logq.append(
        (
            1,
            "try 3 model part 2 needs semantic review: "
            + "Both versions mention the pier. " * 12
            + "Restore the safety inspection.",
            "yellow",
        )
    )
    st.scores[BATTERY[0].id] = 0.02
    visible = " ".join(" ".join(screen(st, 57, 11).splitlines()[:11]).split())
    for phrase in (
        "At dawn the crew",
        "ends at the north pier.",
        "Certificate expired.",
        "Restore the safety inspection.",
        "Try 3 review",
        "Try progress",
        "score 0.02 (floor",
    ):
        assert phrase in visible
    assert tui._draft_edges("It leaves at 8 a.m. and returns at noon. More follows.")[
        0
    ].endswith("returns at noon.")


def test_selected_part_uses_its_own_winning_explanation_and_default_diff():
    st = mid_run()
    st.units = [
        dict(
            name=f"part {i}",
            text="The bus leaves soon.",
            source="The bus departs soon.",
            scores=st.scores,
            prev_text="The bus departs soon.",
            change=f"Explanation for part {i}.",
            changed_at=NOW,
        )
        for i in (1, 2)
    ]
    st.win["unit"] = "part 2"
    st.view = 0
    con = Console(width=75)
    lines = con.render_lines(tui.message_panel(st, 75, now=NOW), pad=False)
    result = "\n".join("".join(seg.text for seg in line) for line in lines)
    assert st.diff_mode == "source"
    assert result.index("Explanation for part 1.") < result.index("departs")
    assert "Explanation for part 2." not in result
    assert any(
        seg.style and seg.style.strike and "departs" in seg.text
        for line in lines
        for seg in line
    )
    assert any(
        seg.style and seg.style.bgcolor and "leaves" in seg.text
        for line in lines
        for seg in line
    )


def test_busy_reference_overview_fits_all_sections_and_preserves_full_details():
    st = mid_run()
    st.cands = [
        Cand(
            k=k,
            model=WRITERS[k % 3],
            focus="",
            status="rejected",
            reason="The run needs a longer manual review. " * 7,
            ended=NOW,
        )
        for k in range(60)
    ]
    st.logq.extend(
        (k, "try needs review: " + "A long explanation. " * 13, "yellow")
        for k in range(60)
    )
    st.units = [
        dict(
            name=f"part {i}",
            text=BEST,
            source=SRC,
            scores=st.scores,
            mean=0.8,
            wins=1,
            words=7,
            stagnant=0,
            n_fail=0,
        )
        for i in (1, 2, 3)
    ]
    out = screen(st, 208, 43)
    assert len(out.splitlines()) <= 43
    for label in (
        "part 1",
        "part 2",
        "part 3",
        "Parameters",
        "Writers at work",
        "Try progress",
        "Run log",
        "Writer statistics",
        "60 rejected",
    ):
        assert label in out
    assert "1–60" in out
    con = Console(width=208)
    assert (
        len(con.render_lines(tui.render(st, 208, 43, NOW, section="lanes"), pad=False))
        > 43
    )


def test_outcomes_stay_in_the_activity_column_as_a_round_fills_up():
    st = mid_run()
    st.prev_scores.clear()
    candidates = [
        Cand(k=i, focus="", model=WRITERS[i % 3], status="rejected") for i in range(60)
    ]
    positions = []
    for active in ([], st.cands, candidates):
        st.cands = active
        rows = screen(st, 208, 43).splitlines()  # 209 × 45 with the app chrome
        assert len(rows) <= 43
        y, x = next(
            (y, row.index("Try progress"))
            for y, row in enumerate(rows)
            if "Try progress" in row
        )
        positions.append((y, x))
        assert x == next(
            row.index("Writers at work") for row in rows if "Writers at work" in row
        )
        for offset, (stage, _) in enumerate(tui.FUNNEL, start=1):
            assert rows[y + offset][x:].startswith(stage)
    assert len(set(positions)) == 1
