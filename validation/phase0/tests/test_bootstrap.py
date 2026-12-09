"""Synthetic launch-plan tests. Never starts processes or writes phase-0 evidence."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location('phase0_bootstrap', ROOT / 'test_bootstrap.py')
bootstrap = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(bootstrap)


def lock_fixture():
    value = json.loads((ROOT / 'inputs.lock.json').read_text(encoding='utf-8'))
    value['measured']['newapi_source_commit'] = '04dfcbb7128982d78b63a2ecb15f6d20c7305f44'
    value['measured']['newapi_exe_sha256'] = 'a' * 64
    value['measured']['newapi_patch_sha256'] = 'b' * 64
    value['measured']['validation_source_sha256'] = 'c' * 64
    value['measured']['go_version'] = '1.26.10'
    value['measured']['bun_version'] = '1.4.4'
    value['measured']['python_version'] = '3.12.12'
    value['measured']['mihomo_source_commit'] = value['reference']['mihomo_commit']
    value['measured']['mihomo_zip_sha256'] = value['reference']['mihomo_zip_sha256']
    value['measured']['mihomo_exe_sha256'] = 'd' * 64
    value['measured']['recovery_sha256'] = 'e' * 64
    value['measured']['powershell_version'] = '7.5.0'
    value['lab'].update({
        'authorization_id': 'synthetic-auth', 'vm_id': 'synthetic-vm',
        'snapshot_id': 'synthetic-snapshot', 'windows_build': '10.0.26200.1',
        'architecture': 'x64', 'rollback_available': True,
        'dedicated_account': True, 'host_data_mounted': False,
        'public_egress_allowed': False,
    })
    value['lab']['network'].update({
        'cidr': '10.80.0.0/24', 'origin_address': '10.80.0.10',
        'direct_address': '10.80.0.11', 'egress_a_address': '10.80.0.12',
        'egress_b_address': '10.80.0.13', 'ca_sha256': 'f' * 64,
        'firewall_policy_sha256': '1' * 64, 'origin_port': 443,
        'backend_port': 14443, 'proxy_a_port': 18081, 'proxy_b_port': 18082,
    })
    return value


class BootstrapTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='phase0-bootstrap-synthetic-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.lock = self.root / 'inputs.lock.json'
        self.value = lock_fixture()
        self.binary = self.root / 'candidate.exe'
        self.binary.write_bytes(b'synthetic binary, never executable')
        self.private = self.root / 'private'
        self.private.mkdir()
        self.binary = self.private / 'candidate.exe'
        self.binary.write_bytes(b'synthetic binary, never executable')
        self.value['measured']['newapi_exe_sha256'] = hashlib.sha256(self.binary.read_bytes()).hexdigest()
        self.lock.write_text(json.dumps(self.value), encoding='utf-8')
        self.plan_args = {
            'lock_path': self.lock, 'vm_id': 'synthetic-vm',
            'authorized_vm_id': 'synthetic-vm', 'candidate_path': self.binary,
            'private_root': self.private, 'credential_ref': 'vault:ref-001',
            'run_id': 'synthetic-run',
        }

    def test_template_lock_is_blocked_before_launch_plan(self):
        result = bootstrap.prepare_launch(
            lock_path=ROOT / 'inputs.lock.json', vm_id='synthetic-vm',
            authorized_vm_id='synthetic-vm', candidate_path=self.binary,
            private_root=self.private, credential_ref='vault:ref-001', run_id='synthetic-run')
        self.assertEqual(result.status, 'blocked')
        self.assertIsNone(result.launch)

    def test_complete_synthetic_fixture_creates_plan_but_never_spawns(self):
        plan = bootstrap.prepare_launch(**self.plan_args)
        self.assertEqual(plan.status, 'plan_only')
        self.assertEqual(Path(plan.launch.argv[0]), self.binary)
        self.assertNotIn('vault:ref-001', ' '.join(plan.launch.argv))
        self.assertNotIn('vault:ref-001', json.dumps(plan.as_dict()))
        self.assertTrue(plan.launch.stdin_required)

    def test_wrong_vm_and_unset_ack_block(self):
        for vm, ack in [('other-vm', 'synthetic-vm'), ('synthetic-vm', None)]:
            args = dict(self.plan_args, vm_id=vm, authorized_vm_id=ack)
            self.assertEqual(bootstrap.prepare_launch(**args).status, 'blocked')

    def test_lock_vm_or_candidate_digest_mismatch_blocks(self):
        for mutate in (
            lambda v: v['lab'].__setitem__('vm_id', 'different-vm'),
            lambda v: v['measured'].__setitem__('newapi_exe_sha256', '9' * 64),
        ):
            value = lock_fixture()
            mutate(value)
            self.lock.write_text(json.dumps(value), encoding='utf-8')
            self.assertEqual(bootstrap.prepare_launch(**self.plan_args).status, 'blocked')
        self.lock.write_text(json.dumps(lock_fixture()), encoding='utf-8')
        self.binary.write_bytes(b'tampered')
        self.assertEqual(bootstrap.prepare_launch(**self.plan_args).status, 'blocked')

    def test_path_port_credential_ref_and_run_id_are_strict(self):
        outside = self.root / 'outside.exe'
        outside.write_bytes(b'x')
        self.assertEqual(bootstrap.prepare_launch(**dict(self.plan_args, candidate_path=outside)).status, 'blocked')
        for ref in ('', 'secret-value', '../vault', 'vault:ref-001 with-space'):
            self.assertEqual(bootstrap.prepare_launch(**dict(self.plan_args, credential_ref=ref)).status, 'blocked')
        self.assertEqual(bootstrap.prepare_launch(**dict(self.plan_args, run_id='../bad')).status, 'blocked')
        value = lock_fixture()
        value['lab']['network']['backend_port'] = 443
        self.lock.write_text(json.dumps(value), encoding='utf-8')
        self.assertEqual(bootstrap.prepare_launch(**self.plan_args).status, 'blocked')

    def test_existing_run_is_not_reused(self):
        (self.private / 'evidence' / 'synthetic-run').mkdir(parents=True)
        self.assertEqual(bootstrap.prepare_launch(**self.plan_args).status, 'blocked')

    def test_typed_observation_assessment_cannot_pass_on_booleans_alone(self):
        observations = {
            'identity_verified': True, 'unauthorized_setup_rejected': True,
            'instrumentation_valid': True, 'negative_control_valid': True,
        }
        self.assertNotEqual(bootstrap.assess_observations('P0-1', observations), 'pass')
        with self.assertRaises(ValueError):
            bootstrap.assess_observations('P0-1', {'identity_verified': 'yes'})
        with self.assertRaises(ValueError):
            bootstrap.assess_observations('P0-1', {'raw_response': 'UNIT-SECRET'})

    def test_foreign_listener_is_observation_only(self):
        calls = []
        adapter = bootstrap.ObservationAdapter(lambda *args: calls.append(args))
        adapter.record_foreign_listener({'owner': 'foreign', 'port': 14443})
        self.assertEqual(calls, [])

