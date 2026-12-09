"""Phase-0 input preflight and redacted case storage; performs no lab operations.

Input validity is not proof of authorization, measured facts, or a gate passing.
This module never starts processes, connects to services, or changes networking.
"""
import argparse
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import tempfile

PINS = {
    'cc_switch_commit': '73ce411e2c987dca21628678e731b947eb91b4b3',
    'magpie_commit': '97651b1b9b77e63ca939e9bfbbbe56a4a4f54ebb',
    'newapi_commit': '04dfcbb7128982d78b63a2ecb15f6d20c7305f44',
    'mihomo_commit': '0455d0d28c4526937380505153e65a843d8612e8',
    'mihomo_zip_sha256': 'f6b855de8722781caea62686f0301f89625fc558d48c1103ffdd98dad7f7f488',
}
GATES = ('P0-1', 'P0-2', 'P0-3', 'P0-4')
GATE_ARTIFACT = {gate: 'newapi_exe_sha256' for gate in GATES[:3]}
GATE_ARTIFACT['P0-4'] = 'recovery_sha256'
HASH = re.compile(r'[0-9a-f]{64}\Z')
ID = re.compile(r'[A-Za-z0-9][A-Za-z0-9_-]{0,95}\Z')
VERSION = re.compile(r'\d+\.\d+\.\d+(?:\.\d+)?\Z')
MEASURED = (
    'newapi_source_commit', 'mihomo_source_commit',
    'newapi_exe_sha256', 'newapi_patch_sha256', 'mihomo_zip_sha256',
    'mihomo_exe_sha256', 'recovery_sha256', 'validation_source_sha256',
    'go_version', 'bun_version', 'python_version', 'powershell_version',
)
LAB = ('authorization_id', 'vm_id', 'snapshot_id', 'windows_build', 'architecture',
       'rollback_available', 'dedicated_account', 'host_data_mounted',
       'public_egress_allowed', 'network')
NETWORK = ('cidr', 'origin_host', 'origin_address', 'direct_address',
           'egress_a_address', 'egress_b_address', 'ca_sha256',
           'firewall_policy_sha256', 'origin_port', 'backend_port',
           'proxy_a_port', 'proxy_b_port')
PRIVATE = tuple(ipaddress.ip_network(value) for value in
                ('10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16'))
REQUIRED_BOOL_OBSERVATIONS = {
    'P0-1': ('identity_verified', 'unauthorized_setup_rejected'),
    'P0-2': ('egresses_distinguishable', 'direct_fallback_absent'),
    'P0-3': ('delivery_phase_observed', 'replay_absent'),
    'P0-4': ('readback_observed', 'connectivity_observed'),
}
BOOL_OBSERVATIONS = {
    'instrumentation_valid', 'negative_control_valid', 'identity_verified',
    'unauthorized_setup_rejected', 'egresses_distinguishable',
    'direct_fallback_absent', 'delivery_phase_observed', 'replay_absent',
    'readback_observed', 'connectivity_observed', 'certificate_rejected',
    'request_fully_received', 'first_event_seen', 'connection_reclaimed',
    'original_credential_valid', 'foreign_process_untouched',
}
COUNT_OBSERVATIONS = {
    'request_count', 'direct_count', 'egress_a_count', 'egress_b_count',
    'primary_count', 'fallback_count', 'administrator_count',
    'credential_disclosure_count', 'conflict_count', 'pending_count',
    'restored_count', 'recovery_elapsed_ms',
}
ID_OBSERVATIONS = {'instance_id', 'channel_id', 'policy_id', 'policy_revision',
                   'request_id', 'owner_id', 'generation_id'}
ENUM_OBSERVATIONS = {
    'recovery_status': {'restored', 'conflict', 'pending'},
    'delivery_status': {'not_sent', 'unknown', 'started', 'completed', 'rate_limited', 'cancelled'},
    'blocked_reason': {'missing_inputs', 'missing_authorization', 'missing_vm',
                       'missing_candidate', 'instrumentation_invalid', 'permission_unavailable'},
}


