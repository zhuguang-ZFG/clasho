"""Private phase-0 HTTPS request counter and controlled Chat Completions origin.

The module does not listen when imported. Its in-memory engine is suitable for
synthetic unit tests; the CLI requires a complete authorized-VM lock, explicit
TLS material, a new evidence directory and a matching VM authorization token.
No request body, header, certificate path, key, or client address is recorded.
"""
import argparse
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hashlib
import importlib.util
import ipaddress
import json
import os
from pathlib import Path
import re
import socket
import ssl
import threading
import time
from types import MappingProxyType
from urllib.parse import parse_qs, urlsplit

MAX_BODY_BYTES = 64 * 1024
MAX_CASES = 256
MAX_PROBES = 4096
MAX_HOLD_SECONDS = 5.0
MAX_EVENTS = 10_000
MAX_CLIENTS = 16
CLIENT_TIMEOUT_SECONDS = 10.0
ID = re.compile(r'[A-Za-z0-9][A-Za-z0-9_-]{0,95}\Z')
HEX = re.compile(r'[0-9a-f]{64}\Z')
ACTIONS = frozenset({'normal_json', 'normal_sse', 'close_before_headers',
                     'sse_then_truncate', 'rate_limit', 'hold_sse'})
SSE_EVENT = b'data: {"id":"controlled","choices":[{"index":0,"delta":{"content":"controlled"}}]}\n\n'
SSE_DONE = b'data: [DONE]\n\n'
RATE_BODY = b'{"error":{"message":"Controlled rate limit","type":"rate_limit_error","code":"rate_limited"}}'
JSON_BODY = b'{"id":"controlled","choices":[{"index":0,"message":{"role":"assistant","content":"controlled"},"finish_reason":"stop"}]}'


class Result:
    __slots__ = ('status', 'close_origin', 'case_id', 'write_failure_observed')

    def __init__(self, status, close_origin=False, case_id=None, write_failure_observed=0):
        self.status = status
        self.close_origin = close_origin
        self.case_id = case_id
        self.write_failure_observed = write_failure_observed


def _safe_id(value):
    return isinstance(value, str) and ID.fullmatch(value) is not None


def _private_address(value):
    try:
        parsed = ipaddress.ip_address(value)
    except (ValueError, TypeError):
        raise ValueError('invalid lab address') from None
    if not isinstance(parsed, ipaddress.IPv4Address) or not parsed.is_private or parsed.is_loopback:
        raise ValueError('origin only accepts configured private IPv4 addresses')
    return str(parsed)


def _validate_config(config):
    if not isinstance(config, dict) or set(config) - {'network', 'plan', 'hold_seconds'}:
        raise ValueError('invalid origin configuration')
    network = config.get('network')
    if not isinstance(network, dict) or set(network) != {
            'origin_address', 'direct_address', 'egress_a_address', 'egress_b_address'}:
        raise ValueError('invalid origin network mapping')
    addresses = {role: _private_address(network[key]) for role, key in (
        ('origin', 'origin_address'), ('direct', 'direct_address'),
        ('egress_a', 'egress_a_address'), ('egress_b', 'egress_b_address'))}
    if len(set(addresses.values())) != 4:
        raise ValueError('origin and egress addresses must be distinct')
    plan = config.get('plan')
    if not isinstance(plan, dict) or not 1 <= len(plan) <= MAX_CASES:
        raise ValueError('invalid controlled case plan')
    for case_id, action in plan.items():
        if not _safe_id(case_id) or action not in ACTIONS:
            raise ValueError('invalid controlled case plan')
    hold = config.get('hold_seconds', 5.0)
    if type(hold) not in (int, float) or not 0 <= hold <= MAX_HOLD_SECONDS:
        raise ValueError('invalid hold duration')
    return MappingProxyType(addresses), MappingProxyType(dict(plan)), float(hold)


