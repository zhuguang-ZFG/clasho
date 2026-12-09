"""Synthetic no-replay classification tests; never certify the upstream transport."""
import importlib.util
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('phase0_no_replay', ROOT / 'test_no_replay.py')
no_replay = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(no_replay)


class NoReplayTests(unittest.TestCase):
    def test_all_planned_fault_points_are_registered(self):
        self.assertEqual(set(no_replay.FAULT_POINTS), {
            'dial_before_connect', 'request_received_no_headers',
            'sse_first_event_then_disconnect', 'explicit_429', 'client_cancel_sse',
        })

    def test_duplicate_upstream_request_is_a_failure(self):
        result = no_replay.classify_case(
            'request_received_no_headers', request_count=2,
            delivery_stage='unknown', instrumentation_valid=True,
        )

        self.assertEqual(result['status'], 'fail')
        self.assertEqual(result['reason'], 'replay_observed')

    def test_missing_count_or_instrumentation_is_blocked(self):
        missing = no_replay.classify_case(
            'explicit_429', request_count=None, delivery_stage='rate_limited',
            instrumentation_valid=True,
        )
        uninstrumented = no_replay.classify_case(
            'explicit_429', request_count=1, delivery_stage='rate_limited',
            instrumentation_valid=False,
        )

        self.assertEqual(missing['status'], 'blocked')
        self.assertEqual(uninstrumented['status'], 'blocked')

    def test_single_request_is_only_within_limit_not_a_gate_pass(self):
        result = no_replay.classify_case(
            'sse_first_event_then_disconnect', request_count=1,
            delivery_stage='started', instrumentation_valid=True,
        )

        self.assertEqual(result['status'], 'within_limit')
        self.assertNotIn('pass', result['status'])

    def test_case_specific_delivery_stage_must_match(self):
        result = no_replay.classify_case(
            'client_cancel_sse', request_count=1,
            delivery_stage='unknown', instrumentation_valid=True,
        )

        self.assertEqual(result['status'], 'blocked')

    def test_dial_failure_must_not_reach_origin(self):
        result = no_replay.classify_case(
            'dial_before_connect', request_count=1,
            delivery_stage='not_sent', instrumentation_valid=True,
        )

        self.assertEqual(result['status'], 'fail')
        self.assertEqual(result['reason'], 'origin_reached_before_dial')

    def test_429_needs_a_verified_retry_after_value(self):
        missing = no_replay.classify_case(
            'explicit_429', request_count=1, delivery_stage='rate_limited',
            instrumentation_valid=True,
        )
        verified = no_replay.classify_case(
            'explicit_429', request_count=1, delivery_stage='rate_limited',
            instrumentation_valid=True, retry_after_seconds=3,
        )

        self.assertEqual(missing['status'], 'blocked')
        self.assertEqual(verified['status'], 'within_limit')

    def test_client_cancel_requires_an_independent_client_observation(self):
        missing = no_replay.classify_case(
            'client_cancel_sse', request_count=1, delivery_stage='cancelled',
            instrumentation_valid=True,
        )
        observed = no_replay.classify_case(
            'client_cancel_sse', request_count=1, delivery_stage='cancelled',
            instrumentation_valid=True, client_cancel_observed=True,
        )

        self.assertEqual(missing['status'], 'blocked')
        self.assertEqual(observed['status'], 'within_limit')


if __name__ == '__main__':
    unittest.main()
