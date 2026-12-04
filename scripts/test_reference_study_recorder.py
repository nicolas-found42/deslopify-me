"""Local fixture for the real native study adapter and recorder."""

import json
import os
import subprocess
import threading
import unittest
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

from reference_study import load, save
from reference_study_ollama import MODEL
from reference_study_recorder import Recorder

JUDGE = "typesafe/jev-1.14-20261014"
WRITER = "fixture/native-writer"
SOURCE = "The study included 24 participants in total.\n"
EDIT = "The study included 24 participants.\n"


def json_reply(value):
    return 200, "application/json", json.dumps(value).encode("utf-8")


def answer(request):
    observed = request["state"]
    results = {}
    for key, question in request["questions"].items():
        criteria = question["criteria"]
        kind = question["type"]
        if kind == "noul":
            instructions = question["instructions"]
            if "rewrite" in observed or "rewrite_hash" in observed:
                result = (
                    0.03 if key.startswith(("content_free_", "deletable_")) else 0.99
                )
            elif "scope" in instructions and "data_boundary" in instructions:
                result = (
                    0.80
                    if key == "voice" and "in total" in observed.get("text", "")
                    else 0.01
                )
            elif "__sentence_" in key or "Could a small edit" in instructions.get(
                "question", ""
            ):
                result = 0.99
            else:
                result = 0.01
            results[key] = {"type": kind, "noul": result}
        elif kind == "score":
            legend = {str(index): item for index, item in enumerate(criteria)}
            top = len(legend) - 1
            results[key] = {
                "type": kind,
                "score": top,
                "confidence": 1,
                "legend": legend,
                "probabilities": {index: int(int(index) == top) for index in legend},
            }
        else:
            options = (
                list(criteria)
                if isinstance(criteria, dict)
                else list(map(str, range(len(criteria))))
            )
            choice = "none" if "none" in options else options[0]
            results[key] = {
                "type": kind,
                "choice": choice,
                "confidence": 1,
                "probabilities": {option: int(option == choice) for option in options},
            }
    return json_reply({"model": JUDGE, "answers": results, "usage": {"cost": 0.000125}})


def native_fixture(method, path, raw):
    if method == "GET" and path == "/v1/models":
        return json_reply({"data": []})
    request = json.loads(raw)
    if method == "POST" and path == "/v1/systemone":
        return answer(request)
    if method == "POST" and path == "/v1/chat/completions" and request.get("stream"):
        content = json.dumps({"text": EDIT.strip(), "change": "Removed repetition."})
        fragment = {"choices": [{"index": 0, "delta": {"content": content}}]}
        finish = {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}
        usage = {
            "choices": [],
            "usage": {
                "prompt_tokens": 175,
                "completion_tokens": 20,
                "cost": 0.00001035,
            },
        }
        reply = "".join(
            f"data: {json.dumps(item)}\n\n" for item in (fragment, finish, usage)
        )
        return 200, "text/event-stream", (reply + "data: [DONE]\n\n").encode()
    return 409, "text/plain", b"Unexpected fixture endpoint"


class NativeStudyRecorder(unittest.TestCase):
    @unittest.skipUnless(
        os.environ.get("REFERENCE_STUDY_ADAPTER"),
        "Requires locally built study adapter",
    )
    def test_actual_editor_delivers_and_captures_writer_and_judge(self):
        for provider, model, cap in (
            ("openrouter", WRITER, 1500),
            ("ollama", MODEL, 4000),
        ):
            with self.subTest(provider=provider):
                self.exercise_editor(provider, model, cap)

    def exercise_editor(self, provider, model, cap):
        binary = os.environ["REFERENCE_STUDY_ADAPTER"]
        policy = Path(__file__).resolve().parents[1] / "rust/battery/bundled.json"
        with TemporaryDirectory() as root:
            root = Path(root)
            source_path = root / "source.txt"
            source_path.write_bytes(SOURCE.encode())
            config = root / "settings.json"
            save(
                config,
                {
                    "writer_spec": f"{provider}:{model}",
                    "editor_judge": JUDGE,
                    "policy_path": str(policy),
                    "profile": "general",
                    "temperature": 0.35,
                    "editor_budget_usd": 1,
                    "max_rounds": 2,
                    "max_tokens": cap,
                },
            )
            with Recorder(root / "capture", native_fixture) as recorder:
                ready = threading.Thread(target=recorder.serve_forever)
                ready.start()
                try:
                    environment = {
                        "DESLOP_TEST_OPENROUTER_BASE": recorder.url,
                        "OPENROUTER_API_KEY": "synthetic-loopback-token",
                        "OLLAMA_API_KEY": "synthetic-loopback-token",
                        "DESLOP_TEST_OLLAMA_BASE": recorder.url,
                        "XDG_CONFIG_HOME": str(root),
                        "HTTP_PROXY": recorder.url,
                        "HTTPS_PROXY": recorder.url,
                        "ALL_PROXY": recorder.url,
                        "NO_PROXY": "127.0.0.1,localhost",
                    }
                    run_dir = root / "editor"
                    result = subprocess.run(
                        [binary, "--run", config, source_path, run_dir],
                        check=False,
                        env=environment,
                        cwd=root,
                        capture_output=True,
                        text=True,
                        timeout=25,
                    )
                finally:
                    recorder.shutdown()
                    ready.join()
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((run_dir / "input.txt").read_bytes(), SOURCE.encode())
            self.assertEqual((run_dir / "best.txt").read_bytes(), EDIT.encode())
            terminal = load(run_dir / "reference-study-terminal.json")
            self.assertTrue(terminal["accepted"])
            self.assertEqual(terminal["settings"]["temperature"], 0.35)
            self.assertEqual(terminal["writer_calls"], 1)
            self.assertEqual(
                terminal["source_sha256"], sha256(SOURCE.encode()).hexdigest()
            )
            self.assertEqual(
                terminal["output_sha256"], sha256(EDIT.encode()).hexdigest()
            )
            self.assertEqual(
                terminal["policy_sha256"], sha256(policy.read_bytes()).hexdigest()
            )
            self.assertEqual(
                terminal["binary_sha256"], sha256(Path(binary).read_bytes()).hexdigest()
            )
            observed = [
                load(path) for path in (root / "capture").glob("*-request.json")
            ]
            writers = [row for row in observed if row["path"] == "/v1/chat/completions"]
            self.assertEqual(len(writers), 1)
            row = writers[0]
            data = (root / "capture" / f"{row['sequence']:05}-request.bin").read_bytes()
            self.assertEqual(row["request_sha256"], sha256(data).hexdigest())
            self.assertNotIn(b"synthetic-loopback-token", data)
            payload = json.loads(data)
            self.assertEqual(payload["model"], model)
            self.assertEqual(payload["temperature"], 0.35)
            self.assertEqual(payload["max_tokens"], cap)
            if provider == "ollama":
                self.assertEqual(payload["reasoning_effort"], "low")
            self.assertIn("24 participants in total", payload["messages"][1]["content"])
            self.assertTrue(any(row["path"] == "/v1/systemone" for row in observed))


if __name__ == "__main__":
    unittest.main()
