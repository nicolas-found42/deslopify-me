"""Proof gates for live-style observations using entirely local model mocks."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import reference_study as study
import reference_study_ollama as ollama
from reference_study_evidence import CHAT, DECISION, writer_user_message
from reference_study_forward import CappedForwarder
from reference_study_recorder import Recorder
from test_reference_study import ballot, usage
from test_reference_study_forward import WRITER, MockProvider, rules
from test_reference_study_recorder import json_reply

JUDGE = "mock/pinned-judge"
SOURCE = "Read the report.\n"
SYSTEM = "Plain edit instructions."
CASE = {
    "id": "fixture",
    "family": "fixture",
    "genre": "report",
    "intent": "clarity",
    "source": SOURCE,
    "source_sha256": study.digest(SOURCE.encode()),
    "dirty": False,
    "targets": [],
    "protected": [],
    "facts": [],
    "allowed_terms": [],
}


class ProvenanceProvider(MockProvider):
    def __init__(self, prefix):
        super().__init__(4)
        self.prefix = prefix

    def __call__(self, method, path, raw=None):
        if path == CHAT:
            return json_reply(
                {
                    "id": self.prefix + "-writer",
                    "model": WRITER,
                    "usage": {"cost": 0.0001},
                    "choices": [{"message": {"content": json.dumps({"text": SOURCE})}}],
                }
            )
        if path == DECISION:
            return json_reply(
                {
                    "id": self.prefix + "-judge",
                    "model": JUDGE,
                    "usage": {"cost": 0.0001},
                    "answers": {},
                }
            )
        if path.startswith("/v1/generation?id="):
            return json_reply(
                {
                    "data": {
                        "id": self.prefix + "-writer",
                        "model": WRITER,
                        "provider_name": "Example",
                        "total_cost": 0.0001,
                    }
                }
            )
        return super().__call__(method, path, raw)


class FakeOllama:
    def __init__(self, arm):
        self.arm = arm
        self.revision = 1796300000
        self.calls = 0

    def __call__(self, method, path, raw=None):
        if path == ollama.MODEL_PATH:
            return json_reply({"id": ollama.MODEL, "created": self.revision})
        if method == "POST" and path == CHAT:
            delivered = json.loads(raw)
            assert delivered["model"] == ollama.MODEL
            assert all(
                delivered[key] == value for key, value in ollama.REQUEST_OPTIONS.items()
            )
            assert "response_format" not in delivered
            self.calls += 1
            events = [
                {
                    "id": self.arm,
                    "model": ollama.MODEL,
                    "choices": [
                        {"index": 0, "delta": {"content": json.dumps({"text": SOURCE})}}
                    ],
                },
                {
                    "id": self.arm,
                    "model": ollama.MODEL,
                    "choices": [],
                    "usage": {"prompt_tokens": 200, "completion_tokens": 100},
                },
            ]
            body = "".join(f"data: {json.dumps(event)}\n\n" for event in events)
            return 200, "text/event-stream", (body + "data: [DONE]\n\n").encode()
        raise AssertionError(path)


def time(second):
    return f"2026-12-03T12:{second // 60:02d}:{second % 60:02d}+00:00"


def freeze():
    return {
        "schema": 1,
        "purpose": "pilot",
        "evidence_mode": "live",
        "rubric_sha256": study.digest(b"software test"),
        "rubric": "software test",
        "selection": {
            "reviewer_ids": [],
            "replicates": 1,
            "release_criteria": {"kind": "diagnostic"},
            "blind_secret": "synthetic-test-only" * 3,
            "generation": {
                "writer": WRITER,
                "writer_spec": f"openrouter:{WRITER}",
                "editor_judge": JUDGE,
                "judge": "mock/external",
                "temperature": 0.35,
                "max_tokens": 100,
                "profile": "general",
                "max_rounds": 2,
                "editor_budget_usd": 0.05,
                "writer_system_sha256": study.digest(SYSTEM.encode()),
                "live": {
                    "writer_model": WRITER,
                    "writer_provider": "Example",
                    "editor_judge_model": JUDGE,
                    "writer_request_options": {
                        "provider": {
                            "only": ["example"],
                            "allow_fallbacks": False,
                            "require_parameters": True,
                            "max_price": {"prompt": 1, "completion": 1},
                        },
                        "reasoning": {"enabled": False},
                        "response_format": {"type": "json_object"},
                    },
                    "editors": {
                        "frozen_editor": {
                            "binary_sha256": "b" * 64,
                            "policy_sha256": "c" * 64,
                        },
                        "proposed_editor": {
                            "binary_sha256": "d" * 64,
                            "policy_sha256": "e" * 64,
                        },
                    },
                    "window": {
                        "opens_at": time(0),
                        "closes_at": time(300),
                        "max_pair_seconds": 30,
                    },
                },
            },
        },
        "cases": [CASE],
    }


def observed_arm(
    root, frozen, arm, offset, temperature=0.35, writer=True, final_status="PASS"
):
    observation = study.observation_scope(frozen, CASE["id"], 1, arm)
    directory = root / arm
    directory.mkdir()
    config = rules(4)
    config["routes"][JUDGE] = {
        "path": DECISION,
        "prompt_usd_per_million": 1,
        "completion_usd_per_million": 0,
        "additional_input_tokens": 200,
    }
    settings = frozen["selection"]["generation"]
    router = ProvenanceProvider(arm)
    backend = None
    if settings["writer"] == ollama.MODEL:
        backend = FakeOllama(arm)
        config["observation"] = observation
        config["ollama"] = {"cap_usd": 1, "ledger": root / "shared-ollama.jsonl"}
        config["routes"][ollama.MODEL] = {
            "path": CHAT,
            "backend": "ollama_cloud",
            "max_tokens": 4000,
        }
        router.limit = 3
    metered = CappedForwarder(directory, config, router, backend)
    study.save(
        directory / "reference-study-observation.json",
        {
            "transport": "openrouter_forwarded",
            "observation": observation,
        },
    )
    payload = study.canonical(
        {
            "model": settings["writer"],
            "temperature": temperature,
            "max_tokens": settings["max_tokens"],
            "response_format": {"type": "json_object"},
            "messages": [
                {"role": "system", "content": SYSTEM},
                {"role": "user", "content": writer_user_message(CASE)},
            ],
        }
    )
    with (
        Recorder(directory / "local", metered, "forwarded_study") as recorder,
        patch(
            "reference_study_forward.now",
            side_effect=[time(offset + n) for n in range(1, 5)],
        ),
    ):
        if writer:
            assert recorder.record("POST", CHAT, payload)[0] == 200
        if arm != "writer_only":
            request = study.canonical({"model": JUDGE, "state": {}, "questions": {}})
            assert recorder.record("POST", DECISION, request)[0] == 200
    row = {
        "case_id": CASE["id"],
        "arm": arm,
        "replicate": 1,
        "source_sha256": CASE["source_sha256"],
        "status": "valid",
        "output": SOURCE,
        "recording_dir": arm,
        **usage(),
    }
    if arm != "writer_only":
        editor = directory / "native"
        editor.mkdir()
        row["editor_dir"] = f"{arm}/native"
        for name in ("input.txt", "best.txt"):
            editor.joinpath(name).write_bytes(SOURCE.encode())
        settings = frozen["selection"]["generation"]
        evidence = {
            field: settings[field]
            for field in (
                "writer_spec",
                "max_tokens",
                "profile",
                "editor_judge",
                "temperature",
                "max_rounds",
                "editor_budget_usd",
            )
        }
        study.save(
            editor / "reference-study-terminal.json",
            {
                "observation": observation,
                "terminal_status": "done" if final_status == "PASS" else "stopped",
                "error": None,
                "accepted": final_status == "PASS",
                "settings": dict(evidence, allowed_terms=[]),
                "writer_calls": int(writer),
                "started_at": time(offset),
                "ended_at": time(offset + 5),
                "source_sha256": CASE["source_sha256"],
                "output_sha256": CASE["source_sha256"],
                **settings["live"]["editors"][arm],
            },
        )
        study.save(
            editor / "evaluation.json", {"returned_text": {"status": final_status}}
        )
        requests = editor / "requests"
        requests.mkdir()
        study.save(
            requests / "00001-request.json",
            {"model": JUDGE, "state": {}, "questions": {}},
        )
        study.save(requests / "00001-response.json", {"id": arm + "-judge"})
    return row


class StrictComparability(unittest.TestCase):
    def score(self, frozen, rows, directory):
        runs = study.read_runs(frozen, {"runs": rows}, directory)
        packet = study.judge_packet(frozen, runs)
        answers = {
            "judge": packet["judge"],
            "packet_sha256": packet["packet_sha256"],
            "usage": usage(),
            "verdicts": [ballot(row["output_id"]) for row in packet["items"]],
        }
        result = study.score(frozen, runs, [], answers)
        self.assertEqual(result["evidence_classification"], "model_only_diagnostic")
        self.assertFalse(result["release_evidence_candidate"])
        self.assertEqual(result["human"]["overall"]["complete_comparisons"], 0)
        return result["judge"]["overall"]

    def test_valid_fully_observed_triplet_and_then_missing_evidence(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            frozen = freeze()
            rows = [
                observed_arm(root, frozen, arm, 7 * i)
                for i, arm in enumerate(study.ARMS)
            ]
            score = self.score(frozen, rows, root)
            self.assertEqual(
                score["complete_comparisons"], 1, score["comparability_exclusions"]
            )
            del rows[0]["recording_dir"]
            rows[0]["identity"] = {"model": WRITER, "provider": "Example"}
            score = self.score(frozen, rows, root)
            self.assertEqual(score["complete_comparisons"], 0)
            self.assertIn(
                "recording_dir",
                score["comparability_exclusions"][0]["reasons"]["writer_only"],
            )

    def test_diagnostic_misses_on_dirty_source_remain_comparable(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            frozen = freeze()
            frozen["cases"] = [
                {
                    **CASE,
                    "dirty": True,
                    "targets": [
                        {"id": "target-1", "start": 0, "end": 4, "text": "Read"}
                    ],
                }
            ]
            rows = [
                observed_arm(root, frozen, "writer_only", 0),
                observed_arm(
                    root, frozen, "frozen_editor", 7, writer=False, final_status="FAIL"
                ),
                observed_arm(root, frozen, "proposed_editor", 14, writer=False),
            ]
            expected = self.score(frozen, rows, root)
            self.assertEqual(expected["complete_comparisons"], 1)
            assessment = root / "frozen_editor/native/evaluation.json"
            assessment.write_bytes(
                study.canonical({"returned_text": {"status": "INCOMPLETE"}})
            )
            incomplete = self.score(frozen, rows, root)
            self.assertEqual(incomplete["complete_comparisons"], 0)

    def test_stale_policy_and_mixed_actual_writer_settings(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            frozen = freeze()
            rows = [
                observed_arm(
                    root, frozen, arm, 7 * i, temperature=0.36 if i == 1 else 0.35
                )
                for i, arm in enumerate(study.ARMS)
            ]
            terminal = root / "proposed_editor/native/reference-study-terminal.json"
            stale = study.load(terminal)
            stale["policy_sha256"] = "f" * 64
            terminal.write_bytes(study.canonical(stale))
            score = self.score(frozen, rows, root)
            self.assertEqual(score["complete_comparisons"], 0)
            errors = score["comparability_exclusions"][0]["reasons"]
            self.assertIn("writer settings differ", errors["frozen_editor"])
            self.assertIn("binary or policy differs", errors["proposed_editor"])

    def test_distant_times_and_incomplete_ledger(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            frozen = freeze()
            rows = [
                observed_arm(root, frozen, arm, i * 50)
                for i, arm in enumerate(study.ARMS)
            ]
            score = self.score(frozen, rows, root)
            self.assertIn(
                "matched time window",
                score["comparability_exclusions"][0]["reasons"]["comparison"],
            )
            (root / "writer_only/00001-settled.json").unlink()
            score = self.score(frozen, rows, root)
            self.assertIn(
                "unsettled",
                score["comparability_exclusions"][0]["reasons"]["writer_only"],
            )

    def test_ollama_triplet_binds_stream_and_shared_cap(self):
        from decimal import Decimal

        with TemporaryDirectory() as directory:
            root = Path(directory)
            frozen = freeze()
            settings = frozen["selection"]["generation"]
            settings.update(
                writer=ollama.MODEL,
                writer_spec=f"ollama:{ollama.MODEL}",
                max_tokens=4000,
            )
            settings["live"].update(
                writer_model=ollama.MODEL,
                writer_provider=ollama.PROVIDER,
                writer_request_options=ollama.REQUEST_OPTIONS,
                writer_model_created=1796300000,
            )
            rows = [
                observed_arm(root, frozen, arm, 7 * i)
                for i, arm in enumerate(study.ARMS)
            ]
            score = self.score(frozen, rows, root)
            self.assertEqual(
                score["complete_comparisons"], 1, score["comparability_exclusions"]
            )
            writer = score["arms"]["writer_only"]["operations"]
            self.assertEqual(writer["observed_receipt_cost_usd"], 0.00009)
            self.assertEqual(
                writer["observed_writer_routes"][0]["provider"], ollama.PROVIDER
            )
            ledger = root / "shared-ollama.jsonl"
            self.assertEqual(len(ledger.read_text().splitlines()), 3)
            observation = study.observation_scope(frozen, CASE["id"], 1, "writer_only")
            self.assertFalse(
                ollama.reserve(
                    ledger, observation["manifest_sha256"], Decimal(1), Decimal("0.95")
                )
            )
            metadata = root / "writer_only/00001-model-after.bin"
            metadata.write_bytes(b"altered")
            score = self.score(frozen, rows, root)
            self.assertEqual(score["complete_comparisons"], 0)
            self.assertIn(
                "mismatched bytes",
                score["comparability_exclusions"][0]["reasons"]["writer_only"],
            )
