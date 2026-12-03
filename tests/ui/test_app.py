import asyncio
import threading
from html import unescape

import pytest
from textual.widgets import Input, OptionList, Static

import engine
import providers
import runner
from providers import Member
from runner import Run, Settings
from state import Cand, RunState
from tests.support.app import (
    EDITED,
    SOURCE,
    Scorer,
    Writer,
    drive,
    fake_launcher,
    settle,
)
from ui.app import (
    Dashboard,
    DeslopApp,
    ModelPicker,
    PromptDialog,
    RunMenu,
    RunScreen,
    SetupScreen,
)

pytestmark = pytest.mark.usefixtures("keys")


def test_setup_screen_lists_the_team_and_every_provider(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert isinstance(screen, SetupScreen)
        assert screen.query_one("#team").row_count == 1
        status = str(screen.query_one("#provider-status").render())
        assert (
            "OpenRouter" in status and "Groq" in status and "Meta Model API" in status
        )
        assert (
            "META_MUSE_API_KEY" in status
        )  # no key set: it names the variable, never a value

    drive(scenario, tmp_path)


def test_picker_adds_marked_models_from_two_providers_and_flags_unpriced_ones(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pilot.press("ctrl+n")
        await settle(pilot)
        picker = app.screen
        assert isinstance(picker, ModelPicker)
        picker.query_one("#provider-list").highlighted = 1  # groq
        await settle(pilot)
        table = picker.query_one("#models")
        assert table.row_count == 2
        picker.set_focus(table)
        await pilot.press(
            "space"
        )  # the table is sorted by name: allam-2-7b first, and no price is listed for it anywhere
        await pilot.press("down", "space")  # openai/gpt-oss-20b: Groq lists its price
        await pilot.press("ctrl+s")
        await settle(pilot)
        assert app.screen is screen
        specs = [m.spec for m in screen.team]
        assert specs == [
            "openrouter:deepseek/deepseek-v4-flash",
            "groq:allam-2-7b",
            "groq:openai/gpt-oss-20b",
        ]
        assert screen.team[1].billing == "unpriced"
        assert screen.team[2].billing == "tokens"
        await pilot.press("ctrl+r")  # a model with no price blocks the run
        await settle(pilot)
        assert isinstance(app.screen, SetupScreen)
        assert "no known price" in str(screen.query_one("#problems").render())

    drive(scenario, tmp_path)


def test_set_price_unblocks_the_run_and_a_run_shows_its_dashboard(tmp_path):
    team = Settings(team=[Member("groq", "allam-2-7b")])

    async def scenario(app, pilot, calls):
        screen = app.screen
        screen.action_open_setup_panel("writer-panel")
        await pilot.pause()
        screen.query_one("#team").focus()
        await pilot.press("p")
        await settle(pilot)
        assert isinstance(app.screen, PromptDialog)
        app.screen.query_one("Input").value = "0.2, 0.4"
        await pilot.press("enter")
        await settle(pilot)
        assert (screen.team[0].price_in, screen.team[0].price_out) == (0.2, 0.4)
        screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot, 1.5)
        assert len(calls) == 1 and calls[0][0] == SOURCE
        assert isinstance(app.screen, RunScreen)
        assert app.last_run.state.text == EDITED
        shot = app.export_screenshot()
        assert app.last_run.state.outcome_code in shot
        app.screen.action_section("header")
        await pilot.pause()
        assert "allam-2-7b@groq" in app.export_screenshot()
        await pilot.press("u")  # use the result as the next input
        await settle(pilot)
        assert isinstance(app.screen, SetupScreen)
        assert app.screen.query_one("#text").text == EDITED

    app, calls = drive(scenario, tmp_path, team)
    assert (
        runner.load_settings().team[0].price_in == 0.2
    )  # the team and price are remembered, nothing else about the run


def test_empty_text_and_empty_team_are_reported_not_started(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pilot.press("ctrl+r")
        await settle(pilot)
        shown = str(screen.query_one("#problems").render())
        assert (
            "Type or paste text, or load a text file." in shown
            and "team is empty" in shown
        )
        assert not calls

    drive(scenario, tmp_path, Settings(team=[]))


def test_auto_start_opens_the_run_at_once(tmp_path):
    async def scenario(app, pilot, calls):
        await settle(pilot, 1.0)
        assert isinstance(app.screen, RunScreen)
        assert calls[0][0] == SOURCE

    drive(scenario, tmp_path, text=SOURCE, auto_start=True)


def test_invalid_number_focuses_the_field_instead_of_starting(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        screen.set_text(SOURCE)
        screen.query_one("#k").value = "0"
        await pilot.press("ctrl+r")
        await settle(pilot)
        assert not calls and isinstance(app.screen, SetupScreen)

    drive(scenario, tmp_path)


def test_the_result_is_delivered_when_the_run_ends_not_when_the_window_closes(tmp_path):
    delivered = []

    async def scenario(app, pilot, calls):
        await settle(pilot, 1.5)
        assert [r.output() for r in delivered] == [
            EDITED
        ]  # still on the run screen: nothing waited for a key or a clean exit
        assert isinstance(app.screen, RunScreen)

    drive(scenario, tmp_path, text=SOURCE, auto_start=True, on_finish=delivered.append)


def test_deslop_opens_the_app_in_ghostty_unless_already_there_or_told_not_to(
    tmp_path, monkeypatch
):
    import deslop

    source = tmp_path / "draft.md"
    source.write_text(SOURCE)
    opened = []
    monkeypatch.setattr(
        deslop, "relaunch_in_ghostty", lambda argv: opened.append(argv) or True
    )
    monkeypatch.delenv("TERM_PROGRAM", raising=False)
    monkeypatch.delenv("DESLOP_NO_GHOSTTY", raising=False)
    assert deslop.main([str(source), "--tui", "--budget", "0.5"]) == 0
    assert opened == [[str(source), "--tui", "--budget", "0.5"]]
    opened.clear()
    for env, argv in (
        ({"TERM_PROGRAM": "ghostty"}, ["--tui"]),
        ({}, ["--tui", "--here"]),
        ({"DESLOP_NO_GHOSTTY": "1"}, ["--tui"]),
    ):
        for k, v in env.items():
            monkeypatch.setenv(k, v)
        assert (
            deslop.main([str(source), *argv]) == 2
        )  # no terminal under pytest: it tried to open the app here, not in Ghostty
        for k in env:
            monkeypatch.delenv(k)
    assert not opened


def test_an_app_run_has_no_limits_and_ends_only_when_you_stop_it(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert (
            not screen.query("#budget")
            and not screen.query("#max_iters")
            and not screen.query("#minutes")
            and not screen.query("#patience")
        )
        screen.query_one("#target").value = "3"
        assert screen.collect() is None  # out of range: refused, field focused
        screen.query_one("#target").value = ""
        screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot, 1.5)
        settings = calls[0][1]
        cfg = settings.config()
        assert settings.endless and cfg.endless
        assert (cfg.budget, cfg.max_iters, cfg.time_limit) == (None, None, None)

    drive(
        scenario,
        tmp_path,
        Settings(
            team=[Member("openrouter", "deepseek/deepseek-v4-flash")],
            budget=0.5,
            max_iters=3,
            time_limit=60,
        ),
    )


def test_second_stop_press_stops_now(tmp_path):
    async def scenario(app, pilot, calls):
        await settle(pilot, 0.5)
        run_screen = app.screen
        assert isinstance(run_screen, RunScreen)
        run = app.last_run
        assert run.alive  # the writer takes 30 s
        await pilot.press("s")
        assert run.state.stop_requested and not run.state.abort_requested
        await pilot.press("s")
        assert run.state.abort_requested
        await settle(pilot, 2.5)
        assert (
            not run.alive
        )  # in-flight tries were dropped, so it ended long before 30 s
        assert "dropped" in run.state.outcome

    drive(scenario, tmp_path, text=SOURCE, auto_start=True, delay=30)


def test_run_details_return_to_overview_without_stopping_and_keep_menu_at_high_zoom(
    tmp_path,
):
    state = RunState(cfg={}, source_text=SOURCE, text=EDITED, status="running")
    done = threading.Event()
    worker = threading.Thread(target=done.wait, daemon=True)
    worker.start()
    run = Run(state, worker, {}, tmp_path, SOURCE)
    app = DeslopApp(Settings(team=[]), SOURCE)

    async def scenario():
        async with app.run_test(size=(16, 3)) as pilot:
            screen = RunScreen(run)
            await app.push_screen(screen)
            dashboard = screen.query_one(Dashboard)
            footer = screen.query_one("#run-shortcuts", Static)

            await pilot.click(footer, offset=(1, 0))
            assert isinstance(app.screen, RunMenu)
            menu = app.screen.query_one(OptionList)
            await pilot.press(
                "home", *(["down"] * menu.get_option_index("log")), "enter"
            )
            assert dashboard.section == "log"
            await pilot.press("escape", "escape")
            assert dashboard.section is None

            await pilot.resize_terminal(48, 20)
            await pilot.click(footer, offset=(1, 0))
            menu = app.screen.query_one(OptionList)
            assert "Enter Select" in " ".join(unescape(app.export_screenshot()).split())
            await pilot.press(
                "home", *(["down"] * menu.get_option_index("params")), "enter"
            )
            assert dashboard.section == "params"
            label = str(footer.render())
            await pilot.click(footer, offset=(label.index("Esc Overview") + 1, 0))
            assert dashboard.section is None
            assert not state.stop_requested and not state.abort_requested

    try:
        asyncio.run(scenario())
    finally:
        done.set()
        worker.join()


def test_run_menu_follows_available_actions_and_saves_finished_result(tmp_path):
    state = RunState(cfg={}, source_text=SOURCE, text=EDITED, status="running")
    done = threading.Event()
    worker = threading.Thread(target=done.wait, daemon=True)
    worker.start()
    run = Run(state, worker, {"text": EDITED}, tmp_path, SOURCE)
    app = DeslopApp(Settings(team=[]), SOURCE)
    saved = tmp_path / "result.txt"

    async def scenario():
        async with app.run_test(size=(48, 20)) as pilot:
            screen = RunScreen(run)
            await app.push_screen(screen)
            await pilot.press("g")
            menu = app.screen.query_one(OptionList)
            ids = {option.id for option in menu.options}
            assert "key:copy" not in ids and "key:spotlight(1)" not in ids
            assert "key:stop_after_round" in ids

            state.cands.append(Cand(k=0, focus="", model="openrouter:test"))
            await settle(pilot)
            assert "key:spotlight(1)" in {option.id for option in menu.options}
            await pilot.press("escape", "right", "v")
            assert state.spotlight == 0 and state.diff_mode == "source"
            await pilot.press("t")
            assert state.spotlight is None and state.diff_mode == "clean"
            assert screen.query_one(Dashboard).section == "text"
            await pilot.press("v")
            assert state.diff_mode != "clean"

            await pilot.press("g")
            menu = app.screen.query_one(OptionList)
            state.status = "done"
            done.set()
            worker.join()
            await settle(pilot)
            ids = {option.id for option in menu.options}
            assert {"key:copy", "key:save"} <= ids
            assert {"key:stop_after_round", "key:stop_now"}.isdisjoint(ids)

            menu.highlighted = menu.get_option_index("key:save")
            await pilot.press("enter")
            assert isinstance(app.screen, PromptDialog)
            app.screen.query_one(Input).value = str(saved)
            await pilot.press("enter")
            assert saved.read_text() == EDITED
            footer = str(screen.query_one("#run-shortcuts", Static).render())
            assert "c Copy" in footer and "w Save" in footer

    try:
        asyncio.run(scenario())
    finally:
        done.set()
        worker.join()


@pytest.mark.parametrize("size", [(33, 10), (16, 3)])
def test_save_at_high_zoom_keeps_the_file_name_and_actions_visible(tmp_path, size):
    state = RunState(cfg={}, source_text=SOURCE, text=EDITED, status="done")
    run = Run(
        state,
        threading.Thread(),
        {"text": EDITED},
        tmp_path / ("run-folder-" * 12),
        SOURCE,
    )
    app = DeslopApp(Settings(team=[]), SOURCE)
    saved = tmp_path / "result.txt"

    async def scenario():
        async with app.run_test(size=size) as pilot:
            await app.push_screen(RunScreen(run))
            await pilot.press("w")
            assert isinstance(app.screen, PromptDialog)
            entry = app.screen.query_one(Input)
            button = app.screen.query_one("#ok")
            assert (
                entry.has_focus and 0 <= entry.region.y < entry.region.bottom <= size[1]
            )
            assert 0 <= button.region.y < button.region.bottom <= size[1]
            screenshot = " ".join(unescape(app.export_screenshot()).split())
            assert "deslopified.txt" in screenshot and "Enter Save" in screenshot
            assert ("Esc back" if size[0] < 19 else "Esc Cancel") in screenshot
            await pilot.press("escape")
            assert isinstance(app.screen, RunScreen)

            await pilot.press("w")
            app.screen.query_one(Input).value = str(saved)
            await pilot.press("enter")
            assert saved.read_text() == EDITED

    asyncio.run(scenario())


# --------------------------------------------------------------------------- the same model more than once
def test_a_model_with_copies_writes_that_many_shares_of_the_tries(tmp_path):
    class Counting(Writer):
        def __init__(self):
            super().__init__()
            self.calls = 0

        async def rewrite(self, prompt, temperature):
            self.calls += 1
            return await super().rewrite(prompt, temperature)

    a, b = Counting(), Counting()
    cfg = engine.Config(
        k=6,
        max_iters=1,
        repair=False,
        tolerance=0,
        polish=0,
        contrast_share=0,
        copies={"x:a": 2},
    )
    st = RunState(cfg={"writers": ["x:a", "x:b"]}, source_text=SOURCE)
    asyncio.run(engine.run(cfg, st, Scorer(), {"x:a": a, "x:b": b}, SOURCE))
    assert (a.calls, b.calls) == (4, 2)  # six tries, three shares: two for a, one for b


def test_settings_remember_a_model_added_twice():
    s = Settings(
        team=[
            Member("groq", "allam-2-7b"),
            Member("ollama", "glm-5.3-flash"),
            Member("groq", "allam-2-7b"),
        ]
    )
    back = Settings.from_dict(s.to_dict())
    assert [m.spec for m in back.team] == [
        "groq:allam-2-7b",
        "ollama:glm-5.3-flash",
        "groq:allam-2-7b",
    ]
    assert s.config().copies == {"groq:allam-2-7b": 2, "ollama:glm-5.3-flash": 1}
    assert s.config().writers == [
        "groq:allam-2-7b",
        "ollama:glm-5.3-flash",
    ]  # the engine still sees each model once


def test_a_model_listed_twice_is_two_writers():
    members = providers.resolve_members(
        ["ollama:glm-5.3-flash", "ollama:glm-5.3-flash", "ollama:other"]
    )
    assert [m.spec for m in members] == [
        "ollama:glm-5.3-flash",
        "ollama:glm-5.3-flash",
        "ollama:other",
    ]


def test_any_model_can_be_added_again_as_another_writer(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert str(screen.query_one("#add").label) == "Add writer"
        for _ in range(
            2
        ):  # the picker lists deepseek first, and it is already on the team
            await pilot.press("ctrl+n")
            await settle(pilot)
            picker = app.screen
            assert isinstance(picker, ModelPicker)
            picker.set_focus(picker.query_one("#models"))
            await pilot.press("enter")
            await settle(pilot)
        assert [m.spec for m in screen.team] == [
            "openrouter:deepseek/deepseek-v4-flash"
        ] * 3
        assert screen.query_one("#team").row_count == 3
        screen.query_one("#team").focus()
        await pilot.press("d")  # removes the selected row only
        assert len(screen.team) == 2
        assert screen.query_one("#team").row_count == 2
        assert "2 writers on the team" in str(screen.query_one("#team-count").render())

    drive(scenario, tmp_path)


def test_setup_screen_scrolls_to_start_in_a_short_window(tmp_path):
    """A zoomed-in terminal leaves few rows; the Start button and options must stay reachable."""
    calls = []
    app = DeslopApp(
        Settings(team=[Member("openrouter", "deepseek/deepseek-v4-flash")]),
        "",
        launcher=fake_launcher(tmp_path, calls),
    )

    async def go():
        async with app.run_test(size=(150, 30)) as pilot:
            await pilot.pause()
            screen = app.screen
            screen.query_one("#run-settings").collapsed = False
            await settle(pilot)
            start = screen.query_one("#start")
            start.scroll_visible(animate=False)
            await settle(pilot)
            assert start.region.y >= 1 and start.region.bottom <= screen.size.height - 1
            assert screen.get_widget_at(*start.region.center)[0] is start

    asyncio.run(go())


async def pick_escalation(app, pilot, provider_row, model_row):
    screen = app.screen
    screen.action_open_setup_panel("writer-panel")
    await pilot.pause()
    screen.query_one("#escalate-pick").focus()
    await pilot.press("enter")
    await settle(pilot)
    picker = app.screen
    assert isinstance(picker, ModelPicker) and picker.single
    picker.query_one("#provider-list").highlighted = provider_row
    await settle(pilot)
    table = picker.query_one("#models")
    picker.set_focus(table)
    table.move_cursor(row=model_row)
    await pilot.press("space")  # marking does nothing in a single choice
    assert not picker.marked
    await pilot.press("enter")
    await settle(pilot)


def test_the_escalation_writer_is_chosen_with_the_picker_and_reaches_the_run(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        assert "Off" in str(screen.query_one("#escalate-name").render())
        await pick_escalation(
            app, pilot, 1, 1
        )  # groq, openai/gpt-oss-20b: Groq lists its price
        assert (
            app.screen is screen and screen.escalate.spec == "groq:openai/gpt-oss-20b"
        )
        assert "groq:openai/gpt-oss-20b" in str(
            screen.query_one("#escalate-name").render()
        )
        screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot, 1.0)
        assert len(calls) == 1

    _, calls = drive(scenario, tmp_path)
    assert calls[0][1].escalate.spec == "groq:openai/gpt-oss-20b"
    assert calls[0][1].config().escalate == "groq:openai/gpt-oss-20b"
    assert runner.load_settings().escalate.spec == "groq:openai/gpt-oss-20b"


def test_an_unpriced_escalation_writer_is_asked_for_its_price_and_can_be_cleared(
    tmp_path,
):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pick_escalation(
            app, pilot, 1, 0
        )  # groq, allam-2-7b: no price listed anywhere
        assert isinstance(app.screen, PromptDialog)
        app.screen.query_one("Input").value = "0.2, 0.4"
        await pilot.press("enter")
        await settle(pilot)
        assert (
            screen.escalate.spec,
            screen.escalate.price_in,
            screen.escalate.price_out,
        ) == ("groq:allam-2-7b", 0.2, 0.4)
        assert "$0.2 input, $0.4 output per million tokens" in str(
            screen.query_one("#escalate-name").render()
        )
        screen.query_one("#escalate-clear").focus()
        await pilot.press("enter")
        await settle(pilot)
        assert screen.escalate is None and screen.collect().escalate is None

    drive(scenario, tmp_path)


def test_an_unpriced_escalation_writer_is_reported_before_the_run(tmp_path):
    async def scenario(app, pilot, calls):
        screen = app.screen
        await pick_escalation(app, pilot, 1, 0)
        await pilot.press("escape")  # leave the price unset
        await settle(pilot)
        screen.set_text(SOURCE)
        await pilot.press("ctrl+r")
        await settle(pilot)
        assert not calls and "Fallback writer" in str(
            screen.query_one("#problems").render()
        )

    drive(scenario, tmp_path)
