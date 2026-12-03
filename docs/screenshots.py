"""Regenerate the TUI screenshots in docs/assets, headless, from a fixed state: no network, no keys, no clock.

    uv run python docs/screenshots.py
    uv run python docs/screenshots.py --zoom-dir /tmp/dashboard-zoom
    uv run python docs/screenshots.py --zoom-dir /tmp/dashboard-zoom --point-range 1 255 --reference-points 14

Textual exports each screen as SVG. The setup screen shows a writer team with one unpriced model; the run screen shows round 4 of a run
with nine tries in flight, the same state tests/ui/test_dashboard.py draws. The optional zoom sweep uses a
busier run and holds the simulated terminal window size constant as the cell size changes.
"""

from __future__ import annotations

import argparse
import asyncio
import os
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "docs" / "assets"
SETUP_SIZE = (150, 44)
RUN_SIZE = (
    190,
    60,
)  # Fits all populated sections of the nine-try documentation fixture.
REFERENCE_GRID = (294, 67)
ZOOM_STOPS = (50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500)
NOW = 1_800_000_000.0

for name in (
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "ZAI_API_KEY",
    "OLLAMA_CLOUD_API_KEY",
    "OLLAMA_API_KEY",
    "META_MUSE_API_KEY",
    "MODEL_API_KEY",
    "OPENCODE_API_KEY",
    "NO_COLOR",
):
    os.environ.pop(name, None)
os.environ.update(
    OPENROUTER_API_KEY="placeholder",
    GROQ_API_KEY="placeholder",
    XDG_CONFIG_HOME=tempfile.mkdtemp(),
    TEXTUAL_ANIMATIONS="none",
)
sys.path[:0] = [str(ROOT / "src")]

import providers  # noqa: E402
from policy.battery import BATTERY  # noqa: E402
from providers import Member, ModelInfo  # noqa: E402
from runner import Run, Settings  # noqa: E402
from state import Cand, RunState  # noqa: E402
from ui import tui  # noqa: E402
from ui.app import DeslopApp, RunScreen  # noqa: E402

LISTINGS = {
    "openrouter": [
        ModelInfo(
            "openrouter", "deepseek/deepseek-v4-flash", price_in=0.1, price_out=0.2
        ),
        ModelInfo(
            "openrouter", "mistralai/mistral-nemo", price_in=0.02, price_out=0.04
        ),
    ],
    "groq": [ModelInfo("groq", "openai/gpt-oss-20b", context=131072)],
}
providers.list_models = lambda pid, refresh=False: LISTINGS.get(pid, [])
tui.time.time = lambda: NOW  # type: ignore[attr-defined]

SRC = "In today's landscape, our robust platform seamlessly empowers teams. Moreover, it leverages AI."
PREV = "Our robust platform helps teams. Moreover, it uses AI."
BEST = "Our platform helps teams. It uses AI."
WRITERS = [
    "openrouter:deepseek/deepseek-v4-flash",
    "groq:openai/gpt-oss-20b",
    "openrouter:mistralai/mistral-nemo",
]


