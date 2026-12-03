"""Compare raw delivery traceback bytes using the original Python entrypoint."""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from check_rust_edit import KEY, ROOT, SCENARIOS, WRITER, serve

TRACEBACK = b"Traceback (most recent call last):\n"

# Python calls the historical file directly. Startup only swaps the test transport.
SITE_CUSTOMIZE = """
import os
from dataclasses import replace

import engine
import providers

base = os.environ["DESLOP_TEST_OPENROUTER_BASE"]
engine.SYSTEMONE_BASE = base
providers.PROVIDERS["openrouter"] = replace(
    providers.PROVIDERS["openrouter"],
    base_url=f"{base}/v1",
    models_url=f"{base}/v1/models",
)
"""


def capture(command, entrypoint, rust, base, work, startup, scenario, destination):
    work.mkdir()
    (work / "input.txt").write_text(scenario.source, encoding="utf-8")
    (work / "directory").mkdir()
    (work / "regular").write_bytes(b"existing file\n")
    (work / "readonly.txt").write_bytes(b"existing protected file\n")
    (work / "readonly.txt").chmod(0o444)
    home = work / "home"
    home.mkdir()
    env = {
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home),
        "PATH": os.defpath,
        "LANG": "C.UTF-8",
        "TZ": "UTC",
        "TERM": "dumb",
        "NO_COLOR": "1",
        "PYTHONPATH": os.pathsep.join((str(startup), str(ROOT / "src"))),
        "OPENROUTER_API_KEY": KEY,
        "DESLOP_TEST_OPENROUTER_BASE": base,
        "HTTP_PROXY": base,
        "HTTPS_PROXY": base,
        "ALL_PROXY": base,
        "NO_PROXY": "127.0.0.1,localhost",
    }
    args = [
        *command,
        "input.txt",
        "--out-dir",
        "run",
        "--writers",
        WRITER,
        "--price",
        f"{WRITER}=0.05,0.08",
        "--budget",
        "0",
        "--k",
        "1",
        "--output",
        destination,
    ]
    result = subprocess.run(
        args,
        executable=rust,
        cwd=work,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=30,
    )
    if result.returncode != 1 or result.stdout or TRACEBACK not in result.stderr:
        raise ValueError(
            f"{entrypoint} {destination}: expected a delivery traceback, got {result!r}"
        )
    if (work / "run/best.txt").read_bytes() != scenario.output.encode():
        raise ValueError(
            f"{entrypoint} {destination}: delivery error changed the saved best text"
        )
    # Wall-clock progress precedes the traceback. Every traceback byte stays intact.
    return result.stderr[result.stderr.index(TRACEBACK) :]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "rust", type=Path, help="deslop binary built with parity-fixtures"
    )
    args = parser.parse_args()
    binary = args.rust.resolve()
    venv = Path(sys.prefix)
    if not (venv / "pyvenv.cfg").is_file() or sys.version_info[:2] != (3, 14):
        parser.error("run with the original CPython 3.14 virtual environment")
    if not binary.is_file() or not os.access(binary, os.X_OK):
        parser.error(f"missing executable {binary}")
    scenario = next(case for case in SCENARIOS if case.name == "clean-source")
    cases = {
        "missing/result.txt": b"FileNotFoundError",
        "directory": b"IsADirectoryError",
        "regular/result.txt": b"NotADirectoryError",
    }
    if os.geteuid() != 0:
        cases["readonly.txt"] = b"PermissionError"

    with tempfile.TemporaryDirectory(prefix="deslop-delivery-traces-") as directory:
        root = Path(directory).resolve()
        startup = root / "startup"
        startup.mkdir()
        (startup / "sitecustomize.py").write_text(SITE_CUSTOMIZE, encoding="utf-8")
        for mode in ("checkout", "installed"):
            layout = root / mode
            layout.mkdir()
            (layout / "src").symlink_to(ROOT / "src")
            (layout / ".venv").symlink_to(venv)
            if mode == "checkout":
                entrypoint = layout / "deslop.py"
                entrypoint.symlink_to(ROOT / "src/deslop.py")
                native = [str(entrypoint)]
                executable = binary
            else:
                entrypoint = layout / "src/deslop.py"
                executable = layout / "bin/deslop"
                executable.parent.mkdir()
                shutil.copy2(binary, executable)
                native = [str(executable)]
            reference = [sys.executable, "-sB", str(entrypoint)]
            for index, (destination, exception) in enumerate(cases.items()):
                with serve(scenario) as (base, fixture):
                    expected = capture(
                        reference,
                        entrypoint,
                        None,
                        base,
                        layout / f"python-{index}",
                        startup,
                        scenario,
                        destination,
                    )
                    actual = capture(
                        native,
                        entrypoint,
                        executable,
                        base,
                        layout / f"rust-{index}",
                        startup,
                        scenario,
                        destination,
                    )
                if (
                    fixture.errors
                    or b"in write_text\n" not in expected
                    or b"in open\n" not in expected
                ):
                    raise ValueError(
                        f"{mode} provider or reference evidence: {fixture.errors}, {expected!r}"
                    )
                if (
                    not expected.splitlines()[-1].startswith(exception + b":")
                    or expected != actual
                ):
                    raise ValueError(
                        f"{mode} {destination}\nPython: {expected!r}\nRust: {actual!r}"
                    )
                print(f"{mode} {destination}: {len(actual)} exact traceback bytes")
        (layout / ".venv").unlink()
        with serve(scenario) as (base, fixture):
            actual = capture(
                native,
                entrypoint,
                executable,
                base,
                layout / "without-venv",
                startup,
                scenario,
                "missing/result.txt",
            )
        if fixture.errors or actual.count(b"\n  File ") != 3 or b"pathlib" in actual:
            raise ValueError(
                f"Python-free layout invented a stdlib location: {actual!r}"
            )
        if not actual.splitlines()[-1].startswith(b"FileNotFoundError:"):
            raise ValueError(
                f"Python-free layout lost the delivery exception: {actual!r}"
            )
        print(
            "installed without matching Python source: three app frames and the exception"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
