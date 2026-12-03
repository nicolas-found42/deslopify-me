import asyncio
import threading
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime

import pytest
from textual.widgets import Input, OptionList, Static, TextArea

import engine
import providers
import runner
from tests.support.app import EDITED, SOURCE, Scorer, Writer
from ui import app
from ui.app import Dashboard, DeslopApp, PromptDialog, RunMenu, RunScreen, SetupScreen


@pytest.fixture
def local_run(monkeypatch, tmp_path):
    class Judge(Scorer):
        def __init__(self, *args, **kwargs):
            pass

        async def __aenter__(self):
            return self

        async def __aexit__(self, *args):
            pass

    release = threading.Event()

    class DraftWriter(Writer):
        async def rewrite(self, prompt, temperature):
            await asyncio.to_thread(release.wait, 8)
            return await super().rewrite(prompt, temperature)

    for provider in providers.PROVIDERS.values():
        for key in provider.env:
            monkeypatch.delenv(key, raising=False)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "config"))
    monkeypatch.setattr(providers, "list_models", lambda *args, **kwargs: [])
    monkeypatch.setattr(engine, "JevScorer", Judge)
    monkeypatch.setattr(engine, "make_generator", lambda *args, **kwargs: DraftWriter())
    yield release
    release.set()


async def wait_for(pilot, predicate):
    async with asyncio.timeout(5):
        while not predicate():
            await pilot.pause(0.05)


def test_first_use_load_run_copy_save_and_reuse(tmp_path, monkeypatch, local_run):
    source = tmp_path / "draft.md"
    source.write_text(SOURCE)
    saved = tmp_path / "my result.txt"
    copied = []
    completed = []
    monkeypatch.setattr(app, "clipboard_read", lambda: SOURCE)

    def copy(text):
        copied.append(text)
        return True

    monkeypatch.setattr(app, "clipboard_write", copy)
    run_folder = tmp_path / "run"
    application = DeslopApp(
        runner.load_settings(), out_dir=run_folder, on_finish=completed.append
    )
    application.animation_level = "none"

    async def scenario():
        async with application.run_test(size=(150, 48)) as pilot:
            setup = application.screen
            assert isinstance(setup, SetupScreen)
            field = setup.query_one(TextArea)
            assert field.has_focus

            await pilot.press("ctrl+r")
            problems = str(setup.query_one("#problems", Static).render())
            assert "OPENROUTER_API_KEY" in problems
            assert "text" in problems.lower()
            assert application.last_run is None

            monkeypatch.setenv("OPENROUTER_API_KEY", "local-test-placeholder")
            await pilot.press("ctrl+o")
            assert isinstance(application.screen, PromptDialog)
            await pilot.resize_terminal(34, 10)
            answer = application.screen.query_one(Input)
            assert (
                answer.has_focus and 0 <= answer.region.y < answer.region.bottom <= 10
            )
            confirm = application.screen.query_one("#ok")
            assert 0 <= confirm.region.y < confirm.region.bottom <= 10
            await pilot.press("escape")
            assert application.screen is setup and not field.text

            await pilot.press("ctrl+o")
            application.screen.query_one(Input).value = str(source)
            await pilot.press("enter")
            assert field.text == SOURCE
            await pilot.resize_terminal(150, 48)
            await pilot.click("#clear")
            assert not field.text
            await pilot.click("#paste")
            assert field.text == SOURCE

            setup.query_one("#k", Input).value = "2"
            await pilot.press("ctrl+r")
            assert isinstance(application.screen, RunScreen)
            run = application.last_run
            await wait_for(pilot, lambda: bool(run.state.cands))
            assert run.alive
            dashboard = application.screen.query_one(Dashboard)
            assert dashboard.has_focus
            await pilot.press("g")
            assert isinstance(application.screen, RunMenu)
            await pilot.resize_terminal(48, 20)
            menu = application.screen.query_one(OptionList)
            menu.highlighted = menu.get_option_index("log")
            await pilot.press("enter")
            assert dashboard.section == "log"
            await pilot.press("escape")
            assert dashboard.section is None and not run.state.stop_requested

            local_run.set()
            await wait_for(pilot, lambda: bool(completed))
            assert run.state.success and completed == [run]
            assert (run_folder / "input.txt").read_text() == SOURCE
            assert (run_folder / "best.txt").read_text() == EDITED
            assert all(
                (run_folder / name).is_file() for name in ("report.md", "events.jsonl")
            )
            assert runner.load_settings().k == 2

            await pilot.press("c", "w")
            assert copied == [EDITED]
            assert isinstance(application.screen, PromptDialog)
            await pilot.resize_terminal(16, 3)
            assert application.screen.query_one(Input).has_focus
            await pilot.press("escape")
            assert not saved.exists()
            await pilot.resize_terminal(48, 20)

            saved.write_text("An earlier result.")
            await pilot.press("w")
            application.screen.query_one(Input).value = str(saved)
            await pilot.press("enter")
            assert saved.read_text() == "An earlier result."
            assert isinstance(application.screen, RunMenu)
            await pilot.press("escape")
            assert saved.read_text() == "An earlier result."

            await pilot.press("w")
            application.screen.query_one(Input).value = str(saved)
            await pilot.press("enter")
            choices = application.screen.query_one(OptionList)
            choices.highlighted = choices.get_option_index("replace")
            await pilot.press("enter")
            assert saved.read_text() == EDITED
            await pilot.press("u")
            assert application.screen is setup and field.text == EDITED

    try:
        asyncio.run(scenario())
    finally:
        local_run.set()
        if application.last_run:
            application.last_run.thread.join(timeout=5)


