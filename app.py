"""The app: build a writer team from every provider you have a key for, give it a text, watch the run, take the result.

    setup screen  team (add / price / remove / test) | the text (type, paste, load a file) | options        ctrl+r starts
    run screen    the live dashboard from tui.py: v changes the text view, ←/→ spotlight a try          s stops, then c copies the result

The screen only reads `RunState` snapshots from the run thread (`runner.start`), exactly as the old dashboard did, and it never shows a key.
"""
from __future__ import annotations

import asyncio
import shutil
import subprocess
from dataclasses import replace
from pathlib import Path
from typing import Callable

from rich.console import RenderableType
from rich.text import Text
from textual import work
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Horizontal, Vertical, VerticalScroll
from textual.screen import ModalScreen, Screen
from textual.widget import Widget
from textual.widgets import Button, Collapsible, DataTable, Footer, Header, Input, OptionList, Select, Static, TextArea
from textual.widgets.option_list import Option

import engine
from battery import BATTERY
import providers
import runner
import spec
import tui
from providers import Member, ModelInfo
from runner import Run, Settings

TEST_PROMPT = "CURRENT TEXT:\nIt is, truly, a robust and seamless tool.\n\nFOCUS FOR THIS ATTEMPT: Cut filler and stock words. Change nothing else."
PICKER_ROWS = 300  # a listing can hold 400+ models; the table shows the best matches and says how many it left out


# --------------------------------------------------------------------------- the system clipboard
def clipboard_read() -> str | None:
    for cmd in (["pbpaste"], ["wl-paste", "-n"], ["xclip", "-selection", "clipboard", "-o"], ["xsel", "-ob"]):
        if shutil.which(cmd[0]):
            try:
                return subprocess.run(cmd, capture_output=True, text=True, timeout=5, check=True).stdout
            except (OSError, subprocess.SubprocessError):
                continue
    return None


def clipboard_write(text: str) -> bool:
    for cmd in (["pbcopy"], ["wl-copy"], ["xclip", "-selection", "clipboard"], ["xsel", "-ib"]):
        if shutil.which(cmd[0]):
            try:
                subprocess.run(cmd, input=text, text=True, timeout=5, check=True)
                return True
            except (OSError, subprocess.SubprocessError):
                continue
    return False


def price_cell(m: Member | ModelInfo) -> str:
    """'0.10 · 0.50' dollars per million tokens in/out, 'plan' for a subscription, 'reported' when the provider returns each call's cost, '?' if unknown."""
    provider = providers.PROVIDERS[m.provider]
    if provider.billing == "flat":
        return "plan"
    if provider.billing == "reported" and (m.price_in is None or m.price_out is None):
        return "reported"
    if isinstance(m, Member) and m.unmetered:
        return "not counted"
    if m.price_in is None or m.price_out is None:
        return "?"
    return f"{m.price_in:g} · {m.price_out:g}"


# --------------------------------------------------------------------------- small dialogs
class PromptDialog(ModalScreen[str | None]):
    BINDINGS = [Binding("escape", "cancel", "Cancel")]

    def __init__(self, title: str, hint: str = "", value: str = "", placeholder: str = ""):
        super().__init__()
        self.title_text, self.hint, self.value, self.placeholder = title, hint, value, placeholder

    def compose(self) -> ComposeResult:
        with Vertical(id="dialog"):
            yield Static(self.title_text, classes="title")
            if self.hint:
                yield Static(self.hint, classes="hint")
            yield Input(self.value, placeholder=self.placeholder, id="answer")
            with Horizontal(classes="buttons"):
                yield Button("OK", id="ok", variant="primary")
                yield Button("Cancel", id="cancel")

    def on_mount(self) -> None:
        self.query_one(Input).focus()

    def on_input_submitted(self, event: Input.Submitted) -> None:
        self.dismiss(event.value)

    def on_button_pressed(self, event: Button.Pressed) -> None:
        self.dismiss(self.query_one(Input).value if event.button.id == "ok" else None)

    def action_cancel(self) -> None:
        self.dismiss(None)


