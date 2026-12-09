"""Synthetic egress-counter contract tests; no sockets, routes, or services."""
import importlib.util
import io
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


origin = load_module('phase0_egress_origin', ROOT / 'origin.py')
harness = load_module('phase0_egress_harness', ROOT / 'test_egress.py')


class Capture:
    def __init__(self):
        self.parts = []

    def write(self, value):
        self.parts.append(value)


def config():
    return {
        'network': {
            'origin_address': '10.60.0.10', 'direct_address': '10.60.0.11',
            'egress_a_address': '10.60.0.12', 'egress_b_address': '10.60.0.13',
        },
        'plan': {'direct-case': 'normal_json', 'a-case': 'normal_json', 'b-case': 'normal_json'},
    }


def send(engine, case_id, peer):
    sink = Capture()
    result = engine.handle(
        'POST', f'/cases/{case_id}/v1/chat/completions?probe=synthetic-{case_id}',
        {'content-length': '2'}, io.BytesIO(b'{}'), peer, sink.write,
    )
    return result


class SyntheticEgressTests(unittest.TestCase):
    def setUp(self):
        self.engine = origin.OriginEngine(config())

    def test_direct_and_two_egresses_are_independently_counted(self):
        send(self.engine, 'direct-case', '10.60.0.11')
        send(self.engine, 'a-case', '10.60.0.12')
        send(self.engine, 'b-case', '10.60.0.13')

        result = harness.assert_expected_egresses(self.engine.snapshot(), {
            'direct-case': 'direct', 'a-case': 'egress_a', 'b-case': 'egress_b',
        })

        self.assertEqual(result, {'status': 'synthetic_counts_match', 'gate_evidence': False})

    def test_negative_control_detects_b_channel_misrouted_through_a(self):
        send(self.engine, 'direct-case', '10.60.0.11')
        send(self.engine, 'a-case', '10.60.0.12')
        send(self.engine, 'b-case', '10.60.0.12')

        with self.assertRaisesRegex(AssertionError, 'unexpected egress'):
            harness.assert_expected_egresses(self.engine.snapshot(), {
                'direct-case': 'direct', 'a-case': 'egress_a', 'b-case': 'egress_b',
            })

    def test_unknown_peer_is_not_counted_as_a_valid_negative_control(self):
        send(self.engine, 'direct-case', '10.60.0.11')
        send(self.engine, 'a-case', '10.60.0.12')
        refused = send(self.engine, 'b-case', '203.0.113.7')
        self.assertEqual(refused.status, 403)

        with self.assertRaisesRegex(AssertionError, 'one complete request'):
            harness.assert_expected_egresses(self.engine.snapshot(), {
                'direct-case': 'direct', 'a-case': 'egress_a', 'b-case': 'egress_b',
            })

    def test_instrumentation_only_marker_cannot_be_promoted_to_gate_evidence(self):
        send(self.engine, 'direct-case', '10.60.0.11')
        snapshot = self.engine.snapshot()
        snapshot['evidence_status'] = 'pass'

        with self.assertRaisesRegex(ValueError, 'instrumentation-only'):
            harness.assert_expected_egresses(snapshot, {'direct-case': 'direct'})

    def test_missing_or_extra_cases_fail_closed(self):
        send(self.engine, 'direct-case', '10.60.0.11')
        with self.assertRaisesRegex(AssertionError, 'case set'):
            harness.assert_expected_egresses(self.engine.snapshot(), {'direct-case': 'direct'})

    def test_invalid_expected_role_is_rejected(self):
        with self.assertRaisesRegex(ValueError, 'unknown expected egress'):
            harness.assert_expected_egresses(
                {'evidence_status': 'instrumentation_only', 'cases': {}},
                {'case': 'fallback'},
            )


if __name__ == '__main__':
    unittest.main()
