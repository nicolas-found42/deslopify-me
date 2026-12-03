"""The app: build a writer team from every provider you have a key for, give it a text, watch the run, take the result.

    setup screen  team (add / price / remove / test) | the text (type, paste, load a file) | options        ctrl+r starts
    run screen    the live dashboard from tui.py: v changes the text view, ←/→ spotlight a try          s stops, then c copies the result

The screen only reads `RunState` snapshots from the run thread (`runner.start`), exactly as the old dashboard did, and it never shows a key.
"""

from __future__ import annotations

import asyncio
import os
import shutil
import subprocess
import sys
from dataclasses import replace
from decimal import Decimal
from pathlib import Path
from tempfile import NamedTemporaryFile
from typing import Callable

from rich.segment import Segment
from rich.style import Style
from rich.text import Text
from textual import on, work
from textual.app import App, ComposeResult
from textual.binding import Binding
from textual.containers import Grid, Horizontal, Vertical, VerticalScroll
from textual.events import Resize
from textual.geometry import Size
from textual.screen import ModalScreen, Screen
from textual.scroll_view import ScrollView
from textual.strip import Strip
from textual.widgets import (
    Button,
    Collapsible,
    DataTable,
    Header,
    Input,
    OptionList,
    Select,
    Static,
    TextArea,
)
from textual.widgets.option_list import Option

import engine
import providers
import runner
from policy import spec
from policy.battery import BATTERY
from providers import Member, ModelInfo
from runner import Run, Settings
from ui import tui
from ui.app_guide import GuideScreen

TEST_PROMPT = "CURRENT TEXT:\nIt is, truly, a robust and seamless tool.\n\nFOCUS FOR THIS ATTEMPT: Cut filler and stock words. Change nothing else."
PICKER_ROWS = 300  # a listing can hold 400+ models; the table shows the best matches and says how many it left out


# --------------------------------------------------------------------------- the system clipboard
def clipboard_read() -> str | None:
    for cmd in (
        ["pbpaste"],
        ["wl-paste", "-n"],
        ["xclip", "-selection", "clipboard", "-o"],
        ["xsel", "-ob"],
    ):
        if shutil.which(cmd[0]):
            try:
                return subprocess.run(
                    cmd, capture_output=True, text=True, timeout=5, check=True
                ).stdout
            except (OSError, subprocess.SubprocessError):
                continue
    return None


def clipboard_write(text: str) -> bool:
    for cmd in (
        ["pbcopy"],
        ["wl-copy"],
        ["xclip", "-selection", "clipboard"],
        ["xsel", "-ib"],
    ):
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


def _writer_price_text(m: Member) -> str:
    labels = {
        "flat": "Subscription plan",
        "reported": "Provider reports the cost of each call",
        "unmetered": "Provider can charge. The app leaves this cost out.",
        "unpriced": "Price needed. Choose Set price.",
    }
    if m.billing != "tokens":
        return labels[m.billing]
    return f"${m.price_in:g} input, ${m.price_out:g} output per million tokens"


def _writer_test_error(error: Exception, key: str) -> Text:
    if isinstance(error, asyncio.TimeoutError):
        return Text("Test timed out", style=tui.WARN).append(
            "\nNo reply in 45 seconds. Try again."
        )

    status = getattr(error, "status_code", None)
    reason = engine.error_reason(error, sys.maxsize).partition(": ")[2]
    secrets = {key, *(p.key() for p in providers.PROVIDERS.values())}
    for secret in sorted(filter(None, secrets), key=len, reverse=True):
        reason = reason.replace(secret, "[key hidden]")

    if status == 401:
        help_text = "Check the API key and restart the app."
    elif status == 402 or "balance" in reason.lower() or "quota" in reason.lower():
        help_text = "Check the provider account for credit or usage limits."
    elif status in {403, 404}:
        help_text = "Check if your provider account can use this model."
    elif status == 429:
        help_text = "The provider limited this call. Wait and try again."
    else:
        help_text = "Check the provider message and try again."
    result = Text("Test failed", style=tui.BAD).append("\n" + help_text)
    if reason:
        result.append("\n" + reason)
    return result


# --------------------------------------------------------------------------- small dialogs
class ReadingDialog(ModalScreen[None]):
    BINDINGS = [Binding("escape", "close", "Close")]

    def __init__(self, title: str, details: str):
        super().__init__()
        self.title_text, self.details = title, details

    def compose(self) -> ComposeResult:
        with Vertical(id="reading-box"):
            with VerticalScroll(id="reading-content"):
                heading = Text(self.title_text + "\n\n", style="bold")
                yield Static(heading.append(self.details), markup=False)
            yield Static("", id="reading-keys")

    def on_mount(self) -> None:
        self.query_one(VerticalScroll).focus()

    def on_resize(self) -> None:
        hint = "[@click=screen.close]Esc Close[/]"
        if self.size.width >= 21:
            hint += "  ↑↓ Scroll"
        self.query_one("#reading-keys", Static).update(hint)

    def action_close(self) -> None:
        self.dismiss()


class PromptDialog(ModalScreen[str | None]):
    BINDINGS = [
        Binding("escape", "cancel", "Cancel"),
        Binding("f1", "help", "Read instructions"),
    ]

    def __init__(
        self,
        title: str,
        hint: str = "",
        value: str = "",
        placeholder: str = "",
        *,
        submit_label: str = "OK",
        compact_title: str | None = None,
    ):
        super().__init__()
        self.title_text, self.hint, self.value, self.placeholder = (
            title,
            hint,
            value,
            placeholder,
        )
        self.submit_label = submit_label
        self.compact_title = compact_title or title

    def compose(self) -> ComposeResult:
        with Vertical(id="dialog"):
            yield Static(Text(self.title_text), id="prompt-title", classes="title")
            if self.hint:
                with VerticalScroll(id="prompt-help"):
                    yield Static(Text(self.hint), id="prompt-hint", classes="hint")
            yield Input(self.value, placeholder=self.placeholder, id="answer")
            with Horizontal(classes="buttons"):
                yield Button(self.submit_label, id="ok", variant="primary")
                yield Button("Cancel", id="cancel")

    def on_mount(self) -> None:
        self.query_one(Input).focus()

    def on_resize(self) -> None:
        width, height = self.size
        compact = width < 52 or height < 16
        tiny = width < 19
        self.set_class(compact, "-compact-dialog")
        self.set_class(tiny, "-tiny-dialog")
        self.set_class(height < 6, "-short-dialog")
        if self.hint:
            help_view = self.query_one("#prompt-help", VerticalScroll)
            help_view.styles.max_height = min(
                8, max(1, height - (3 if compact else 12))
            )
        title = Text(self.compact_title if compact else self.title_text)
        if self.hint and compact:
            help_link = Text(
                "F1 Help", style=Style(underline=True, meta={"@click": "screen.help"})
            )
            if tiny:
                title = help_link
                if width >= 16:
                    title.append(" ")
                    title.append(
                        "Esc back",
                        style=Style(underline=True, meta={"@click": "screen.cancel"}),
                    )
            elif title.cell_len + 2 + help_link.cell_len <= width:
                title.append("  ").append(help_link)
            elif height < 6:
                title = help_link
        self.query_one("#prompt-title", Static).update(title)
        submit = f"Enter {self.submit_label}" if compact else self.submit_label
        self.query_one("#ok", Button).label = (
            submit if len(submit) + 2 <= width else "Enter"
        )
        cancel = "Esc Cancel" if compact else "Cancel"
        self.query_one("#cancel", Button).label = "Esc" if width < 23 else cancel

    def on_input_submitted(self, event: Input.Submitted) -> None:
        self.submit()

    def on_button_pressed(self, event: Button.Pressed) -> None:
        if event.button.id == "ok":
            self.submit()
        else:
            self.action_cancel()

    def submit(self) -> None:
        self.dismiss(self.query_one(Input).value)

    def action_cancel(self) -> None:
        self.dismiss(None)

    def action_help(self) -> None:
        if self.hint:
            self.app.push_screen(ReadingDialog(self.title_text, self.hint))


class OpenTextDialog(PromptDialog):
    instructions = "Enter the path of a plain text or Markdown file. The file replaces the text in the editor."

    def __init__(self):
        super().__init__(
            "Open a text file",
            self.instructions,
            "",
            "File path",
            submit_label="Open",
            compact_title="Open text file",
        )

    def submit(self) -> None:
        answer = self.query_one("#answer", Input)
        name = answer.value.strip().strip("'\"")
        try:
            text = Path(name).expanduser().read_text(encoding="utf-8")
        except UnicodeDecodeError:
            error = "This file needs a different format. Export it as UTF-8 plain text and open the exported file."
        except (OSError, RuntimeError, ValueError) as exc:
            reason = getattr(exc, "strerror", None) or str(exc)
            error = (
                f"Cannot open this file. {reason}. Check the file path and try again."
            )
        else:
            self.dismiss(text)
            return
        self.hint = error + "\n" + self.instructions
        self.compact_title = "File did not open"
        self.on_resize()
        self.query_one("#prompt-hint", Static).update(Text(self.hint))
        self.query_one("#prompt-help", VerticalScroll).scroll_home(animate=False)
        answer.focus()


class SaveResultDialog(PromptDialog):
    def __init__(self, out_dir: Path, filename: str = "deslopified.txt"):
        super().__init__(
            "Save result",
            f"The run folder is {out_dir}. Choose a file name or path.",
            filename,
            "File name or path",
            submit_label="Save",
        )


