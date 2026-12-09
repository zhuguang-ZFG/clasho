"""Synthetic handler tests; no TCP listener, TLS socket, or VM gate run."""
import importlib.util
import io
import json
from pathlib import Path
import socket
import tempfile
import unittest
import hashlib

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('phase0_origin', ROOT / 'origin.py')
origin = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(origin)


def fixture_config():
    return {
        'network': {
            'origin_address': '10.50.0.10', 'direct_address': '10.50.0.11',
            'egress_a_address': '10.50.0.12', 'egress_b_address': '10.50.0.13',
        },
        'plan': {
            'normal': 'normal_sse', 'pre': 'close_before_headers',
            'truncated': 'sse_then_truncate', 'rate': 'rate_limit',
            'hold': 'hold_sse',
        },
        'hold_seconds': 0.1,
    }


def case_key(case_id):
    return hashlib.sha256(case_id.encode('ascii')).hexdigest()


class Capture:
    def __init__(self):
        self.parts = []
        self.fail_after = None

    def write(self, data):
        if self.fail_after is not None and len(self.parts) >= self.fail_after:
            raise BrokenPipeError('synthetic peer closed')
        self.parts.append(data)


class OriginTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix='p0-origin-')
        self.addCleanup(self.scratch.cleanup)
        self.config = fixture_config()
        self.engine = origin.OriginEngine(self.config)

    def handle(self, case, *, peer='10.50.0.11', forwarded=None, body=b'{}', sink=None):
        capture = sink or Capture()
        headers = {'content-length': str(len(body))}
        if forwarded is not None:
            headers['x-forwarded-for'] = forwarded
        result = self.engine.handle('POST', f'/cases/{case}/v1/chat/completions?probe=fixture-probe', headers,
                                    io.BytesIO(body), peer, capture.write)
        return result, b''.join(capture.parts)

    def test_known_peer_counts_source_ip_and_ignores_forwarded_header(self):
        result, response = self.handle('normal', forwarded='10.50.0.13')
        self.assertEqual(result.status, 200)
        self.assertIn(b'transfer-encoding: chunked', response.lower())
        snapshot = self.engine.snapshot()
        self.assertEqual(snapshot['cases'][case_key('normal')]['direct_count'], 1)
        self.assertEqual(snapshot['cases'][case_key('normal')]['egress_b_count'], 0)
        self.assertEqual(snapshot['cases'][case_key('normal')]['fully_received_count'], 1)
        self.assertEqual(snapshot['cases'][case_key('normal')]['first_event_emitted_count'], 1)
        self.assertNotIn('10.50.0.11', json.dumps(snapshot))

    def test_unknown_peer_is_refused_without_counting_or_echoing_address(self):
        result, response = self.handle('normal', peer='203.0.113.8')
        self.assertEqual(result.status, 403)
        self.assertNotIn(b'203.0.113.8', response)
        self.assertEqual(self.engine.snapshot()['cases'][case_key('normal')]['request_count'], 0)

    def test_closed_before_headers_records_complete_request_but_no_response(self):
        result, _ = self.handle('pre')
        self.assertTrue(result.close_origin)
        state = self.engine.snapshot()['cases'][case_key('pre')]
        self.assertEqual(state['fully_received_count'], 1)
        self.assertEqual(state['response_headers_emitted_count'], 0)
        self.assertEqual(state['first_event_emitted_count'], 0)
        self.assertEqual(state['origin_close_requested_count'], 1)

    def test_sse_truncation_emits_first_event_without_terminal_marker(self):
        result, response = self.handle('truncated')
        self.assertTrue(result.close_origin)
        self.assertIn(b'data: ', response)
        self.assertNotIn(b'0\r\n\r\n', response)
        state = self.engine.snapshot()['cases'][case_key('truncated')]
        self.assertEqual(state['first_event_emitted_count'], 1)
        self.assertEqual(state['origin_close_requested_count'], 1)

    def test_explicit_rate_limit_has_fixed_retry_after(self):
        result, response = self.handle('rate')
        self.assertEqual(result.status, 429)
        self.assertIn(b'retry-after: 3', response.lower())
        self.assertEqual(self.engine.snapshot()['cases'][case_key('rate')]['request_count'], 1)

    def test_warm_http11_requests_are_each_counted_without_forcing_close(self):
        first, _ = self.handle('normal')
        second, _ = self.handle('normal')
        self.assertFalse(first.close_origin)
        self.assertFalse(second.close_origin)
        state = self.engine.snapshot()['cases'][case_key('normal')]
        self.assertEqual(state['request_count'], 2)
        self.assertEqual(state['direct_count'], 2)

    def test_replay_identifier_is_hashed_and_raw_identifier_never_logged(self):
        path_id = 'probe-private-looking-value'
        self.engine.handle('POST', f'/cases/normal/v1/chat/completions?probe={path_id}',
                           {'content-length': '2'}, io.BytesIO(b'{}'), '10.50.0.12',
                           Capture().write)
        self.engine.handle('POST', f'/cases/normal/v1/chat/completions?probe={path_id}',
                           {'content-length': '2'}, io.BytesIO(b'{}'), '10.50.0.12',
                           Capture().write)
        snapshot = self.engine.snapshot()
        state = snapshot['cases'][case_key('normal')]
        self.assertEqual(state['egress_a_count'], 2)
        self.assertEqual(state['repeated_probe_count'], 1)
        self.assertNotIn(path_id, json.dumps(snapshot))

    def test_short_and_oversize_bodies_are_rejected_before_request_count(self):
        short = self.engine.handle('POST', '/cases/normal/v1/chat/completions?probe=short',
                                   {'content-length': '4'}, io.BytesIO(b'{}'),
                                   '10.50.0.11', Capture().write)
        large = self.engine.handle('POST', '/cases/normal/v1/chat/completions?probe=large',
                                   {'content-length': str(origin.MAX_BODY_BYTES + 1)},
                                   io.BytesIO(b''), '10.50.0.11', Capture().write)
        self.assertEqual(short.status, 400)
        self.assertEqual(large.status, 413)
        self.assertEqual(self.engine.snapshot()['cases'][case_key('normal')]['request_count'], 0)

    def test_unplanned_case_and_unsafe_methods_never_reach_upstream_behavior(self):
        unknown = self.engine.handle('POST', '/cases/unknown/v1/chat/completions',
                                     {'content-length': '2'}, io.BytesIO(b'{}'),
                                     '10.50.0.11', Capture().write)
        wrong_method = self.engine.handle('GET', '/cases/normal/v1/chat/completions',
                                          {}, io.BytesIO(), '10.50.0.11', Capture().write)
        self.assertEqual(unknown.status, 404)
        self.assertEqual(wrong_method.status, 405)

    def test_response_write_failure_is_not_mislabeled_as_peer_cancellation(self):
        sink = Capture()
        sink.fail_after = 1
        result, _ = self.handle('hold', sink=sink)
        self.assertEqual(result.write_failure_observed, 1)
        state = self.engine.snapshot()['cases'][case_key('hold')]
        self.assertEqual(state['write_failure_observed_count'], 1)
        self.assertNotIn('cancelled_count', state)

    def test_plan_limits_and_unknown_actions_are_rejected(self):
        with self.assertRaises(ValueError):
            origin.OriginEngine({'network': self.config['network'], 'plan': {'x': 'run_shell'}})
        with self.assertRaises(ValueError):
            origin.OriginEngine({'network': self.config['network'],
                                 'plan': {str(i): 'normal_sse' for i in range(origin.MAX_CASES + 1)}})

    def test_response_and_snapshot_never_contain_body_header_secret_or_raw_address(self):
        result, response = self.handle('normal', body=b'{"prompt":"VERY-SECRET"}',
                                       forwarded='Bearer SECRET')
        rendered = response + json.dumps(self.engine.snapshot()).encode()
        for secret in (b'VERY-SECRET', b'Bearer SECRET', b'10.50.0.11'):
            self.assertNotIn(secret, rendered)
        self.assertEqual(result.status, 200)

    def test_snapshot_hashes_operator_case_labels(self):
        label = 'accidental-secret-value'
        config = fixture_config()
        config['plan'] = {label: 'normal_json'}
        engine = origin.OriginEngine(config)
        response = Capture()
        engine.handle('POST', f'/cases/{label}/v1/chat/completions?probe=private',
                      {'content-length': '2'}, io.BytesIO(b'{}'), '10.50.0.11', response.write)
        self.assertNotIn(label, json.dumps(engine.snapshot()))

    def test_evidence_snapshot_is_exclusive_private_and_contains_only_aggregate_facts(self):
        self.handle('normal', body=b'{"prompt":"NEVER-WRITE"}', forwarded='secret-header')
        evidence = Path(self.scratch.name) / 'evidence'
        origin._write_snapshot(self.engine, evidence, 'owned-run', 'a' * 64)
        payload = (evidence / 'origin-summary.json').read_text(encoding='utf-8')
        self.assertIn('inputs_lock_sha256', payload)
        self.assertIn('direct_count', payload)
        self.assertNotIn('NEVER-WRITE', payload)
        self.assertNotIn('secret-header', payload)
        with self.assertRaises(ValueError):
            origin._write_snapshot(self.engine, evidence, 'owned-run', 'a' * 64)

    def test_evidence_snapshot_rejects_linked_or_escaping_targets(self):
        evidence = Path(self.scratch.name) / 'evidence'
        target = Path(self.scratch.name) / 'outside'
        target.mkdir()
        evidence.symlink_to(target, target_is_directory=True)
        with self.assertRaises(ValueError):
            origin._write_snapshot(self.engine, evidence, 'owned-run', 'a' * 64)

    def test_http_handler_bounds_slow_client_socket_lifetime(self):
        server_socket, peer_socket = socket.socketpair()
        self.addCleanup(server_socket.close)
        self.addCleanup(peer_socket.close)

        class Server:
            client_timeout_seconds = origin.CLIENT_TIMEOUT_SECONDS

        handler = origin._Handler.__new__(origin._Handler)
        handler.request = server_socket
        handler.server = Server()
        handler.setup()
        self.assertEqual(server_socket.gettimeout(), origin.CLIENT_TIMEOUT_SECONDS)

    def test_managed_origin_run_writes_summary_after_graceful_interrupt(self):
        evidence = Path(self.scratch.name) / 'run-evidence'

        class Server:
            def serve_forever(self, poll_interval):
                raise KeyboardInterrupt

            def server_close(self):
                self.closed = True

        fake = Server()
        origin._serve_and_record(fake, self.engine, evidence, 'owned-run', 'b' * 64)
        self.assertTrue(fake.closed)
        self.assertTrue((evidence / 'origin-summary.json').is_file())


if __name__ == '__main__':
    unittest.main()
