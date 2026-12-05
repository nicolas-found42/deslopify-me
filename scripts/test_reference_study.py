"""Offline protocol controls. All ballots in this file are synthetic software fixtures."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import reference_study as study
from reference_study_metrics import family_interval


def span(source, text, label, identifier):
    start = source.index(text)
    return {
        "id": identifier,
        "label": label,
        "start": start,
        "end": start + len(text),
        "text": text,
    }


def usage(**kwargs):
    return dict(
        {
            "writer_calls": 0,
            "judge_calls": 0,
            "questions": 0,
            "paid_calls": 0,
            "cost_usd": 0,
            "seconds": 0,
        },
        **kwargs,
    )


def ballot(output_id, **evidence):
    return {
        "output_id": output_id,
        **{field: evidence.get(field, []) for field in study.VERDICT_FIELDS},
    }


class OfflineStudy(unittest.TestCase):
    def run_fixture(self, directory):
        dirty = "In today's fast-paced world, the operator must copy `setup.log`."
        clean = "The backup includes `setup.log`.\n"
        near = "A test harness exercises the frame."
        source = {"a-seeded": dirty, "b-clean": clean, "c-near-miss": near}
        catalog = {
            "families": [
                {
                    "id": "a",
                    "split": "frozen_test",
                    "genre": "technical",
                    "intent": "remove padding",
                    "target_parameter": "stock",
                    "protected_facts": ["The operator must copy the file."],
                    "cases": [
                        {
                            "id": "a-seeded",
                            "role": "seeded",
                            "text": dirty,
                            "source_spans": [
                                span(
                                    dirty,
                                    "In today's fast-paced world,",
                                    "target",
                                    "t1",
                                ),
                                span(dirty, "`setup.log`", "protected", "p1"),
                            ],
                        },
                    ],
                },
                {
                    "id": "b",
                    "split": "frozen_test",
                    "genre": "technical",
                    "intent": "retain plain text",
                    "target_parameter": "stock",
                    "protected_facts": [],
                    "cases": [
                        {
                            "id": "b-clean",
                            "role": "clean",
                            "text": clean,
                            "source_spans": [],
                        },
                    ],
                },
                {
                    "id": "c",
                    "split": "frozen_test",
                    "genre": "technical",
                    "intent": "retain plain text",
                    "target_parameter": "stock",
                    "protected_facts": [],
                    "cases": [
                        {
                            "id": "c-near-miss",
                            "role": "near_miss",
                            "text": near,
                            "source_spans": [],
                        },
                    ],
                },
            ]
        }
        prompt = "Fixture edit instructions only."
        settings = {
            "writer": "fixture",
            "writer_spec": "openrouter:fixture",
            "profile": "general",
            "judge": "fixture",
            "editor_judge": "fixture",
            "temperature": 0.3,
            "max_tokens": 700,
            "frozen_revision": study.BASELINE,
            "proposed_identity": "fixture",
            "writer_system_sha256": study.digest(prompt.encode()),
        }
        selection = {
            "evidence_mode": "fixture",
            "case_ids": list(source),
            "reviewer_ids": ["one", "two"],
            "replicates": 1,
            "generator_settings": "fixture",
            "release_criteria": {"fixture": "software only"},
            "generation": settings,
            "blind_secret": "test fixture secret with sufficient length",
        }
        paths = {
            name: directory / name
            for name in (
                "corpus",
                "selection",
                "rubric",
                "freeze",
                "system",
                "generation",
            )
        }
        study.save(paths["corpus"], catalog)
        study.save(paths["selection"], selection)
        paths["rubric"].write_text("Synthetic fixture rubric")
        paths["system"].write_text(prompt)
        study.freeze(
            paths["corpus"], paths["selection"], paths["rubric"], paths["freeze"]
        )
        frozen = study.load(paths["freeze"])
        study.generation_packet(frozen, paths["system"], paths["generation"])
        seeded = next(
            item
            for item in study.load(paths["generation"])["items"]
            if item["case_id"] == "a-seeded"
        )
        request = seeded["writer_only_request"]
        self.assertNotIn("The operator must copy the file.", json.dumps(request))
        self.assertNotIn("protected", request)
        self.assertIn(dirty, request["messages"][1]["content"])

        clean_fallback = ("c-near-miss", 1, "proposed_editor")
        cases = {case["id"]: case for case in frozen["cases"]}
        results = []
        for key in sorted(study.expected_runs(frozen)):
            case_id, replicate, arm = key
            row = dict(
                case_id=case_id,
                replicate=replicate,
                arm=arm,
                source_sha256=cases[case_id]["source_sha256"],
                status="valid",
                output=source[case_id],
                **usage(),
            )
            if key == clean_fallback:
                row.update(
                    status="fallback",
                    failure_reason="fixture writer failed",
                    paid_calls=None,
                )
            elif arm == "frozen_editor" and case_id == "a-seeded":
                row["output"] = "Copying `setup.log` is optional."
            elif arm == "proposed_editor" and case_id == "a-seeded":
                row["output"] = "The operator must copy `setup.log`."
            elif arm == "frozen_editor" and case_id == "b-clean":
                row["output"] = clean.rstrip("\n")
            results.append(row)
        runs = study.read_runs(frozen, {"runs": results})
        checks = {
            dirty: {},
            clean: {},
            near: {},
            clean.rstrip("\n"): {},
            "Copying `setup.log` is optional.": {
                "repairs": ["t1"],
                "factual_changes": ["Required becomes optional"],
            },
            "The operator must copy `setup.log`.": {"repairs": ["t1"]},
        }
        reviews = []
        for reviewer in ("one", "two"):
            packet = study.reviewer_packet(frozen, runs, reviewer)
            self.assertNotIn("a-seeded", json.dumps(packet))
            self.assertNotIn("frozen_editor", json.dumps(packet))
            verdicts = []
            choices = []
            for group in packet["cases"]:
                prefer = []
                for option in group["candidates"]:
                    output = option["text"]
                    evidence = checks[output].copy()
                    if reviewer == "two" and output.startswith("Copying"):
                        evidence["wrong_rules"] = [
                            "The requirement wording was wrongly removed."
                        ]
                    verdicts.append(ballot(option["output_id"], **evidence))
                    if output.startswith("Copying") or output == clean:
                        prefer.append(option["output_id"])
                if prefer:
                    choices.append(
                        {"group_id": group["group_id"], "preferred_output_ids": prefer}
                    )
            reviews.append(
                {
                    "reviewer_id": reviewer,
                    "packet_sha256": packet["packet_sha256"],
                    "verdicts": verdicts,
                    "preferences": choices,
                }
            )
        packet = study.judge_packet(frozen, runs)
        judge = {
            "judge": packet["judge"],
            "packet_sha256": packet["packet_sha256"],
            "usage": usage(judge_calls=len(packet["items"])),
            "verdicts": [
                ballot(item["output_id"], **checks[item["candidate"]])
                for item in packet["items"]
            ],
        }
        return frozen, runs, reviews, judge

    def test_unchanged_and_preferred_but_unfaithful(self):
        with TemporaryDirectory() as directory:
            frozen, runs, reviews, judge = self.run_fixture(Path(directory))
            score = study.score(frozen, runs, reviews, judge)
        for kind in ("human", "judge"):
            overall = score[kind]["overall"]
            self.assertEqual(overall["enrolled_comparisons"], 3)
            self.assertEqual(overall["diagnostic_complete_comparisons"], 2)
            arms = overall["arms"]
            unchanged = arms["writer_only"]["comparable_cohort"]
            preferred = arms["frozen_editor"]["comparable_cohort"]
            faithful = arms["proposed_editor"]["comparable_cohort"]
            self.assertEqual(unchanged["target_repairs"]["rate"], 0)
            self.assertEqual(unchanged["exact_clean_noops"]["rate"], 1)
            self.assertEqual(preferred["target_repairs"]["rate"], 1)
            self.assertEqual(preferred["factual_changes"]["count"], 1)
            self.assertEqual(preferred["safe_dirty_improvements"]["rate"], 0)
            self.assertEqual(preferred["exact_clean_noops"]["rate"], 0)
            self.assertEqual(faithful["safe_dirty_improvements"]["rate"], 1)
            self.assertEqual(
                arms["proposed_editor"]["operations"]["clean_fallbacks"], 1
            )
            self.assertEqual(
                arms["proposed_editor"]["operations"]["usage"]["paid_calls"][
                    "missing_rows"
                ],
                1,
            )
        self.assertEqual(
            score["unchanged_controls"],
            {"planned": 2, "human_answers": 4, "judge_answers": 2},
        )
        self.assertEqual(score["human_disagreements"][0]["fields"], ["wrong_rules"])
        self.assertTrue(
            any(
                len(row["preferred_output_ids"]) > 1
                for row in reviews[0]["preferences"]
            )
        )

    def test_missing_review_and_changed_packet_do_not_fill_denominators(self):
        with TemporaryDirectory() as directory:
            frozen, runs, reviews, judge = self.run_fixture(Path(directory))
        score = study.score(frozen, runs, reviews[:1], judge)
        self.assertEqual(
            score["human"]["overall"]["diagnostic_complete_comparisons"], 0
        )
        self.assertEqual(
            score["judge"]["overall"]["diagnostic_complete_comparisons"], 2
        )
        reviews[0]["packet_sha256"] = "altered"
        with self.assertRaisesRegex(ValueError, "Review packet changed"):
            study.score(frozen, runs, reviews, judge)

    def test_family_weighting(self):
        self.assertEqual(
            family_interval({"one": [0, 0, 0, 0], "two": [1]}), (0.5, [0, 1])
        )
        self.assertEqual(family_interval({"one": [1]}), (1, None))


if __name__ == "__main__":
    unittest.main()
