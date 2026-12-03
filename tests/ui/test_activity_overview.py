import io

from rich.console import Console

from state import Cand, RunState
from ui import tui

NOW = 1_800_000_000.0
WRITERS = ["openrouter:example/alpha", "openrouter:example/beta"]


def activity(st, width=105, *, overview):
    console = Console(width=width, file=io.StringIO(), color_system="truecolor")
    renderable = tui.lanes_panel(st, width, NOW, overview=overview)
    return console.render_lines(renderable, pad=False)


def plain(lines):
    return "\n".join("".join(s.text for s in line) for line in lines)


def test_overview_groups_by_exact_identity_and_keeps_live_and_failed_tries_visible():
    st = RunState(cfg={"writers": WRITERS}, iteration=2)
    live = Cand(
        k=0,
        focus="",
        model=WRITERS[0],
        unit="part 1",
        label="plain words",
        status="generating",
        started=NOW - 5,
    )
    live.raw = '{"text": "It grows an orchard'
    failed = Cand(
        k=1,
        focus="",
        model=WRITERS[1],
        unit="part 2",
        label="protect dates",
        status="error",
        reason="writer timed out",
    )
    st.cands = [live, failed]
    for index in range(2, 29):
        split = index >= 11
        st.cands.append(
            Cand(
                k=index,
                focus="",
                model=WRITERS[split],
                unit="part 2" if split else "part 1",
                label="protect dates" if split else "plain words",
            )
        )
    st.spotlight = 5
    lines = activity(st, overview=True)
    overview = plain(lines)
    assert "26 waiting to start" in overview and "tries 3–5, 7–29" in overview
    assert "alpha part 1 plain words [3–5, 7–11]" in overview
    assert "beta part 2 protect dates [12–29]" in overview
    assert (
        "▶6" in overview
        and "writer timed out" in overview
        and "It grows an orchard" in overview
    )
    assert any(
        seg.style and seg.style.meta.get("@click") == "screen.section('lanes')"
        for line in lines
        for seg in line
    )
    full = activity(st, overview=False)
    assert plain(full).count("Waiting to start") == 27
    assert "Read tries" in plain(full)
    assert len(lines) < len(full) // 2


def test_small_overview_groups_dissimilar_waiting_rows_by_writer_without_losing_ids():
    st = RunState(cfg={"writers": WRITERS})
    st.cands = [
        Cand(k=k, focus="", model=WRITERS[k % 2], label=f"check condition {k}")
        for k in range(27)
    ]
    st.cands[
        2
    ].ended = NOW  # A stopped try still has an individually accessible status.
    lines = activity(st, width=46, overview=True)
    overview = plain(lines)
    assert "26 waiting to start · tries 1–2, 4–27" in overview
    assert "alpha ×13 · beta ×13" in overview
    assert "Stopped before it could finish" in " ".join(
        overview.replace("│", "").split()
    )
    assert len(lines) < len(activity(st, width=46, overview=False)) // 2


def test_writer_details_distinguish_duplicate_model_names_and_small_costs():
    writers = ["openrouter:org-a/same-name", "openrouter:org-b/same-name"]
    st = RunState(cfg={"writers": writers})
    st.init_models(writers)
    st.model_stats[writers[0]].update(
        cost=0.00008, timed=1, ttft_s=1.2, lat_s=3.6, tok=240, gen_s=2.4
    )
    st.model_stats[writers[1]].update(billing="unmetered")
    st.cands = [Cand(k=i, focus="", model=m) for i, m in enumerate(writers)]
    console = Console(width=46, file=io.StringIO(), color_system=None)
    stats = plain(console.render_lines(tui.writers_panel(st, width=46), pad=False))
    stats = " ".join(stats.replace("│", "").split())
    assert all(model in stats for model in writers)
    assert "Under $0.0001" in stats and "Cost not counted" in stats
    assert "Average reply start 1.2s" in stats and "100 tokens per second" in stats
    assert "No reply times recorded yet" in stats
    lanes = plain(activity(st, width=46, overview=False))
    assert all(model in lanes for model in writers)
    assert "Try 1" in lanes and "Try 2" in lanes
