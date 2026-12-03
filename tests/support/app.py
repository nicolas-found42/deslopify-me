import asyncio
import threading

import engine
from policy import preservation
from providers import Member
from runner import Run, Settings
from state import RunState
from ui.app import (
    DeslopApp,
)

SOURCE = "We leverage robust methods to study the sample."
EDITED = "We use reliable methods to study the sample."


class Scorer:
    async def score(self, text, shuffle_seed=None):
        scores = {p.id: 0.99 for p in engine.BATTERY if p.kind in engine.JEV_KINDS}
        scores["stock"] = 0.2 if "leverage" in text else 0.99
        return scores, 0

    async def faithful(self, original, text):
        return 1.0, 0

    async def audit(self, original, text):
        _, questions = preservation.audit_request(original, text)
        return preservation.Audit({key: 0.99 for key in questions}, tuple(questions)), 0


class Writer:
    pricing = engine.Pricing("tokens", 1.0, 2.0)

    def __init__(self, delay=0.0):
        self.delay = delay

    async def rewrite(self, prompt, temperature):
        await asyncio.sleep(self.delay)
        return EDITED, "Plainer wording.", 0.001


def fake_launcher(tmp_path, calls, delay=0.0):
    def launch(text, settings, out_dir):
        calls.append((text, settings))
        st = RunState(
            cfg={
                "writers": [m.spec for m in settings.team],
                "jev_model": settings.judge,
                "budget": settings.budget or None,
            },
            source_text=text,
        )
        result = {}

        def work():
            cfg = engine.Config(
                k=1, max_iters=1, repair=False, tolerance=0, polish=0, contrast_share=0
            )
            result["text"] = asyncio.run(
                engine.run(
                    cfg,
                    st,
                    Scorer(),
                    {m.spec: Writer(delay) for m in settings.team},
                    text,
                )
            )

        thread = threading.Thread(target=work, daemon=True)
        thread.start()
        return Run(st, thread, result, tmp_path, text)

    return launch


def drive(scenario, tmp_path, settings=None, text="", delay=0.0, **kw):
    calls = []
    app = DeslopApp(
        settings or Settings(team=[Member("openrouter", "deepseek/deepseek-v4-flash")]),
        text,
        launcher=fake_launcher(tmp_path, calls, delay),
        **kw,
    )

    async def go():
        async with app.run_test(size=(150, 48)) as pilot:
            await pilot.pause()
            await scenario(app, pilot, calls)

    asyncio.run(go())
    return app, calls


async def settle(pilot, seconds=0.4):
    await pilot.pause(seconds)