def run_state() -> RunState:
    st = RunState(
        cfg={"writers": WRITERS, "jev_model": "typesafe/jev-1.14", "copies": {}}
    )
    st.started, st.status, st.iteration, st.phase = (
        NOW - 100,
        "running",
        4,
        "round 4: 9 tries",
    )
    st.source_text, st.text, st.prev_text, st.changed_at = SRC, BEST, PREV, NOW - 2
    st.change = "Cut the stacked buzzwords in the opener."
    st.win = dict(model=WRITERS[0], label="cut filler", unit="", before=8, after=6)
    floor = {p.id: tui.thr_of(st, p) for p in BATTERY}
    st.prev_scores = {
        pid: f - 0.10 if i < 8 else min(1.0, f + 0.05)
        for i, (pid, f) in enumerate(floor.items())
    }
    st.scores = {
        pid: f - 0.10 if i < 6 else min(1.0, f + 0.05)
        for i, (pid, f) in enumerate(floor.items())
    }
    st.baseline = dict(st.prev_scores)
    st.init_models(WRITERS)
    st.cost_gen, st.cost_jev = 0.009, 0.014
    st.funnel = dict(
        planned=36,
        written=31,
        content_passed=28,
        meaning_passed=17,
        scored=16,
        elite=5,
        duplicate=3,
        semantic=6,
        gates=2,
        errors=3,
    )
    for i, model in enumerate(WRITERS):
        st.model_stats[model].update(
            tries=(12, 12, 11)[i],
            valid=(6, 5, 5)[i],
            wins=(2, 1, 1)[i],
            errors=1,
            cost=0.003,
        )
    st.rounds = [
        {"iteration": i, "n_fail": n} for i, n in enumerate((14, 11, 8, 6), start=1)
    ]
    st.logq.extend(
        [
            (92, "Round 4 started with 9 tries.", ""),
            (96, "Try 4 removed a claim from the input.", "yellow"),
            (98, "The best text now has 6 parameters below their floors.", "green"),
        ]
    )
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
        if status == "error":
            c.status = "generating"
        c.status = status
        if status == "generating":
            c.raw = '{"text": "Our platform helps teams. It is not just a too'
        if status in ("scored", "faithful?", "scoring", "checking", "rejected"):
            c.text, c.change = BEST.replace("helps", "lets"), "Swapped a verb."
        if status == "scored":
            c.n_fail, c.mean = 4, 0.82
        if status in ("rejected", "error"):
            c.reason = (
                "The edit removed a claim from the input."
                if status == "rejected"
                else "The writer did not reply in time."
            )
            c.ended = NOW - 1
        st.cands.append(c)
    return st


