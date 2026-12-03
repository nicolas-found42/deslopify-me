"""Replay real Rust CLI artifacts from diagnostic loopback editing runs."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from check_rust_edit import (
    MULTI_UNIT,
    SCENARIOS,
    Scenario,
    execute,
    keep_receipt,
    probe,
    serve,
)

ROOT = Path(__file__).resolve().parents[1]
FIXTURE_ORIGIN = "typesafe_rust_fixture"
ADAPTER = "typesafe_rust"
REPLAY_TEST = "native_receipt_integration::real_native_cli_receipts"


def scenarios() -> tuple[Scenario, ...]:
    common = {scenario.name: scenario for scenario in SCENARIOS}
    water = "The cooler held 12 water samples at 4 °C."
    return (
        common["clean-source"],
        common["writer-edit"],
        common["fresh-style-rejection"],
        common["large-integer-counts"],
        Scenario(
            "mixed-markdown-edit",
            MULTI_UNIT.replace(water, water[:-1] + " in total."),
            MULTI_UNIT,
            writer_text=water,
            baseline_defect=True,
            min_writes=1,
            expected_tries=("scored",),
            unit_words=20,
        ),
    )


def capture(root: Path, rust: Path, calibrate: Path, scenario: Scenario) -> None:
    with serve(scenario) as (base, backend):
        receipt = execute(
            scenario,
            "rust",
            rust,
            Path(sys.executable),
            ROOT / "src",
            root / "work",
            base,
            backend,
        )
    problems = probe(scenario, receipt)
    if problems:
        raise ValueError(f"{scenario.name}: {problems}")
    retained = root / scenario.name
    keep_receipt(receipt, retained)
    run = retained / "run"
    metadata = json.loads(receipt.artifacts["run/evaluation.json"])["metadata"]
    endpoint = f"{base}/v1/systemone"
    for recorded in (metadata, metadata["scoring_context"]):
        if (recorded.get("evidence_origin"), recorded.get("evaluator_adapter")) != (
            FIXTURE_ORIGIN,
            ADAPTER,
        ):
            raise ValueError(
                f"{scenario.name}: saved metadata misidentifies diagnostic origin"
            )
    if metadata.get("evaluator_endpoint") != endpoint:
        raise ValueError(
            f"{scenario.name}: evaluation did not record the loopback endpoint"
        )

    def packet(payload: dict) -> str:
        return json.dumps(
            {key: payload[key] for key in ("model", "state", "questions")},
            sort_keys=True,
            ensure_ascii=False,
        )

    requests = []
    for path in sorted((run / "requests").glob("*-request.json")):
        request = json.loads(path.read_bytes())
        identity = tuple(
            request.get(key)
            for key in ("evidence_origin", "evaluator_adapter", "evaluator_endpoint")
        )
        if identity != (FIXTURE_ORIGIN, ADAPTER, endpoint):
            raise ValueError(
                f"{scenario.name}: request {path.name} misidentifies diagnostic origin"
            )
        requests.append(packet(request))
    sent = [
        packet(json.loads(exchange.body))
        for exchange in receipt.exchanges
        if exchange.path == "/v1/systemone"
    ]
    if not requests or Counter(requests) != Counter(sent):
        raise ValueError(
            f"{scenario.name}: persisted typed packets differ from HTTP requests"
        )

    manifest = retained / "cases.jsonl"
    dataset = retained / "must-not-export.jsonl"
    manifest.write_text(
        json.dumps(
            dict(
                id=scenario.name,
                family_id=scenario.name,
                split="calibration",
                genre="news",
                run_dir="run",
            )
        )
        + "\n",
        encoding="utf-8",
    )
    result = subprocess.run(
        [
            str(calibrate),
            "prepare",
            str(manifest),
            "--name",
            "synthetic loopback",
            "--out",
            str(dataset),
        ],
        env={"HOME": str(root), "PATH": os.defpath, "LANG": "C.UTF-8", "TZ": "UTC"},
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        timeout=10,
    )
    if (
        result.returncode == 0
        or dataset.exists()
        or b"diagnostic only" not in result.stderr
    ):
        raise ValueError(
            f"{scenario.name}: public prepare did not reject diagnostic origin: {result.stderr!r}"
        )
    print(
        f"{scenario.name}: {len(requests)} captured typed packets, public prepare refused diagnostic origin",
        flush=True,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "rust_bin_dir", type=Path, help="cargo binaries built with parity-fixtures"
    )
    args = parser.parse_args()
    rust = args.rust_bin_dir.resolve() / "deslop"
    calibrate = rust.with_name("deslop-calibrate")
    for binary in (rust, calibrate):
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error(f"missing executable {binary}")
    with tempfile.TemporaryDirectory(prefix="deslop-native-receipt-") as temporary:
        root = Path(temporary)
        for scenario in scenarios():
            capture(root, rust, calibrate, scenario)
        env = os.environ.copy()
        env["DESLOP_NATIVE_RECEIPT_TEST_DIR"] = str(root)
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--lib",
                "--features",
                "parity-fixtures",
                REPLAY_TEST,
                "--",
                "--ignored",
                "--exact",
                "--nocapture",
            ],
            cwd=ROOT,
            env=env,
            check=True,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
