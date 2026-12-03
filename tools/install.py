"""Install the six native Rust commands into a new directory."""

import argparse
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
        subprocess.run(
            [
                "cargo",
                "install",
                "--locked",
                "--quiet",
                "--path",
                str(ROOT),
                "--root",
                str(destination),
            ],
            check=True,
        )
        resources = Path("src/policy/resources")
        shutil.copytree(ROOT / resources, destination / resources)
        bin_dir = destination / "bin"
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
