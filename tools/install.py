"""Install the application and its locked dependencies into a new directory."""

import argparse
import os
import shlex
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
COMMANDS = {
    "deslop": "deslop.py",
    "deslop-observe": "observe.py",
    "deslop-bench": "bench.py",
    "deslop-calibrate": "calibration.py",
    "deslop-make-battery": "make_battery.py",
    "deslop-corpus-floors": "corpus_floors.py",
}


def install(destination: Path) -> None:
    destination = destination.expanduser().resolve()
    if destination.is_relative_to(ROOT / "src"):
        raise ValueError("Choose an installation directory outside the source tree.")
    destination.mkdir(parents=True, exist_ok=False)
    try:
        venv = destination / ".venv"
        env = os.environ.copy()
        env.pop("VIRTUAL_ENV", None)
        env["UV_PROJECT_ENVIRONMENT"] = str(venv)
        subprocess.run(
            [
                "uv",
                "sync",
                "--locked",
                "--no-default-groups",
                "--no-install-project",
                "--project",
                str(ROOT),
            ],
            env=env,
            check=True,
        )
        shutil.copytree(
            ROOT / "src",
            destination / "src",
            ignore=shutil.ignore_patterns("__pycache__", "*.pyc"),
        )
        bin_dir = destination / "bin"
        bin_dir.mkdir()
        for name, script in COMMANDS.items():
            command = shlex.join(
                [str(venv / "bin/python"), "-EsB", str(destination / "src" / script)]
            )
            launcher = bin_dir / name
            launcher.write_text(f'#!/bin/sh\nexec {command} "$@"\n')
            launcher.chmod(0o755)
    except BaseException:
        # Only this invocation can own the newly created directory.
        shutil.rmtree(destination)
        raise
    print(f"Installed {bin_dir / 'deslop'}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "directory", type=Path, help="new installation directory on macOS or Linux"
    )
    try:
        install(parser.parse_args().directory)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")
