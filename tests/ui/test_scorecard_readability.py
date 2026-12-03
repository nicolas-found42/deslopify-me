import io

from rich.console import Console

from policy.battery import BATTERY
from state import RunState
from ui import tui


def render(panel, width):
    console = Console(width=width, file=io.StringIO(), color_system="truecolor")
    return console.render_lines(panel, pad=False)


def plain(lines):
    return ["".join(segment.text for segment in line) for line in lines]


def test_parameter_result_explains_the_floor_and_distinguishes_a_close_failure():
    param = next(p for p in BATTERY if p.id == "copula_avoid")
    st = RunState(cfg={}, status="running", scores={p.id: p.threshold for p in BATTERY})
    st.scores[param.id] = param.threshold - 0.001
    missing = next(p for p in BATTERY if p.id == "faithful")
    del st.scores[missing.id]

    for width in (32, 72):
        rows = plain(render(tui.params_panel(st, width, now=0), width))
        assert "The floor is the lowest passing score." in " ".join(
            " ".join(rows).replace("│", "").split()
        )
        failure = next(i for i, row in enumerate(rows) if "Use simple words" in row)
        result = " ".join(rows[failure : failure + 4])
        assert all(value in result for value in ("0.699", "0.700", "Fail"))
        assert any("No score" in row for row in rows)


def test_log_shows_its_empty_state_and_removes_stale_stop_instruction():
    st = RunState(cfg={}, status="running")
    assert any(
        "no log messages." in row for row in plain(render(tui.log_panel(st, 48), 48))
    )

    st.status, st.outcome = "stopped", "The run stopped."
    finished = "\n".join(plain(render(tui.log_panel(st, 48), 48)))
    assert "The run stopped." in finished
    assert "press q" not in finished


def test_log_keeps_wrapped_messages_aligned_and_readable():
    st = RunState(cfg={}, status="running")
    st.logq.extend(
        [
            (59, "  try 2 writer timed out", "red"),
            (
                60,
                "try 3 re-checking one score, because the previous result was close to its floor",
                "dim",
            ),
        ]
    )
    lines = render(tui.log_panel(st, 48), 48)
    rows = plain(lines)
    assert any("Time since the run started" in row for row in rows)
    first = next(row for row in rows if "try 3" in row)
    assert rows[rows.index(first) + 1][first.index("try 3")] != " "

    for index, event in enumerate(st.logq):
        message = [
            segment
            for row in lines
            for segment in row
            if segment.style
            and segment.style.meta.get("log_event") == id(event)
            and segment.text.strip()
            and ":" not in segment.text
        ]
        assert message
        assert all(not segment.style.dim for segment in message)
        if index == 0:
            assert any(
                segment.style.color.get_truecolor().hex == tui.BAD
                for segment in message
            )
        else:
            assert len(message) > 1