class ModelPicker(ModalScreen[list[ModelInfo]]):
    """Pick writer models: providers on the left (a tick means its key is set), that provider's models on the right with prices."""

    BINDINGS = [Binding("escape", "cancel", "Cancel"), Binding("space", "mark", "Mark"), Binding("ctrl+s", "confirm", "Add marked")]

    def __init__(self, on_team: set[str], lister: Callable[[str], list[ModelInfo]] | None = None, *, single: bool = False):
        super().__init__()
        self.single = single  # choose one model (the escalation writer): enter takes the highlighted row, nothing is marked
        self.on_team = on_team
        self.lister = lister or providers.list_models
        self.current: str | None = None
        self.cache: dict[str, list[ModelInfo]] = {}
        self.marked: dict[str, ModelInfo] = {}
        self.sort_by, self.reverse = "model", False
        self.shown: list[ModelInfo] = []

    def compose(self) -> ComposeResult:
        with Vertical(id="picker"):
            yield Static("Choose the escalation writer" if self.single else "Add writers", classes="title")
            with Horizontal(id="picker-body"):
                yield OptionList(*[Option(self._provider_label(p), id=p.id) for p in providers.PROVIDERS.values()], id="provider-list")
                with Vertical(id="model-pane"):
                    yield Input(placeholder="filter models: type part of a name", id="filter")
                    yield DataTable(id="models", cursor_type="row", zebra_stripes=True)
                    yield Static("", id="picker-status", classes="hint")
            yield Static("enter chooses the highlighted model; it writes only the one-sentence edits of a part that has stalled · click a column title to sort · tab switches pane · esc cancels"
                         if self.single else
                         "space marks a model, enter adds the marked ones (or the highlighted one); ● = already on the team (you can add it again) · click a column title to sort · tab switches pane · esc cancels", classes="hint")

    @staticmethod
    def _provider_label(p: providers.Provider) -> Text:
        t = Text()
        t.append("✔ " if p.key() else "✘ ", style="green" if p.key() else "red")
        t.append(p.label)
        return t

    def on_mount(self) -> None:
        table = self.query_one("#models", DataTable)
        table.add_column("", key="mark", width=2)
        table.add_column("model", key="model")
        table.add_column("context", key="context")
        table.add_column("$/M in", key="in")
        table.add_column("$/M out", key="out")
        options = self.query_one("#provider-list", OptionList)
        first = next((i for i, p in enumerate(providers.PROVIDERS.values()) if p.key()), 0)
        options.highlighted = first
        self.query_one("#filter", Input).focus()

    # -- loading a provider's models ------------------------------------------------------------------------------------------
    def on_option_list_option_highlighted(self, event: OptionList.OptionHighlighted) -> None:
        pid = event.option.id
        if pid is None or pid == self.current:
            return
        self.current = pid
        if pid in self.cache:
            self.render_models()
            return
        self.set_status(f"loading {providers.PROVIDERS[pid].label} models…")
        self.query_one("#models", DataTable).clear()
        self.fetch(pid)

    @work(thread=True, exclusive=True, group="models")
    def fetch(self, pid: str) -> None:
        try:
            models, error = self.lister(pid), ""
        except providers.ProviderError as e:
            models, error = [], str(e)
        except Exception as e:  # a listing must never take the app down
            models, error = [], f"{type(e).__name__}: {e}"
        self.app.call_from_thread(self.loaded, pid, models, error)

    def loaded(self, pid: str, models: list[ModelInfo], error: str) -> None:
        if error:
            if pid == self.current:
                self.query_one("#models", DataTable).clear()
                self.set_status(f"✘ {error}")
            return
        self.cache[pid] = models
        if pid == self.current:
            self.render_models()

    def set_status(self, text: str) -> None:
        self.query_one("#picker-status", Static).update(text)

    # -- the table ------------------------------------------------------------------------------------------------------------
    def render_models(self) -> None:
        pid = self.current
        if pid is None or pid not in self.cache:
            return
        needle = self.query_one("#filter", Input).value.strip().lower()
        models = [m for m in self.cache[pid] if needle in m.id.lower() or needle in m.name.lower()]
        keys = {"model": lambda m: m.id.lower(), "context": lambda m: m.context or 0, "in": lambda m: (m.price_in is None, m.price_in or 0.0),
                "out": lambda m: (m.price_out is None, m.price_out or 0.0)}
        models.sort(key=keys[self.sort_by], reverse=self.reverse)
        self.shown = models[:PICKER_ROWS]
        table = self.query_one("#models", DataTable)
        table.clear()
        for m in self.shown:
            mark = Text("✓", style="bold green") if m.spec in self.marked else Text("●", style="cyan") if m.spec in self.on_team else Text(" ")
            ctx = f"{m.context // 1000}k" if m.context else ""
            flat = providers.PROVIDERS[m.provider].billing == "flat"
            pin, pout = ("plan", "plan") if flat else tuple("?" if x is None else f"{x:g}" for x in (m.price_in, m.price_out))
            table.add_row(mark, m.id, ctx, pin, pout, key=m.id)
        extra = f" · showing the first {PICKER_ROWS}, narrow the filter" if len(models) > PICKER_ROWS else ""
        self.set_status(f"{len(models)} of {len(self.cache[pid])} models{extra} · {len(self.marked)} marked")

    def on_input_changed(self, event: Input.Changed) -> None:
        if event.input.id == "filter":
            self.render_models()

    def on_input_submitted(self, event: Input.Submitted) -> None:
        if event.input.id == "filter":
            self.query_one("#models", DataTable).focus()

    def on_data_table_header_selected(self, event: DataTable.HeaderSelected) -> None:
        name = str(event.column_key.value)
        if name in ("model", "context", "in", "out"):
            self.reverse = not self.reverse if self.sort_by == name else False
            self.sort_by = name
            self.render_models()

    def _cursor_model(self) -> ModelInfo | None:
        table = self.query_one("#models", DataTable)
        if not self.shown or table.cursor_row >= len(self.shown):
            return None
        return self.shown[table.cursor_row]

    def check_action(self, action: str, parameters: tuple) -> bool | None:
        return not (self.single and action in ("mark", "confirm"))  # one choice: enter on a row, no marking

    def action_mark(self) -> None:
        m = self._cursor_model()
        if m is None or not isinstance(self.focused, DataTable):
            return
        if m.spec in self.marked:
            del self.marked[m.spec]
        else:
            self.marked[m.spec] = m
        row = self.query_one("#models", DataTable).cursor_row
        self.render_models()
        self.query_one("#models", DataTable).move_cursor(row=row)

    def on_data_table_row_selected(self, event: DataTable.RowSelected) -> None:
        self.action_confirm()

    def action_confirm(self) -> None:
        picked = list(self.marked.values())
        if not picked:
            m = self._cursor_model()
            if m is not None:
                picked = [m]
        self.dismiss(picked)

    def action_cancel(self) -> None:
        self.dismiss([])


