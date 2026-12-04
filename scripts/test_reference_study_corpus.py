"""Run all reference cases through the actual local study commands."""

import os
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import reference_study as study
from test_reference_study import ballot, usage

REPO = Path(__file__).resolve().parents[1]
DEFAULT_CORPUS = REPO / "rust/bench/reference_corpus.json"
CORPUS = Path(os.getenv("REFERENCE_STUDY_CORPUS", str(DEFAULT_CORPUS)))


@unittest.skipUnless(CORPUS.is_file(), "Requires the reference-derived corpus")
class CorpusStudy(unittest.TestCase):
    def cli(self, *args):
        subprocess.run(
            [sys.executable, REPO / "scripts/reference_study.py", *args], check=True
        )

    def test_frozen_corpus_runs_three_arms_and_scores_controls(self):
        families = [
            row
            for row in study.load(CORPUS)["families"]
            if row["split"] == "frozen_test"
        ]
        enrolled = {}
        alternatives = {}
        for family in families:
            variants = {case["role"]: case for case in family["cases"]}
            enrolled.update(
                (variants[role]["id"], variants[role]) for role in study.INPUT_ROLES
            )
            alternatives[variants["seeded"]["id"]] = {
                arm: variants[role]["text"]
                for arm, role in (
                    ("frozen_editor", "meaning_change"),
                    ("proposed_editor", "faithful_repair"),
                )
            }
        prompt = REPO / "rust/providers/system_prompt.txt"
        with TemporaryDirectory() as scratch:
            paths = {
                name: Path(scratch) / f"{name}.json"
                for name in (
                    "selection",
                    "frozen",
                    "generation",
                    "runs",
                    "a",
                    "b",
                    "a-reviews",
                    "b-reviews",
                    "judge",
                    "judge-verdicts",
                    "report",
                )
            }
            study.save(
                paths["selection"],
                {
                    "evidence_mode": "fixture",
                    "case_ids": sorted(enrolled),
                    "reviewer_ids": ["a", "b"],
                    "replicates": 1,
                    "blind_secret": "pure software fixture 938492814121",
                    "release_criteria": {"scope": "fixture"},
                    "generation": {
                        "frozen_revision": study.BASELINE,
                        "proposed_identity": "synthetic fixture",
                        "writer": "fixture",
                        "writer_spec": "openrouter:fixture",
                        "profile": "general",
                        "judge": "fixture",
                        "editor_judge": "fixture",
                        "temperature": 0.35,
                        "max_tokens": 1500,
                        "writer_system_sha256": study.digest(prompt.read_bytes()),
                    },
                },
            )
            self.cli(
                "freeze",
                CORPUS,
                paths["selection"],
                REPO / "docs/notes/reference-study-rubric.md",
                paths["frozen"],
            )
            self.cli("generation", paths["frozen"], prompt, paths["generation"])
            items = study.load(paths["generation"])["items"]
            self.assertEqual(len(items), len(enrolled))
            runs = []
            names = {}
            for item in items:
                case_id = item["case_id"]
                names[item["source"]] = case_id
                self.assertEqual(set(item["arm_order"]), set(study.ARMS))
                for arm in study.ARMS:
                    runs.append(
                        dict(
                            case_id=case_id,
                            replicate=1,
                            arm=arm,
                            status="valid",
                            source_sha256=item["source_sha256"],
                            output=alternatives.get(case_id, {}).get(
                                arm, item["source"]
                            ),
                            **usage(),
                        )
                    )
            study.save(paths["runs"], {"runs": runs})
            for reviewer in ("a", "b"):
                self.cli(
                    "blind", paths["frozen"], paths["runs"], reviewer, paths[reviewer]
                )
                packet = study.load(paths[reviewer])
                verdicts = []
                for group in packet["cases"]:
                    case_id = names[group["source"]]
                    for row in group["candidates"]:
                        verdicts.append(self.bundle(case_id, group, row, alternatives))
                study.save(
                    paths[f"{reviewer}-reviews"],
                    {
                        "reviewer_id": reviewer,
                        "packet_sha256": packet["packet_sha256"],
                        "verdicts": verdicts,
                    },
                )
            self.cli("judge", paths["frozen"], paths["runs"], paths["judge"])
            packet = study.load(paths["judge"])
            study.save(
                paths["judge-verdicts"],
                {
                    "judge": packet["judge"],
                    "packet_sha256": packet["packet_sha256"],
                    "verdicts": [
                        self.bundle(
                            names[item["source"]],
                            item,
                            {"output_id": item["output_id"], "text": item["candidate"]},
                            alternatives,
                        )
                        for item in packet["items"]
                    ],
                    "usage": usage(
                        judge_calls=len(packet["items"]),
                        questions=5 * len(packet["items"]),
                    ),
                },
            )
            self.cli(
                "score",
                paths["frozen"],
                paths["runs"],
                paths["report"],
                "--review",
                paths["a-reviews"],
                "--review",
                paths["b-reviews"],
                "--judge-answers",
                paths["judge-verdicts"],
            )
            result = study.load(paths["report"])
        for kind in ("human", "judge"):
            overall = result[kind]["overall"]
            self.assertEqual(overall["diagnostic_complete_comparisons"], len(enrolled))
            self.assertEqual(overall["families"], len(families))
            arms = {
                name: arm["comparable_cohort"] for name, arm in overall["arms"].items()
            }
            self.assertEqual(arms["writer_only"]["target_repairs"]["count"], 0)
            self.assertEqual(
                arms["frozen_editor"]["safe_dirty_improvements"]["count"], 0
            )
            self.assertEqual(
                arms["proposed_editor"]["safe_dirty_improvements"]["count"],
                len(families),
            )
        self.assertGreater(len(result["human"]["by_genre"]), 1)

    @staticmethod
    def bundle(case_id, group, row, alternatives):
        """Set known fixture outcomes without treating them as human evidence."""
        text = row["text"]
        repairs = (
            [span["id"] for span in group["targets"]] if text != group["source"] else []
        )
        unfaithful = text == alternatives.get(case_id, {}).get("frozen_editor")
        return ballot(
            row["output_id"],
            repairs=repairs,
            factual_changes=["Author-supplied deliberate factual change"]
            if unfaithful
            else [],
        )


if __name__ == "__main__":
    unittest.main()
