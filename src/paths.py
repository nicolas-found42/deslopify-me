"""Writable defaults for checkout commands and standalone source installations."""

from pathlib import Path

# The checkout has project metadata. A source installation only needs src/ and its venv.
root = Path(__file__).resolve().parents[1]
CHECKOUT = (root / "pyproject.toml").is_file()
WORKSPACE = root if CHECKOUT else Path.cwd()
CLI_COMMAND = "uv run deslop.py" if CHECKOUT else "deslop"
