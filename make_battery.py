#!/usr/bin/env python3
"""Build the complete mandatory manifest without making API calls.

Synthetic screening may suggest experimental phrasings but cannot change
requirements or floors. A validated offline calibration report can update floors.
"""
from __future__ import annotations

import argparse
import json
from dataclasses import replace
from pathlib import Path

import battery
from battery import Param
from slop_candidates import CANDIDATES, RUBRIC_VERSION


def build(chosen: dict | None = None) -> tuple[list[Param], dict]:
    if chosen is not None:
        raise ValueError(
            "legacy chosen.json screening cannot define production floors; "
            "use calibration.py and --calibration with a validated report"
        )
    params = [
        Param(
            id=pid, group=s["group"], label=s["label"], q=s["phrasings"][0],
            source=s["source"], required=True, kind=s["kind"],
            levels=tuple(s.get("levels", ())), score_q=s.get("score_q", ""),
            threshold=0.8, scope=s["scope"], criteria=dict(s["criteria"]),
            acceptable_levels=tuple(s.get("acceptable_levels", ())),
            rubric_version=RUBRIC_VERSION, calibration_status="pending",
            floor_origin="provisional_policy", fix=s["fix"], aggregate=s["aggregate"],
        )
        for pid, s in CANDIDATES.items()
    ]
    battery.validate(params)
    return params, {
        "note": "Every requirement is mandatory. Floors are explicit provisional policy, not calibrated claims.",
        "development": "Synthetic screening does not approve requirements or thresholds.",
    }


def from_calibration(params: list[Param], report: dict) -> list[Param]:
    from calibration import validate_report_for_promotion
    validate_report_for_promotion(report, params)
    evidence_id = report["dataset_digest"]
    return [
        replace(
            p, threshold=report["thresholds"][p.id], calibration_status="validated",
            floor_origin=f"calibration:{evidence_id}",
            calibration_context=dict(report["scorer"]),
        )
        for p in params
    ]


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--calibration", type=Path, help="validated human-labeled calibration report")
    parser.add_argument("--out", type=Path, default=battery.BATTERY_FILE)
    args = parser.parse_args(argv)
    params, notes = build()
    if args.calibration:
        # A second calibration is based on the currently installed floors, not
        # necessarily the initial provisional ones. Keep the reviewed rubric.
        baseline = battery.load()
        if battery.rubric_hash(baseline) != battery.rubric_hash(params):
            raise ValueError("installed evaluator rubric differs from the reviewed builder; regenerate and recalibrate")
        params = from_calibration(baseline, json.loads(args.calibration.read_text()))
        notes["calibration_report"] = str(args.calibration)
    battery.dump(args.out, params, notes)
    print(f"Wrote {len(params)} mandatory parameters; calibration={params[0].calibration_status}; hash={battery.manifest_hash(params)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
