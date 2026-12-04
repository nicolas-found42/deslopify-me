"""Record exact loopback fixture requests and replay their local responses."""

import argparse
import threading
from collections import defaultdict
from functools import partial
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from reference_study import load, save


class Recorder(ThreadingHTTPServer):
    def __init__(self, output, responder, transport="loopback_fixture"):
        output.mkdir(mode=0o700)
        self.output = output
        self.responder = responder
        self.transport = transport
        self.receipt_lock = threading.Lock()
        self.sequence = 0
        super().__init__(("127.0.0.1", 0), Handler)

    @property
    def url(self):
        host, port = self.server_address
        return f"http://{host}:{port}"

    def record(self, method, path, request):
        # Write the request before invoking the local replay and record the reply
        # before delivery. Authorization headers are never recorded.
        with self.receipt_lock:
            self.sequence += 1
            stem = f"{self.sequence:05}"
            self.output.joinpath(f"{stem}-request.bin").write_bytes(request)
            record = {
                "sequence": self.sequence,
                "method": method,
                "path": path,
                "request_sha256": sha256(request).hexdigest(),
                "transport": self.transport,
            }
            save(self.output.joinpath(f"{stem}-request.json"), record)
            status, content_type, response = self.responder(method, path, request)
            self.output.joinpath(f"{stem}-response.bin").write_bytes(response)
            save(
                self.output.joinpath(f"{stem}-response.json"),
                {
                    "status": status,
                    "content_type": content_type,
                    "response_sha256": sha256(response).hexdigest(),
                },
            )
            return status, content_type, response


class Handler(BaseHTTPRequestHandler):
    def dispatch(self):
        try:
            size = int(self.headers.get("Content-Length", 0))
        except ValueError:
            self.send_error(400)
            return
        if not 0 <= size <= 8_000_000 or self.headers.get("Transfer-Encoding"):
            self.send_error(413)
            return
        request = self.rfile.read(size)
        status, content_type, response = self.server.record(
            self.command, self.path, request
        )
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)

    do_GET = dispatch
    do_POST = dispatch

    def log_message(self, _format, *_args):
        pass


def replay(fixtures_root, method, path, request, fixtures, counters):
    key = f"{method} {path}"
    index = counters[key]
    counters[key] += 1
    choices = fixtures.get(key, [])
    if index >= len(choices):
        return 409, "text/plain", b"Unexpected fixture request"
    fixture = choices[index]
    if sha256(request).hexdigest() != fixture["request_sha256"]:
        return 409, "text/plain", b"Fixture request bytes differ"
    path = (fixtures_root / fixture["response"]).resolve()
    if not path.is_relative_to(fixtures_root.resolve()):
        return 409, "text/plain", b"Fixture response must stay in the fixture directory"
    response = path.read_bytes()
    return fixture["status"], fixture["content_type"], response


def cli():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("recordings", type=Path)
    args = parser.parse_args()
    responder = partial(
        replay,
        args.fixtures.parent,
        fixtures=load(args.fixtures),
        counters=defaultdict(int),
    )
    with Recorder(args.recordings, responder) as server:
        print(server.url, flush=True)
        server.serve_forever()


if __name__ == "__main__":
    cli()
