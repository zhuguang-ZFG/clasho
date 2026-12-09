#!/usr/bin/env python3
"""Task 0 preflight for the Pi preview counting instrument.

This is an instrument test, not product traffic. A loopback gate rejects
unauthorized model/path/key before a loopback upstream sees them. The upstream
counter must observe the legal request exactly once and no unauthorized request.
"""

from __future__ import annotations

import argparse
import json
import threading
import urllib.error
import urllib.request
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CALLER_KEY = "test-caller-key"
LEGAL_MODEL = "clasho-chat"
LEGAL_PATH = "/v1/chat/completions"


class Counters:
    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.values = {
            "upstream_received": 0,
            "upstream_accepted": 0,
            "gate_forwarded": 0,
            "gate_rejected_model": 0,
            "gate_rejected_path": 0,
            "gate_rejected_auth": 0,
        }

    def add(self, name: str) -> None:
        with self.lock:
            self.values[name] += 1

    def snapshot(self) -> dict[str, int]:
        with self.lock:
            return dict(self.values)


class QuietHandler(BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass

    def send_json(self, status: int, payload: dict[str, object]) -> None:
        body = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class UpstreamHandler(QuietHandler):
    server: "InstrumentServer"

    def do_POST(self) -> None:
        self.server.counters.add("upstream_received")
        length = int(self.headers.get("Content-Length", "0"))
        try:
            payload = json.loads(self.rfile.read(length) or b"{}")
        except json.JSONDecodeError:
            self.send_json(400, {"error": "invalid_json"})
            return
        if self.path != LEGAL_PATH or payload.get("model") != LEGAL_MODEL:
            self.send_json(403, {"error": "not_allowed"})
            return
        self.server.counters.add("upstream_accepted")
        self.send_json(
            200,
            {
                "id": "preflight-upstream",
                "object": "chat.completion",
                "choices": [{"message": {"role": "assistant", "content": "preflight-ok"}}],
            },
        )


class GateHandler(QuietHandler):
    server: "InstrumentServer"

    def do_POST(self) -> None:
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        if self.path != LEGAL_PATH:
            self.server.counters.add("gate_rejected_path")
            self.send_json(404, {"error": "unknown_path"})
            return
        if self.headers.get("Authorization") != f"Bearer {CALLER_KEY}":
            self.server.counters.add("gate_rejected_auth")
            self.send_json(401, {"error": "invalid_key"})
            return
        try:
            payload = json.loads(body or b"{}")
        except json.JSONDecodeError:
            self.send_json(400, {"error": "invalid_json"})
            return
        if payload.get("model") != LEGAL_MODEL:
            self.server.counters.add("gate_rejected_model")
            self.send_json(403, {"error": "model_not_granted"})
            return

        self.server.counters.add("gate_forwarded")
        request = urllib.request.Request(
            self.server.upstream_url + LEGAL_PATH,
            data=body,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            with opener.open(request, timeout=5) as response:
                status = response.status
                response_body = response.read()
        except urllib.error.HTTPError as error:
            status = error.code
            response_body = error.read()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response_body)))
        self.end_headers()
        self.wfile.write(response_body)


class InstrumentServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, handler: type[BaseHTTPRequestHandler], counters: Counters) -> None:
        super().__init__(("127.0.0.1", 0), handler)
        self.counters = counters
        self.upstream_url = ""

    @property
    def url(self) -> str:
        host, port = self.server_address
        return f"http://{host}:{port}"


def post(url: str, body: dict[str, object], key: str | None) -> tuple[int, dict[str, object]]:
    headers = {"Content-Type": "application/json"}
    if key is not None:
        headers["Authorization"] = f"Bearer {key}"
    request = urllib.request.Request(
        url,
        data=json.dumps(body).encode("utf-8"),
        headers=headers,
        method="POST",
    )
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(request, timeout=5) as response:
            return response.status, json.loads(response.read() or b"{}")
    except urllib.error.HTTPError as error:
        return error.code, json.loads(error.read() or b"{}")