def test_invalid_run_folder_keeps_input_and_shows_a_recoverable_error(
    tmp_path, monkeypatch, local_run
):
    monkeypatch.setenv("OPENROUTER_API_KEY", "local-test-placeholder")
    blocked = tmp_path / "run [file]"
    blocked.write_text("Keep this file.")
    application = DeslopApp(runner.load_settings(), SOURCE, out_dir=blocked)
    local_run.set()

    async def scenario():
        async with application.run_test(size=(80, 24)) as pilot:
            setup = application.screen
            await pilot.press("ctrl+r")
            assert application.screen is setup and application.last_run is None
            assert setup.query_one(TextArea).text == SOURCE
            problems = str(setup.query_one("#problems", Static).render())
            assert "run files" in problems
            assert "run [file]" in problems
            assert "folder" in problems.lower()
            assert blocked.read_text() == "Keep this file."

            original = blocked.rename(tmp_path / "original [file]")
            await pilot.press("ctrl+r")
            assert isinstance(application.screen, RunScreen)
            await wait_for(pilot, lambda: not application.last_run.alive)
            assert (blocked / "input.txt").read_text() == SOURCE
            assert original.read_text() == "Keep this file."

    asyncio.run(scenario())


def test_two_runs_starting_in_the_same_second_keep_separate_records(
    tmp_path, monkeypatch, local_run
):
    class FixedClock:
        @staticmethod
        def now():
            return datetime(2026, 12, 3, 12)

    monkeypatch.setattr(runner, "datetime", FixedClock)
    monkeypatch.setattr(runner, "HERE", tmp_path)
    monkeypatch.setenv("OPENROUTER_API_KEY", "local-test-placeholder")
    local_run.set()
    inputs = [SOURCE, "Teams check the samples every day."]
    settings = runner.Settings(k=1, max_iters=1)

    with ThreadPoolExecutor(max_workers=2) as executor:
        starts = [executor.submit(runner.start, text, settings) for text in inputs]
        runs = [task.result(timeout=5) for task in starts]
    for run in runs:
        run.thread.join(timeout=5)
        assert not run.alive
    assert runs[0].out_dir != runs[1].out_dir
    assert [(run.out_dir / "input.txt").read_text() for run in runs] == inputs
    assert all((run.out_dir / "report.md").is_file() for run in runs)


def test_explicit_run_folder_preserves_unrelated_files_and_prior_records(
    tmp_path, monkeypatch, local_run
):
    monkeypatch.setenv("OPENROUTER_API_KEY", "local-test-placeholder")
    local_run.set()
    chosen = tmp_path / "chosen run"
    chosen.mkdir()
    note = chosen / "notes.md"
    note.write_text("An unrelated note.")
    settings = runner.Settings(k=1, max_iters=1)

    first = runner.start(SOURCE, settings, chosen)
    first.thread.join(timeout=5)
    assert not first.alive and first.out_dir == chosen
    report = (chosen / "report.md").read_bytes()
    with pytest.raises(runner.StartError, match="already has run files"):
        runner.start("Other text.", settings, chosen)
    assert (chosen / "input.txt").read_text() == SOURCE

    (chosen / "input.txt").rename(chosen / "old-input.txt")
    with pytest.raises(runner.StartError, match="already has run files"):
        runner.start("Other text.", settings, chosen)
    assert (chosen / "report.md").read_bytes() == report
    assert note.read_text() == "An unrelated note."
    assert not (chosen / "input.txt").exists()


def test_two_starts_cannot_reserve_the_same_explicit_folder(
    tmp_path, monkeypatch, local_run
):
    monkeypatch.setenv("OPENROUTER_API_KEY", "local-test-placeholder")
    local_run.set()
    chosen = tmp_path / "chosen run"
    settings = runner.Settings(k=1, max_iters=1)

    def launch(text):
        try:
            return runner.start(text, settings, chosen)
        except runner.StartError as error:
            return error

    with ThreadPoolExecutor(max_workers=2) as executor:
        outcomes = list(executor.map(launch, [SOURCE, "Other text."]))
    (run,) = [outcome for outcome in outcomes if isinstance(outcome, runner.Run)]
    (rejected,) = [
        outcome for outcome in outcomes if isinstance(outcome, runner.StartError)
    ]
    run.thread.join(timeout=5)
    assert not run.alive
    assert "already has run files" in str(rejected)
    assert (chosen / "input.txt").read_text() == run.text
