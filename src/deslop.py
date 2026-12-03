#!/usr/bin/env python3
"""Deslopify: edit formulaic prose while preserving its meaning.

All 31 contextual criteria are mandatory. Every criterion must clear its own floor,
and preservation plus final document validation must pass before success is reported.

    zsh -c 'uv run deslop.py'                            # opens the app in Ghostty: build a model team, paste the text, run it
    zsh -c 'uv run deslop.py draft.txt'                  # the result on stdout, the log on stderr
    zsh -c 'uv run deslop.py draft.txt -o clean.txt'
    pbpaste | zsh -c 'uv run deslop.py -' | pbcopy
    zsh -c 'uv run deslop.py draft.txt --tui'            # the app, running this file at once (best in a 150x44+ terminal; --here keeps it in this terminal)
    zsh -c 'uv run deslop.py draft.txt --writers groq:openai/gpt-oss-20b,ollama:glm-5.3-flash,deepseek/deepseek-v4-flash'

Cheap writer models edit; TypeSafe Jev grades every try on the slop battery (`battery_deslop.json`) and checks that the meaning is kept. Jev is
called only through the TypeSafe Python SDK (`typesafe-sdk`, pinned model `typesafe/jev-1.14-20261014`) and needs OPENROUTER_API_KEY. Writers can run on OpenRouter,
Groq, Z.ai (pay-as-you-go or Coding Plan), Ollama Cloud or the Meta Model API: write them `provider:model`, a bare id is an OpenRouter model. Each
provider's key comes from the environment (exported by ~/.zshenv, so run under zsh) and is never printed.
Every run writes runs/<timestamp>/{report.md,best.txt,input.txt,history.json,events.jsonl,evaluation.json}.
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import shutil
import subprocess
import sys
import time
from pathlib import Path

import engine
import providers
import runner
from paths import CHECKOUT, CLI_COMMAND
from policy import battery, spec
from runner import Settings

HERE = Path(__file__).resolve().parent
DEFAULT_WRITERS = ",".join(engine.DEFAULT_WRITERS)


def parse(argv: list[str] | None = None) -> argparse.Namespace:
    return build_parser().parse_args(argv)


def build_parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(
        prog=None if CHECKOUT else "deslop",
        description="Edit formulaic writing while keeping its meaning. To paste a draft and choose settings, "
        f"open the app from a terminal with: {CLI_COMMAND} --here",
        epilog=f"Edit a UTF-8 plain-text file: {CLI_COMMAND} draft.txt -o edited.txt\n"
        f"Check protected details offline: {CLI_COMMAND} edited.txt --check-against draft.txt\n"
        "Online editing sends the text to your writers and the Jev checker. The checker requires "
        "OPENROUTER_API_KEY. Open F1 help in the app for connection instructions.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    launch = ap.add_argument_group("Open the app or supply text")
    files = ap.add_argument_group("Save or copy the result")
    writers = ap.add_argument_group("Choose writers and checks")
    search = ap.add_argument_group("Adjust the search and spending limits")
    launch.add_argument(
        "input",
        nargs="?",
        default=None,
        help="text file to deslopify, or - for stdin; with no input on a terminal the app opens",
    )
    writers.add_argument(
        "--profile",
        choices=["general", "academic"],
        default="general",
        help="choose the writing context; both profiles require all parameters and bidirectional semantic review",
    )
    writers.add_argument(
        "--audience",
        default="source",
        help='intended reader, such as "statistics researchers"; default preserves the source audience',
    )
    writers.add_argument(
        "--check-against",
        type=Path,
        help="offline preservation check; prints JSON without API calls",
    )
    files.add_argument(
        "-o", "--output", type=Path, help="write the result here instead of stdout"
    )
    search.add_argument(
        "--budget",
        type=float,
        default=1.0,
        help="spending target in US dollars for the checker and writers, checked between rounds; 0 = no limit (default 1.00)",
    )
    search.add_argument(
        "--k",
        type=int,
        default=12,
        help="number of edits proposed per text section in each round (default 12)",
    )
    search.add_argument(
        "--patience",
        type=int,
        default=6,
        help="a unit stops after this many rounds without a new best (default 6)",
    )
    search.add_argument(
        "--tolerance",
        type=int,
        default=0,
        help="compatibility option; only 0 is valid because every parameter is mandatory",
    )
    search.add_argument(
        "--polish",
        type=int,
        default=0,
        help="optional extra search after all floors pass; stop after this many rounds without improvement (default 0)",
    )
    search.add_argument(
        "--max-iters",
        "--max-rounds",
        dest="max_iters",
        type=int,
        default=0,
        help="stop after this many rounds; 0 = none (default)",
    )
    search.add_argument(
        "--time-limit",
        default=None,
        metavar="DURATION",
        help="stop after this long, cutting a round in progress: 90s, 5m, 1h (default: none)",
    )
    search.add_argument(
        "--target-grade",
        type=float,
        default=None,
        metavar="MEAN",
        help="optional diagnostic mean target for polishing; cannot bypass any floor or final validation (default: none)",
    )
    writers.add_argument(
        "--threshold",
        type=float,
        default=None,
        help="removed override: supplying it is an error; edit versioned per-parameter floors in the battery",
    )
    search.add_argument(
        "--unit-words",
        type=int,
        default=220,
        help="a long text is split into units of about this many words (default 220)",
    )
    search.add_argument(
        "--temp",
        default="0.2,0.5",
        help="how much writer responses can vary; enter low,high from 0 to 2 (equal numbers use a fixed value) (default 0.2,0.5)",
    )
    writers.add_argument(
        "--allow",
        default="",
        help="comma-separated terms allowed in context; shared by localization, judging and writer feedback (for example 'robust,landscape')",
    )
    writers.add_argument(
        "--writers",
        default=DEFAULT_WRITERS,
        help="comma-separated writer models, each `provider:model` (providers: "
        + ", ".join(providers.PROVIDERS)
        + "); a bare id is an OpenRouter model",
    )
    writers.add_argument(
        "--price",
        action="append",
        default=[],
        metavar="SPEC=IN,OUT",
        help="$ per million tokens for a writer whose price is unknown (SPEC=0.10,0.50), SPEC=free, or SPEC=skip to leave its spend out of the budget; repeatable",
    )
    writers.add_argument(
        "--escalate",
        default="",
        metavar="SPEC",
        help="a stronger writer, `provider:model`, for the one-sentence edits of a unit that has stalled for two rounds; priced like --writers (default: none)",
    )
    writers.add_argument(
        "--system-file",
        type=Path,
        help="a writer system prompt to use instead of engine.SYSTEM_PROMPT (compare prompts with bench.py --system-file)",
    )
    writers.add_argument(
        "--jev-model",
        default=runner.DEFAULT_JUDGE,
        help="model ID for the Jev checker (default %(default)s)",
    )
    writers.add_argument(
        "--battery",
        type=Path,
        default=battery.BATTERY_FILE,
        help="battery json (default battery_deslop.json)",
    )
    files.add_argument(
        "--out-dir", type=Path, help="where the run files go (default runs/<timestamp>)"
    )
    launch.add_argument(
        "--tui",
        action="store_true",
        help="the app instead of a plain log: with a file it runs it at once, with none it opens the setup screen",
    )
    launch.add_argument(
        "--no-hold",
        action="store_true",
        help="TUI only: exit when the run ends instead of waiting for a key",
    )
    launch.add_argument(
        "--here",
        action="store_true",
        help="open the app in this terminal instead of a new Ghostty window",
    )
    files.add_argument(
        "--copy",
        action="store_true",
        help="copy the result to the clipboard when the run ends",
    )
    return ap


GHOSTTY_APPS = (
    Path("/Applications/Ghostty.app"),
    Path.home() / "Applications" / "Ghostty.app",
)


def ghostty_app() -> Path | None:
    return (
        next((a for a in GHOSTTY_APPS if a.exists()), None)
        if sys.platform == "darwin"
        else None
    )


def relaunch_in_ghostty(argv: list[str]) -> bool:
    """Open this same command in a new Ghostty window (the app is meant to live there) and report whether that worked. The window runs under zsh, which
    reads ~/.zshenv for the provider keys, starts in the current directory, and stays open after the app closes so the summary can be read."""
    app = ghostty_app()
    if app is None or shutil.which("open") is None:
        return False
    command = f"cd {shlex.quote(os.getcwd())} && exec {shlex.join([sys.executable, str(HERE / 'deslop.py'), *argv])}"
    try:
        subprocess.Popen(
            [
                "open",
                "-n",
                "-a",
                str(app),
                "--args",
                "--wait-after-command=true",
                "--window-width=170",
                "--window-height=50",
                "-e",
                "/bin/zsh",
                "-c",
                command,
            ],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except OSError:
        return False
    return True


def read_input(path: str) -> str:
    try:
        return (
            sys.stdin.read() if path == "-" else Path(path).read_text(encoding="utf-8")
        )
    except UnicodeDecodeError as error:
        name = "standard input" if path == "-" else str(path)
        raise ValueError(
            f"Cannot read {name} as UTF-8 text. Export your document as a UTF-8 plain-text file and try again."
        ) from error


def parse_prices(
    items: list[str],
) -> dict[str, tuple[float | None, float | None, bool]]:
    out = {}
    for item in items:
        name, sep, price = item.rpartition("=")
        if not sep or not name:
            raise ValueError(f"--price {item!r}: write SPEC=IN,OUT")
        out[providers.canonical(name)] = providers.parse_price(price)
    return out


def settings_from_args(
    args: argparse.Namespace, base: Settings, defaults: argparse.Namespace
) -> Settings:
    """`base` with every option the command line set (that is, every option that differs from its default) laid over it."""
    s = base
    given = lambda name: getattr(args, name) != getattr(defaults, name)  # noqa: E731
    if given("writers") or args.price:
        s.team = providers.resolve_members(
            [w.strip() for w in args.writers.split(",") if w.strip()],
            parse_prices(args.price),
        )
    if args.escalate.strip():
        s.escalate = providers.resolve_members(
            [args.escalate.strip()], parse_prices(args.price)
        )[0]
    for name, attr in (
        ("profile", "profile"),
        ("audience", "audience"),
        ("budget", "budget"),
        ("k", "k"),
        ("patience", "patience"),
        ("tolerance", "tolerance"),
        ("polish", "polish"),
        ("max_iters", "max_iters"),
        ("threshold", "threshold"),
        ("unit_words", "unit_words"),
        ("temp", "temp"),
        ("allow", "allow"),
        ("jev_model", "judge"),
        ("battery", "battery"),
        ("target_grade", "target_grade"),
    ):
        if given(name):
            setattr(s, attr, getattr(args, name))
    if given("time_limit"):
        s.time_limit = runner.parse_duration(args.time_limit)
    if args.system_file:
        s.system = args.system_file.read_text()
    return s


def deliver(run: runner.Run, args: argparse.Namespace, done: set[int]) -> bool:
    """Write the result to -o and/or the clipboard (once per run). True if there was a result to deliver; stdout is left to the caller."""
    st = run.state
    if run.alive or st.status not in {"done", "stopped"}:
        return False
    out = run.output()
    if not out:
        return False
    if id(run) not in done:
        done.add(id(run))
        if args.output:
            args.output.write_text(out)
        if args.copy:
            from ui import app

            print(
                "copied to the clipboard"
                if app.clipboard_write(out)
                else "no clipboard tool found; result not copied",
                file=sys.stderr,
            )
    return True


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args, defaults = parser.parse_args(argv), parser.parse_args([])
    if args.check_against is not None:
        try:
            original = read_input(str(args.check_against))
            candidate = read_input(args.input or "-")
        except ValueError as e:
            print(str(e), file=sys.stderr)
            return 2
        except OSError as e:
            print(
                f"Cannot read check input: {e.strerror or type(e).__name__}",
                file=sys.stderr,
            )
            return 2
        problems = spec.check(candidate, spec.Source.of(original, args.profile))
        print(
            json.dumps(
                {
                    "deterministic_checks_passed": not problems,
                    "problems": problems,
                    "semantic_review_required": candidate != original,
                    "scope": "Exact protected material, numeric occurrences, detected names, and structure; not proof of factual equivalence.",
                },
                indent=2,
            )
        )
        return 1 if problems else 0
    interactive = args.input is None and sys.stdin.isatty()
    if (
        (args.tui or interactive)
        and args.input != "-"
        and not args.here
        and os.environ.get("TERM_PROGRAM") != "ghostty"
        and not os.environ.get("DESLOP_NO_GHOSTTY")
    ):
        if relaunch_in_ghostty(list(sys.argv[1:] if argv is None else argv)):
            print("Opened in Ghostty.", file=sys.stderr)
            return 0
        print(
            "Ghostty was not found or would not open; using this terminal.",
            file=sys.stderr,
        )
    if args.input == "-" and sys.stdin.isatty():
        print(
            f"Give a file, or pipe text in: pbpaste | {CLI_COMMAND} -   (or run with no input to open the app)",
            file=sys.stderr,
        )
        return 2
    if (args.tui or interactive) and not (sys.stdin.isatty() and sys.stdout.isatty()):
        print(
            "The app needs a terminal for its keyboard and screen, so it cannot read its text from a pipe or write to one. Give a file, or run it in a terminal.",
            file=sys.stderr,
        )
        return 2
    text = ""
    if not interactive:
        try:
            text = read_input(args.input or "-")
        except ValueError as e:
            print(str(e), file=sys.stderr)
            return 2
        except OSError as e:
            print(
                f"Cannot read {args.input}: {e.strerror or e}. Give the path of a text file, or pipe text in with -",
                file=sys.stderr,
            )
            return 2
        if not text.strip():
            print("The input is empty.", file=sys.stderr)
            return 2
    try:
        settings = settings_from_args(
            args, runner.load_settings() if interactive else Settings(), defaults
        )
    except (ValueError, OSError) as e:
        print(str(e), file=sys.stderr)
        return 2
    delivered: set[int] = set()
    if args.tui or interactive:
        from ui import app

        run = app.run_app(
            settings,
            text,
            auto_start=bool(text),
            out_dir=args.out_dir,
            hold=not args.no_hold,
            on_finish=lambda r: deliver(r, args, delivered),
        )
        if run is None:
            return 0
        from rich.console import Console

        from ui import tui

        tui.final_summary(run.state.snapshot(), Console())
    else:
        try:
            run = runner.start(text, settings, args.out_dir)
        except runner.StartError as e:
            print(str(e), file=sys.stderr)
            return 2
        st = run.state
        shown = 0
        try:
            while run.alive:
                snap = st.snapshot()
                for t, msg, _ in list(snap.logq)[shown:]:  # type: ignore[arg-type]
                    print(f"[{t:5.1f}s] {msg}", file=sys.stderr, flush=True)
                shown = len(snap.logq)
                time.sleep(0.3)
        except KeyboardInterrupt:
            st.stop_requested = True
            print(
                "stop requested: finishing this round, then writing the report (Ctrl-C again to stop now)",
                file=sys.stderr,
            )
            try:
                run.thread.join(timeout=120)
            except KeyboardInterrupt:
                st.abort_requested = True
                print("stopping now: dropping the tries in flight", file=sys.stderr)
                run.thread.join(timeout=60)
        for t, msg, _ in list(st.snapshot().logq)[shown:]:  # type: ignore[arg-type]
            print(f"[{t:5.1f}s] {msg}", file=sys.stderr)
    run.thread.join(timeout=5)
    st = run.state
    if st.status == "error":
        print(st.outcome or "Editing failed; no output was written.", file=sys.stderr)
        return 1
    if not deliver(run, args, delivered):
        print(f"no result: {st.outcome or st.status}", file=sys.stderr)
        return 1
    if not args.output and not args.copy:
        sys.stdout.write(run.output())
    print(
        f"{st.outcome}\nreport: {run.out_dir / 'report.md'}  cost: ${st.cost_jev + st.cost_gen:.4f}",
        file=sys.stderr,
    )
    return 0 if st.success else 1


if __name__ == "__main__":
    sys.exit(main())