def run() -> dict[str, object]:
    counters = Counters()
    upstream = InstrumentServer(UpstreamHandler, counters)
    gate = InstrumentServer(GateHandler, counters)
    gate.upstream_url = upstream.url
    threads = [
        threading.Thread(target=upstream.serve_forever, daemon=True),
        threading.Thread(target=gate.serve_forever, daemon=True),
    ]
    for thread in threads:
        thread.start()

    cases: list[dict[str, object]] = []
    try:
        status, _ = post(
            gate.url + LEGAL_PATH,
            {"model": LEGAL_MODEL, "messages": [{"role": "user", "content": "hello"}]},
            CALLER_KEY,
        )
        observed = counters.snapshot()
        cases.append(
            {
                "caseId": "preflight-legal-request",
                "expected": {"gate_status": 200, "upstream_accepted": 1},
                "observed": {"gate_status": status, "upstream_accepted": observed["upstream_accepted"]},
                "result": "pass" if status == 200 and observed["upstream_accepted"] == 1 else "fail",
            }
        )

        status, _ = post(
            gate.url + LEGAL_PATH,
            {"model": "foreign-model", "messages": [{"role": "user", "content": "blocked"}]},
            CALLER_KEY,
        )
        observed = counters.snapshot()
        cases.append(
            {
                "caseId": "preflight-unauthorized-model",
                "expected": {"gate_status": 403, "upstream_accepted_delta": 0},
                "observed": {
                    "gate_status": status,
                    "upstream_accepted_delta": observed["upstream_accepted"] - 1,
                    "gate_rejected_model": observed["gate_rejected_model"],
                },
                "result": "pass"
                if status == 403
                and observed["upstream_accepted"] == 1
                and observed["gate_rejected_model"] == 1
                else "fail",
            }
        )

        status, _ = post(gate.url + "/v1/admin", {"model": LEGAL_MODEL}, CALLER_KEY)
        observed = counters.snapshot()
        cases.append(
            {
                "caseId": "preflight-unauthorized-path",
                "expected": {"gate_status": 404, "upstream_accepted_delta": 0},
                "observed": {
                    "gate_status": status,
                    "upstream_accepted_delta": observed["upstream_accepted"] - 1,
                    "gate_rejected_path": observed["gate_rejected_path"],
                },
                "result": "pass"
                if status == 404
                and observed["upstream_accepted"] == 1
                and observed["gate_rejected_path"] == 1
                else "fail",
            }
        )

        status, _ = post(gate.url + LEGAL_PATH, {"model": LEGAL_MODEL}, None)
        observed = counters.snapshot()
        cases.append(
            {
                "caseId": "preflight-missing-caller-key",
                "expected": {"gate_status": 401, "upstream_accepted_delta": 0},
                "observed": {
                    "gate_status": status,
                    "upstream_accepted_delta": observed["upstream_accepted"] - 1,
                    "gate_rejected_auth": observed["gate_rejected_auth"],
                },
                "result": "pass"
                if status == 401
                and observed["upstream_accepted"] == 1
                and observed["gate_rejected_auth"] == 1
                else "fail",
            }
        )
    finally:
        for server in (gate, upstream):
            server.shutdown()
            server.server_close()

    observed = counters.snapshot()
    return {
        "schema_version": 1,
        "kind": "instrument_preflight",
        "generated_at": None,
        "result": "pass" if all(case["result"] == "pass" for case in cases) else "fail",
        "product_traffic": "unverified",
        "scope": "loopback gate/upstream; not a Pi or product request",
        "counts": observed,
        "cases": cases,
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    result = run()
    result["generated_at"] = datetime.now(timezone.utc).isoformat()
    text = json.dumps(result, indent=2) + "\n"
    print(text, end="")
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8")
    return 0 if result["result"] == "pass" else 1


if __name__ == "__main__":
    raise SystemExit(main())