# --------------------------------------------------------------------------- the setup screen
class TeamTable(DataTable):
    BINDINGS = [Binding("a", "screen.add", "Add writer"), Binding("p", "screen.price", "Set price"), Binding("delete,backspace,d", "screen.remove", "Remove"),
                Binding("t", "screen.test", "Test team")]


class SetupScreen(Screen):
    HORIZONTAL_BREAKPOINTS = [(0, "-narrow"), (110, "-wide")]
    BINDINGS = [Binding("ctrl+r", "start", "Start"), Binding("ctrl+n", "add", "Add writer"), Binding("ctrl+t", "test", "Test team"), Binding("ctrl+o", "load", "Load file")]

    def __init__(self, settings: Settings, text: str = ""):
        super().__init__()
        self.settings = settings
        self.team: list[Member] = list(settings.team)
        self.escalate: Member | None = settings.escalate
        self.initial_text = text
        self.status: dict[str, Text] = {}

    # -- layout ---------------------------------------------------------------------------------------------------------------
    def compose(self) -> ComposeResult:
        s = self.settings
        yield Header(show_clock=False)
        with Horizontal(id="main"):
            with Vertical(id="left"):
                yield Static("Writer team", classes="title")
                yield TeamTable(id="team", cursor_type="row", zebra_stripes=True)
                with Horizontal(classes="buttons"):
                    yield Button("Add writer", id="add", variant="primary")
                    yield Button("Set price", id="price")
                    yield Button("Remove", id="remove")
                    yield Button("Test team", id="test")
                yield Static("", id="team-note", classes="hint")
                with Horizontal(classes="escalate"):
                    yield Static("escalate to", classes="label")
                    yield Static("", id="escalate-name")
                    yield Button("Choose…", id="escalate-pick")
                    yield Button("Clear", id="escalate-clear")
                yield Static("Providers", classes="title")
                yield Static("", id="provider-status")
            with Vertical(id="right"):
                yield Static("Text to deslopify", classes="title")
                yield TextArea(self.initial_text, id="text", soft_wrap=True, placeholder="Type or paste the text here, or load a file.")
                with Horizontal(classes="buttons"):
                    yield Static("", id="count")
                    yield Button("Load file…", id="load")
                    yield Button("Paste clipboard", id="paste")
                    yield Button("Clear", id="clear")
                yield Static("Options", classes="title")
                with Horizontal(classes="options"):
                    yield Static("profile", classes="label")
                    yield Select([("general", "general"), ("academic: protect citations, quotes, numbers", "academic")], value=s.profile, allow_blank=False, id="profile")
                    yield Static("judge", classes="label")
                    yield Select([(s.judge, s.judge)], value=s.judge, allow_blank=False, id="judge")
                with Horizontal(classes="options"):
                    yield Static("tries/round", classes="label")
                    yield Input(str(s.k), type="integer", id="k")
                    yield Static("keep words", classes="label")
                    yield Input(s.allow, placeholder="robust,landscape", id="allow", tooltip="Stock words that may stay in the text")
                yield Static(f"All {len(BATTERY)} criteria must pass, followed by final document validation.", classes="hint")
                yield Static("Stopping", classes="title")
                yield Static("The run searches until the result passes, or you stop it: s stops after the round, x stops now. "
                             "Nothing else ends it: no budget, round, time or patience limit.", classes="hint")
                with Collapsible(title="More options", collapsed=True):
                    with Horizontal(classes="options"):
                        yield Static("polish", classes="label")
                        yield Input(str(s.polish), type="integer", id="polish", tooltip="Optional extra search after all floors pass; 0 stops at the first complete pass")
                        yield Static("mean aim", classes="label")
                        yield Input(f"{s.target_grade:g}" if s.target_grade else "", placeholder="off", type="number", id="target", tooltip="Optional polishing aim only. A diagnostic mean never waives a mandatory floor or final validation.")
                    with Horizontal(classes="options"):
                        yield Static("unit words", classes="label")
                        yield Input(str(s.unit_words), type="integer", id="unit_words")
                        yield Static("temperature", classes="label")
                        yield Input(s.temp, id="temp")
                    with Horizontal(classes="options"):
                        yield Static("audience", classes="label")
                        yield Input(s.audience, placeholder="source", id="audience", tooltip="The intended reader; source preserves the audience implied by the original")
                yield Static("", id="problems")
                yield Button("▶  Start deslopifying   ctrl+r", id="start", variant="success")
        yield Footer()

    def on_mount(self) -> None:
        self.title = "deslopify-me"
        self.sub_title = "build a team, paste a text, run"
        table = self.query_one("#team", DataTable)
        table.add_column("provider", key="provider")
        table.add_column("model", key="model")
        table.add_column("$/M in · out", key="price")
        table.add_column("check", key="check")
        self.refresh_team()
        self.set_escalation(self.escalate)
        self.update_count()
        self.query_one("#text" if self.team else "#add").focus()
        self.fetch_judges()

    @work(thread=True, exclusive=True, group="judges")
    def fetch_judges(self) -> None:
        try:
            ids = [m.id for m in providers.list_models(providers.OPENROUTER) if m.id.startswith("typesafe/")]
        except Exception:
            return
        self.app.call_from_thread(self.set_judges, ids)

    def set_judges(self, ids: list[str]) -> None:
        select = self.query_one("#judge", Select)
        current = runner.DEFAULT_JUDGE if select.value == Select.NULL else str(select.value)
        options = list(dict.fromkeys([runner.DEFAULT_JUDGE, current, *ids]))
        select.set_options([(name, name) for name in options])
        select.value = current

    # -- the team -------------------------------------------------------------------------------------------------------------
    def refresh_team(self) -> None:
        table = self.query_one("#team", DataTable)
        row = table.cursor_row
        table.clear()
        for m in self.team:
            prov = providers.PROVIDERS[m.provider]
            table.add_row(prov.label, m.model, Text(price_cell(m), style="red" if m.billing == "unpriced" else ""), self.status.get(m.spec, Text("")))
        if self.team:
            table.move_cursor(row=min(row, len(self.team) - 1))
        notes = [m.problem() for m in self.team if m.problem()]
        missing = sorted({providers.PROVIDERS[m.provider].env_hint for m in self.team if providers.PROVIDERS[m.provider].key() is None})
        text = Text()
        if not self.team:
            text.append("No writers yet: press a or “Add models”.", style="yellow")
        if notes:
            text.append("\n".join(f"✘ {n}" for n in notes) + "\nSelect the model and press p to set its price.", style="red")
        if missing:
            text.append(("\n" if text else "") + "✘ no key set for: " + ", ".join(missing), style="red")
        if not text and self.team:
            text.append(f"{len(self.team)} writer{'s' if len(self.team) > 1 else ''}. Each try is made by one of them; the Jev judge grades all of them. Add the same model again for more of its tries.", style="dim")
        self.query_one("#team-note", Static).update(text)
        lines = Text()
        for prov, ok in providers.provider_status():
            lines.append("✔ " if ok else "✘ ", style="green" if ok else "red")
            lines.append(f"{prov.label:<18}", style="" if ok else "dim")
            lines.append(f" {prov.env_hint if not ok else 'key found'}" + (f"  ({prov.billing})" if ok else "") + "\n", style="dim")
        lines.append("\nThe Jev judge always runs on OpenRouter.", style="dim")
        self.query_one("#provider-status", Static).update(lines)

    def selected_member(self) -> Member | None:
        table = self.query_one("#team", DataTable)
        return self.team[table.cursor_row] if self.team and table.cursor_row < len(self.team) else None

    def action_add(self) -> None:
        self.app.push_screen(ModelPicker({m.spec for m in self.team}), self.add_models)

    def add_models(self, picked: list[ModelInfo] | None) -> None:
        for info in picked or []:  # a model already on the team is added again as another writer
            known = next((m for m in self.team if m.spec == info.spec), None)
            self.team.append(known or providers.member_from(info))
        self.refresh_team()

    def action_remove(self) -> None:
        m = self.selected_member()
        if m is not None:
            del self.team[self.query_one("#team", DataTable).cursor_row]  # this row only; the same model may be on the team more than once
            if not any(x.spec == m.spec for x in self.team):
                self.status.pop(m.spec, None)
            self.refresh_team()

    def action_price(self) -> None:
        m = self.selected_member()
        if m is None:
            return
        if providers.PROVIDERS[m.provider].billing != "metered":
            self.notify(f"{providers.PROVIDERS[m.provider].label} bills by "
                        f"{'the cost it reports with each call' if providers.PROVIDERS[m.provider].billing == 'reported' else 'a plan'}, so a price is not used.", severity="warning")
            return
        current = "skip" if m.unmetered else f"{m.price_in:g},{m.price_out:g}" if m.price_in is not None and m.price_out is not None else ""

        def done(answer: str | None) -> None:
            if answer is None or not answer.strip():
                return
            try:
                pin, pout, skip = providers.parse_price(answer)
            except ValueError as e:
                self.notify(str(e), severity="error")
                return
            self.team[:] = [x.with_price(pin, pout, skip) if x.spec == m.spec else x for x in self.team]  # one price per model, however many rows it has
            self.refresh_team()

        self.app.push_screen(PromptDialog(f"Price of {m.spec}", "Dollars per million tokens, input then output: 0.10,0.50. Or “free”, or “skip” to leave this model's spend out of the budget.",
                                          current, "0.10,0.50"), done)

    def action_test(self) -> None:
        if not self.team:
            self.notify("Add a writer first.", severity="warning")
            return
        for m in self.team:
            self.status[m.spec] = Text("testing…", style="dim")
        self.refresh_team()
        self.test_team(list({m.spec: m for m in self.team}.values()))  # once per model

    @work(exclusive=True, group="test")
    async def test_team(self, team: list[Member]) -> None:
        async def one(m: Member) -> None:
            key = providers.PROVIDERS[m.provider].key()
            if key is None:
                self.set_check(m, Text(f"✘ {providers.PROVIDERS[m.provider].env_hint} not set", style="red"))
                return
            t0 = asyncio.get_running_loop().time()
            try:
                reply = await asyncio.wait_for(engine.make_generator(m, key).rewrite(TEST_PROMPT, 0.2), timeout=45)
                self.set_check(m, Text(f"✔ {asyncio.get_running_loop().time() - t0:.1f}s · replied {len(reply[0].split())} words", style="green"))
            except Exception as e:
                self.set_check(m, Text("✘ " + (engine.error_reason(e, 70) if not isinstance(e, asyncio.TimeoutError) else "no reply in 45 s"), style="red"))

        await asyncio.gather(*(one(m) for m in team))

    def set_check(self, m: Member, text: Text) -> None:
        self.status[m.spec] = text
        self.refresh_team()

    # -- the text -------------------------------------------------------------------------------------------------------------
    def update_count(self) -> None:
        words = spec.word_count(self.query_one("#text", TextArea).text)
        self.query_one("#count", Static).update(f"{words:,} words")

    def on_text_area_changed(self, event: TextArea.Changed) -> None:
        self.update_count()

    def set_text(self, text: str) -> None:
        self.query_one("#text", TextArea).load_text(text)
        self.update_count()

    def action_load(self) -> None:
        def done(answer: str | None) -> None:
            if not answer or not answer.strip():
                return
            path = Path(answer.strip().strip("'\"")).expanduser()
            try:
                self.set_text(path.read_text())
            except (OSError, UnicodeDecodeError) as e:
                self.notify(f"Cannot read {path}: {getattr(e, 'strerror', None) or type(e).__name__}", severity="error")

        self.app.push_screen(PromptDialog("Load a text file", "Path of a plain-text or Markdown file. It replaces the text above.", "", "~/Documents/draft.md"), done)

    def paste_clipboard(self) -> None:
        text = clipboard_read()
        if text is None:
            self.notify("No clipboard tool found. Paste with your terminal's paste shortcut instead.", severity="warning")
        elif text:
            self.query_one("#text", TextArea).insert(text)
        else:
            self.notify("The clipboard is empty.", severity="warning")

    # -- buttons --------------------------------------------------------------------------------------------------------------
    def on_button_pressed(self, event: Button.Pressed) -> None:
        {"add": self.action_add, "price": self.action_price, "remove": self.action_remove, "test": self.action_test, "load": self.action_load,
         "paste": self.paste_clipboard, "clear": lambda: self.set_text(""), "start": self.action_start,
         "escalate-pick": self.action_pick_escalation, "escalate-clear": lambda: self.set_escalation(None)}[str(event.button.id)]()

    # -- the escalation writer ------------------------------------------------------------------------------------------------
    def action_pick_escalation(self) -> None:
        current = {self.escalate.spec} if self.escalate else set()
        self.app.push_screen(ModelPicker(current, single=True), self.escalation_picked)

    def escalation_picked(self, picked: list[ModelInfo] | None) -> None:
        if not picked:
            return
        member = providers.member_from(picked[0])
        self.set_escalation(member)
        if member.billing == "unpriced":
            self.price_escalation()

    def price_escalation(self) -> None:
        m = self.escalate
        if m is None:
            return

        def done(answer: str | None) -> None:
            if answer is None or not answer.strip() or self.escalate is None:
                return
            try:
                self.set_escalation(self.escalate.with_price(*providers.parse_price(answer)))
            except ValueError as e:
                self.notify(f"Price of {m.spec}: {e}", severity="error")

        self.app.push_screen(PromptDialog(f"Price of {m.spec}", "It has no listed price. Dollars per million tokens, input then output: 0.10,0.50. "
                                          "Or “free”, or “skip” to leave its spend uncounted.", "", "0.10,0.50"), done)

    def set_escalation(self, member: providers.Member | None) -> None:
        self.escalate = member
        label = self.query_one("#escalate-name", Static)
        if member is None:
            label.update(Text("off", style="dim"))
        else:
            t = Text(member.spec, style="bold")
            price = escalate_text(member)[len(member.spec):].lstrip("=")
            t.append(f"  {price}" if price else ("  ? no price: choose it again" if member.billing == "unpriced" else ""),
                     style="red" if member.billing == "unpriced" else "dim")
            label.update(t)

    # -- starting -------------------------------------------------------------------------------------------------------------
    def collect(self) -> Settings | None:
        """The screen's choices as Settings, or None (with the offending field focused and named) if one cannot be read."""
        def number(field: str, kind: type, minimum: float = 0):
            widget = self.query_one(f"#{field}", Input)
            try:
                value = kind(widget.value.strip() or "0")
                if value < minimum:
                    raise ValueError
                return value
            except ValueError:
                widget.focus()
                self.notify(f"“{widget.value}” is not a valid {field.replace('_', ' ')}.", severity="error")
                raise

        try:
            target_text = self.query_one("#target", Input).value.strip()
            target = float(target_text) if target_text and float(target_text) else None
            if target is not None and not 0 < target <= 1:
                self.query_one("#target", Input).focus()
                self.notify("The optional polishing aim must be above 0 and at most 1. Blank turns it off; every floor remains mandatory.", severity="error")
                return None
            return Settings(team=list(self.team), escalate=self.escalate, profile=str(self.query_one("#profile", Select).value),
                            audience=self.query_one("#audience", Input).value.strip() or "source", judge=str(self.query_one("#judge", Select).value),
                            allow=self.query_one("#allow", Input).value, temp=self.query_one("#temp", Input).value.strip() or "0.2,0.5",
                            system=self.settings.system, battery=self.settings.battery,
                            budget=self.settings.budget, k=number("k", int, 1), patience=self.settings.patience, tolerance=0,
                            polish=number("polish", int), unit_words=number("unit_words", int, 20), max_iters=self.settings.max_iters,
                            time_limit=self.settings.time_limit, target_grade=target)
        except ValueError:
            return None

    def action_start(self) -> None:
        s = self.collect()
        if s is None:
            return
        text = self.query_one("#text", TextArea).text
        problems = s.problems() + ([] if text.strip() else ["There is no text yet: type, paste or load some."])
        box = self.query_one("#problems", Static)
        if problems:
            box.update(Text("\n".join(f"✘ {p}" for p in problems), style="red"))
            return
        box.update("")
        self.settings = s
        runner.save_settings(s)
        self.app.start_run(s, text)  # type: ignore[attr-defined]