def matches(pattern, value):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def readiness(value):
    """Return stable errors containing known field paths, never supplied values."""
    errors = []

    def error(path, code='missing_or_invalid'):
        errors.append({'path': path, 'code': code})

    def shape(obj, keys, path):
        if not isinstance(obj, dict):
            error(path)
            return {}
        if set(obj) - set(keys):
            error(path, 'unknown_fields')
        return obj

    value = shape(value, ('schema_version', 'reference', 'measured', 'lab'), '$')
    if type(value.get('schema_version')) is not int or value['schema_version'] != 1:
        error('schema_version')
    reference = shape(value.get('reference'), PINS, 'reference')
    for field, pinned in PINS.items():
        if reference.get(field) != pinned:
            error(f'reference.{field}', 'pin_mismatch')
    measured = shape(value.get('measured'), MEASURED, 'measured')
    for field in MEASURED:
        item = measured.get(field)
        pattern = re.compile(r'[0-9a-f]{40}\Z') if field.endswith('commit') else HASH if field.endswith('sha256') else VERSION
        if not matches(pattern, item):
            error(f'measured.{field}')
    for field, pinned in [('newapi_source_commit', PINS['newapi_commit']),
                          ('mihomo_source_commit', PINS['mihomo_commit'])]:
        if measured.get(field) != pinned:
            error(f'measured.{field}', 'pin_mismatch')
    if measured.get('mihomo_zip_sha256') != PINS['mihomo_zip_sha256']:
        error('measured.mihomo_zip_sha256', 'pin_mismatch')
    for field, expected in [('go_version', '1.26.10'), ('bun_version', '1.4.4')]:
        if measured.get(field) != expected:
            error(f'measured.{field}', 'version_mismatch')
    if not str(measured.get('python_version', '')).startswith('3.12.'):
        error('measured.python_version', 'version_mismatch')
    lab = shape(value.get('lab'), LAB, 'lab')
    for field in ('authorization_id', 'vm_id', 'snapshot_id'):
        if not matches(ID, lab.get(field)):
            error(f'lab.{field}')
    if not matches(VERSION, lab.get('windows_build')):
        error('lab.windows_build')
    for field, expected in [('architecture', 'x64'), ('rollback_available', True),
                            ('dedicated_account', True), ('host_data_mounted', False),
                            ('public_egress_allowed', False)]:
        if type(lab.get(field)) is not type(expected) or lab.get(field) != expected:
            error(f'lab.{field}')
    network = shape(lab.get('network'), NETWORK, 'lab.network')
    if network.get('origin_host') != 'relay.clasho.test':
        error('lab.network.origin_host')
    subnet = None
    try:
        candidate = ipaddress.ip_network(network.get('cidr'), strict=True)
        if not isinstance(candidate, ipaddress.IPv4Network) or not any(candidate.subnet_of(p) for p in PRIVATE):
            raise ValueError('not RFC1918')
        subnet = candidate
    except (TypeError, ValueError):
        error('lab.network.cidr')
    addresses = []
    for field in ('origin_address', 'direct_address', 'egress_a_address', 'egress_b_address'):
        try:
            address = ipaddress.ip_address(network.get(field))
            if subnet is None or address not in subnet or address in (subnet.network_address, subnet.broadcast_address):
                raise ValueError('outside private subnet')
            addresses.append(address)
        except (TypeError, ValueError):
            error(f'lab.network.{field}')
    if len(set(addresses)) != len(addresses):
        error('lab.network', 'indistinguishable_addresses')
    for field in ('ca_sha256', 'firewall_policy_sha256'):
        if not matches(HASH, network.get(field)):
            error(f'lab.network.{field}')
    ports = []
    for field in ('origin_port', 'backend_port', 'proxy_a_port', 'proxy_b_port'):
        port = network.get(field)
        if type(port) is not int or not 1 <= port <= 65535:
            error(f'lab.network.{field}')
        else:
            ports.append(port)
    if len(set(ports)) != len(ports):
        error('lab.network', 'duplicate_ports')
    return errors


