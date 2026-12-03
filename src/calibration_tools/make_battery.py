#!/usr/bin/env python3
"""Build the complete mandatory manifest without making API calls.

Synthetic screening may suggest experimental phrasings but cannot change
requirements or floors. A validated offline calibration report can update floors.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from dataclasses import replace
from pathlib import Path

from paths import WORKSPACE
from policy import battery, preservation
from policy.battery import Param
from policy.slop_candidates import CANDIDATES, RUBRIC_VERSION

# TypeSafe documents P(defect) <= 0.30 (score >= 0.70) as the "no defect" line for a Noul; it is the floor for any
# judged parameter without corpus evidence. `faithful` uses the meaning audit's floor (see build()).
DEFAULT_FLOOR = 0.70


def proxy_floors(params: list[Param]) -> tuple[dict[str, float], str]:
    """Floors derived by corpus_floors.py, for each parameter whose definition is the one they were measured with, and their provenance.

    A floor carries its parameter's definition hash, so changing one question drops only that parameter's floor (to DEFAULT_FLOOR).
    A file without per-parameter hashes applies only to exactly the rubric it was derived for.
    """
    from calibration_tools import corpus_floors

    found = corpus_floors.load_floors()
    if not found:
        return {}, ""
    by_id = {p.id: p for p in params}
    whole = found.get("rubric_hash") == battery.rubric_hash(params)
    floors = {
        pid: row["floor"]
        for pid, row in found["parameters"].items()
        if pid in by_id
        and (
            row.get("definition_hash") == battery.param_hash(by_id[pid])
            if "definition_hash" in row
            else whole
        )
    }
    if not floors:
        return {}, ""
    digest = hashlib.sha256(corpus_floors.FLOORS_FILE.read_bytes()).hexdigest()[:12]
    return floors, f"proxy_corpus:{digest}"


def build(chosen: dict | None = None) -> tuple[list[Param], dict]:
    if chosen is not None:
        raise ValueError(
            "legacy chosen.json screening cannot define production floors; "
            "use calibration.py and --calibration with a validated report"
        )
    params = [
        Param(
            id=pid,
            group=s["group"],
            label=s["label"],
            q=s["phrasings"][0],
            source=s["source"],
            required=True,
            kind=s["kind"],
            levels=tuple(s.get("levels", ())),
            score_q=s.get("score_q", ""),
            threshold=DEFAULT_FLOOR,
            scope=s["scope"],
            criteria=dict(s["criteria"]),
            acceptable_levels=tuple(s.get("acceptable_levels", ())),
            rubric_version=RUBRIC_VERSION,
            calibration_status="pending",
            floor_origin="provisional_policy",
            fix=s["fix"],
            aggregate=s["aggregate"],
        )
        for pid, s in CANDIDATES.items()
    ]
    floors, origin = proxy_floors(params)
    if floors:
        params = [
            replace(p, threshold=floors[p.id], floor_origin=origin)
            if p.id in floors
            else p
            for p in params
        ]
    # `faithful` is the weakest answer of the per-passage meaning audit, so it shares the audit's measured floor.
    params = [
        replace(
            p, threshold=preservation.AUTO_ACCEPT, floor_origin="semantic_audit_floor"
        )
        if p.id == "faithful"
        else p
        for p in params
    ]
    battery.validate(params)
    return params, {
        "note": "Every requirement is mandatory. Floors are proxy-calibrated or provisional policy, not validated claims.",
        "floors": (
            f"Judged parameters use corpus proxy floors ({origin}, proxy_floors.json): the 2nd percentile of human "
            "passages, kept within 0.30-0.70. Others use 0.70."
        )
        if floors
        else "Every parameter uses the 0.70 default floor.",
        "development": "Synthetic screening does not approve requirements or thresholds.",
    }


def from_calibration(params: list[Param], report: dict) -> list[Param]:
    from calibration_tools.cli import validate_report_for_promotion

    validate_report_for_promotion(report, params)
    evidence_id = report["dataset_digest"]
    return [
        replace(
            p,
            threshold=report["thresholds"][p.id],
            calibration_status="validated",
            floor_origin=f"calibration:{evidence_id}",
            calibration_context=dict(report["scorer"]),
        )
        for p in params
    ]


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--calibration", type=Path, help="validated human-labeled calibration report"
    )
    parser.add_argument("--out", type=Path, default=WORKSPACE / "battery_deslop.json")
    args = parser.parse_args(argv)
    params, notes = build()
    if args.calibration:
        # A second calibration is based on the currently installed floors, not
        # necessarily the initial provisional ones. Keep the reviewed rubric.
        baseline = battery.load()
        if battery.rubric_hash(baseline) != battery.rubric_hash(params):
            raise ValueError(
                "installed evaluator rubric differs from the reviewed builder; regenerate and recalibrate"
            )
        params = from_calibration(baseline, json.loads(args.calibration.read_text()))
        notes["calibration_report"] = str(args.calibration)
    battery.dump(args.out, params, notes)
    print(
        f"Wrote {len(params)} mandatory parameters; calibration={params[0].calibration_status}; hash={battery.manifest_hash(params)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
