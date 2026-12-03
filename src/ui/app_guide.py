"""Offline help for people editing text in the terminal app."""

from __future__ import annotations

from rich.text import Text
from textual.app import ComposeResult
from textual.binding import Binding
from textual.containers import Vertical, VerticalScroll
from textual.screen import ModalScreen
from textual.widgets import Button, Static

from paths import CLI_COMMAND

TOPICS = {
    "connect": (
        "Connect a provider",
        (
            "A provider runs an AI model. An API key connects this app to your account and can spend its credit. The default writers and the checker use OpenRouter.",
            "1. Open https://openrouter.ai/settings/keys in your browser. Sign in, create a key, set a spending limit if you want one, and copy the key.",
            "2. Keep your draft somewhere safe and close the app. In the same zsh or bash terminal where you launch it, enter the command below. Then paste the key and press Enter. The terminal hides what you paste.",
            "read -rs OPENROUTER_API_KEY && export OPENROUTER_API_KEY",
            f"3. Run {CLI_COMMAND} --here. This terminal keeps the key until you close it. Open Writer team and check its connection status. For other services, that section gives the environment variable to use in place of OPENROUTER_API_KEY.",
        ),
    ),
    "writers": (
        "Writers and cost",
        (
            "Writers propose edits. A separate checker, Jev, scores the writing and checks the meaning. Starting sends your text to the services used by the selected writers and checker. Testing a writer also makes a service request.",
            "Open Writer team to see each writer, provider and price. Adding another copy of a writer gives it another place on the team. A fallback writer can try a focused edit when progress stalls.",
            "Interactive runs have no spending limit. Press s to finish the current round and stop, or x to stop now. Command-line runs can use a budget in US dollars, checked between rounds. Input and output prices count the text sent and received, per million tokens (pieces of text). A free price counts zero. Skipping the price leaves that writer's charges out of the estimate.",
        ),
    ),
    "checks": (
        "How edits are checked",
        (
            "A unit is a section of your text. In each round, writers suggest edits for units that still need work. Each suggestion is a try. The dashboard lets you read a try and see why it advanced or was rejected.",
            "Content checks protect details such as numbers and quotations. Jev checks whether edits preserve meaning and scores 31 writing criteria. Each criterion has a minimum score, called its floor. The average helps you track progress.",
            "For a PASS, the assembled document must clear the content checks, all 31 floors and the final meaning check. Open Sections and keys on the dashboard to inspect individual checks, attempts and the activity log.",
        ),
    ),
    "keys": (
        "Keyboard shortcuts",
        (
            "In setup, use Tab or Shift+Tab to move between controls. Enter activates a button. Ctrl+O opens a text file, Ctrl+N adds a writer, Ctrl+T tests the team, and Ctrl+R starts the run.",
            "In the writer team table, use the arrows to select a writer. Press a to add, p to set a price, or Delete, Backspace or d to remove a copy. Press t to test the team. In the model list, Space marks a model and Ctrl+S adds the marked models. Esc cancels.",
            "During a run, press g for Sections and keys. The menu lists the actions available now. Scroll with the arrows or Page Up and Page Down. Esc returns to the overview. Press s to stop after the round or x to stop now.",
            "In help, use Tab to move, Enter to choose, and the arrows to scroll. Esc goes back one screen. F1 closes the guide.",
        ),
    ),
    "results": (
        "Read and keep a result",
        (
            "After the run ends, press t to read the returned text. Press c to copy it, w to save it, or u to put it into setup for another edit. Open Sections and keys for the same actions. Press b to return to setup with the original input.",
            "PASS means the final document passed every required check. FAIL means a final check found a problem. INCOMPLETE means the run ended without a final decision. NO_EDITABLE_CONTENT means the app found only protected material and returned it unchanged.",
            "When a run falls short of PASS, inspect the returned text. It may be an edit that passed the meaning check or your original. A selected try is an individual proposal. The run folder holds the original, best text and report so you can return to them later.",
        ),
    ),
}


class GuideScreen(ModalScreen[None]):
    BINDINGS = [Binding("escape", "back", "Back"), Binding("f1", "close", "Close help")]
    DEFAULT_CSS = """
    GuideScreen { align: center middle; }
    GuideScreen #guide-box { width: 100%; max-width: 76; height: 100%; max-height: 30; background: $surface; }
    GuideScreen #guide-pages, GuideScreen #guide-details { height: 1fr; padding: 0 1; }
    GuideScreen #guide-intro, GuideScreen #guide-copy { height: auto; color: $text; }
    GuideScreen .topic { width: 100%; height: auto; min-height: 1; content-align-horizontal: left; text-style: underline; margin: 0; }
    GuideScreen #guide-back { width: 100%; height: 1; min-width: 0; text-style: underline; }
    """

    def compose(self) -> ComposeResult:
        with Vertical(id="guide-box"):
            with VerticalScroll(id="guide-pages"):
                yield Static(
                    Text()
                    .append("Edit your first text\n", style="bold")
                    .append(
                        "Paste or type your draft into the editor. You can also load a plain-text file. "
                        "Read the message above Start run. When you’re ready, press Ctrl+R. "
                        "After the run, press t to read the result.\n\nChoose a topic. Use Tab and Enter, or click.",
                        style="none",
                    ),
                    id="guide-intro",
                )
                for key, (title, _) in TOPICS.items():
                    yield Button(
                        title, id=f"topic-{key}", classes="topic", compact=True
                    )
            with VerticalScroll(id="guide-details"):
                yield Static("", id="guide-copy", markup=False)
            yield Button("Close help", id="guide-back", compact=True)

    def on_mount(self) -> None:
        self.topic: str | None = None
        self.query_one("#guide-details").display = False
        self.query_one("#guide-pages").focus()

    def on_button_pressed(self, event: Button.Pressed) -> None:
        key = event.button.id or ""
        if key == "guide-back":
            self.action_back()
        elif key.startswith("topic-"):
            self.topic = key.removeprefix("topic-")
            title, paragraphs = TOPICS[self.topic]
            self.query_one("#guide-copy", Static).update(
                Text()
                .append(title + "\n\n", style="bold")
                .append("\n\n".join(paragraphs), style="none")
            )
            self.query_one("#guide-pages").display = False
            detail = self.query_one("#guide-details", VerticalScroll)
            detail.display = True
            detail.focus()
            detail.scroll_home(animate=False)
            self.query_one("#guide-back", Button).label = "Back to topics"

    def action_back(self) -> None:
        if self.topic is None:
            self.action_close()
            return
        self.query_one("#guide-details").display = False
        self.query_one("#guide-pages").display = True
        self.query_one(f"#topic-{self.topic}").focus()
        self.query_one("#guide-back", Button).label = "Close help"
        self.topic = None

    def action_close(self) -> None:
        self.dismiss()
