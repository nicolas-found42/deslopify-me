import asyncio
import threading

import pytest

from runner import Run, Settings
from state import RunState
from ui.app import Dashboard, DeslopApp, RunScreen


@pytest.mark.parametrize("size", [(48, 20), (80, 24)])
def test_new_log_events_keep_the_line_in_view_until_home(tmp_path, size):
    async def scenario():
        state = RunState(cfg={}, status="running")
        for index in range(32):
            state.log(
                f"History event {index:02d}. "
                + f"Details for history event {index:02d}. " * 5
            )
        app = DeslopApp(Settings(team=[]), "", launcher=lambda *args: None)
        app.animation_level = "none"
        done = threading.Event()
        thread = threading.Thread(target=done.wait, daemon=True)
        thread.start()
        try:
            async with app.run_test(size=size) as pilot:
                await app.push_screen(RunScreen(Run(state, thread, {}, tmp_path, "")))
                app.screen.action_section("log")
                dashboard = app.screen.query_one(Dashboard)
                await pilot.press("down", "down", "down", "down", "down")
                await pilot.pause(0.3)
                old_scroll = dashboard.scroll_y
                visible = dashboard.render_line(0).text
                assert old_scroll > 0
                for index in range(6):
                    state.log(
                        f"New event {index:02d}. "
                        + f"Details for new event {index:02d}. " * 5
                    )
                await pilot.pause(0.3)
                assert dashboard.scroll_y > old_scroll
                assert dashboard.render_line(0).text == visible
                await pilot.press("home")
                await pilot.pause(0.3)
                assert dashboard.scroll_y == 0
                assert any("New event 05" in line.text for line in dashboard.lines[:8])
                state.log("New event 06")
                await pilot.pause(0.3)
                assert dashboard.scroll_y == 0
                assert any("New event 06" in line.text for line in dashboard.lines[:8])
        finally:
            done.set()
            thread.join()

    asyncio.run(scenario())
