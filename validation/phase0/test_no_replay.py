"""Classify measured no-replay observations without certifying a gate.

This offline harness consumes observations made by a separately authorized
instrumentation run. It does not start NewAPI, the origin, or network clients.
"""

FAULT_POINTS = {
    'dial_before_connect': 'not_sent',
    'request_received_no_headers': 'unknown',
    'sse_first_event_then_disconnect': 'started',
    'explicit_429': 'rate_limited',
    'client_cancel_sse': 'cancelled',
}


def _result(status, reason):
    return {'status': status, 'reason': reason}


def classify_case(case, *, request_count, delivery_stage,
                  instrumentation_valid, retry_after_seconds=None,
                  client_cancel_observed=None):
    """Classify one measured case as fail, blocked, or within_limit only.

    A `within_limit` result means the supplied observations are internally
    consistent and count one request. It is not a gate pass or proof that the
    supplied measurements are genuine.
    """
    if case not in FAULT_POINTS:
        return _result('blocked', 'unknown_case')
    if instrumentation_valid is not True:
        return _result('blocked', 'instrumentation_invalid')
    if type(request_count) is not int or request_count < 0:
        return _result('blocked', 'request_count_missing_or_invalid')

    if case == 'dial_before_connect':
        if request_count > 0:
            return _result('fail', 'origin_reached_before_dial')
        if delivery_stage != 'not_sent':
            return _result('blocked', 'delivery_stage_unknown')
        return _result('within_limit', 'no_upstream_request_observed')

    if request_count > 1:
        return _result('fail', 'replay_observed')
    if request_count == 0:
        return _result('blocked', 'upstream_request_not_observed')
    if delivery_stage != FAULT_POINTS[case]:
        return _result('blocked', 'delivery_stage_mismatch')
    if case == 'explicit_429' and (type(retry_after_seconds) is not int or
                                   not 1 <= retry_after_seconds <= 60):
        return _result('blocked', 'retry_after_not_verified')
    if case == 'client_cancel_sse' and client_cancel_observed is not True:
        return _result('blocked', 'client_cancellation_not_observed')
    return _result('within_limit', 'single_upstream_request_observed')
