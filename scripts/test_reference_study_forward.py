"""Offline tests of the provider sender's authorization, reservation, and routing checks."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from reference_study import attach_receipts
from reference_study_forward import CHAT, CappedForwarder
from test_reference_study_recorder import json_reply

WRITER = "mock/pinned-writer"
SOURCE = b'{"model":"mock/pinned-writer","messages":[{"role":"user","content":"Edit this."}],"max_tokens":100,"temperature":0.35}'


def rules(limit):
    return {
        "cap_usd": limit,
        "routes": {
            WRITER: {
                "path": CHAT,
                "provider_slug": "example",
                "provider_name": "Example",
                "reasoning": {"enabled": False},
                "max_tokens": 100,
                "additional_input_tokens": 500,
                "prompt_usd_per_million": 1,
                "completion_usd_per_million": 1,
            },
        },
    }


class MockProvider:
    def __init__(self, limit, actual_provider="Example"):
        self.limit = limit
        self.actual_provider = actual_provider
        self.calls = []

    def __call__(self, method, path, raw=None):
        self.calls.append((method, path, raw))
        if path == "/v1/key":
            return json_reply(
                {
                    "data": {
                        "limit": self.limit,
                        "limit_remaining": self.limit,
                        "limit_reset": None,
                        "include_byok_in_limit": True,
                        "is_management_key": False,
                    }
                }
            )
        if path == CHAT:
            return json_reply(
                {
                    "id": "mock-completion",
                    "model": WRITER,
                    "usage": {"cost": 0.0004},
                    "choices": [{"message": {"content": "Fixture."}}],
                }
            )
        if path == "/v1/generation?id=mock-completion":
            return json_reply(
                {
                    "data": {
                        "model": WRITER,
                        "provider_name": self.actual_provider,
                        "total_cost": 0.0004,
                    }
                }
            )
        raise AssertionError(path)


class ForwardingStudy(unittest.TestCase):
    def test_checks_provider_limit_and_stops_before_exceeding_local_reservation(self):
        with TemporaryDirectory() as directory:
            path = Path(directory)
            high_key = MockProvider(7)
            with self.assertRaisesRegex(ValueError, "dedicated non-resetting"):
                CappedForwarder(path, rules(5), high_key)
            self.assertEqual(high_key.calls, [("GET", "/v1/key", None)])

            provider = MockProvider(0.001)
            forward = CappedForwarder(path, rules(0.001), provider)
            self.assertEqual(forward("POST", CHAT, SOURCE)[0], 200)
            self.assertEqual(forward("POST", CHAT, SOURCE)[0], 402)
            self.assertEqual(
                len([call for call in provider.calls if call[0] == "POST"]), 1
            )
            delivered = json.loads(provider.calls[1][2])
            self.assertEqual(delivered["provider"]["only"], ["example"])
            self.assertFalse(delivered["provider"]["allow_fallbacks"])
            settled = json.loads((path / "00001-settled.json").read_bytes())
            self.assertEqual(settled["provider"], "Example")
            self.assertEqual(settled["cost_usd"], "0.0004")

            frozen = {
                "selection": {
                    "generation": {
                        "writer": WRITER,
                        "editor_judge": "fixture/judge",
                        "temperature": 0.35,
                        "max_tokens": 100,
                    }
                }
            }
            row = {"receipts": ["00001-settled.json"], "arm": "writer_only"}
            attach_receipts(frozen, row, path, set())
            self.assertEqual(row["observed_receipts"][0]["cost_usd"], 0.0004)
            self.assertEqual(row["observed_receipts"][0]["provider"], "Example")
            (path / "00001-generation-metadata.bin").write_bytes(b"tampered")
            with self.assertRaisesRegex(ValueError, "routing metadata differs"):
                attach_receipts(frozen, row, path, set())

    def test_retains_uncertain_spend_and_stops_on_provider_drift(self):
        with TemporaryDirectory() as directory:
            path = Path(directory)
            provider = MockProvider(5, actual_provider="Different provider")
            forward = CappedForwarder(path, rules(5), provider)
            self.assertEqual(forward("POST", CHAT, SOURCE)[0], 502)
            self.assertTrue((path / "00001-reservation.json").exists())
            self.assertTrue((path / "00001-upstream-response.bin").exists())
            self.assertTrue((path / "00001-uncertain.json").exists())
            self.assertEqual(forward("POST", CHAT, SOURCE)[0], 402)
            self.assertEqual(
                len([call for call in provider.calls if call[0] == "POST"]), 1
            )


if __name__ == "__main__":
    unittest.main()
