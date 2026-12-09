"""Synthetic origin failure matrix; no listeners, sockets, or network are used."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('phase0_origin_failure_matrix', ROOT / 'origin.py')
origin = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(origin)


class Capture:
    def __init__(self, fail_after=None):
        self.parts = []
        self.fail_after = fail_after

    def write(self, data):
        if self.fail_after is not None and len(self.parts) >= self.fail_after:
            raise BrokenPipeError('synthetic write failure')
        self.parts.append(data)

    @property
    def bytes(self):
        return b''.join(self.parts)


def case_key(case_id):
    return hashlib.sha256(case_id.encode('ascii')).hexdigest()


def make_engine(hold_seconds=0.02):
    return origin.OriginEngine({
        'network': {
            'origin_address': '10.90.0.10',
            'direct_address': '10.90.0.11',
            'egress_a_address': '10.90.0.12',
            'egress_b_address': '10.90.0.13',
        },
        'plan': {
            'pre': 'close_before_headers',
            'truncated': 'sse_then_truncate',
            'rate': 'rate_limit',
            'held': 'hold_sse',
            'normal': 'normal_json',
        },
        'hold_seconds': hold_seconds,
    })


def send(engine, case_id, *, peer='10.90.0.11', target=None, headers=None,
         body=b'{}', sink=None, method='POST'):
    output = sink or Capture()
    request_target = target or f'/cases/{case_id}/v1/chat/completions?probe=probe-{case_id}'
    request_headers = {'content-length': str(len(body))} if headers is None else headers
    result = engine.handle(method, request_target, request_headers, io.BytesIO(body), peer, output.write)
    return result, output.bytes


class OriginFailureMatrixTests(unittest.TestCase):
    def setUp(self):
        self.engine = make_engine()

    def metrics(self, case):
        snapshot = self.engine.snapshot()
        self.assertEqual(snapshot['evidence_status'], 'instrumentation_only')
        return snapshot['cases'][case_key(case)]

    def test_failure_before_headers_is_distinct_from_completed_response(self):
        result, response = send(self.engine, 'pre')

        self.assertEqual(result.status, 0)
        self.assertTrue(result.close_origin)
        self.assertEqual(response, b'')
        observed = self.metrics('pre')
        self.assertEqual(observed['fully_received_count'], 1)
        self.assertEqual(observed['response_headers_emitted_count'], 0)
        self.assertEqual(observed['first_event_emitted_count'], 0)
        self.assertEqual(observed['origin_close_requested_count'], 1)

    def test_first_sse_event_then_truncation_has_no_done_or_zero_chunk(self):
        result, response = send(self.engine, 'truncated')

        self.assertEqual(result.status, 200)
        self.assertTrue(result.close_origin)
        self.assertIn(b'HTTP/1.1 200 OK\r\n', response)
        self.assertIn(b'data: {"id":"controlled"', response)
        self.assertNotIn(b'data: [DONE]', response)
        self.assertNotIn(b'0\r\n\r\n', response)
        observed = self.metrics('truncated')
        self.assertEqual(observed['fully_received_count'], 1)
        self.assertEqual(observed['response_headers_emitted_count'], 1)
        self.assertEqual(observed['first_event_emitted_count'], 1)
        self.assertEqual(observed['origin_close_requested_count'], 1)

    def test_rate_limit_remains_explicit_429_and_has_no_success_event(self):
        result, response = send(self.engine, 'rate')

        self.assertEqual(result.status, 429)
        self.assertFalse(result.close_origin)
        self.assertIn(b'HTTP/1.1 429 Too Many Requests', response)
        self.assertIn(b'retry-after: 3', response.lower())
        self.assertIn(b'"type":"rate_limit_error"', response)
        observed = self.metrics('rate')
        self.assertEqual(observed['request_count'], 1)
        self.assertEqual(observed['fully_received_count'], 1)
        self.assertEqual(observed['response_headers_emitted_count'], 1)
        self.assertEqual(observed['first_event_emitted_count'], 0)

    def test_hold_sse_is_bounded_and_never_claims_completion(self):
        result, response = send(self.engine, 'held')

        self.assertEqual(result.status, 200)
        self.assertFalse(result.close_origin)
        self.assertIn(b'data: {"id":"controlled"', response)
        self.assertIn(b'controlled heartbeat', response)
        self.assertNotIn(b'data: [DONE]', response)
        self.assertNotIn(b'0\r\n\r\n', response)
        observed = self.metrics('held')
        self.assertEqual(observed['response_headers_emitted_count'], 1)
        self.assertEqual(observed['first_event_emitted_count'], 1)
        self.assertEqual(observed['origin_close_requested_count'], 0)

    def test_malformed_route_query_and_content_length_do_not_reach_case_counters(self):
        probes = [
            send(self.engine, 'normal', target='/absolute/cross-host', headers={'content-length': '2'}),
            send(self.engine, 'normal', target='/cases/normal/v1/chat/completions?probe=x&unexpected=y',
                 headers={'content-length': '2'}),
            send(self.engine, 'normal', target='/cases/normal/v1/chat/completions?probe=bad%ZZ',
                 headers={'content-length': '2'}),
            send(self.engine, 'normal', headers={'content-length': '+2'}),
            send(self.engine, 'normal', headers={'content-length': '2', 'transfer-encoding': 'chunked'}),
        ]

        self.assertEqual([result.status for result, _ in probes], [404, 404, 400, 411, 400])
        observed = self.metrics('normal')
        self.assertEqual(observed['request_count'], 0)
        self.assertEqual(observed['fully_received_count'], 0)

    def test_peer_and_body_rejections_are_not_counted_as_upstream_requests(self):
        unknown_peer = send(self.engine, 'normal', peer='203.0.113.77')
        short_body = send(self.engine, 'normal', headers={'content-length': '5'}, body=b'{}')
        oversized = send(self.engine, 'normal', headers={'content-length': str(origin.MAX_BODY_BYTES + 1)})
        unsafe_method = send(self.engine, 'normal', method='PUT')

        self.assertEqual([unknown_peer[0].status, short_body[0].status,
                          oversized[0].status, unsafe_method[0].status], [403, 400, 413, 405])
        rendered = b''.join(response for _, response in (unknown_peer, short_body, oversized, unsafe_method))
        self.assertNotIn(b'203.0.113.77', rendered)
        self.assertEqual(self.metrics('normal')['request_count'], 0)

    def test_snapshot_distinguishes_request_phases_without_claiming_gate_pass(self):
        send(self.engine, 'pre')
        send(self.engine, 'truncated')
        send(self.engine, 'rate')
        send(self.engine, 'normal', sink=Capture(fail_after=1))

        snapshot = self.engine.snapshot()
        self.assertEqual(snapshot['evidence_status'], 'instrumentation_only')
        self.assertEqual(self.metrics('pre')['response_headers_emitted_count'], 0)
        self.assertEqual(self.metrics('truncated')['first_event_emitted_count'], 1)
        self.assertEqual(self.metrics('rate')['first_event_emitted_count'], 0)
        self.assertEqual(self.metrics('normal')['write_failure_observed_count'], 1)
        self.assertNotIn('pass', json.dumps(snapshot).lower())
        self.assertNotIn('10.90.0.11', json.dumps(snapshot))

    def test_configuration_rejects_invalid_or_unbounded_synthetic_inputs(self):
        network = {
            'origin_address': '10.91.0.10', 'direct_address': '10.91.0.11',
            'egress_a_address': '10.91.0.12', 'egress_b_address': '10.91.0.13',
        }
        invalid = [
            {'network': network, 'plan': {'bad/label': 'normal_json'}},
            {'network': network, 'plan': {'x': 'normal_json'}, 'hold_seconds': -1},
            {'network': network, 'plan': {'x': 'normal_json'}, 'hold_seconds': origin.MAX_HOLD_SECONDS + 1},
            {'network': dict(network, egress_b_address='10.91.0.12'), 'plan': {'x': 'normal_json'}},
            {'network': dict(network, origin_address='127.0.0.1'), 'plan': {'x': 'normal_json'}},
            {'network': network, 'plan': {'x': 'normal_json'}, 'unexpected': 'field'},
        ]
        for config in invalid:
            with self.subTest(config=config):
                with self.assertRaises(ValueError):
                    origin.OriginEngine(config)


if __name__ == '__main__':
    unittest.main()