def escalate_text(member: providers.Member | None) -> str:
    """A saved escalation writer as the field shows it, with any price the user set."""
    if member is None:
        return ""
    if member.unmetered:
        return f"{member.spec}=skip"
    user_priced = member.price_in is not None and providers.PROVIDERS[member.provider].billing != "reported"
    return member.spec + (f"={member.price_in:g},{member.price_out:g}" if user_priced and member.price_out is not None else "")


# --------------------------------------------------------------------------- the run screen
class Dashboard(Widget):
    """tui.render drawn into the widget's own size, refreshed five times a second."""

    def __init__(self, run: Run):
        super().__init__()
        self.run = run

    def on_mount(self) -> None:
        self.set_interval(0.2, self.refresh)

    def render(self) -> RenderableType:
        return tui.render(self.run.state.snapshot(), max(20, self.size.width), max(10, self.size.height))


class RunScreen(Screen):
    BINDINGS = [Binding("s,q,escape", "stop_or_back", "Stop after round"), Binding("x", "stop_now", "Stop now"), Binding("c", "copy", "Copy result"), Binding("w", "save", "Save as…"), Binding("u", "reuse", "Use result as input"),
                Binding("b", "back", "Back to setup"), Binding("v", "diff_mode", "Text view"), Binding("right", "spotlight(1)", "Next try", key_display="→"),
                Binding("left", "spotlight(-1)", "Previous try", key_display="←"), *[Binding(str(i), f"view({i})", show=False) for i in range(10)]]

    def __init__(self, run: Run):
        super().__init__()
        self.run = run
        self.finished = False

    def compose(self) -> ComposeResult:
        yield Header(show_clock=False)
        yield Dashboard(self.run)
        yield Footer()

    def on_mount(self) -> None:
        self.title = "deslopify-me"
        self.sub_title = "running"
        self.set_interval(0.3, self.tick)

    def tick(self) -> None:
        if self.run.alive or self.finished:
            return
        self.finished = True
        st = self.run.state
        self.sub_title = "done" if st.success else st.status
        self.refresh_bindings()
        self.notify(st.outcome or st.status, severity="information" if st.success else "warning", timeout=8)
        self.app.run_finished(self.run)  # type: ignore[attr-defined]
        if not self.app.hold:  # type: ignore[attr-defined]
            self.app.exit()

    def check_action(self, action: str, parameters: tuple) -> bool | None:
        """Copy, save, reuse and back only exist once the run is over, so the footer shows only what works now."""
        if action == "stop_now":
            return self.run.alive
        return not self.run.alive if action in ("copy", "save", "reuse", "back") else True

    def action_view(self, n: int) -> None:
        """A digit shows that unit; 0 follows the lead again and leaves any spotlighted try."""
        st = self.run.state
        st.view = None if n == 0 else n - 1 if n <= len(st.units) else st.view
        if n == 0:
            st.spotlight = None

    def action_diff_mode(self) -> None:
        """Cycle the text panel: changes since the input, the latest winning edit, the clean text."""
        st = self.run.state
        modes = tui.DIFF_MODES
        st.diff_mode = modes[(modes.index(st.diff_mode) + 1) % len(modes)] if st.diff_mode in modes else modes[0]
        self.notify(f"Text view: {tui.MODE_TITLE[st.diff_mode]}", timeout=2)

    def action_spotlight(self, step: int) -> None:
        """Walk the tries of the round in the text panel (→ next, ← previous); past either end it returns to the best text."""
        st = self.run.state
        n = len(st.cands)
        if not n:
            st.spotlight = None
            return
        order = [None, *range(n)]
        current = st.spotlight if st.spotlight is not None and st.spotlight < n else None
        st.spotlight = order[(order.index(current) + step) % len(order)]

    def action_stop_or_back(self) -> None:
        """First press: finish the round in progress, then stop. A second press while it is stopping drops the tries in flight (stop now)."""
        st = self.run.state
        if not self.run.alive:
            self.action_back()
        elif st.stop_requested:
            self.action_stop_now()
        else:
            st.stop_requested = True
            st.log("stop pressed: finishing this round, then writing the report (press x to stop now)", "yellow")

    def action_stop_now(self) -> None:
        st = self.run.state
        if self.run.alive and not st.abort_requested:
            st.stop_requested = st.abort_requested = True
            st.log("stop now: dropping the tries in flight, then writing the report", "yellow")

    def action_back(self) -> None:
        if not self.run.alive:
            self.app.pop_screen()

    def action_copy(self) -> None:
        if clipboard_write(self.run.output()):
            self.notify("Result copied to the clipboard.")
        else:
            self.app.copy_to_clipboard(self.run.output())
            self.notify("No clipboard tool found; sent the result with the terminal's clipboard escape (not every terminal accepts it). Press w to save it instead.", severity="warning")

    def action_save(self) -> None:
        def done(answer: str | None) -> None:
            if not answer or not answer.strip():
                return
            path = Path(answer.strip().strip("'\"")).expanduser()
            try:
                path.write_text(self.run.output())
                self.notify(f"Saved to {path}")
            except OSError as e:
                self.notify(f"Cannot write {path}: {e.strerror or type(e).__name__}", severity="error")

        self.app.push_screen(PromptDialog("Save the result", f"The run folder {self.run.out_dir} already holds best.txt and report.md.", "deslopified.txt", "path"), done)

    def action_reuse(self) -> None:
        if self.run.alive:
            return
        self.app.pop_screen()
        setup = self.app.screen
        if isinstance(setup, SetupScreen):
            setup.set_text(self.run.output())


