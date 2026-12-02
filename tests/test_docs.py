import subprocess
import sys
from pathlib import Path

import battery

ROOT = Path(__file__).resolve().parents[1]


def test_parameter_table_in_the_docs_is_generated_from_the_rubric():
    table = subprocess.run([sys.executable, str(ROOT / 'docs/parameters/table.py')], capture_output=True, text=True, check=True).stdout.strip()
    readme = (ROOT / 'docs/parameters/README.md').read_text()
    assert table in readme, 'regenerate the table: uv run python docs/parameters/table.py'
    assert all(f'`{pid}`' in readme for pid in battery.EXPECTED_IDS)