class PriceDialog(PromptDialog):
    def __init__(self, member: Member):
        value = ""
        if member.unmetered:
            value = "skip"
        elif member.price_in is not None and member.price_out is not None:
            value = f"{member.price_in:g},{member.price_out:g}"
        self.instructions = (
            "US dollars per million tokens. Enter input price, then output price. Example 0.10,0.50.\n"
            "Type free to record zero cost or skip to leave the cost out of app totals. Your provider can still charge.\n"
            f"Model {member.spec}"
        )
        super().__init__(
            "Set model price",
            self.instructions,
            value,
            "0.10,0.50 or free or skip",
            submit_label="Save",
            compact_title="Model price",
        )

    def submit(self) -> None:
        answer = self.query_one("#answer", Input)
        try:
            providers.parse_price(answer.value)
        except ValueError:
            error = "Enter two prices of zero or more, free, or skip.\n"
            self.hint = error + self.instructions
            self.compact_title = "Invalid price"
            self.on_resize()
            self.query_one("#prompt-hint", Static).update(
                Text(error, style=tui.BAD).append(self.instructions)
            )
            self.query_one("#prompt-help", VerticalScroll).scroll_home(animate=False)
            answer.focus()
            return
        super().submit()


class ModelPicker(ModalScreen[list[ModelInfo]]):
    """Filter, inspect, sort and select the models from a provider."""

    BINDINGS = [
        Binding("escape", "cancel", "Cancel"),
        Binding("f1", "picker_menu", "Picker menu"),
        Binding("space", "mark", "Mark"),
        Binding("ctrl+s", "confirm", "Add marked"),
    ]
    SORT_LABELS = {
        "model": "Model ID",
        "context": "Context limit",
        "in": "Input price",
        "out": "Output price",
    }

    def __init__(
        self,
        on_team: set[str],
        lister: Callable[[str], list[ModelInfo]] | None = None,
        *,
        single: bool = False,
    ):
        super().__init__()
        self.single = single  # choose one model (the escalation writer): enter takes the highlighted row, nothing is marked
        self.on_team = on_team
        self.lister = lister or providers.list_models
        self.current: str | None = None
        self.cache: dict[str, list[ModelInfo]] = {}
        self.marked: dict[str, ModelInfo] = {}
        self.sort_by, self.reverse = "model", False
        self.shown: list[ModelInfo] = []
        self.status_text = ""
        self.column_layout: tuple[int, bool] | None = None
        self.listing_request = 0

    def compose(self) -> ComposeResult:
        with Vertical(id="picker"):
            yield Static(
                "Choose a fallback writer" if self.single else "Add writers",
                classes="title",
                id="picker-title",
            )
            with Horizontal(id="picker-body"):
                yield OptionList(
                    *[
                        Option(self._provider_label(p), id=p.id)
                        for p in providers.PROVIDERS.values()
                    ],
                    id="provider-list",
                )
                with Vertical(id="model-pane"):
                    yield Static("", id="picker-status")
                    yield Input(placeholder="Find a model", id="filter")
                    yield DataTable(
                        id="models",
                        cursor_type="row",
                        zebra_stripes=True,
                        cell_padding=1,
                    )
            yield Static("", id="picker-keys")

    @staticmethod
    def _provider_label(p: providers.Provider) -> Text:
        available = bool(p.key())
        return (
            Text(p.label, style="bold")
            .append("\n")
            .append(
                "API key found" if available else "API key missing",
                style=tui.GOOD if available else tui.WARN,
            )
        )

    def on_mount(self) -> None:
        options = self.query_one("#provider-list", OptionList)
        options.border_title = "Providers"
        first = next(
            (i for i, p in enumerate(providers.PROVIDERS.values()) if p.key()), 0
        )
        options.highlighted = first
        self.query_one("#filter", Input).focus()
        self.on_resize()

    def on_resize(self) -> None:
        width, height = self.size
        wide = width >= 96
        self.set_class(not wide, "-narrow-picker")
        self.set_class(height < 16, "-short-picker")
        self.set_class(height < 7, "-tiny-picker")
        table = self.query_one("#models", DataTable)
        table.show_header = height >= 7
        self.configure_columns(width, wide)
        self.update_picker_keys()

    def configure_columns(self, width: int, wide: bool) -> None:
        name_width = max(5, min(62, width - (75 if wide else 9)))
        layout = (name_width, wide)
        if layout == self.column_layout:
            return
        self.column_layout = layout
        selected = self._cursor_model()
        table = self.query_one("#models", DataTable)
        table.clear(columns=True)
        table.add_column("", key="mark", width=1)
        table.add_column("Model ID", key="model", width=name_width)
        if wide:
            table.add_column("Context tokens", key="context")
            table.add_column("Input price", key="in")
            table.add_column("Output price", key="out")
        self.render_models(selected)

    def update_picker_keys(self) -> None:
        width = self.size.width
        row = Text()
        shortcuts = [("F1 Menu", "picker_menu"), ("Details", "details")]
        if width < 35:
            shortcuts.append(("Esc", "cancel"))
        shortcuts.append(("Providers", "providers"))
        if self._cursor_model() or self.marked:
            shortcuts.append(("Enter Use" if self.single else "Enter Add", "confirm"))
        if width >= 35:
            shortcuts.append(("Esc Cancel" if width >= 56 else "Esc", "cancel"))
        shortcuts.append(("Sort", "sort_models"))
        for label, action in shortcuts:
            separator = "  " if row else ""
            if row.cell_len + len(separator) + len(label) <= width:
                row.append(separator)
                row.append(
                    label,
                    style=Style(underline=True, meta={"@click": f"screen.{action}"}),
                )
        self.query_one("#picker-keys", Static).update(row)

    # -- loading a provider's models ------------------------------------------------------------------------------------------
    def on_option_list_option_highlighted(
        self, event: OptionList.OptionHighlighted
    ) -> None:
        if event.option.id is not None:
            self.select_provider(event.option.id)

    def select_provider(self, pid: str) -> None:
        if pid == self.current:
            return
        self.current = pid
        self.listing_request += 1
        self.shown = []
        table = self.query_one("#models", DataTable)
        table.clear()
        table.scroll_home(animate=False)
        self.update_picker_keys()
        if pid in self.cache:
            self.render_models()
            return
        self.set_status(f"Loading models from {providers.PROVIDERS[pid].label}…")
        self.fetch(pid, self.listing_request)

    @work(thread=True, exclusive=True, group="models")
    def fetch(self, pid: str, request: int) -> None:
        try:
            models, error = self.lister(pid), ""
        except providers.ProviderError as e:
            models, error = [], str(e)
        except Exception as e:  # a listing must never take the app down
            models, error = [], f"{type(e).__name__}: {e}"
        self.app.call_from_thread(self.loaded, pid, request, models, error)

    def loaded(
        self, pid: str, request: int, models: list[ModelInfo], error: str
    ) -> None:
        if (
            request != self.listing_request
            or pid != self.current
            or self not in self.app.screen_stack
        ):
            return
        if error:
            self.set_status(
                f"Cannot load models from {providers.PROVIDERS[pid].label}. {error}"
            )
            return
        self.cache[pid] = models
        self.render_models()

    def set_status(self, text: str) -> None:
        self.status_text = text
        self.query_one("#picker-status", Static).update(Text(text))

    # -- the table ------------------------------------------------------------------------------------------------------------
    def render_models(self, selected: ModelInfo | None = None) -> None:
        pid = self.current
        if pid is None or pid not in self.cache:
            return
        needle = self.query_one("#filter", Input).value.strip().lower()
        models = [
            m
            for m in self.cache[pid]
            if needle in m.id.lower() or needle in m.name.lower()
        ]
        keys = {
            "model": lambda m: m.id.lower(),
            "context": lambda m: m.context or 0,
            "in": lambda m: (m.price_in is None, m.price_in or 0.0),
            "out": lambda m: (m.price_out is None, m.price_out or 0.0),
        }
        models.sort(key=keys[self.sort_by], reverse=self.reverse)
        if selected is None:
            selected = self._cursor_model()
        self.shown = models[:PICKER_ROWS]
        table = self.query_one("#models", DataTable)
        table.clear()
        wide = bool(self.column_layout and self.column_layout[1])
        for m in self.shown:
            mark = (
                Text("✓", style=f"bold {tui.GOOD}")
                if m.spec in self.marked
                else Text("●", style="cyan")
                if m.spec in self.on_team
                else Text(" ")
            )
            cells = [mark, Text(m.id, no_wrap=True, overflow="ellipsis")]
            if wide:
                cells.extend([self.context_limit(m), *self.model_prices(m)])
            table.add_row(*cells, key=m.id)
        if selected in self.shown:
            table.move_cursor(row=self.shown.index(selected), animate=False)
        noun = ("match" if needle else "model") + ("s" if len(models) != 1 else "")
        count = f"{len(models)} {noun}"
        if len(models) > PICKER_ROWS:
            count += f" (first {PICKER_ROWS} shown)"
        marked = f" · {len(self.marked)} marked" if not self.single else ""
        provider = providers.PROVIDERS[pid]
        units = (
            " · Prices per million tokens"
            if wide and provider.billing != "flat"
            else ""
        )
        self.set_status(f"{provider.label} · {count}{marked}{units}")
        self.update_picker_keys()

    @staticmethod
    def context_limit(model: ModelInfo) -> str:
        return f"{model.context:,}" if model.context is not None else "Unknown"

    @staticmethod
    def model_prices(model: ModelInfo) -> tuple[str, str]:
        if providers.PROVIDERS[model.provider].billing == "flat":
            return "Plan", "Plan"

        def price(value: float | None) -> str:
            return "Unknown" if value is None else f"${Decimal(str(value)):f}"

        return price(model.price_in), price(model.price_out)

    def on_input_changed(self, event: Input.Changed) -> None:
        if event.input.id == "filter":
            self.render_models()

    def on_input_submitted(self, event: Input.Submitted) -> None:
        if event.input.id == "filter":
            self.query_one("#models", DataTable).focus()

    def on_data_table_header_selected(self, event: DataTable.HeaderSelected) -> None:
        name = str(event.column_key.value)
        if name in self.SORT_LABELS:
            self.sort_models(name)

    def sort_models(self, name: str) -> None:
        self.reverse = not self.reverse if self.sort_by == name else False
        self.sort_by = name
        self.render_models()

    def _cursor_model(self) -> ModelInfo | None:
        table = self.query_one("#models", DataTable)
        row = table.cursor_row
        return (
            self.shown[row]
            if 0 <= row < min(len(self.shown), table.row_count)
            else None
        )

    def action_picker_menu(self) -> None:
        model = self._cursor_model()
        choices = {
            "providers": "Choose provider",
            "details": "Read model details" if model else "Read full status",
            "sort_models": "Sort models",
            "filter": "Find a model",
        }
        if model and not self.single:
            choices["toggle_mark"] = (
                "Unmark model" if model.spec in self.marked else "Mark model"
            )
        if model or self.marked:
            choices["confirm"] = (
                "Use model"
                if self.single
                else "Add marked models"
                if self.marked
                else "Add model"
            )
        choices["picker_help"] = "Read picker help"
        choices["cancel"] = "Cancel"

        async def choose(action: str | None) -> None:
            if action:
                await self.app.run_action(action, default_namespace=self)

        options = [Option(label, id=key) for key, label in choices.items()]
        self.app.push_screen(
            RunMenu(lambda: options, "providers", title="Model picker"), choose
        )

    def action_filter(self) -> None:
        self.query_one("#filter", Input).focus()

    def action_picker_help(self) -> None:
        guidance = (
            "The fallback writer makes a small edit when a unit has stopped improving."
            if self.single
            else "Use Space to mark or unmark a model. Press Ctrl+S to add marked models. "
            "You can mark models from different providers. A dot shows a model already on the writer team. You can add it again."
        )
        self.app.push_screen(
            ReadingDialog(
                "Choose a writer",
                "Choose a provider. Enter part of a name in Find a model. "
                "Press Enter in the search field to move to the models. Use ↑ and ↓ to highlight a model. "
                "Choose Details to read its complete ID, context limit, and prices. "
                "Press Enter on the model to use it or to add the marked models.\n\n"
                + guidance,
            )
        )

    def action_providers(self) -> None:
        def choose(pid: str | None) -> None:
            if pid:
                self.query_one("#provider-list", OptionList).highlighted = list(
                    providers.PROVIDERS
                ).index(pid)
                self.select_provider(pid)

        options = [
            Option(self._provider_label(provider), id=provider.id)
            for provider in providers.PROVIDERS.values()
        ]
        selected = self.current or next(iter(providers.PROVIDERS))
        self.app.push_screen(
            RunMenu(lambda: options, selected, title="Providers"), choose
        )

    def action_sort_models(self) -> None:
        def choose(name: str | None) -> None:
            if name:
                self.sort_models(name)

        direction = "high to low" if self.reverse else "low to high"
        if self.sort_by == "model":
            direction = "Z to A" if self.reverse else "A to Z"
        options = [
            Option(label + (f" ({direction})" if name == self.sort_by else ""), id=name)
            for name, label in self.SORT_LABELS.items()
        ]
        self.app.push_screen(
            RunMenu(lambda: options, self.sort_by, title="Sort models"), choose
        )

    def action_details(self) -> None:
        model = self._cursor_model()
        provider = providers.PROVIDERS.get(self.current or "")
        if model:
            details = [f"Full model ID\n{model.spec}"]
            if model.name and model.name != model.id:
                details.append(model.name)
            context = self.context_limit(model)
            details.append(
                f"Context limit\n{context} tokens"
                if model.context is not None
                else "Context limit\nUnknown"
            )
            if providers.PROVIDERS[model.provider].billing == "flat":
                details.append("Price\nThe subscription plan covers this model.")
            else:
                price_in, price_out = self.model_prices(model)
                details.append(
                    f"Prices per million tokens\nInput {price_in}\nOutput {price_out}"
                )
                if providers.PROVIDERS[model.provider].billing == "reported":
                    details.append("The provider reports the cost of each call.")
            if model.spec in self.on_team:
                details.append(
                    "This model is already on the writer team. You can add it again."
                )
            if model.spec in self.marked:
                details.append("Marked to add.")
        else:
            details = [self.status_text or "Choose a provider to see its models."]
        if provider:
            details.append(
                "API key found."
                if provider.key()
                else f"API key missing. Set {provider.env_hint} and open the app again from that terminal."
            )
        self.app.push_screen(
            ReadingDialog(
                "Model details" if model else "Picker status", "\n\n".join(details)
            )
        )

    def check_action(self, action: str, parameters: tuple) -> bool | None:
        return not (
            self.single and action in ("mark", "confirm")
        )  # one choice: enter on a row, no marking

    def action_mark(self) -> None:
        if isinstance(self.focused, DataTable):
            self.action_toggle_mark()

    def action_toggle_mark(self) -> None:
        m = self._cursor_model()
        if m is None or self.single:
            return
        if m.spec in self.marked:
            del self.marked[m.spec]
        else:
            self.marked[m.spec] = m
        self.render_models()

    def on_data_table_row_selected(self, event: DataTable.RowSelected) -> None:
        self.action_confirm()

    def action_confirm(self) -> None:
        picked = list(self.marked.values())
        if not picked:
            m = self._cursor_model()
            if m is not None:
                picked = [m]
        if picked:
            self.dismiss(picked)

    def action_cancel(self) -> None:
        self.dismiss([])