# --------------------------------------------------------------------------- the app
class DeslopApp(App[None]):
    ENABLE_COMMAND_PALETTE = False
    TITLE = "deslopify-me"
    CSS = """
    .title { text-style: bold; color: $accent; margin-top: 1; height: 1; }
    .hint { color: $text-muted; }
    .buttons { height: auto; margin-top: 1; }
    .buttons Button { margin-right: 1; }
    #count { width: 1fr; color: $text-muted; padding-top: 1; }
    #main { height: 1fr; padding: 0 1; }
    #left { width: 46%; margin-right: 2; overflow-y: auto; }
    #right { width: 1fr; overflow-y: auto; }
    .-narrow #main { layout: vertical; overflow-y: auto; }
    .-narrow #left, .-narrow #right { width: 100%; height: auto; margin: 0; }
    .-narrow #text { height: 10; }
    #team { height: auto; min-height: 4; max-height: 16; }
    #text { height: 1fr; min-height: 6; }
    .options { height: 3; }
    .escalate { height: 3; margin-top: 1; }
    .escalate .label { width: auto; padding: 1 1 0 0; color: $text-muted; }
    #escalate-name { width: 1fr; padding-top: 1; }
    .escalate Button { margin-left: 1; min-width: 10; }
    .options .label { width: auto; padding: 1 1 0 0; color: $text-muted; }
    .options Select { width: 1fr; margin-right: 1; }
    .options Input { width: 1fr; margin-right: 1; }
    #problems { height: auto; margin-top: 1; }
    #start { width: 100%; margin-top: 1; }
    #team-note, #provider-status { height: auto; }
    #dialog { width: 80%; max-width: 90; height: auto; padding: 1 2; border: thick $accent; background: $surface; }
    PromptDialog, ModelPicker { align: center middle; }
    #picker { width: 92%; height: 90%; padding: 1 2; border: thick $accent; background: $surface; }
    #picker-body { height: 1fr; }
    #provider-list { width: 24; margin-right: 1; }
    #model-pane { width: 1fr; }
    #models { height: 1fr; }
    Dashboard { height: 1fr; }
    """

    def __init__(self, settings: Settings, text: str = "", auto_start: bool = False, out_dir: Path | None = None, hold: bool = True,
                 launcher: Callable[[str, Settings, Path | None], Run] = runner.start, on_finish: Callable[[Run], None] | None = None):
        super().__init__()
        self.settings, self.text, self.auto_start, self.out_dir, self.hold, self.launcher = settings, text, auto_start, out_dir, hold, launcher
        self.on_finish = on_finish
        self.last_run: Run | None = None

    def run_finished(self, run: Run) -> None:
        """Called once when a run ends, while the screen is still open: the result is delivered here, so closing the window afterwards loses nothing."""
        if self.on_finish is not None:
            self.on_finish(run)

    async def on_mount(self) -> None:
        await self.push_screen(SetupScreen(self.settings, self.text))
        if self.auto_start:
            self.start_run(self.settings, self.text)

    def start_run(self, settings: Settings, text: str) -> bool:
        settings = replace(settings, endless=True)  # an app run ends only when it passes or you stop it
        """Launch a run and show its screen. --out-dir applies to the first run only, so a second run cannot overwrite the first."""
        try:
            run = self.launcher(text, settings, self.out_dir if self.last_run is None else None)
        except runner.StartError as e:
            self.notify(str(e), severity="error", timeout=10)
            return False
        self.last_run = run
        self.push_screen(RunScreen(run))
        return True


def run_app(settings: Settings, text: str = "", auto_start: bool = False, out_dir: Path | None = None, hold: bool = True,
            on_finish: Callable[[Run], None] | None = None) -> Run | None:
    """Open the app and return the last run it started (None if none). A run still going when the app closes is asked to stop and given time to
    write its report."""
    app = DeslopApp(settings, text, auto_start, out_dir, hold, on_finish=on_finish)
    app.run()
    run = app.last_run
    if run is not None and run.alive:
        run.state.stop_requested = True
        run.thread.join(timeout=120)
    return run
