"""Planning and comparison tools for calibrating the mandatory battery.

    uv run python calibration.py plan                          # false-positive budget and sample sizes for the battery
    uv run python calibration.py template --out cases.jsonl    # a multi-genre case manifest to fill and run
    uv run python calibration.py compare-framing labeled.jsonl --out framing.json   # live: defect vs clean questions

None of these promote a floor. `plan` is arithmetic. `template` writes an empty case
manifest for `calibration.py prepare`. `compare-framing` scores labelled records with
both question framings and reports false acceptance and false rejection per framing;
it makes Jev calls and needs OPENROUTER_API_KEY.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import math
import os
from pathlib import Path

from calibration_tools.cli import binomial_upper, load_dataset, write_jsonl
from policy import battery

GENRES = (
    "work email",
    "internal memo",
    "technical documentation",
    "support reply",
    "formal notice",
    "essay or opinion",
    "academic abstract",
    "academic methods",
    "product or marketing copy",
    "personal note",
    "meeting summary",
    "news-style report",
)
SPLIT_SHARE = (("development", 0.6), ("calibration", 0.2), ("frozen_test", 0.2))


def sidak_per_parameter(target_pass: float, parameters: int) -> float:
    """Largest per-parameter false-positive rate that keeps P(clean text passes all) >= target_pass, for independent gates."""
    if not 0 < target_pass < 1 or parameters < 1:
        raise ValueError(
            "target pass rate must be in (0, 1) and there must be at least one parameter"
        )
    return 1 - target_pass ** (1 / parameters)


def clean_pass_rate(per_parameter_fpr: float, parameters: int, units: int = 1) -> float:
    return (1 - per_parameter_fpr) ** (parameters * units)


def passages_needed(
    per_parameter_fpr: float,
    confidence: float = 0.95,
    failures: int = 0,
    limit: int = 1_000_000,
) -> int:
    """Smallest N clean passages whose exact one-sided upper bound on the false-positive rate, with `failures`
    observed, is at or below `per_parameter_fpr` at `confidence`."""
    if failures == 0:
        return math.ceil(math.log(1 - confidence) / math.log(1 - per_parameter_fpr))
    lo, hi = failures + 1, limit
    if binomial_upper(failures, hi, confidence) > per_parameter_fpr:
        raise ValueError("no sample size within the search limit reaches that bound")
    while lo < hi:
        mid = (lo + hi) // 2
        if binomial_upper(failures, mid, confidence) <= per_parameter_fpr:
            hi = mid
        else:
            lo = mid + 1
    return lo


def plan(parameters: int, target_pass: float, confidence: float) -> dict:
    alpha = sidak_per_parameter(target_pass, parameters)
    comparisons = 2 * (
        parameters + 1
    )  # calibration.run_calibration's Bonferroni family
    promotion_confidence = 1 - (1 - confidence) / comparisons
    return {
        "parameters": parameters,
        "target_clean_pass_rate": target_pass,
        "sidak_per_parameter_fpr": alpha,
        "clean_pass_rate_at": {
            f"{rate:.3%}": clean_pass_rate(rate, parameters)
            for rate in (alpha, 0.005, 0.01, 0.02, 0.05, 0.10)
        },
        "clean_passages_needed": {
            f"{confidence:.0%} confidence, 0 failures": passages_needed(
                alpha, confidence
            ),
            f"{confidence:.0%} confidence, 1 failure": passages_needed(
                alpha, confidence, 1
            ),
            f"{confidence:.0%} confidence, 2 failures": passages_needed(
                alpha, confidence, 2
            ),
            f"promotion ({promotion_confidence:.5f} per comparison), 0 failures": passages_needed(
                alpha, promotion_confidence
            ),
        },
        "multi_unit_clean_pass_rate_at_sidak_fpr": {
            f"{units} x 220-word units": clean_pass_rate(alpha, parameters, units)
            for units in (1, 3, 5, 10)
        },
        "notes": [
            "Rates assume independent parameters; correlated false positives make the joint pass rate higher than shown.",
            "Each clean passage should be 150-250 words of real human writing, spread across genres, with families kept in one split.",
            "Worst-unit aggregation compounds per unit; document-rate parameters are judged once per text and compound less.",
        ],
    }


def format_plan(p: dict) -> str:
    lines = [
        f"{p['parameters']} mandatory parameters, target: {p['target_clean_pass_rate']:.0%} of clean passages pass all of them.",
        f"Per-parameter false-positive budget (Sidak): {p['sidak_per_parameter_fpr']:.4%}",
        "",
        "Clean pass rate if every parameter has this false-positive rate:",
    ]
    lines += [
        f"  {rate:>8}  ->  {value:.1%}"
        for rate, value in p["clean_pass_rate_at"].items()
    ]
    lines += ["", "Clean passages needed to show the budget is met:"]
    lines += [f"  {k}: {v:,}" for k, v in p["clean_passages_needed"].items()]
    lines += ["", "Documents split into units, at the Sidak budget:"]
    lines += [
        f"  {k}: {v:.1%}"
        for k, v in p["multi_unit_clean_pass_rate_at_sidak_fpr"].items()
    ]
    lines += [""] + [f"- {n}" for n in p["notes"]]
    return "\n".join(lines)


def template(per_genre: int, prefix: str = "case") -> list[dict]:
    """A case manifest skeleton: one family per passage, families assigned to splits by genre, run_dir left to fill."""
    rows = []
    for g, genre in enumerate(GENRES):
        for i in range(per_genre):
            share, cut = i / per_genre, 0.0
            split = SPLIT_SHARE[-1][0]
            for name, frac in SPLIT_SHARE:
                cut += frac
                if share < cut:
                    split = name
                    break
            slug = genre.replace(" ", "-")
            rows.append(
                {
                    "id": f"{prefix}-{slug}-{i + 1:03d}",
                    "family_id": f"{slug}-{i + 1:03d}",
                    "split": split,
                    "genre": genre,
                    "run_dir": "",
                    "source_note": "",
                    "target_words": "150-250",
                    "instructions": "Paste a real human-written passage, run deslop on it, and put the run directory in run_dir. "
                    "Every variant of this passage must keep this family_id.",
                }
            )
    return rows


async def compare_framing(
    dataset: Path, *, threshold: float = 0.8, diagnostic: bool = False
) -> dict:
    """Score every labelled record with both framings and count disagreements with the human labels."""
    import engine

    _, records, digest = load_dataset(dataset, diagnostic=diagnostic)
    key = os.environ["OPENROUTER_API_KEY"]
    counts: dict[str, dict[str, dict[str, int]]] = {}
    cost = 0.0
    for framing in engine.FRAMINGS:
        tally = counts.setdefault(framing, {})
        async with engine.JevScorer(key, framing=framing) as scorer:
            for record in records:
                scored, c = await scorer.score_detailed(
                    record["text"],
                    original=record.get("original", ""),
                    profile="general",
                    stage="calibration_framing",
                )
                cost += c
                for pid, rec in scored.items():
                    label = record["labels"].get(pid)
                    if label is None:
                        continue
                    row = tally.setdefault(
                        pid, {"false_accept": 0, "false_reject": 0, "bad": 0, "good": 0}
                    )
                    passed = rec.score >= threshold
                    if label:
                        row["good"] += 1
                        row["false_reject"] += not passed
                    else:
                        row["bad"] += 1
                        row["false_accept"] += passed
    summary = {
        framing: {
            "false_accept": sum(r["false_accept"] for r in t.values()),
            "bad": sum(r["bad"] for r in t.values()),
            "false_reject": sum(r["false_reject"] for r in t.values()),
            "good": sum(r["good"] for r in t.values()),
        }
        for framing, t in counts.items()
    }
    return {
        "dataset_digest": digest,
        "records": len(records),
        "threshold": threshold,
        "cost": round(cost, 5),
        "summary": summary,
        "per_parameter": counts,
        "note": "Diagnostic comparison only; it never changes a floor or the production framing.",
    }


def cli(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("plan", help="false-positive budget and sample sizes")
    p.add_argument(
        "--parameters",
        type=int,
        default=None,
        help="default: the installed battery size",
    )
    p.add_argument("--target-pass", type=float, default=0.90)
    p.add_argument("--confidence", type=float, default=0.95)
    p.add_argument("--json", action="store_true")
    t = sub.add_parser("template", help="write a multi-genre case manifest skeleton")
    t.add_argument("--out", required=True, type=Path)
    t.add_argument("--per-genre", type=int, default=40)
    c = sub.add_parser(
        "compare-framing", help="live: defect vs clean question framing against labels"
    )
    c.add_argument("dataset", type=Path)
    c.add_argument("--out", required=True, type=Path)
    c.add_argument("--threshold", type=float, default=0.8)
    c.add_argument(
        "--diagnostic", action="store_true", help="allow the synthetic fixture"
    )
    args = parser.parse_args(argv)
    if args.command == "plan":
        result = plan(
            args.parameters or len(battery.BATTERY), args.target_pass, args.confidence
        )
        print(json.dumps(result, indent=2) if args.json else format_plan(result))
    elif args.command == "template":
        rows = template(args.per_genre)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(
            "\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n"
        )
        print(
            f"Wrote {len(rows)} cases across {len(GENRES)} genres to {args.out}; fill run_dir, then run `calibration.py prepare`."
        )
    else:
        report = asyncio.run(
            compare_framing(
                args.dataset, threshold=args.threshold, diagnostic=args.diagnostic
            )
        )
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(report, indent=2) + "\n")
        for framing, s in report["summary"].items():
            print(
                f"{framing:>7}: false accept {s['false_accept']}/{s['bad']}, false reject {s['false_reject']}/{s['good']}"
            )
        print(f"cost ${report['cost']:.4f}; wrote {args.out}")
    return 0


__all__ = [
    "GENRES",
    "clean_pass_rate",
    "cli",
    "compare_framing",
    "passages_needed",
    "plan",
    "sidak_per_parameter",
    "template",
    "write_jsonl",
]
