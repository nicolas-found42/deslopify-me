"""Launch the native executable under its historical checkout script name."""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
COMMANDS = {
    "deslop.py": "deslop",
    "observe.py": "deslop-observe",
    "bench.py": "deslop-bench",
    "calibration.py": "deslop-calibrate",
    "make_battery.py": "deslop-make-battery",
    "corpus_floors.py": "deslop-corpus-floors",
}


def launch() -> None:
    script = Path(sys.argv[0]).name
    name = COMMANDS[script]
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    if not target.is_absolute():
        target = ROOT / target
    # Cargo checks the dependency graph so a checkout launcher always uses the
    # source and assets from the working tree. Build output stays off stdout.
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--quiet",
            "--bin",
            name,
            "--target-dir",
            str(target),
        ],
        cwd=ROOT,
        check=True,
    )
    os.execv(target / "debug" / name, [str(ROOT / script), *sys.argv[1:]])


if __name__ == "__main__":
    launch()
else:
    # Existing checkout imports, for example `import deslop` in developer
    # scripts, keep exposing the original Python interface used as the oracle.
    from importlib.util import module_from_spec, spec_from_file_location

    source = ROOT / "src"
    sys.path.insert(0, str(source))
    spec = spec_from_file_location(__name__, source / (__name__ + ".py"))
    assert spec is not None and spec.loader is not None
    module = module_from_spec(spec)
    sys.modules[__name__] = module
    spec.loader.exec_module(module)