def sha256_file(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def validate_observations(observations):
    if not isinstance(observations, dict):
        raise ValueError('observations must be an allowlisted object')
    for field, value in observations.items():
        if field in BOOL_OBSERVATIONS:
            valid = type(value) is bool
        elif field in COUNT_OBSERVATIONS:
            valid = type(value) is int and 0 <= value <= 2**53 - 1
        elif field in ID_OBSERVATIONS:
            valid = matches(ID, value)
        elif field in ENUM_OBSERVATIONS:
            valid = isinstance(value, str) and value in ENUM_OBSERVATIONS[field]
        else:
            raise ValueError('unallowlisted observation field')
        if not valid:
            raise ValueError('invalid typed observation value')


def safe_id(value):
    if not matches(ID, value):
        raise ValueError('invalid opaque identifier')
    return value


def no_links(path):
    for item in (path, *path.parents):
        if item.is_symlink() or item.is_junction():
            raise ValueError('evidence directory must not traverse links')


class EvidenceWriter:
    """Store supplied case facts; never execute or independently certify a gate."""

    def __init__(self, lock_path, evidence_root, run_id):
        self.lock_path = Path(lock_path)
        lock_bytes = self.lock_path.read_bytes()
        self.lock_sha256 = hashlib.sha256(lock_bytes).hexdigest()
        self.lock = json.loads(lock_bytes)
        self.errors = readiness(self.lock)
        self.root = Path(evidence_root).absolute() / safe_id(run_id)
        no_links(self.root)

    def capture(self, gate, case, status, artifact_sha256, observations, elapsed_ms):
        if gate not in GATES or status not in ('pass', 'fail', 'blocked'):
            raise ValueError('invalid gate or status')
        safe_id(case)
        if sha256_file(self.lock_path) != self.lock_sha256:
            raise ValueError('input lock changed during run')
        if type(elapsed_ms) is not int or not 0 <= elapsed_ms <= 2**53 - 1:
            raise ValueError('invalid elapsed_ms')
        validate_observations(observations)
        if status != 'blocked' and self.errors:
            raise ValueError('input lock incomplete; only blocked records allowed')
        if status == 'blocked':
            if 'blocked_reason' not in observations:
                raise ValueError('blocked record requires typed blocked_reason')
            if artifact_sha256 is not None and not matches(HASH, artifact_sha256):
                raise ValueError('invalid artifact hash')
        else:
            expected = self.lock['measured'][GATE_ARTIFACT[gate]]
            if not matches(HASH, artifact_sha256) or artifact_sha256 != expected:
                raise ValueError('gate artifact does not match input lock')
        if status == 'pass':
            required = ('instrumentation_valid', 'negative_control_valid',
                        *REQUIRED_BOOL_OBSERVATIONS[gate])
            if not all(observations.get(field) is True for field in required):
                raise ValueError('pass requires typed measured observations')
        record = {'schema_version': 1, 'gate': gate, 'case': case, 'status': status,
                  'artifact_sha256': artifact_sha256,
                  'inputs_lock_sha256': self.lock_sha256,
                  'observations': observations, 'elapsed_ms': elapsed_ms}
        no_links(self.root)
        self.root.mkdir(parents=True, exist_ok=True)
        target = self.root / f'{gate}-{case}.json'
        # Publish a complete, flushed record through a same-directory hard link.
        # link() refuses existing targets, including symlinks, unlike replace().
        temporary = None
        try:
            with tempfile.NamedTemporaryFile(mode='w', dir=self.root, prefix='.case-',
                                             suffix='.tmp', encoding='utf-8',
                                             newline='\n', delete=False) as stream:
                temporary = Path(stream.name)
                json.dump(record, stream, sort_keys=True, indent=2)
                stream.write('\n')
                stream.flush()
                os.fsync(stream.fileno())
            os.link(temporary, target)
        finally:
            if temporary is not None:
                temporary.unlink(missing_ok=True)
        return target


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--lock', type=Path, default=Path(__file__).with_name('inputs.lock.json'))
    args = parser.parse_args(argv)
    try:
        lock_bytes = args.lock.read_bytes()
        errors = readiness(json.loads(lock_bytes))
    except (OSError, ValueError):
        print(json.dumps({'status': 'unverified', 'errors': [{'path': '$', 'code': 'unreadable_or_invalid_json'}]}))
        return 2
    print(json.dumps({'status': 'unverified' if errors else 'ready_for_measurement',
                      'inputs_lock_sha256': hashlib.sha256(lock_bytes).hexdigest(),
                      'gates': {gate: 'unverified' for gate in GATES}, 'errors': errors},
                     sort_keys=True, indent=2))
    return 2 if errors else 0


if __name__ == '__main__':
    raise SystemExit(main())