class OriginEngine:
    """Bounded, thread-safe request parser and controlled response writer."""

    def __init__(self, config):
        addresses, plan, hold_seconds = _validate_config(config)
        self._addresses = addresses
        self._plan = plan
        self._hold_seconds = hold_seconds
        self._lock = threading.Lock()
        self._seen_probes = {case: set() for case in plan}
        self._metrics = {case: Counter({
            'request_count': 0, 'direct_count': 0, 'egress_a_count': 0,
            'egress_b_count': 0, 'fully_received_count': 0,
            'response_headers_emitted_count': 0, 'first_event_emitted_count': 0,
            'origin_close_requested_count': 0, 'local_write_shutdown_count': 0,
            'write_failure_observed_count': 0, 'repeated_probe_count': 0,
            'malformed_request_count': 0,
        }) for case in plan}
        self._events = []

    @staticmethod
    def _reply(write, status, reason, headers=(), body=b''):
        start = f'HTTP/1.1 {status} {reason}\r\n'.encode('ascii')
        block = start + b''.join(name.lower().encode('ascii') + b': ' + str(value).encode('ascii') + b'\r\n'
                                 for name, value in headers) + b'\r\n'
        write(block)
        if body:
            write(body)

    def _reject(self, write, status, reason, body, close=True):
        headers = [('Content-Type', 'application/json'), ('Content-Length', str(len(body))),
                   ('Connection', 'close' if close else 'keep-alive')]
        self._reply(write, status, reason, headers, body)
        return Result(status, close)

    def handle(self, method, target, headers, body_stream, peer_address, write):
        """Handle one request. Inputs are bounded; only aggregate facts persist."""
        case_id = None
        try:
            peer = str(ipaddress.ip_address(peer_address))
        except (ValueError, TypeError):
            return self._reject(write, 403, 'Forbidden', b'{"error":"unknown private peer"}')
        role = next((name for name, address in self._addresses.items()
                     if name != 'origin' and address == peer), None)
        if role is None:
            return self._reject(write, 403, 'Forbidden', b'{"error":"unknown private peer"}')
        try:
            parsed = urlsplit(target)
            match = re.fullmatch(r'/cases/([A-Za-z0-9][A-Za-z0-9_-]{0,95})/v1/chat/completions',
                                 parsed.path)
            query = parse_qs(parsed.query, strict_parsing=True, keep_blank_values=True,
                             max_num_fields=2)
            if method != 'POST':
                return self._reject(write, 405, 'Method Not Allowed', b'{"error":"method"}')
            if parsed.scheme or parsed.netloc or parsed.fragment or not match or set(query) - {'probe'}:
                return self._reject(write, 404, 'Not Found', b'{"error":"route"}')
            case_id = match.group(1)
            if case_id not in self._plan:
                return self._reject(write, 404, 'Not Found', b'{"error":"case"}')
            probes = query.get('probe', [])
            if len(probes) != 1 or not _safe_id(probes[0]):
                return self._reject(write, 400, 'Bad Request', b'{"error":"probe"}')
            normalized = {str(key).lower(): str(value) for key, value in headers.items()}
            if 'transfer-encoding' in normalized:
                return self._reject(write, 400, 'Bad Request', b'{"error":"length required"}')
            length_text = normalized.get('content-length', '')
            if not length_text.isascii() or not length_text.isdecimal():
                return self._reject(write, 411, 'Length Required', b'{"error":"length required"}')
            length = int(length_text)
            if length > MAX_BODY_BYTES:
                return self._reject(write, 413, 'Content Too Large', b'{"error":"body limit"}')
            body = body_stream.read(length)
            if len(body) != length:
                return self._reject(write, 400, 'Bad Request', b'{"error":"short body"}')
            del body
        except (ValueError, OverflowError):
            return self._reject(write, 400, 'Bad Request', b'{"error":"request syntax"}')

        digest = hashlib.sha256(probes[0].encode('ascii')).hexdigest()
        with self._lock:
            metrics = self._metrics[case_id]
            seen = self._seen_probes[case_id]
            if digest not in seen and len(seen) >= MAX_PROBES:
                return self._reject(write, 429, 'Too Many Requests', b'{"error":"probe limit"}')
            repeated = digest in seen
            seen.add(digest)
            metrics['request_count'] += 1
            metrics[f'{role}_count'] += 1
            metrics['fully_received_count'] += 1
            if repeated:
                metrics['repeated_probe_count'] += 1
            if len(self._events) < MAX_EVENTS:
                self._events.append((case_id, role, repeated))

        action = self._plan[case_id]
        try:
            if action == 'close_before_headers':
                self._increment(case_id, 'origin_close_requested_count')
                return Result(0, True, case_id)
            if action == 'rate_limit':
                self._reply(write, 429, 'Too Many Requests', (
                    ('Content-Type', 'application/json'), ('Content-Length', str(len(RATE_BODY))),
                    ('Retry-After', '3'), ('Connection', 'keep-alive')),
                    RATE_BODY)
                self._increment(case_id, 'response_headers_emitted_count')
                return Result(429, False, case_id)
            if action == 'normal_json':
                self._reply(write, 200, 'OK', (
                    ('Content-Type', 'application/json'), ('Content-Length', str(len(JSON_BODY))),
                    ('Connection', 'keep-alive')), JSON_BODY)
                self._increment(case_id, 'response_headers_emitted_count')
                self._increment(case_id, 'first_event_emitted_count')
                return Result(200, False, case_id)
            self._reply(write, 200, 'OK', (
                ('Content-Type', 'text/event-stream'), ('Cache-Control', 'no-cache'),
                ('Transfer-Encoding', 'chunked'),
                ('Connection', 'close' if action in ('sse_then_truncate',) else 'keep-alive')))
            self._increment(case_id, 'response_headers_emitted_count')
            self._emit_chunk(write, SSE_EVENT)
            self._increment(case_id, 'first_event_emitted_count')
            if action == 'sse_then_truncate':
                self._increment(case_id, 'origin_close_requested_count')
                return Result(200, True, case_id)
            if action == 'hold_sse':
                deadline = time.monotonic() + self._hold_seconds
                heartbeat = self._chunk(b': controlled heartbeat\n\n')
                while time.monotonic() < deadline:
                    time.sleep(min(0.1, deadline - time.monotonic()))
                    write(heartbeat)
            else:
                self._emit_chunk(write, SSE_DONE)
                write(b'0\r\n\r\n')
            return Result(200, False, case_id)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, OSError):
            self._increment(case_id, 'write_failure_observed_count')
            return Result(200, True, case_id, 1)

    @staticmethod
    def _chunk(payload):
        return f'{len(payload):X}\r\n'.encode('ascii') + payload + b'\r\n'

    def _emit_chunk(self, write, payload):
        write(self._chunk(payload))

    def _increment(self, case_id, field):
        with self._lock:
            self._metrics[case_id][field] += 1

    def record_local_write_shutdown(self, case_id):
        """Record a local half-close; this does not prove remote receipt or close."""
        if case_id in self._metrics:
            self._increment(case_id, 'local_write_shutdown_count')

    def snapshot(self):
        with self._lock:
            return {'cases': {hashlib.sha256(case.encode('ascii')).hexdigest(): dict(values)
                              for case, values in self._metrics.items()},
                    'bounded_event_count': len(self._events),
                    'evidence_status': 'instrumentation_only'}