def zoom_run_state() -> RunState:
    st = run_state()
    writers = WRITERS + [
        "openrouter:qwen/qwen3.7-flash",
        "openrouter:nvidia/nemotron-3-super",
    ]
    st.cfg["writers"] = writers
    st.cfg["copies"] = {writers[0]: 2}
    st.cost_jev, st.cost_gen = 0.021, 0.014
    st.init_models(writers)
    paragraphs = [
        (
            "In today's fast-paced urban landscape, dependable bus service is more important than ever. The transit team is "
            "taking a comprehensive look at the routes that cross the river. The turn onto Bank Street consistently slows "
            "down buses at 8 a.m., delaying people who need to connect at the market. The goal is to give riders a connection "
            "they can rely on even when traffic around the bridge is heavy.",
            "Buses slow at the Bank Street turn at 8 a.m. and riders can miss their connection at the market. The transit team "
            "is reviewing the river routes so riders can make that connection in heavy traffic.",
        ),
        (
            "Moreover, it is important to note that some of the worst delays happened on the days when the bridge had one lane "
            "closed for resurfacing. Before proposing a timetable change, dispatchers compared those days with four weeks of "
            "ordinary traffic. The review found a shorter but consistent delay on Tuesdays and Thursdays that was still enough "
            "to make a connection difficult for people walking across the market terminal.",
            "Dispatchers compared bridge resurfacing days with four weeks of ordinary traffic. Tuesdays and Thursdays had a "
            "smaller delay that still made the walk between connections difficult.",
        ),
        (
            "The team is working to develop a robust plan to hold the last market connection for up to three minutes. A dispatcher "
            "would make the call after checking how far both buses are from the terminal. They will also check whether the delay "
            "would affect people waiting at later stops. During the trial, each hold will be recorded so the team can see how often "
            "it helped riders make their connection.",
            "Dispatchers would hold the last market connection for up to three minutes after checking both buses and later stops. "
            "They will record each hold and count how often it helps riders connect.",
        ),
        (
            "To ensure a seamless experience, the transit office will share the proposed change in a notice at the terminal. The "
            "notice will explain the dates of the four-week trial and give riders two ways to report a missed connection. People can "
            "call dispatch or use the form printed on the back of the notice. The office will publish the trial results in October.",
            "The transit office will post the four-week trial dates at the terminal. Riders can call dispatch or use the form on the "
            "notice to report a missed connection. The office will publish the results in October.",
        ),
    ]
    st.units = []
    for i in range(2):
        pairs = paragraphs if i == 0 else paragraphs[2:] + paragraphs[:2]
        source = "\n\n".join(before for before, _ in pairs)
        text = "\n\n".join(after for _, after in pairs)
        scores = {
            p.id: min(1.0, tui.thr_of(st, p) + 0.05)
            if j % (4 - i)
            else 0.12 + (j % 8) / 10
            for j, p in enumerate(BATTERY)
        }
        failures = sum(scores[p.id] < tui.thr_of(st, p) for p in BATTERY)
        mean = sum(scores.values()) / len(scores)
        st.units.append(
            dict(
                key=f"u{i}",
                name=f"part {i + 1}",
                text=text,
                source=source,
                scores=scores,
                n_fail=failures,
                mean=mean,
                done=False,
                passed=False,
                stagnant=i,
                wins=2 - i,
                words=len(text.split()),
                history=[[24, 0.2], [15, 0.4], [failures, mean]],
                confirmed=False,
                archive=[],
                prev_text=source,
                changed_at=NOW - 2,
            )
        )
    st.n_units = len(st.units)
    st.source_text = "\n\n".join(unit["source"] for unit in st.units)
    st.text = "\n\n".join(unit["text"] for unit in st.units)
    st.prev_text = st.source_text
    st.scores = st.units[0]["scores"]
    st.change = "Moved the missed connection into the first sentence and tightened the dispatch instructions."
    st.win.update(
        unit="part 1",
        label="start with the consequence",
        before=15,
        after=st.units[0]["n_fail"],
    )

    statuses = (
        ["generating"] * 7
        + ["checking", "faithful?", "scoring", "scored", "rejected", "error"]
        + ["queued"] * 27
    )
    labels = (
        "start with the consequence",
        "plain words",
        "close plainly",
        "one sentence",
        "contrast",
    )
    st.iteration, st.phase = 2, f"round 2: {len(statuses)} tries"
    st.cands = []
    for i, status in enumerate(statuses):
        unit = st.units[i % len(st.units)]
        model = writers[i % len(writers)]
        c = Cand(
            k=i,
            focus="",
            model=model,
            unit=unit["name"],
            label=labels[i % len(labels)],
            base=unit["source"],
        )
        if status != "queued":
            c.started = NOW - 3 - i / 2
        if status == "generating" and i % 2 == 0:
            c.raw = '{"text": "Buses slow at the Bank Street turn, and riders can miss the last connection at the market'
        if status in {"checking", "faithful?", "scoring", "scored", "rejected"}:
            c.text, c.change = unit["text"], st.change
        if status in {"scored", "rejected", "error"}:
            c.status = {
                "scored": "scoring",
                "rejected": "faithful?",
                "error": "generating",
            }[status]
            c.ended = NOW - 0.5
            c.reason = {
                "scored": "",
                "rejected": "changed the time of the connection",
                "error": "writer timed out",
            }[status]
        if status == "scored":
            c.n_fail, c.mean = unit["n_fail"], unit["mean"]
        c.status = status
        st.cands.append(c)

    for i, model in enumerate(writers):
        st.model_stats[model].update(
            tries=14 - i,
            valid=5 - i,
            wins=i % 2,
            errors=int(i == 4),
            cost=0.003,
            timed=7,
            ttft_s=8.7 + i,
            lat_s=21.4 + i,
            tok=4500,
            gen_s=11.2 + i,
        )
    st.funnel = dict(
        planned=83,
        written=47,
        content_passed=41,
        meaning_passed=25,
        tries=56,
        gates=5,
        repaired=3,
        duplicate=4,
        recall=1,
        faithful=10,
        scored=21,
        elite=8,
        errors=2,
    )
    st.logq.clear()
    for i in range(12):
        st.log(
            f"try {i + 1} passed content gates and entered the meaning check", "grey70"
        )
    st.log(
        "try 12 needs review: the edit removed the link between the resurfacing days and the longest delays",
        "yellow",
    )
    st.log(
        f"part 1: new best from {providers.short(writers[0])} · 15 → {st.units[0]['n_fail']} failing",
        "green",
    )
    return st


