import os
import shlex
import subprocess
import sys
from pathlib import Path

import pytest

import deslop

pytestmark = pytest.mark.skipif(sys.platform != "darwin", reason="macOS launchers")


@pytest.mark.parametrize("use_clipboard", [False, True])
def test_finder_launcher_reads_input_and_preserves_arguments(tmp_path, use_clipboard):
    root = Path(__file__).resolve().parents[2]
    source = tmp_path / "a draft with spaces.txt"
    source.write_text("input from file")
    target = tmp_path / "cargo output"
    (target / "debug").mkdir(parents=True)
    for command, body in [
        (tmp_path / "pbpaste", 'printf "input from clipboard"'),
        (tmp_path / "cargo", 'printf "%s\\n" "$@"'),
        (target / "debug/deslop", 'printf "%s\\n" "$PWD" "$2" "$3"; cat "$1"'),
    ]:
        command.write_text("#!/bin/sh\n" + body + "\n")
        command.chmod(0o755)
    args = [] if use_clipboard else [str(source)]
    result = subprocess.run(
        ["/bin/zsh", "-f", str(root / "watch.command"), *args],
        cwd=tmp_path,
        check=True,
        capture_output=True,
        text=True,
        env={
            "PATH": f"{tmp_path}:{os.defpath}",
            "TMPDIR": str(tmp_path),
            "CARGO_TARGET_DIR": str(target),
        },
    )
    assert result.stdout.splitlines() == [
        "build",
        "--quiet",
        "--locked",
        "--bin",
        "deslop",
        "--target-dir",
        str(target),
        str(root),
        "--tui",
        "--copy",
        "input from clipboard" if use_clipboard else "input from file",
    ]


def test_ghostty_relaunches_the_same_source_and_arguments(monkeypatch, tmp_path):
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr(
        deslop, "ghostty_app", lambda: Path("/Applications/Ghostty.app")
    )
    launched = []
    monkeypatch.setattr(subprocess, "Popen", lambda cmd, **kw: launched.append(cmd))
    args = ["draft 'with spaces'.txt", "--tui", "--here"]
    assert deslop.relaunch_in_ghostty(args)
    assert shlex.split(launched[0][-1]) == [
        "cd",
        str(tmp_path),
        "&&",
        "exec",
        sys.executable,
        str(Path(deslop.__file__).resolve()),
        *args,
    ]