class _Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    server_version = 'ClashoPhase0Origin'
    sys_version = ''

    def setup(self):
        self.request.settimeout(self.server.client_timeout_seconds)
        super().setup()

    def log_message(self, _format, *_args):
        # BaseHTTPRequestHandler's default log includes the full request target.
        return

    def _dispatch(self):
        address = self.client_address[0]
        result = self.server.engine.handle(self.command, self.path, self.headers,
                                           self.rfile, address, self.wfile.write)
        if result.close_origin:
            self.close_connection = True
            try:
                self.connection.shutdown(socket.SHUT_WR)
                self.server.engine.record_local_write_shutdown(result.case_id)
            except OSError:
                pass

    do_POST = _dispatch

    def do_GET(self):
        result = self.server.engine.handle('GET', self.path, self.headers, self.rfile,
                                           self.client_address[0], self.wfile.write)
        self.close_connection = result.close_origin


class _BoundedServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = False
    client_timeout_seconds = CLIENT_TIMEOUT_SECONDS

    def __init__(self, address, handler, engine):
        self.engine = engine
        self._slots = threading.BoundedSemaphore(MAX_CLIENTS)
        super().__init__(address, handler)

    def process_request(self, request, client_address):
        if not self._slots.acquire(blocking=False):
            try:
                request.sendall(b'HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\n'
                                b'Content-Length: 0\r\n\r\n')
            except OSError:
                pass
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()


def _read_lock(path):
    root_value = os.environ.get('CLASHO_P0_ROOT')
    if not root_value:
        raise ValueError('private phase-0 root is not configured')
    raw_root = Path(os.path.abspath(root_value))
    _reject_path_links(raw_root)
    private_root = raw_root.resolve(strict=True)
    if not private_root.is_dir():
        raise ValueError('private phase-0 root is invalid')
    lock_path = _owned_path(path, private_root, must_exist=True)
    lab_path = lock_path.with_name('lab.py')
    spec = importlib.util.spec_from_file_location('phase0_origin_lab', lab_path)
    if spec is None or spec.loader is None:
        raise ValueError('phase-0 preflight module missing')
    lab = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(lab)
    lock_bytes = lock_path.read_bytes()
    lock = json.loads(lock_bytes)
    errors = lab.readiness(lock)
    if errors:
        raise ValueError('input lock is incomplete')
    expected_vm = lock['lab']['vm_id']
    if os.environ.get('CLASHO_P0_AUTHORIZED_VM') != expected_vm:
        raise ValueError('authorized VM identity is not confirmed')
    return lock, hashlib.sha256(lock_bytes).hexdigest(), private_root


def _reject_path_links(path):
    for item in (path, *path.parents):
        if item.is_symlink() or item.is_junction():
            raise ValueError('phase-0 path must not traverse links')


