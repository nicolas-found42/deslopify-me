"""Exercise the installed commands and UI from a directory outside the checkout."""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from install import COMMANDS, ROOT, install


def check_ui(binary: Path, work: Path) -> None:
    from check_rust_tui import Step, environment, open_terminal

    with open_terminal([str(binary), "--here"], work, environment(work)) as term:
        term.step(Step("setup", marker=b"Text to edit"))
        draft = b"An offline terminal draft."
        term.step(
            Step("enter draft", b"\x1b[200~" + draft + b"\x1b[201~", marker=draft)
        )
        term.step(Step("offline help", b"\x1bOP", marker=b"Connect a provider"))
        # Only the rectangle previously covered by the guide gets repainted.
        term.step(Step("close help", b"\x1b", marker=b"4 words"))
        term.step(Step("quit", b"\x11", exits=True))


def check_commands(prefix: Path, work: Path) -> None:
    work.mkdir()
    # Do not propagate provider credentials, user config, or a local Python import path.
    env = {
        "PATH": str(work / "empty-path"),
        "HOME": str(work),
        "XDG_CONFIG_HOME": str(work / "config"),
    }

    def run(args, *, code=0):
        result = subprocess.run(
            args, cwd=work, env=env, text=True, capture_output=True, timeout=30
        )
        assert result.returncode == code, (args, result.stdout, result.stderr)
        return result

    Path(env["PATH"]).mkdir()

    for name, script in COMMANDS.items():
        result = run([prefix / "bin" / name, "--help"])
        assert "usage:" in result.stdout
        assert "usage:" in run([sys.executable, ROOT / "src" / script, "--help"]).stdout

    deslop = prefix / "bin/deslop"
    (work / "original.txt").write_text("The sample had 24 participants.")
    for participants, code in [(24, 0), (42, 1)]:
        (work / "candidate.txt").write_text(
            f"The sample had {participants} participants."
        )
        args = ["candidate.txt", "--check-against", "original.txt"]
        result = run([deslop, *args], code=code)
        legacy = run([sys.executable, ROOT / "src/deslop.py", *args], code=code)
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

    assert not any(prefix.rglob("*.py")), "the installation contains Python source"
    check_ui(deslop, work)
    print(
        "All six launchers, offline exit codes, policy rebuild, saved run and native setup/help passed."
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--installed", type=Path, help="check an existing source installation"
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="deslop external ") as directory:
        temp = Path(directory).resolve()
        if temp.is_relative_to(ROOT):
            parser.error("Set TMPDIR to a directory outside the checkout.")
        prefix = args.installed.resolve() if args.installed else temp / "installed app"
        if not args.installed:
            install(prefix)
        check_commands(prefix, temp / "separate working directory")
