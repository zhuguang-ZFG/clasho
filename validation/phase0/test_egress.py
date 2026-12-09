"""Synthetic P0-2 counter assertions; this harness never configures routing."""
import hashlib


ROLE_FIELDS = {
    'direct': 'direct_count',
    'egress_a': 'egress_a_count',
    'egress_b': 'egress_b_count',
}


def case_key(case_id):
    return hashlib.sha256(case_id.encode('ascii')).hexdigest()


def assert_expected_egresses(snapshot, expected_roles):
    """Check synthetic source observations; never produce gate evidence."""
    if not isinstance(snapshot, dict) or snapshot.get('evidence_status') != 'instrumentation_only':
        raise ValueError('snapshot is not an instrumentation-only origin snapshot')
    cases = snapshot.get('cases')
    if not isinstance(cases, dict) or not expected_roles:
        raise ValueError('expected route cases are required')
    if set(expected_roles.values()) - set(ROLE_FIELDS):
        raise ValueError('unknown expected egress role')
    if set(cases) != {case_key(case) for case in expected_roles}:
        raise AssertionError('observed case set does not match expected case set')

    for case_id, expected_role in expected_roles.items():
        observed = cases[case_key(case_id)]
        if observed.get('request_count') != 1 or observed.get('fully_received_count') != 1:
            raise AssertionError('each synthetic route case must have one complete request')
        for role, field in ROLE_FIELDS.items():
            expected_count = int(role == expected_role)
            if observed.get(field) != expected_count:
                raise AssertionError('synthetic request reached an unexpected egress role')
    return {'status': 'synthetic_counts_match', 'gate_evidence': False}
