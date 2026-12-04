"""Pinned local Jev reservations work with uncapped provider keys."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import reference_study_jev as jev
from reference_study import canonical
from reference_study_forward import CHAT, DECISION, CappedForwarder
from test_reference_study_recorder import json_reply


def fixture_provider(spend, calls):
    def respond(method, path, raw=None):
        calls.append((method, path))
        request = json.loads(raw)
        return json_reply(
            {
                "id": str(len(calls)),
                "model": jev.MODEL,
                "usage": {"input_tokens": 400, "cost": spend},
                "answers": {
                    key: {"type": "noul", "noul": 0.01} for key in request["questions"]
                },
            }
        )

    return respond


def configure(root, limit):
    return {
        "cap_usd": limit,
        "local_jev": {"cap_usd": limit, "ledger": root / "shared-jev-ledger.jsonl"},
        "routes": {jev.MODEL: {"path": DECISION}},
        "observation": {"manifest_sha256": "0" * 64},
    }


def decision(model=jev.MODEL, state=None):
    request = {
        "state": {"text": "The witness recalled the number."}
        if state is None
        else state,
        "model": model,
        "questions": {"fact": {"type": "noul"}},
    }
    return canonical(request)


class JevOnlyPilot(unittest.TestCase):
    def test_bounds_and_reconciles_across_attempt_directories(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            calls = []
            config = configure(root, 0.011025)
            for i, code in enumerate((200, 402)):
                folder = root / str(i)
                folder.mkdir()
                relay = CappedForwarder(
                    folder, config, fixture_provider("0.0000168", calls)
                )
                self.assertEqual(relay("POST", CHAT, decision())[0], 400)
                self.assertEqual(
                    relay("POST", DECISION, decision("other/model"))[0], 400
                )
                self.assertEqual(
                    relay("POST", DECISION, decision(state={"image_url": "mock"}))[0],
                    400,
                )
                self.assertEqual(relay("POST", DECISION, decision())[0], code)
            self.assertEqual(calls, [("POST", DECISION)])
            entries = [
                json.loads(line)
                for line in (root / "shared-jev-ledger.jsonl").read_text().splitlines()
            ]
            self.assertEqual(
                [entry["event"] for entry in entries], ["reserved", "settled"]
            )
            self.assertEqual(entries[0]["amount_usd"], "0.011010048")

    def test_pricing_mismatch_blocks_new_recorders(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            calls = []
            config = configure(root, 1)
            for i, code in enumerate((502, 402)):
                folder = root / str(i)
                folder.mkdir()
                relay = CappedForwarder(
                    folder, config, fixture_provider("0.001", calls)
                )
                self.assertEqual(relay("POST", DECISION, decision())[0], code)
            self.assertEqual(calls, [("POST", DECISION)])