def _owned_path(path, root, *, must_exist):
    raw = Path(os.path.abspath(path))
    _reject_path_links(raw)
    if not raw.is_relative_to(root):
        raise ValueError('phase-0 input must remain inside the private root')
    return raw.resolve(strict=must_exist)


def _certificate_check(cert_path, ca_path, lock):
    ca_bytes = Path(ca_path).read_bytes()
    if hashlib.sha256(ca_bytes).hexdigest() != lock['lab']['network']['ca_sha256']:
        raise ValueError('lab CA fingerprint differs from input lock')
    decoded = ssl._ssl._test_decode_cert(str(Path(cert_path).resolve(strict=True)))
    sans = decoded.get('subjectAltName', ())
    expected = {('DNS', lock['lab']['network']['origin_host']),
                ('IP Address', lock['lab']['network']['origin_address'])}
    if not expected.issubset(set(sans)):
        raise ValueError('origin certificate lacks the locked DNS and IP identities')


def _write_snapshot(engine, evidence_dir, run_id, lock_hash):
    if not _safe_id(run_id):
        raise ValueError('invalid opaque run id')
    target = Path(os.path.abspath(evidence_dir))
    _reject_path_links(target)
    if target.exists():
        raise ValueError('evidence output must be a new directory')
    target.parent.mkdir(parents=True, exist_ok=True)
    target.mkdir()
    (target / 'origin-summary.json').write_text(json.dumps({
        'schema_version': 1, 'run_id_sha256': hashlib.sha256(run_id.encode()).hexdigest(),
        'inputs_lock_sha256': lock_hash, **engine.snapshot()}, sort_keys=True, indent=2),
        encoding='utf-8')


def _serve_and_record(server, engine, evidence_dir, run_id, lock_hash):
    try:
        try:
            server.serve_forever(poll_interval=0.25)
        except KeyboardInterrupt:
            # A controlled Ctrl+C is the normal end of a private lab run.
            pass
    finally:
        server.server_close()
        _write_snapshot(engine, evidence_dir, run_id, lock_hash)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--lock', type=Path, required=True)
    parser.add_argument('--plans', type=Path, required=True)
    parser.add_argument('--cert', type=Path, required=True)
    parser.add_argument('--key', type=Path, required=True)
    parser.add_argument('--ca', type=Path, required=True)
    parser.add_argument('--bind', required=True)
    parser.add_argument('--port', type=int, required=True)
    parser.add_argument('--evidence', type=Path, required=True)
    parser.add_argument('--run-id', required=True)
    parser.add_argument('--authorized-private-vm', action='store_true', required=True,
                        help='explicitly acknowledge this listener runs only in the authorized isolated VM')
    args = parser.parse_args(argv)
    server = None
    try:
        lock, lock_hash, _private_root = _read_lock(args.lock)
        network = lock['lab']['network']
        bind = _private_address(args.bind)
        if bind != network['origin_address'] or args.port != network['origin_port']:
            raise ValueError('bind address and port must exactly match the locked lab origin')
        plans_path = _owned_path(args.plans, _private_root, must_exist=True)
        cert_path = _owned_path(args.cert, _private_root, must_exist=True)
        key_path = _owned_path(args.key, _private_root, must_exist=True)
        ca_path = _owned_path(args.ca, _private_root, must_exist=True)
        _certificate_check(cert_path, ca_path, lock)
        config = json.loads(plans_path.read_text(encoding='utf-8'))
        config['network'] = {key: network[key] for key in
                             ('origin_address', 'direct_address', 'egress_a_address', 'egress_b_address')}
        engine = OriginEngine(config)
        output = Path(os.path.abspath(args.evidence))
        _reject_path_links(output)
        if output == _private_root or not output.is_relative_to(_private_root):
            raise ValueError('evidence output must remain below private phase-0 root')
        if args.run_id in output.parts:
            raise ValueError('run id must not appear in filesystem path')
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        context.load_cert_chain(str(cert_path), str(key_path))
        server = _BoundedServer((bind, args.port), _Handler, engine)
        server.socket = context.wrap_socket(server.socket, server_side=True)
        print(json.dumps({'status': 'instrumentation_only', 'inputs_lock_sha256': lock_hash,
                          'case_count': len(config['plan'])}, sort_keys=True), flush=True)
        _serve_and_record(server, engine, output, args.run_id, lock_hash)
        server = None
        return 0
    except (OSError, ValueError, KeyError, json.JSONDecodeError) as error:
        # Error content never includes provided paths, values, headers, or credentials.
        print(json.dumps({'status': 'not_started', 'reason': type(error).__name__}), flush=True)
        return 2
    finally:
        if server is not None:
            server.server_close()


if __name__ == '__main__':
    raise SystemExit(main())
