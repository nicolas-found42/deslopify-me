"""Exercise the installed commands and UI from a directory outside the checkout."""

import argparse
import asyncio
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from install import COMMANDS, ROOT, install


def check_ui(source: Path) -> None:
    # Run this probe with the installed interpreter. Only the copied source is visible.
    sys.path.insert(0, str(source))
    import providers
    import runner
    from policy import battery
    from ui.app import DeslopApp, GuideScreen, SetupScreen

    assert runner.HERE == Path.cwd()
    assert battery.BATTERY_FILE.is_relative_to(source)
    assert len(battery.load()) == 31
    assert (
        battery.manifest_hash()
        == json.loads(battery.BATTERY_FILE.read_text())["meta"]["manifest_hash"]
    )

    async def open_help():
        app = DeslopApp(runner.Settings())
        async with app.run_test() as pilot:
            assert isinstance(app.screen, SetupScreen)
            await pilot.press("f1")
            assert isinstance(app.screen, GuideScreen)

    with patch.object(providers, "list_models", return_value=[]):
        asyncio.run(open_help())


def check_commands(prefix: Path, work: Path) -> None:
    work.mkdir()
    # Do not propagate provider credentials, user config, or a local Python import path.
    env = {
        "PATH": os.defpath,
        "HOME": str(work),
        "XDG_CONFIG_HOME": str(work / "config"),
    }

    def run(args, *, code=0):
        result = subprocess.run(
            args, cwd=work, env=env, text=True, capture_output=True, timeout=30
        )
        assert result.returncode == code, (args, result.stdout, result.stderr)
        return result

    for name, script in COMMANDS.items():
        result = run([prefix / "bin" / name, "--help"])
        assert "usage:" in result.stdout
        assert "usage:" in run([sys.executable, ROOT / script, "--help"]).stdout

    deslop = prefix / "bin/deslop"
    (work / "original.txt").write_text("The sample had 24 participants.")
    for participants, code in [(24, 0), (42, 1)]:
        (work / "candidate.txt").write_text(
            f"The sample had {participants} participants."
        )
        args = ["candidate.txt", "--check-against", "original.txt"]
        result = run([deslop, *args], code=code)
        legacy = run([sys.executable, ROOT / "deslop.py", *args], code=code)
        assert result.stdout == legacy.stdout and result.stderr == legacy.stderr
        assert json.loads(result.stdout)["deterministic_checks_passed"] == (code == 0)

    run([prefix / "bin/deslop-make-battery"])
    generated = json.loads((work / "battery_deslop.json").read_text())
    shipped = json.loads((ROOT / "battery_deslop.json").read_text())
    assert generated["meta"]["manifest_hash"] == shipped["meta"]["manifest_hash"]
    assert len(generated["parameters"]) == 31
    prior = work / "prior run"
    prior.mkdir()
    (prior / "events.jsonl").write_text(
        '{"kind":"run_end","t":1.0,"outcome_code":"PASS","success":true}\n'
    )
    report = run([prefix / "bin/deslop-observe", "report", prior, "--json"])
    assert json.loads(report.stdout)[prior.name]["outcome_code"] == "PASS"

    run(
        [
            prefix / ".venv/bin/python",
            "-EsB",
            Path(__file__).resolve(),
            "--ui",
            prefix / "src",
        ]
    )
    print(
        "All six launchers, offline exit codes, policy rebuild, saved run and Textual setup/help passed."
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ui", type=Path, help=argparse.SUPPRESS)
    parser.add_argument(
        "--installed", type=Path, help="check an existing source installation"
    )
    args = parser.parse_args()
    if args.ui:
        check_ui(args.ui)
    else:
        with tempfile.TemporaryDirectory(prefix="deslop external ") as directory:
            temp = Path(directory).resolve()
            if temp.is_relative_to(ROOT):
                parser.error("Set TMPDIR to a directory outside the checkout.")
            prefix = (
                args.installed.resolve() if args.installed else temp / "installed app"
            )
            if not args.installed:
                install(prefix)
            check_commands(prefix, temp / "separate working directory")
