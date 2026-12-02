"""Regenerate the TUI screenshots in docs/assets, headless, from a fixed state: no network, no keys, no clock.

    uv run python docs/screenshots.py

Textual exports each screen as SVG. The setup screen shows a writer team with one unpriced model; the run screen shows round 4 of a run
with nine tries in flight, the same state tests/test_dashboard.py draws.
"""
from __future__ import annotations

import asyncio
import os
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "docs" / "assets"
SIZE = (150, 44)  # the TUI's wide layout starts at 150x44
NOW = 1_800_000_000.0

for name in ("OPENROUTER_API_KEY", "GROQ_API_KEY", "ZAI_API_KEY", "OLLAMA_CLOUD_API_KEY", "OLLAMA_API_KEY", "META_MUSE_API_KEY", "MODEL_API_KEY",
             "OPENCODE_API_KEY"):
    os.environ.pop(name, None)
os.environ.update(OPENROUTER_API_KEY="placeholder", GROQ_API_KEY="placeholder", XDG_CONFIG_HOME=tempfile.mkdtemp(), TEXTUAL_ANIMATIONS="none")
sys.path[:0] = [str(ROOT)]

import providers  # noqa: E402
import tui  # noqa: E402
from app import DeslopApp, RunScreen  # noqa: E402
from battery import BATTERY  # noqa: E402
from providers import Member, ModelInfo  # noqa: E402
from runner import Run, Settings  # noqa: E402
from state import Cand, RunState  # noqa: E402

LISTINGS = {
    "openrouter": [ModelInfo("openrouter", "deepseek/deepseek-v4-flash", price_in=0.1, price_out=0.2), ModelInfo("openrouter", "mistralai/mistral-nemo", price_in=0.02, price_out=0.04)],
    "groq": [ModelInfo("groq", "openai/gpt-oss-20b", context=131072)],
}
providers.list_models = lambda pid, refresh=False: LISTINGS.get(pid, [])
tui.time.time = lambda: NOW  # type: ignore[attr-defined]

SRC = "In today's landscape, our robust platform seamlessly empowers teams. Moreover, it leverages AI."
PREV = "Our robust platform helps teams. Moreover, it uses AI."
BEST = "Our platform helps teams. It uses AI."
WRITERS = ["openrouter:deepseek/deepseek-v4-flash", "groq:openai/gpt-oss-20b", "openrouter:mistralai/mistral-nemo"]


def run_state() -> RunState:
    st = RunState(cfg={"writers": WRITERS, "jev_model": "typesafe/jev-1.14", "budget": 1.0, "copies": {}})
    st.started, st.status, st.iteration, st.phase = NOW - 100, "running", 4, "round 4: 9 tries"
    st.source_text, st.text, st.prev_text, st.changed_at = SRC, BEST, PREV, NOW - 2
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


async def shoot() -> None:
    team = [Member("openrouter", "deepseek/deepseek-v4-flash"), Member("groq", "openai/gpt-oss-20b"), Member("openrouter", "mistralai/mistral-nemo")]
    app = DeslopApp(Settings(team=team), SRC, launcher=lambda *a: None)
    async with app.run_test(size=SIZE) as pilot:
        await pilot.pause(0.5)
        app.save_screenshot(str(OUT / "tui-setup.svg"))
        done = threading.Event()
        thread = threading.Thread(target=done.wait, daemon=True)
        thread.start()
        app.push_screen(RunScreen(Run(run_state(), thread, {}, OUT, SRC)))
        await pilot.pause(0.8)
        app.save_screenshot(str(OUT / "tui-run.svg"))
        done.set()


if __name__ == "__main__":
    asyncio.run(shoot())
    print(f"wrote {OUT / 'tui-setup.svg'} and {OUT / 'tui-run.svg'}")