async def shoot_zoom(out: Path, native_points: range, reference_points: int) -> None:
    out.mkdir(parents=True, exist_ok=True)
    native = out / "native"
    if native_points:
        native.mkdir(exist_ok=True)
    stops = [
        (out, f"zoom-{zoom:03d}", zoom, 100, f"{zoom}%") for zoom in ZOOM_STOPS
    ] + [
        (native, f"point-{points:03d}", points, reference_points, f"{points}pt")
        for points in native_points
    ]
    st = zoom_run_state()
    app = DeslopApp(Settings(team=[]), st.source_text, launcher=lambda *a: None)
    done = threading.Event()
    thread = threading.Thread(target=done.wait, daemon=True)
    thread.start()
    try:
        async with app.run_test(size=REFERENCE_GRID) as pilot:
            await app.push_screen(RunScreen(Run(st, thread, {}, out, st.source_text)))
            captured: dict[tuple[int, int], Path] = {}
            for folder, name, scale, reference, label in stops:
                cols, rows = (
                    max(1, value * reference // scale) for value in REFERENCE_GRID
                )
                filename = folder / f"{name}-{cols}x{rows}.svg"
                if (cols, rows) in captured:
                    filename.unlink(missing_ok=True)
                    filename.hardlink_to(captured[cols, rows])
                else:
                    await pilot.resize_terminal(cols, rows)
                    await pilot.pause()
                    if (app.size.width, app.size.height) != (cols, rows):
                        raise RuntimeError(
                            f"Expected a {cols} × {rows} terminal, got {app.size}"
                        )
                    filename.write_text(
                        app.export_screenshot(simplify=True), encoding="utf-8"
                    )
                    captured[cols, rows] = filename
                print(f"{label:>5} · {cols:>3} × {rows:<3} · {filename}", flush=True)
    finally:
        done.set()
        thread.join()


async def shoot() -> None:
    team = [
        Member("openrouter", "deepseek/deepseek-v4-flash"),
        Member("groq", "openai/gpt-oss-20b"),
        Member("openrouter", "mistralai/mistral-nemo"),
    ]
    app = DeslopApp(Settings(team=team), SRC, launcher=lambda *a: None)
    async with app.run_test(size=SETUP_SIZE) as pilot:
        await pilot.pause(0.5)
        app.save_screenshot(str(OUT / "tui-setup.svg"))
        await pilot.resize_terminal(*RUN_SIZE)
        done = threading.Event()
        thread = threading.Thread(target=done.wait, daemon=True)
        thread.start()
        app.push_screen(RunScreen(Run(run_state(), thread, {}, OUT, SRC)))
        await pilot.pause(0.8)
        app.save_screenshot(str(OUT / "tui-run.svg"))
        done.set()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument(
        "--zoom-dir",
        type=Path,
        help="write synthetic run screenshots across the zoom sweep to this directory",
    )
    parser.add_argument(
        "--point-range",
        type=int,
        nargs=2,
        metavar=("MIN", "MAX"),
        help="also capture every whole-point font size in this range",
    )
    parser.add_argument(
        "--reference-points",
        type=int,
        default=14,
        help="font size in points at 100%% when using --point-range",
    )
    args = parser.parse_args()
    native_points = range(0)
    if args.point_range:
        start, end = args.point_range
        if not args.zoom_dir or not 1 <= start <= end or args.reference_points < 1:
            parser.error(
                "--point-range requires --zoom-dir and positive, ascending font sizes"
            )
        native_points = range(start, end + 1)
    if args.zoom_dir:
        asyncio.run(shoot_zoom(args.zoom_dir, native_points, args.reference_points))
    else:
        asyncio.run(shoot())
        print(f"wrote {OUT / 'tui-setup.svg'} and {OUT / 'tui-run.svg'}")
