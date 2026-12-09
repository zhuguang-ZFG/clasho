"""Synthetic schema/writer unit tests, never phase-0 measurement evidence."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('phase0_lab', ROOT / 'lab.py')
lab = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lab)


def complete_fixture():
    """Invented values are confined to unit-test temporary directories."""
    value = json.loads((ROOT / 'inputs.lock.json').read_text(encoding='utf-8'))
    value['measured'] = {
        'newapi_source_commit': lab.PINS['newapi_commit'],
        'mihomo_source_commit': lab.PINS['mihomo_commit'],
        'newapi_exe_sha256': 'a' * 64,
        'newapi_patch_sha256': 'b' * 64,
        'mihomo_zip_sha256': lab.PINS['mihomo_zip_sha256'],
        'mihomo_exe_sha256': 'c' * 64,
        'recovery_sha256': 'd' * 64,
        'validation_source_sha256': 'e' * 64,
        'go_version': '1.26.10',
        'bun_version': '1.4.4',
        'python_version': '3.12.12',
        'powershell_version': '7.5.0',
    }
    value['lab'] = {
        'authorization_id': 'unit-authorization', 'vm_id': 'unit-vm',
        'snapshot_id': 'unit-snapshot', 'windows_build': '10.0.26200.1',
        'architecture': 'x64', 'rollback_available': True,
        'dedicated_account': True, 'host_data_mounted': False,
        'public_egress_allowed': False,
        'network': {
            'cidr': '10.50.0.0/24', 'origin_host': 'relay.clasho.test',
            'origin_address': '10.50.0.10', 'direct_address': '10.50.0.11',
            'egress_a_address': '10.50.0.12', 'egress_b_address': '10.50.0.13',
            'ca_sha256': 'f' * 64, 'firewall_policy_sha256': '1' * 64,
            'origin_port': 443, 'backend_port': 14443,
            'proxy_a_port': 18081, 'proxy_b_port': 18082,
        },
    }
    return value


class LabTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix='p0-schema-unit-')
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)

    def lock(self, value=None):
        path = self.root / 'inputs.lock.json'
        path.write_text(json.dumps(value or complete_fixture()), encoding='utf-8')
        return path

    def test_template_is_incomplete_and_preserves_reference_pins(self):
        value = json.loads((ROOT / 'inputs.lock.json').read_text(encoding='utf-8'))
        errors = lab.readiness(value)
        self.assertTrue(errors)
        self.assertIn('measured.newapi_exe_sha256', {e['path'] for e in errors})
        self.assertIn('lab.authorization_id', {e['path'] for e in errors})
        self.assertEqual(value['reference'], lab.PINS)
        self.assertIsNone(value['measured']['newapi_exe_sha256'])

    def test_complete_synthetic_input_and_exact_pin_drift(self):
        value = complete_fixture()
        self.assertEqual(lab.readiness(value), [])
        value['reference']['newapi_commit'] = '0' * 40
        self.assertIn('reference.newapi_commit', {e['path'] for e in lab.readiness(value)})

    def test_readiness_rejects_nonprivate_or_indistinguishable_egress(self):
        for field, changed in [('cidr', '8.8.8.0/24'),
                               ('egress_b_address', '10.50.0.12'),
                               ('origin_address', 'https://secret@example.com')]:
            value = complete_fixture()
            value['lab']['network'][field] = changed
            self.assertTrue(lab.readiness(value), field)
        value = complete_fixture()
        value['lab']['public_egress_allowed'] = True
        self.assertTrue(lab.readiness(value))

    def test_schema_does_not_echo_unknown_secret_fields(self):
        value = complete_fixture()
        value['lab']['password'] = 'UNIT-SECRET-MUST-NOT-ESCAPE'
        errors = lab.readiness(value)
        self.assertTrue(errors)
        self.assertNotIn('UNIT-SECRET', json.dumps(errors))

    def test_missing_measured_source_and_rollback_are_not_ready(self):
        value = complete_fixture()
        value['measured'].pop('newapi_source_commit')
        value['lab']['rollback_available'] = False
        paths = {e['path'] for e in lab.readiness(value)}
        self.assertIn('measured.newapi_source_commit', paths)
        self.assertIn('lab.rollback_available', paths)

    def test_every_gate_record_binds_exact_lock_and_own_artifact(self):
        lock = self.lock()
        writer = lab.EvidenceWriter(lock, self.root / 'evidence', 'unit-run')
        for gate in lab.GATES:
            artifact = complete_fixture()['measured'][lab.GATE_ARTIFACT[gate]]
            observations = {name: True for name in lab.REQUIRED_BOOL_OBSERVATIONS[gate]}
            observations['instrumentation_valid'] = True
            observations['negative_control_valid'] = True
            path = writer.capture(gate, 'unit-case', 'pass', artifact, observations, 4)
            record = json.loads(path.read_text())
            self.assertEqual(record['inputs_lock_sha256'], lab.sha256_file(lock))
            self.assertEqual(record['artifact_sha256'], artifact)
            self.assertEqual(record['gate'], gate)
        lock.write_text(lock.read_text() + '\n')
        with self.assertRaisesRegex(ValueError, 'lock changed'):
            writer.capture('P0-1', 'later', 'pass', 'a' * 64,
                           {'instrumentation_valid': True, 'identity_verified': True,
                            'unauthorized_setup_rejected': True}, 1)

    def test_pass_needs_complete_lock_correct_artifact_and_observations(self):
        incomplete = json.loads((ROOT / 'inputs.lock.json').read_text(encoding='utf-8'))
        writer = lab.EvidenceWriter(self.lock(incomplete), self.root / 'evidence', 'unit-run')
        with self.assertRaisesRegex(ValueError, 'incomplete'):
            writer.capture('P0-1', 'unit-case', 'pass', 'a' * 64, {}, 0)
        writer = lab.EvidenceWriter(self.lock(), self.root / 'evidence', 'unit-run')
        for artifact, observations in [('9' * 64, {'instrumentation_valid': True}),
                                       ('a' * 64, {}),
                                       ('a' * 64, {'instrumentation_valid': False})]:
            with self.assertRaises(ValueError):
                writer.capture('P0-1', 'unit-case', 'pass', artifact, observations, 1)

    def test_secret_fields_types_paths_and_overwrite_are_rejected(self):
        writer = lab.EvidenceWriter(self.lock(), self.root / 'evidence', 'unit-run')
        for observations in [{'authorization': 'Bearer secret'}, {'request_count': True},
                             {'request_count': -1}, {'request_count': '4'},
                             {'instance_id': 'https://secret@example.com'},
                             {'recovery_status': 'secret'}, {'body': {'nested': 'secret'}}]:
            with self.assertRaises(ValueError):
                writer.capture('P0-1', 'unit-case', 'fail', 'a' * 64, observations, 1)
        for case in ['../escape', '..', 'a/b', 'a\\b', 'x:stream', 'bad name']:
            with self.assertRaises(ValueError):
                writer.capture('P0-1', case, 'blocked', None,
                               {'blocked_reason': 'missing_inputs'}, 0)
        path = writer.capture('P0-1', 'blocked-case', 'blocked', None,
                              {'blocked_reason': 'missing_inputs'}, 0)
        original = path.read_bytes()
        with self.assertRaises(FileExistsError):
            writer.capture('P0-1', 'blocked-case', 'blocked', None,
                           {'blocked_reason': 'missing_inputs'}, 0)
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual(list(path.parent.glob('.case-*.tmp')), [])


if __name__ == '__main__':
    unittest.main()
