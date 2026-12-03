"""Headless checks for the document the finished run returns."""

import asyncio
from threading import Event, Thread

import pytest
from textual.widgets import Input, OptionList, Static, TextArea

from runner import Run, Settings
from state import RunState
from ui import app as app_module
from ui.app import Dashboard, DeslopApp, RunScreen, SaveResultDialog, SetupScreen
from ui.app_guide import GuideScreen

ORIGINAL = "The original opening.\n\nThe original ending."
EDITED = "The revised opening.\n\nThe revised ending."


@pytest.mark.parametrize(
    ("status", "code", "returned", "meaning"),
    [
        ("done", "PASS", EDITED, "The document passed final validation."),
        ("stopped", "FAIL", EDITED, "Final validation found a problem."),
        (
            "stopped",
            "INCOMPLETE",
            ORIGINAL,
            "Final validation could not confirm a pass.",
        ),
        ("error", "INCOMPLETE", ORIGINAL, "Final validation could not confirm a pass."),
        ("done", "NO_EDITABLE_CONTENT", ORIGINAL, "All content was protected."),
    ],
)
def test_finished_result_explains_the_outcome_and_reads_the_full_returned_document(
    tmp_path, status, code, returned, meaning
):
    state = RunState(
        cfg={}, source_text=ORIGINAL, text=returned, status=status, outcome_code=code
    )
    state.success = code == "PASS"
    if code != "NO_EDITABLE_CONTENT":
        state.units = [
            dict(
                name=f"part {i}",
                source=f"Original {i}",
                text=f"Historical draft {i}",
                scores={},
                mean=0,
                words=3,
                wins=1,
                stagnant=0,
            )
            for i in (1, 2)
        ]
        state.view = 1
    run = Run(state, Thread(), {"text": returned}, tmp_path, ORIGINAL)
    app = DeslopApp(Settings(team=[]), ORIGINAL)

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            screen = RunScreen(run)
            await app.push_screen(screen)
            screen.tick()
            await pilot.pause()
            dashboard = screen.query_one(Dashboard)
            assert dashboard.section == "result"
            text = " ".join(line.text.strip("│ ") for line in dashboard.lines)
            assert meaning in " ".join(text.split())
            assert "Historical draft" not in text
            assert all(paragraph in text for paragraph in returned.split("\n\n"))
            assert (
                "This is your original text."
                if returned == ORIGINAL
                else "This is the full edited document."
            ) in text
            assert all(
                action in text
                for action in (
                    "Copy result",
                    "Save result",
                    "Use result as input",
                    "Back to setup",
                )
            )

    asyncio.run(scenario())


def test_user_can_finish_reading_details_then_copy_the_same_document_the_app_saves_and_reuses(
    tmp_path, monkeypatch
):
    done = Event()
    worker = Thread(target=done.wait, daemon=True)
    worker.start()
    state = RunState(
        cfg={}, source_text=ORIGINAL, text="Historical unit text.", status="running"
    )
    run = Run(state, worker, {}, tmp_path, ORIGINAL)
    app = DeslopApp(Settings(team=[]), ORIGINAL)
    input_path = tmp_path / "input.txt"
    input_path.write_text(ORIGINAL)
    monkeypatch.chdir(tmp_path)
    copy = []

    def clipboard(text):
        copy.append(text)
        return True

    monkeypatch.setattr(app_module, "clipboard_write", clipboard)

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            screen = RunScreen(run)
            await app.push_screen(screen)
            dashboard = screen.query_one(Dashboard)
            screen.action_section("text")
            run.result["text"] = EDITED
            state.set(
                status="stopped",
                outcome_code="FAIL",
                outcome="FAIL: one required parameter failed.",
            )
            done.set()
            worker.join()
            screen.tick()
            assert dashboard.section == "text"
            await pilot.resize_terminal(16, 3)
            footer = screen.query_one("#run-shortcuts", Static)
            assert "t Result" in str(footer.render())
            await pilot.press("t")
            assert dashboard.section == "result"
            await pilot.resize_terminal(48, 20)
            assert any("The revised opening." in line.text for line in dashboard.lines)
            await pilot.press("g")
            menu = app.screen.query_one(OptionList)
            menu.highlighted = menu.get_option_index("guide")
            await pilot.press("enter")
            assert isinstance(app.screen, GuideScreen)
            await pilot.press("escape")
            assert dashboard.section == "result"

            await pilot.press("c", "w")
            assert copy == [EDITED]
            assert isinstance(app.screen, SaveResultDialog)
            app.screen.query_one(Input).value = str(input_path)
            await pilot.press("enter")
            assert input_path.read_text() == ORIGINAL
            assert isinstance(app.screen, SaveResultDialog)
            await pilot.press("escape", "w")
            assert app.screen.query_one(Input).value == "deslopified.txt"
            await pilot.press("enter")
            assert (tmp_path / "deslopified.txt").read_text() == EDITED

            await pilot.press("b")
            assert isinstance(app.screen, SetupScreen)
            assert app.screen.query_one(TextArea).text == ORIGINAL
            await app.push_screen(RunScreen(run))
            await pilot.press("u")
            assert isinstance(app.screen, SetupScreen)
            assert app.screen.query_one(TextArea).text == EDITED
            assert input_path.read_text() == ORIGINAL

    try:
        asyncio.run(scenario())
    finally:
        done.set()
        worker.join()
