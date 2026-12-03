"""Export the reference argparse grammar and help text for the native parser."""

import argparse
import json
import sys
import textwrap
from pathlib import Path
from unittest.mock import patch

from _colorize import get_theme

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "src"))

import deslop  # noqa: E402
import observe  # noqa: E402
from benchmarks import cli as benchmark  # noqa: E402
from calibration_tools import cli as calibration  # noqa: E402
from calibration_tools import corpus_floors, make_battery, plan  # noqa: E402
from policy import battery  # noqa: E402


class Captured(Exception):
    def __init__(self, parser):
        self.parser = parser


def capture(parser, *args, **kwargs):
    raise Captured(parser)


def wrap_words(text):
    # Keep the original formatter's optional line break positions in option prose.
    return textwrap.TextWrapper()._split(" ".join(text.split()))


def table(parser):
    fmt = parser._get_formatter()
    fmt._set_color(False)
    color = parser._get_formatter()
    color._theme = get_theme(force_color=True).argparse
    parts, pos = fmt._get_actions_usage_parts(
        parser._actions, parser._mutually_exclusive_groups
    )
    colored_parts, _ = color._get_actions_usage_parts(
        parser._actions, parser._mutually_exclusive_groups
    )
    out = dict(
        prog=parser.prog,
        description=parser.description,
        raw=isinstance(fmt, argparse.RawDescriptionHelpFormatter),
        epilog=parser.epilog,
        usage=parts,
        colored_usage=colored_parts,
        pos_start=pos,
        groups={},
        actions=[],
        children={},
    )
    if not out["raw"] and out["description"]:
        out["description"] = wrap_words(out["description"])
    for group in parser._action_groups:
        entries = []
        for action in group._group_actions:
            if action.help == argparse.SUPPRESS:
                continue
            for item in [action, *fmt._iter_indented_subactions(action)]:
                entries.append(
                    dict(
                        label=fmt._format_action_invocation(item),
                        colored_label=color._format_action_invocation(item),
                        words=wrap_words(fmt._expand_help(item)) if item.help else [],
                        indent=2 if item is action else 4,
                    )
                )
        if entries:
            out["groups"][group.title] = entries
    for action in parser._actions:
        default = action.default
        if isinstance(default, Path):
            default = (
                "@battery"
                if default == battery.BATTERY_FILE
                else "@workspace/" + default.relative_to(ROOT).as_posix()
            )
        choices = list(action.choices or [])
        out["actions"].append(
            dict(
                dest=action.dest,
                error_name=argparse._get_action_name(action),
                options=action.option_strings,
                kind=type(action).__name__.removeprefix("_").removesuffix("Action"),
                type=getattr(action.type, "__name__", "str"),
                choices=choices,
                required=action.required,
                nargs=action.nargs,
                default=default,
            )
        )
        if isinstance(action, argparse._SubParsersAction):
            out["children"] = {k: table(v) for k, v in action.choices.items()}
    return out


def export():
    specs = {}
    for key, prog, build in [
        ("deslop", "deslop.py", deslop.main),
        ("deslop_checkout", "deslop.py", deslop.main),
        ("observe", "observe.py", observe.main),
        ("bench", "bench.py", benchmark.main),
        ("calibration", "calibration.py", calibration.main),
        ("calibration_prepare", "calibration.py", calibration._preparation_cli),
        ("calibration_plan", "calibration.py", plan.cli),
        ("make_battery", "make_battery.py", make_battery.main),
        ("corpus_floors", "corpus_floors.py", corpus_floors.main),
    ]:
        checkout = key == "deslop_checkout"
        with (
            patch("argparse.ArgumentParser.parse_args", capture),
            patch.object(sys, "argv", [prog]),
            patch.object(sys, "orig_argv", [sys.executable, prog]),
            patch.object(deslop, "CHECKOUT", checkout),
            patch.object(
                deslop, "CLI_COMMAND", "uv run deslop.py" if checkout else "deslop"
            ),
        ):
            try:
                build([])
            except Captured as exc:
                specs[key] = table(exc.parser)
    target = ROOT / "rust/resources/commands.json"
    target.write_text(json.dumps(specs, ensure_ascii=False, indent=1) + "\n")


if __name__ == "__main__":
    export()