# --------------------------------------------------------------------------- the setup screen
class TeamTable(DataTable):
    BINDINGS = [
        Binding("a", "screen.add", "Add writer"),
        Binding("p", "screen.price", "Set price"),
        Binding("delete,backspace,d", "screen.remove", "Remove"),
        Binding("t", "screen.test", "Test team"),
    ]

    def on_resize(self, event: Resize) -> None:
        if event.size.width == getattr(self, "_shown_width", None) or not self.columns:
            return
        self._shown_width = event.size.width
        actions = self.screen.query_one("#team-actions", Grid)
        actions.set_class(event.size.width >= 56, "-wide-team-actions")
        actions.set_class(event.size.width < 26, "-single-team-actions")
        self.screen.refresh_team(update_readiness=False)


class SetupScreen(Screen):
    HORIZONTAL_BREAKPOINTS = [(0, "-setup-narrow"), (32, "-setup-wide")]
    VERTICAL_BREAKPOINTS = [
        (0, "-setup-tiny"),
        (14, "-setup-short"),
        (25, "-setup-medium"),
        (38, "-setup-tall"),
    ]
    BINDINGS = [
        Binding("ctrl+r", "start", "Start"),
        Binding("ctrl+n", "add", "Add writer"),
        Binding("ctrl+t", "test", "Test team"),
        Binding("ctrl+o", "load", "Load file"),
    ]

    def __init__(self, settings: Settings, text: str = ""):
        super().__init__()
        self.settings = settings
        self.team: list[Member] = list(settings.team)
        self.escalate: Member | None = settings.escalate
        self.initial_text = text
        self.status: dict[str, Text] = {}
        self._show_validation_details = False

    def compose(self) -> ComposeResult:
        yield Header(show_clock=False)
        with VerticalScroll(id="setup-main"):
            with Vertical(id="setup-sheet"):
                with Horizontal(id="setup-heading"):
                    yield Static("Text to edit", id="setup-title")
                    yield Button(
                        "How to use the app",
                        id="help",
                        compact=True,
                        action="app.guide",
                    )
                yield TextArea(
                    self.initial_text,
                    id="text",
                    soft_wrap=True,
                    placeholder="Type or paste your text here.",
                )
                yield Static("", id="count")
                with Horizontal(id="setup-text-tools"):
                    yield Button("Load file", id="load", compact=True)
                    yield Button("Paste clipboard", id="paste", compact=True)
                    yield Button("Clear text", id="clear", compact=True)
                yield Static("", id="readiness")
                yield Button("Start run (Ctrl+R)", id="start", variant="primary")
                yield Static("", id="problems", markup=False)
                with Collapsible(
                    title="Writer team", id="writer-panel", collapsed=True
                ):
                    yield from self.writer_controls()
                with Collapsible(
                    title="Run settings", id="run-settings", collapsed=True
                ):
                    yield from self.run_settings_controls()
                yield Static("Tab moves between controls.", id="setup-keys")

    @staticmethod
    def setting_field(
        label: str, help_text: str, widget: Input | Select
    ) -> ComposeResult:
        with Vertical(classes="setting-field"):
            yield Static(label, classes="setting-label")
            yield Static(help_text, classes="setting-help")
            if isinstance(widget, Input):
                yield Static("", id=f"{widget.id}-error", classes="setting-error")
            yield widget

    def run_settings_controls(self) -> ComposeResult:
        s = self.settings
        yield Static("Text and judge", classes="title")
        yield from self.setting_field(
            "Profile",
            "Use General for most writing. Academic protects research details such as citations and numbers.",
            Select(
                [("General", "general"), ("Academic", "academic")],
                value=s.profile,
                allow_blank=False,
                id="profile",
            ),
        )
        yield from self.setting_field(
            "Audience",
            "Who will read the text. Use source to keep the audience the text already implies.",
            Input(s.audience, placeholder="source", id="audience"),
        )
        yield from self.setting_field(
            "Allowed terms",
            "These words can stay if a pattern flags them. Enter terms separated by commas.",
            Input(s.allow, placeholder="robust, landscape", id="allow"),
        )
        yield from self.setting_field(
            "Judge",
            "TypeSafe Jev checks meaning and scores the text. Its model runs on OpenRouter.",
            Select([(s.judge, s.judge)], value=s.judge, allow_blank=False, id="judge"),
        )
        yield Static(
            f"All {len(BATTERY)} parameters must pass. Each floor is a minimum passing score. Final validation checks the whole text.",
            classes="setting-help",
        )
        yield Static("Search options", classes="title")
        yield from self.setting_field(
            "Tries per round",
            "A try asks one writer for an edit. Set how many tries each unit can get per round.",
            Input(str(s.k), type="integer", id="k"),
        )
        yield from self.setting_field(
            "Words per unit",
            "A unit is a part of the text that the app edits on its own. Give an approximate size of 20 words or more.",
            Input(str(s.unit_words), type="integer", id="unit_words"),
        )
        yield from self.setting_field(
            "Polish rounds",
            "After a unit passes, keep searching for this many rounds without a better text. Use 0 to turn off extra rounds.",
            Input(str(s.polish), type="integer", id="polish"),
        )
        yield from self.setting_field(
            "Polishing target",
            "An average score that can end polishing early. Every parameter must still pass. Use a value above 0 through 1, or leave blank.",
            Input(
                f"{s.target_grade:g}" if s.target_grade else "",
                placeholder="Off",
                type="number",
                id="target",
            ),
        )
        yield from self.setting_field(
            "Writer temperature range",
            "The app picks a value in this range for each try. Higher values give more varied edits. Use two numbers from 0 to 2, lower first.",
            Input(s.temp, placeholder="0.2, 0.5", id="temp"),
        )
        yield Static("When the run stops", classes="title")
        yield Static(
            "The app has no budget, time, round or patience limit. Press s to finish the current round or x to stop now. "
            "The app also stops when the result passes or it cannot edit or check the text.",
            classes="setting-help",
        )

    def fallback_writer_controls(self) -> ComposeResult:
        with Vertical(classes="fallback-writer"):
            yield Static("Fallback writer (optional)", classes="title")
            yield Static(
                "The app can use this writer for one-sentence edits after a unit goes two rounds without a better text.",
                classes="setting-help",
            )
            yield Static("", id="escalate-name")
            with Horizontal(classes="fallback-buttons"):
                yield Button("Choose writer", id="escalate-pick", compact=True)
                yield Button("Set price", id="escalate-price", compact=True)
                yield Button("Clear", id="escalate-clear", compact=True)

    def on_mount(self) -> None:
        self.title = "deslopify-me"
        self.sub_title = "Set up a run"
        self.mount_writer_controls()
        self.update_count()
        self.query_one("#text", TextArea).focus()
        self.fetch_judges()

    def on_resize(self) -> None:
        compact = self.size.width < 46
        self.query_one("#help", Button).label = (
            "Help (F1)" if compact else "How to use the app"
        )
        self.query_one("#paste", Button).label = (
            "Paste" if compact else "Paste clipboard"
        )
        self.query_one("#clear", Button).label = "Clear" if compact else "Clear text"
        self.query_one("#start", Button).label = (
            "Start run" if self.size.width < 25 else "Start run (Ctrl+R)"
        )

    def open_setup_panel(self, panel_id: str) -> Collapsible:
        panel = self.query_one(f"#{panel_id}", Collapsible)
        panel.collapsed = False
        return panel

    def action_open_setup_panel(self, panel_id: str) -> None:
        if panel_id == "provider-panel":
            self.open_setup_panel("writer-panel")
        panel = self.open_setup_panel(panel_id)
        self.call_after_refresh(panel.scroll_visible, animate=False, top=True)

    @work(thread=True, exclusive=True, group="judges")
    def fetch_judges(self) -> None:
        try:
            ids = [
                m.id
                for m in providers.list_models(providers.OPENROUTER)
                if m.id.startswith("typesafe/")
            ]
        except Exception:
            return
        self.app.call_from_thread(self.set_judges, ids)

    def set_judges(self, ids: list[str]) -> None:
        select = self.query_one("#judge", Select)
        current = (
            runner.DEFAULT_JUDGE if select.value == Select.NULL else str(select.value)
        )
        options = list(dict.fromkeys([runner.DEFAULT_JUDGE, current, *ids]))
        select.set_options([(name, name) for name in options])
        select.value = current

    def writer_controls(self) -> ComposeResult:
        yield Static(
            "Writers propose edits. The judge checks the edits.", classes="hint"
        )
        yield Static("", id="team-count")
        yield TeamTable(id="team", cursor_type="row", zebra_stripes=True)
        yield Static("", id="team-note")
        with Grid(id="team-actions"):
            yield Button("Add writer", id="add", variant="primary", compact=True)
            yield Button("Set price", id="price", compact=True)
            yield Button("Remove", id="remove", compact=True)
            yield Button("Test team", id="test", compact=True)
        yield Static(
            "A team test sends sample text to each writer model, including the optional fallback writer. Your provider can charge for each call.",
            classes="hint",
        )
        yield from self.fallback_writer_controls()
        with Collapsible(
            title="Providers and API keys", id="provider-panel", collapsed=True
        ):
            yield Static(
                "Set each API key in your terminal. Start the app again from that terminal. Press F1 and choose Connect a provider for the steps.",
                classes="hint",
            )
            yield Static("", id="provider-status", markup=False)

    def mount_writer_controls(self) -> None:
        table = self.query_one("#team", TeamTable)
        table.add_column("Writer", key="model")
        table.add_column("Status", key="check")
        self.set_escalation(self.escalate)

    # -- the team -------------------------------------------------------------------------------------------------------------
    def _chosen_model(self, model: ModelInfo) -> Member:
        return self._test_members().get(model.spec) or providers.member_from(model)

    def _test_members(self) -> dict[str, Member]:
        members = {m.spec: m for m in self.team}
        if self.escalate:
            members[self.escalate.spec] = self.escalate
        return members

    def refresh_team(self, *, update_readiness: bool = True) -> None:
        table = self.query_one("#team", TeamTable)
        row = max(0, table.cursor_row)
        table.clear()
        # Full IDs and explanations wrap in the selected writer's details.
        width = table.size.width or 40
        status_width = min(12, max(6, width // 2))
        name_width = max(6, width - status_width - 5)
        names = tui._writer_names(m.spec for m in self.team)
        for m in self.team:
            name = Text(names[m.spec])
            name.truncate(name_width, overflow="ellipsis")
            if not providers.PROVIDERS[m.provider].key():
                state = Text("Key needed", style=tui.WARN)
            elif m.problem():
                state = Text("Price needed", style=tui.WARN)
            else:
                check = self.status.get(m.spec)
                state = check.split("\n")[0] if check else Text("Untested")
            state.truncate(status_width, overflow="ellipsis")
            table.add_row(name, state)
        if self.team:
            table.move_cursor(row=min(row, len(self.team) - 1))
        count = len(self.team)
        self.query_one("#team-count", Static).update(
            f"{count} {'writer' if count == 1 else 'writers'} on the team."
            if count
            else ""
        )
        self.show_selected_writer()
        self._show_provider_keys()
        self._show_escalation()
        self.query_one("#price", Button).disabled = not self.team
        self.query_one("#remove", Button).disabled = not self.team
        self.query_one("#test", Button).disabled = not (self.team or self.escalate)
        if update_readiness:
            self.update_readiness()

    def show_selected_writer(self) -> None:
        m = self.selected_member()
        if m is None:
            details = Text("Choose Add writer to build your team.")
        else:
            details = self._writer_details(m)
        self.query_one("#team-note", Static).update(details)

    def on_data_table_row_highlighted(self, event: DataTable.RowHighlighted) -> None:
        if event.data_table.id == "team":
            self.show_selected_writer()

    def _writer_details(self, m: Member) -> Text:
        p = providers.PROVIDERS[m.provider]
        details = Text().append(m.spec, style="bold")
        details.append(f"\n{p.label} · {_writer_price_text(m)}", style="white")
        if not p.key():
            details.append(f"\nSet {p.env_hint} and restart the app.", style=tui.WARN)
        if check := self.status.get(m.spec):
            details.append("\n").append_text(check)
        return details

    def _show_provider_keys(self) -> None:
        lines = Text()
        for p, has_key in providers.provider_status():
            if lines:
                lines.append("\n\n")
            lines.append(p.label, style="bold white")
            lines.append(
                f" · {'API key found' if has_key else 'API key missing'}",
                style=tui.GOOD if has_key else tui.WARN,
            )
            if p.id == providers.OPENROUTER:
                lines.append("\nThe judge needs an OpenRouter API key.")
            if not has_key:
                lines.append(f"\nSet {p.env_hint}.")
                if p.env[1:]:
                    lines.append(f" You can also set {' or '.join(p.env[1:])}.")
            billing = {
                "reported": "The provider reports the cost of each call.",
                "metered": "The provider charges for input and output tokens.",
                "flat": "The provider uses a subscription plan.",
            }[p.billing]
            lines.append(f"\n{billing}")
        self.query_one("#provider-status", Static).update(lines)

    def selected_member(self) -> Member | None:
        table = self.query_one("#team", TeamTable)
        return (
            self.team[table.cursor_row]
            if 0 <= table.cursor_row < len(self.team)
            else None
        )

    def action_add(self) -> None:
        self.app.push_screen(ModelPicker({m.spec for m in self.team}), self.add_models)

    def add_models(self, picked: list[ModelInfo] | None) -> None:
        if not picked:
            return
        first_added = len(self.team)
        self.team.extend(self._chosen_model(info) for info in picked)
        self.refresh_team()
        self.action_open_setup_panel("writer-panel")
        table = self.query_one("#team", TeamTable)
        table.move_cursor(row=first_added)
        self.call_after_refresh(table.focus)

    def action_remove(self) -> None:
        m = self.selected_member()
        if m is None:
            return
        del self.team[self.query_one("#team", TeamTable).cursor_row]
        if m.spec not in self._test_members():
            self.status.pop(m.spec, None)
        self.refresh_team()

    def action_price(self) -> None:
        if (m := self.selected_member()) is not None:
            self._price_model(m)

    def _price_model(self, m: Member) -> None:
        if providers.PROVIDERS[m.provider].billing != "metered":
            self.notify(_writer_price_text(m))
            return

        def done(answer: str | None) -> None:
            if answer is None:
                return
            priced = m.with_price(*providers.parse_price(answer))
            self.team[:] = [priced if x.spec == m.spec else x for x in self.team]
            if self.escalate and self.escalate.spec == m.spec:
                self.escalate = priced
            if priced != m:
                self.status.pop(m.spec, None)
            self.refresh_team()

        self.app.push_screen(PriceDialog(m), done)

    def action_test(self) -> None:
        members = self._test_members()
        if not members:
            self.notify("Add a writer first.", severity="warning")
            return
        self.action_open_setup_panel("writer-panel")
        if self.team:
            self.call_after_refresh(self.query_one("#team", TeamTable).focus)
        eligible = []
        for key, m in members.items():
            provider = providers.PROVIDERS[m.provider]
            if not provider.key():
                status = Text("Test skipped", style=tui.WARN).append(
                    f"\nSet {provider.env_hint} and restart the app."
                )
            elif m.problem():
                status = Text("Test skipped", style=tui.WARN).append(
                    "\nChoose Set price and test again."
                )
            else:
                status = Text("Testing")
                eligible.append(m)
            self.status[key] = status
        self.refresh_team(update_readiness=False)
        self.test_team(eligible)

    @work(exclusive=True, group="test")
    async def test_team(self, team: list[Member]) -> None:
        async def one(m: Member) -> None:
            p = providers.PROVIDERS[m.provider]
            key = p.key()
            if key is None:
                self.set_check(
                    m,
                    Text("Test skipped", style=tui.WARN).append(
                        f"\nSet {p.env_hint} and restart the app."
                    ),
                )
                return
            t0 = asyncio.get_running_loop().time()
            try:
                reply = await asyncio.wait_for(
                    engine.make_generator(m, key).rewrite(TEST_PROMPT, 0.2), timeout=45
                )
                elapsed = asyncio.get_running_loop().time() - t0
                words = spec.word_count(reply[0])
                self.set_check(
                    m,
                    Text("Test passed", style=tui.GOOD).append(
                        f"\nReply took {elapsed:.1f} seconds and had {words} words."
                    ),
                )
            except Exception as e:
                self.set_check(m, _writer_test_error(e, key))

        await asyncio.gather(*(one(m) for m in team))

    def set_check(self, m: Member, text: Text) -> None:
        if self._test_members().get(m.spec) == m:
            self.status[m.spec] = text
            self.refresh_team(update_readiness=False)

    # -- the text -------------------------------------------------------------------------------------------------------------
    def update_count(self) -> None:
        words = spec.word_count(self.query_one("#text", TextArea).text)
        self.query_one("#count", Static).update(
            f"{words:,} {'word' if words == 1 else 'words'}"
        )
        self.update_readiness()

    def on_text_area_changed(self, event: TextArea.Changed) -> None:
        self.update_count()

    @on(Input.Changed, ".setting-field Input")
    @on(Select.Changed, ".setting-field Select")
    def update_readiness_after_setting(self) -> None:
        self.update_readiness()

    def set_text(self, text: str) -> None:
        editor = self.query_one("#text", TextArea)
        editor.load_text(text)
        editor.focus()
        self.update_count()

    def action_load(self) -> None:
        def opened(text: str | None) -> None:
            if text is not None:
                self.set_text(text)

        self.app.push_screen(OpenTextDialog(), opened)

    def paste_clipboard(self) -> None:
        text = clipboard_read()
        if text is None:
            self.notify(
                "No clipboard tool found. Paste with your terminal's paste shortcut instead.",
                severity="warning",
            )
        elif text:
            editor = self.query_one("#text", TextArea)
            editor.insert(text)
            editor.focus()
        else:
            self.notify("The clipboard is empty.", severity="warning")

    # -- buttons --------------------------------------------------------------------------------------------------------------
    def on_button_pressed(self, event: Button.Pressed) -> None:
        {
            "add": self.action_add,
            "price": self.action_price,
            "remove": self.action_remove,
            "test": self.action_test,
            "load": self.action_load,
            "paste": self.paste_clipboard,
            "clear": lambda: self.set_text(""),
            "start": self.action_start,
            "escalate-pick": self.action_pick_escalation,
            "escalate-price": self.price_escalation,
            "escalate-clear": lambda: self.set_escalation(None),
        }[str(event.button.id)]()

    # -- the escalation writer ------------------------------------------------------------------------------------------------
    def action_pick_escalation(self) -> None:
        current = {self.escalate.spec} if self.escalate else set()
        self.app.push_screen(ModelPicker(current, single=True), self.escalation_picked)

    def escalation_picked(self, picked: list[ModelInfo] | None) -> None:
        if not picked:
            return
        member = self._chosen_model(picked[0])
        self.set_escalation(member)
        if member.problem():
            self.price_escalation()

    def price_escalation(self) -> None:
        if self.escalate is not None:
            self._price_model(self.escalate)

    def set_escalation(self, member: Member | None) -> None:
        previous = self.escalate
        self.escalate = member
        if member:
            # A model on both lists uses one generator and one price. A saved
            # escalation price is the one the runner already uses for that model.
            self.team[:] = [
                member if current.spec == member.spec else current
                for current in self.team
            ]
        if previous and previous.spec not in self._test_members():
            self.status.pop(previous.spec, None)
        self.refresh_team()

    def _show_escalation(self) -> None:
        label = self.query_one("#escalate-name", Static)
        label.update(
            self._writer_details(self.escalate) if self.escalate else Text("Off")
        )
        self.query_one("#escalate-price", Button).disabled = not self.escalate
        self.query_one("#escalate-clear", Button).disabled = not self.escalate

    # -- starting -------------------------------------------------------------------------------------------------------------
    @on(Input.Changed, ".setting-field Input")
    def clear_setting_error(self, event: Input.Changed) -> None:
        self.query_one(f"#{event.input.id}-error", Static).update("")

    def _show_setting_error(self, field: str, message: str) -> None:
        self.show_start_problems([], reveal=False)
        self.query_one("#run-settings", Collapsible).collapsed = False
        widget = self.query_one(f"#{field}", Input)
        error = self.query_one(f"#{field}-error", Static)
        error.update(message)

        def reveal() -> None:
            widget.focus()
            error.scroll_visible(animate=False, top=True)

        self.call_after_refresh(reveal)

    def collect(self, *, reveal_error: bool = True) -> Settings | None:
        """Read the form and optionally show the first setting that needs to change."""
        values = {}
        for field, minimum, message in (
            ("k", 1, "Enter a whole number of 1 or more for tries per round."),
            (
                "unit_words",
                20,
                "Enter a whole number of 20 or more for words per unit.",
            ),
            ("polish", 0, "Enter a whole number of 0 or more for polish rounds."),
        ):
            try:
                value = int(self.query_one(f"#{field}", Input).value.strip() or "0")
                if value < minimum:
                    raise ValueError
            except ValueError:
                if reveal_error:
                    self._show_setting_error(field, message)
                return None
            values[field] = value
        try:
            target_text = self.query_one("#target", Input).value.strip()
            target = (float(target_text) or None) if target_text else None
            if target is not None and not 0 < target <= 1:
                raise ValueError
        except ValueError:
            if reveal_error:
                self._show_setting_error(
                    "target",
                    "Enter a polishing target above 0 through 1, such as 0.85. Leave blank or use 0 to turn it off.",
                )
            return None
        temp = self.query_one("#temp", Input).value.strip() or "0.2,0.5"
        try:
            runner.parse_temperature(temp)
        except ValueError as error:
            if reveal_error:
                self._show_setting_error("temp", str(error))
            return None
        return Settings(
            team=list(self.team),
            escalate=self.escalate,
            profile=str(self.query_one("#profile", Select).value),
            audience=self.query_one("#audience", Input).value.strip() or "source",
            judge=str(self.query_one("#judge", Select).value),
            allow=self.query_one("#allow", Input).value,
            temp=temp,
            system=self.settings.system,
            battery=self.settings.battery,
            budget=self.settings.budget,
            k=values["k"],
            patience=self.settings.patience,
            tolerance=0,
            polish=values["polish"],
            unit_words=values["unit_words"],
            max_iters=self.settings.max_iters,
            time_limit=self.settings.time_limit,
            target_grade=target,
        )

    def _start_problems(self, settings: Settings, *, has_text: bool) -> list[str]:
        problems = [
            problem.replace("Escalation writer:", "Fallback writer:", 1)
            if problem.startswith("Escalation writer:")
            else problem
            for problem in settings.problems()
        ]
        if not has_text:
            problems.insert(0, "Type or paste text, or load a text file.")
        return problems

    def update_readiness(self) -> None:
        has_text = bool(self.query_one("#text", TextArea).text.strip())
        current = self.collect(reveal_error=False)
        problems = self._start_problems(current, has_text=has_text) if current else []
        panel = None
        if not has_text:
            message = (
                "Add text to start." if self.team else "Add text and a writer to start."
            )
        elif not self.team:
            message, panel = "Add a writer in Writer team.", "writer-panel"
        elif any(member.problem() for member in self.team):
            message, panel = "Set a writer price in Writer team.", "writer-panel"
        elif runner.JUDGE_KEY.key() is None:
            message, panel = (
                "Set the OpenRouter API key for the judge.",
                "provider-panel",
            )
        elif any(
            providers.PROVIDERS[member.provider].key() is None for member in self.team
        ):
            message, panel = (
                "Set the missing provider key in Writer team.",
                "provider-panel",
            )
        elif self.escalate and (
            self.escalate.problem()
            or providers.PROVIDERS[self.escalate.provider].key() is None
        ):
            message, panel = "Check the fallback writer in Writer team.", "writer-panel"
        elif not current or problems:
            message, panel = "Check Run settings before you start.", "run-settings"
        else:
            message = (
                "Ready to start.\nModel services receive your text and may charge. "
                "No app spending cap. s stops after the round. x stops now."
            )
        status = Text(message)
        if panel:
            status.stylize(
                Style(
                    underline=True,
                    meta={"@click": f"screen.open_setup_panel('{panel}')"},
                )
            )
        self.query_one("#readiness", Static).update(status)
        if self._show_validation_details:
            self.show_start_problems(problems, reveal=False)

    def show_start_problems(self, problems: list[str], *, reveal: bool = True) -> None:
        box = self.query_one("#problems", Static)
        box.display = bool(problems)
        if not problems:
            box.update("")
            return
        message = Text("Run did not start\n", style="bold")
        for problem in problems:
            message.append(f"\n• {problem}")
        box.update(message)
        if reveal:
            self.call_after_refresh(box.scroll_visible, animate=False)

    def action_start(self) -> None:
        s = self.collect()
        if s is None:
            return
        editor = self.query_one("#text", TextArea)
        has_text = bool(editor.text.strip())
        problems = self._start_problems(s, has_text=has_text)
        self._show_validation_details = bool(problems)
        self.show_start_problems(problems, reveal=has_text)
        if problems:
            if not has_text:
                editor.focus()
            return
        runner.save_settings(s)
        self.settings = s
        self.app.start_run(s, editor.text)  # type: ignore[attr-defined]


# --------------------------------------------------------------------------- the run screen
def _replace_result_file(path: Path, text: str) -> None:
    """Write the whole result before replacing the file the user approved."""
    with NamedTemporaryFile(
        mode="w", encoding="utf-8", dir=path.parent, delete=False
    ) as target:
        temporary = Path(target.name)
        try:
            target.write(text)
            target.close()
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)


class Dashboard(ScrollView, can_focus=True, inherit_bindings=False):
    """Keep a cell-width rendering of the live snapshot, including lines outside the viewport."""

    BINDINGS = [
        binding
        for binding in ScrollView.BINDINGS
        if binding.key in {"up", "down", "pageup", "pagedown", "home", "end"}
    ]

    def __init__(self, run: Run):
        super().__init__()
        self.run = run
        self.section: str | None = None
        self.lines: list[Strip] = []
        self._log_entries: list[tuple[float, str, str]] = []

    def on_mount(self) -> None:
        super().on_mount()
        self.set_interval(0.2, self.redraw)

    def on_resize(self) -> None:
        self.redraw()

    @staticmethod
    def _log_event_id(line: Strip) -> int | None:
        for segment in line:
            if (
                segment.style
                and (event_id := segment.style.meta.get("log_event")) is not None
            ):
                return event_id
        return None

    def _log_anchor(self) -> tuple[int, int] | None:
        row = int(self.scroll_target_y)
        if not self._log_entries or not 0 < row < len(self.lines):
            return None
        event_id = self._log_event_id(self.lines[row])
        if event_id is None:
            return None
        start = row
        while start > 0 and self._log_event_id(self.lines[start - 1]) == event_id:
            start -= 1
        return event_id, row - start

    def _restore_log_anchor(self, event_id: int, offset: int) -> None:
        rows = (
            i
            for i, line in enumerate(self.lines)
            if self._log_event_id(line) == event_id
        )
        # If the rolling log dropped this event, stay with the oldest entries still visible.
        target = self.max_scroll_y
        for index, target in enumerate(rows):
            if index == offset:
                break
        target = min(target, self.max_scroll_y)
        if target != self.scroll_target_y:
            self.scroll_to(y=target, animate=False, immediate=True)

    def redraw(self) -> None:
        width, height = self.size
        if not width or not height:
            return
        anchor = self._log_anchor() if self.section == "log" else None
        st = self.run.state.snapshot()
        # Reserve a stable one-cell scrollbar gutter so a live update never rewraps the document twice.
        width = max(1, width - 1)
        if self.section == "result" and not self.run.alive:
            view = tui.run_result_panel(st, self.run.output(), self.run.text, width)
        else:
            view = tui.render(st, width, height, section=self.section)
        options = self.app.console.options.update(
            width=width, height=None, highlight=False
        )
        self.lines = Strip.from_lines(
            Segment.split_lines(self.app.console.render(view, options))
        )
        self.virtual_size = Size(width, len(self.lines))
        # Keep the previous snapshot's event tuples alive until the new layout is built.
        # The log uses the tuples' identities to distinguish events with identical contents.
        self._log_entries = list(st.logq) if self.section == "log" else []
        if anchor is not None:
            self._restore_log_anchor(*anchor)
        self.refresh()

    def render_line(self, y: int) -> Strip:
        index = int(self.scroll_y) + y
        width = self.scrollable_content_region.width
        if index >= len(self.lines):
            return Strip.blank(width, self.rich_style)
        return (
            self.lines[index]
            .crop_extend(0, width, self.rich_style)
            .apply_style(self.rich_style)
        )

    def show_section(self, key: str | None) -> None:
        self._log_entries.clear()
        self.section = key
        self.redraw()
        self.scroll_home(animate=False, immediate=True)


class RunMenu(ModalScreen[str | None]):
    """One keyboard- and mouse-accessible list, including commands that exceed the footer width."""

    BINDINGS = [Binding("escape,g", "cancel", "Close")]

    def __init__(
        self,
        options: Callable[[], list[Option]],
        selected: str,
        title: str = "Sections and keys",
    ):
        super().__init__()
        self.options, self.selected, self.heading = options, selected, title

    def compose(self) -> ComposeResult:
        with Vertical(id="run-menu-box"):
            yield OptionList(*self.options(), id="run-menu")
            yield Static("", id="run-menu-hint")

    def on_mount(self) -> None:
        menu = self.query_one(OptionList)
        menu.border_title = self.heading
        menu.highlighted = menu.get_option_index(self.selected)
        menu.focus()
        self.set_interval(0.25, self.update_options)

    def update_options(self) -> None:
        menu = self.query_one(OptionList)
        options = self.options()
        ids = [option.id for option in options]
        if ids == [option.id for option in menu.options]:
            return
        highlighted = menu.highlighted_option
        menu.clear_options().add_options(options)
        menu.highlighted = (
            ids.index(highlighted.id) if highlighted and highlighted.id in ids else 0
        )

    def on_option_list_option_selected(self, event: OptionList.OptionSelected) -> None:
        self.dismiss(event.option.id)

    def on_resize(self) -> None:
        width, height = self.size
        self.set_class(height < 6, "-short-screen")
        keys = (
            "↑↓ Move  Enter Select  "
            if width >= 36
            else "↑↓  Enter  "
            if width >= 22
            else ""
        )
        self.query_one("#run-menu-hint", Static).update(
            keys + "[@click=screen.cancel]Esc Close[/]"
        )

    def action_cancel(self) -> None:
        self.dismiss(None)


class RunScreen(Screen):
    BINDINGS = [
        Binding("g", "sections", "Sections and keys"),
        Binding("escape", "overview", ""),
        Binding("s,q", "stop_or_back", ""),
        Binding("x", "stop_now", "Stop now"),
        Binding("c", "copy", "Copy result"),
        Binding("w", "save", "Save result"),
        Binding("u", "reuse", "Use result as input"),
        Binding("b", "back", "Back to setup"),
        Binding("t", "best_text", "Read best text"),
        Binding("v", "diff_mode", "Change text view"),
        Binding("right", "spotlight(1)", "Next try", key_display="→"),
        Binding("left", "spotlight(-1)", "Previous try", key_display="←"),
        *[Binding(str(i), f"view({i})", show=False) for i in range(10)],
    ]

    BINDINGS += [
        Binding(
            "left_square_bracket",
            "part(-1)",
            "Previous unit",
            key_display="[",
            show=False,
        ),
        Binding(
            "right_square_bracket", "part(1)", "Next unit", key_display="]", show=False
        ),
    ]

    def __init__(self, run: Run):
        super().__init__()
        self.run = run
        self.finished = False

    def compose(self) -> ComposeResult:
        yield Header(show_clock=False)
        yield Dashboard(self.run)
        yield Static("", id="run-shortcuts")

    def on_resize(self) -> None:
        self.set_class(self.size.height < 8, "-short-screen")
        self.update_shortcuts()

    def update_shortcuts(self) -> None:
        width = self.size.width
        section = self.query_one(Dashboard).section
        row = Text()

        def add(label: str, action: str = "") -> None:
            separator = "  " if row else ""
            label_text = Text(label)
            if row.cell_len + len(separator) + label_text.cell_len > width:
                return
            if action:
                label_text.stylize(
                    Style(underline=True, meta={"@click": f"screen.{action}"})
                )
            row.append(separator).append(label_text)

        add(
            "g Sections and keys" if width >= 66 else "g Menu" if width >= 6 else "g",
            "sections",
        )
        if not self.run.alive:
            if section != "result":
                add("t View result" if width >= 66 else "t Result", "best_text")
            add("c Copy result" if width >= 66 else "c Copy", "copy")
            add("w Save result" if width >= 66 else "w Save", "save")
        if section:
            add("Esc Overview" if width >= 20 else "Esc Back", "overview")
        add("↑↓ Scroll")
        if section == "log":
            add("Home Latest events" if width >= 66 else "Home Latest", "latest_log")
        if self.run.alive and not self.run.state.abort_requested:
            if self.run.state.stop_requested:
                add("x Stop now", "stop_now")
            else:
                add("s Stop after round", "stop_after_round")
        if width >= 72 and self.run.alive:
            add("t Read best text", "best_text")
        self.query_one("#run-shortcuts", Static).update(row)

    def section_choices(self) -> dict[str, str]:
        choices = {"overview": "Overview", **tui.SECTIONS}
        if not self.run.alive:
            choices = {"result": "Run result", **choices}
        if len(self.run.state.units) < 2:
            del choices["units"]
        return choices

    def menu_options(self) -> list[Option]:
        dashboard = self.query_one(Dashboard)
        options = [
            Option(label, id=key) for key, label in self.section_choices().items()
        ]
        options.append(Option("F1  How to use the app", id="guide"))
        options.append(
            Option(
                Text("Actions", style="bold white"), id="actions-heading", disabled=True
            )
        )
        if dashboard.section == "log":
            options.append(Option("Home  Latest events", id="key:latest_log"))
        if self.run.alive and not self.run.state.stop_requested:
            options.append(
                Option("s  Stop after this round", id="key:stop_after_round")
            )
        for binding in self.BINDINGS:
            if not binding.description or binding.action == "sections":
                continue
            if self.check_action(binding.action, ()):
                key = binding.key_display or binding.key.split(",")[0]
                description = (
                    "View result"
                    if binding.action == "best_text" and not self.run.alive
                    else binding.description
                )
                if binding.action == "diff_mode" and dashboard.section == "result":
                    description = "Compare text"
                options.append(
                    Option(f"{key}  {description}", id="key:" + binding.action)
                )
        return options

    def action_sections(self) -> None:
        async def choose(key: str | None) -> None:
            if key is None:
                return
            if key == "guide":
                await self.app.run_action("guide", default_namespace=self.app)
            elif key.startswith("key:"):
                await self.app.run_action(key[4:], default_namespace=self)
            else:
                self.action_section(key)

        current = self.query_one(Dashboard).section
        selected = (
            current if current and current in self.section_choices() else "overview"
        )
        self.app.push_screen(RunMenu(self.menu_options, selected), choose)

    def action_section(self, key: str) -> None:
        if key == "result" and self.run.alive:
            return
        self.query_one(Dashboard).show_section(None if key == "overview" else key)
        self.update_shortcuts()

    def action_overview(self) -> None:
        if self.query_one(Dashboard).section is not None:
            self.action_section("overview")

    def action_latest_log(self) -> None:
        self.action_section("log")

    def action_part(self, step: int) -> None:
        st = self.run.state
        if len(st.units) > 1:
            selected, _ = tui.selected(st)
            self.action_view(
                ((selected if selected is not None else st.lead) + step) % len(st.units)
                + 1
            )

    def on_mount(self) -> None:
        self.title = "deslopify-me"
        self.sub_title = "Run dashboard"
        self.query_one(Dashboard).focus()
        self.set_interval(0.3, self.tick)

    def tick(self) -> None:
        if self.run.alive or self.finished:
            return
        self.finished = True
        self.refresh_bindings()
        dashboard = self.query_one(Dashboard)
        if dashboard.section is None and not dashboard.scroll_y:
            self.action_section("result")
        else:
            self.update_shortcuts()
            self.notify("The run ended. Press t to view the result.")
        self.app.run_finished(self.run)  # type: ignore[attr-defined]
        if not self.app.hold:  # type: ignore[attr-defined]
            self.app.exit()

    def check_action(self, action: str, parameters: tuple) -> bool | None:
        """Copy, save, reuse and back only exist once the run is over, so the footer shows only what works now."""
        if action == "part" or action.startswith("part("):
            return len(self.run.state.units) > 1
        if action == "spotlight" or action.startswith("spotlight("):
            return bool(self.run.state.cands)
        if action == "diff_mode":
            with self.run.state.lock:
                return (
                    self.query_one(Dashboard).section == "result"
                    or tui.spot(self.run.state) is None
                )
        if action == "stop_now":
            return self.run.alive and not self.run.state.abort_requested
        return (
            not self.run.alive if action in ("copy", "save", "reuse", "back") else True
        )

    def reveal_text(self) -> None:
        dashboard = self.query_one(Dashboard)
        if (
            dashboard.section
            or dashboard.scroll_y
            or dashboard.size.height < 44
            or dashboard.size.width < 110
        ):
            self.action_section("text")

    def action_best_text(self) -> None:
        if not self.run.alive:
            self.action_section("result")
            return
        st = self.run.state
        st.spotlight = None
        st.diff_mode = "clean"
        self.action_section("text")

    def action_view(self, n: int) -> None:
        """Show the selected part or return to the leading text."""
        st = self.run.state
        if n == 0 or 1 <= n <= len(st.units):
            st.view = n - 1 if n else None
            st.spotlight = None
            self.reveal_text()

    def action_diff_mode(self) -> None:
        """Cycle through the current draft, changes since the input, and the latest winning edit."""
        st = self.run.state
        opening_comparison = self.query_one(Dashboard).section == "result"
        with st.lock:
            if opening_comparison:
                st.spotlight = None
            modes = tui.DIFF_MODES
            next_mode = (
                modes[(modes.index(st.diff_mode) + 1) % len(modes)]
                if st.diff_mode in modes
                else modes[0]
            )
            st.diff_mode = (
                "source" if opening_comparison and next_mode == "clean" else next_mode
            )
        self.reveal_text()

    def action_spotlight(self, step: int) -> None:
        """Walk the tries of the round in the text panel (→ next, ← previous); past either end it returns to the best text."""
        st = self.run.state
        with st.lock:
            n = len(st.cands)
            if not n:
                st.spotlight = None
                return
            order = [None, *range(n)]
            current = (
                st.spotlight
                if st.spotlight is not None and 0 <= st.spotlight < n
                else None
            )
            st.spotlight = order[(order.index(current) + step) % len(order)]
        self.reveal_text()

    def action_stop_or_back(self) -> None:
        """Keep the keyboard shortcut that returns to setup after the run ends."""
        if self.run.alive:
            if self.run.state.stop_requested:
                self.action_stop_now()
            else:
                self.action_stop_after_round()
        else:
            self.action_back()

    def action_stop_after_round(self) -> None:
        st = self.run.state
        if self.run.alive and not st.stop_requested:
            st.stop_requested = True
            st.log(
                "The app will finish this round and then stop. Press x to stop now.",
                "yellow",
            )
            self.update_shortcuts()

    def action_stop_now(self) -> None:
        st = self.run.state
        if self.run.alive and not st.abort_requested:
            st.stop_requested = st.abort_requested = True
            st.log(
                "Stopping now. The app discards tries that have not finished and then writes the report.",
                "yellow",
            )
            self.update_shortcuts()

    def action_back(self) -> None:
        if not self.run.alive:
            self.app.pop_screen()

    def action_copy(self) -> None:
        result = self.run.output()
        if clipboard_write(result):
            self.notify("Result copied to the clipboard.")
        else:
            self.app.copy_to_clipboard(result)
            self.notify(
                "The app asked the terminal to copy the result. If paste fails, press w to save it.",
                severity="warning",
            )

    def action_save(self) -> None:
        if self.run.alive:
            return

        def prompt(filename: str = "deslopified.txt") -> None:
            self.app.push_screen(
                SaveResultDialog(self.run.out_dir, filename), choose_path
            )

        def cannot_save(path: Path, reason: str) -> None:
            self.notify(f"Could not save {path}. {reason}", severity="error")
            prompt(str(path))

        def save(path: Path, *, replace_file: bool = False) -> None:
            try:
                path = path.expanduser()
                resolved = path.resolve()
                folder = self.run.out_dir.resolve()
                if (
                    resolved.parent == folder
                    and resolved.name.casefold() in runner.RUN_RECORD_NAMES
                    or resolved.is_relative_to(folder / "requests")
                ):
                    cannot_save(
                        path, "Choose a different path to keep the run records."
                    )
                    return
                if replace_file:
                    _replace_result_file(path, self.run.output())
                else:
                    with path.open("x", encoding="utf-8") as target:
                        target.write(self.run.output())
            except FileExistsError:
                if not path.is_file():
                    cannot_save(path, "Choose a file name.")
                    return
                choices = [
                    Option(Text(path.name), id="filename", disabled=True),
                    Option("Choose another name", id="rename"),
                    Option("Replace this file", id="replace"),
                    Option("Cancel", id="cancel"),
                ]

                def existing(choice: str | None) -> None:
                    if choice == "rename":
                        prompt(str(path))
                    elif choice == "replace":
                        save(path, replace_file=True)

                self.app.push_screen(
                    RunMenu(lambda: choices, "rename", "File already exists"), existing
                )
                return
            except (OSError, RuntimeError, ValueError) as exc:
                cannot_save(path, getattr(exc, "strerror", None) or str(exc))
                return
            self.notify(f"Saved to {path}")

        def choose_path(answer: str | None) -> None:
            if not answer or not answer.strip():
                return
            path = Path(answer.strip().strip("'\""))
            save(path)

        prompt()

    def action_reuse(self) -> None:
        if self.run.alive:
            return
        self.app.pop_screen()
        setup = self.app.screen
        if isinstance(setup, SetupScreen):
            setup.set_text(self.run.output())


# --------------------------------------------------------------------------- the app
class DeslopApp(App[None]):
    BINDINGS = [Binding("f1", "guide", "Help")]

    def action_guide(self) -> None:
        if not isinstance(self.screen, GuideScreen):
            self.push_screen(GuideScreen())

    ENABLE_COMMAND_PALETTE = False
    TITLE = "deslopify-me"
    CSS = """
    .title { text-style: bold; color: $accent; margin-top: 1; height: 1; }
    .hint { color: $text; }
    SetupScreen Button.-primary, PromptDialog Button.-primary { background: $primary-darken-2; color: #ffffff; }
    SetupScreen Button.-primary:focus, PromptDialog Button.-primary:focus { text-style: bold underline; }
    SetupScreen Button.-style-default:disabled { text-opacity: 0.8; }
    #run-settings .title, .fallback-writer .title { height: auto; }
    .setting-field, .fallback-writer { height: auto; }
    .setting-field { margin-bottom: 1; }
    .setting-label, .setting-help, .setting-error { height: auto; color: $text; }
    .setting-label { text-style: bold; }
    .setting-error { color: $text-error; text-style: bold; }
    .setting-field Input, .setting-field Select { width: 1fr; }
    .setting-field Input > .input--placeholder { color: $text; }
    .fallback-buttons { height: auto; }
    .fallback-buttons Button { min-width: 0; width: auto; margin-right: 1; }
    .-setup-narrow .fallback-buttons { layout: vertical; }
    .buttons { height: auto; margin-top: 1; }
    .buttons Button { margin-right: 1; }
    SetupScreen #setup-main { height: 1fr; align: center top; overflow-x: hidden; scrollbar-size-vertical: 1; scrollbar-gutter: stable; }
    SetupScreen #setup-sheet { height: auto; width: 100%; max-width: 100; padding: 0 1 1 1; }
    SetupScreen #setup-heading, SetupScreen #setup-text-tools { height: auto; }
    SetupScreen #setup-title { height: auto; width: 1fr; text-style: bold; color: $text; }
    SetupScreen #help, SetupScreen #setup-text-tools Button { height: 1; min-width: 0; padding: 0; text-style: underline; }
    SetupScreen #setup-text-tools Button { margin-right: 1; }
    SetupScreen.-setup-narrow #setup-heading, SetupScreen.-setup-narrow #setup-text-tools { layout: vertical; }
    SetupScreen.-setup-narrow #setup-text-tools Button { width: 100%; text-align: left; }
    SetupScreen #count, SetupScreen #readiness, SetupScreen #setup-keys { height: auto; color: $text; }
    SetupScreen #readiness { margin-top: 1; }
    SetupScreen #text { height: 9; }
    SetupScreen #text .text-area--placeholder { color: $text; }
    SetupScreen.-setup-tiny Header { display: none; }
    SetupScreen.-setup-tiny #text { height: 4; }
    SetupScreen.-setup-tiny #readiness { margin-top: 0; }
    SetupScreen.-setup-tiny #start { height: 1; border: none; }
    SetupScreen.-setup-short #text { height: 6; }
    SetupScreen.-setup-tall #text { height: 17; }
    SetupScreen #start { width: 100%; margin-top: 0; }
    SetupScreen #writer-panel, SetupScreen #run-settings { height: auto; border: none; padding: 0 1; }
    SetupScreen #writer-panel, SetupScreen #setup-keys { margin-top: 1; }
    #team { height: auto; min-height: 3; max-height: 12; }
    #team-count, #team-note, #provider-status { height: auto; }
    #team-note { padding: 1 0; }
    #team-actions { grid-size: 2 2; grid-columns: 1fr 1fr; grid-gutter: 0 1; height: auto; margin-bottom: 1; }
    #team-actions.-wide-team-actions { grid-size: 4 1; grid-columns: 1fr 1fr 1fr 1fr; }
    #team-actions.-single-team-actions { grid-size: 1 4; grid-columns: 1fr; }
    #team-actions Button { min-width: 0; width: 100%; }
    SetupScreen #problems { display: none; height: auto; color: $text-error; padding: 1 0; }
    #dialog { width: 80%; max-width: 90; height: auto; padding: 1 2; border: thick $accent; background: $surface; }
    PromptDialog, ModelPicker, ReadingDialog { align: center middle; }
    #dialog { max-height: 100%; }
    #prompt-help { height: auto; scrollbar-size-vertical: 1; }
    #prompt-hint { height: auto; color: $text; }
    PromptDialog.-compact-dialog #dialog { width: 100%; max-width: 60; padding: 0; border: none; }
    PromptDialog.-compact-dialog .title, PromptDialog.-compact-dialog .buttons { height: 1; margin-top: 0; }
    PromptDialog.-short-dialog #prompt-help, PromptDialog.-tiny-dialog #cancel { display: none; }
    PromptDialog.-compact-dialog Input { height: 1; padding: 0; border: none; background: $boost; }
    PromptDialog.-compact-dialog .buttons Button { height: 1; min-width: 0; border: none; }
    #reading-box { width: 100%; max-width: 78; height: 100%; max-height: 30; background: $surface; }
    #reading-content { height: 1fr; scrollbar-size-vertical: 1; }
    #reading-content Static { height: auto; color: $text; }
    #reading-keys { height: 1; background: $boost; color: $text; }
    #picker { width: 100%; max-width: 168; height: 100%; max-height: 54; padding: 0 1; border: round $accent; background: $surface; }
    #picker-body { height: 1fr; }
    #picker-title { margin-top: 0; }
    #provider-list { width: 26; height: 100%; margin-right: 1; }
    #model-pane { width: 1fr; }
    #models { height: 1fr; }
    #picker-status, #picker-keys { height: 1; color: $text; }
    #picker-keys { background: $boost; }
    ModelPicker.-narrow-picker #provider-list { display: none; }
    ModelPicker.-short-picker #picker { padding: 0; border: none; }
    ModelPicker.-short-picker #filter { height: 1; padding: 0; border: none; background: $boost; }
    ModelPicker.-tiny-picker #picker-title, ModelPicker.-tiny-picker #picker-status { display: none; }
    Dashboard { height: 1fr; overflow-x: hidden; scrollbar-size-vertical: 1; scrollbar-gutter: stable; }
    #run-shortcuts, #run-menu-hint { height: 1; background: $surface; color: $text; }
    RunScreen.-short-screen Header, RunMenu.-short-screen #run-menu-hint { display: none; }
    RunMenu { align: center middle; }
    RunMenu.-short-screen #run-menu { border: none; }
    #run-menu-box { width: 100%; max-width: 48; height: 100%; max-height: 24; }
    #run-menu { height: 1fr; border: round $accent; padding: 0; }
    #run-menu-hint { text-align: center; }
    """

    def __init__(
        self,
        settings: Settings,
        text: str = "",
        auto_start: bool = False,
        out_dir: Path | None = None,
        hold: bool = True,
        launcher: Callable[[str, Settings, Path | None], Run] = runner.start,
        on_finish: Callable[[Run], None] | None = None,
    ):
        # Ghostty supports true color. A launcher (including an automation
        # shell) can pass its own NO_COLOR setting into this interactive TUI.
        if os.environ.get("TERM_PROGRAM") == "ghostty":
            os.environ.pop("NO_COLOR", None)
        super().__init__()
        (
            self.settings,
            self.text,
            self.auto_start,
            self.out_dir,
            self.hold,
            self.launcher,
        ) = settings, text, auto_start, out_dir, hold, launcher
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
        settings = replace(
            settings, endless=True
        )  # an app run ends only when it passes or you stop it
        """Launch a run and show its screen. --out-dir applies to the first run only, so a second run cannot overwrite the first."""
        try:
            run = self.launcher(
                text, settings, self.out_dir if self.last_run is None else None
            )
        except runner.StartError as e:
            screen = self.screen
            if isinstance(screen, SetupScreen):
                screen.show_start_problems([str(e)])
            else:
                self.notify(str(e), severity="error", timeout=10)
            return False
        self.last_run = run
        self.push_screen(RunScreen(run))
        return True


def run_app(
    settings: Settings,
    text: str = "",
    auto_start: bool = False,
    out_dir: Path | None = None,
    hold: bool = True,
    on_finish: Callable[[Run], None] | None = None,
) -> Run | None:
    """Open the app and return the last run it started (None if none). A run still going when the app closes is asked to stop and given time to
    write its report."""
    app = DeslopApp(settings, text, auto_start, out_dir, hold, on_finish=on_finish)
    app.run()
    run = app.last_run
    if run is not None and run.alive:
        run.state.stop_requested = True
        run.thread.join(timeout=120)
    return run
