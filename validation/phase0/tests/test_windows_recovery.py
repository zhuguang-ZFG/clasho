"""Offline tests for the recovery decision engine; never modify Windows networking."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / 'network_recovery.ps1'
POWERSHELL = shutil.which('powershell.exe') or shutil.which('powershell')


@unittest.skipUnless(os.name == 'nt' and POWERSHELL, 'Windows PowerShell is required')
class RecoverySelfTests(unittest.TestCase):
    def run_action(self, action, *args):
        completed = subprocess.run(
            [POWERSHELL, '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
             '-File', str(SCRIPT), '-Action', action, *map(str, args)],
            capture_output=True, text=True, timeout=20, check=False,
        )
        return completed

    def test_self_test_runs_offline_compare_and_restore_cases(self):
        completed = self.run_action('self-test')

        self.assertEqual(completed.returncode, 0, completed.stderr)
        result = json.loads(completed.stdout)
        self.assertEqual(result['status'], 'self_test_passed')
        self.assertEqual(result['cases'], 8)
        self.assertFalse(result['network_touched'])

    def test_inspect_rejects_missing_journal_without_creating_it(self):
        with tempfile.TemporaryDirectory(prefix='p0-recovery-test-') as temp:
            journal = Path(temp) / 'state.json'
            completed = self.run_action('inspect', '-StatePath', journal)

            self.assertNotEqual(completed.returncode, 0)
            self.assertFalse(journal.exists())
            self.assertNotIn('pass', completed.stdout.lower())

    def test_inspect_reads_a_valid_journal_without_changing_it(self):
        value = {
            'schema_version': 1,
            'entries': [{
                'kind': 'proxy', 'resource_id': 'ProxyEnable', 'interface_index': 7,
                'owner_pid': 123, 'operation_id': 'test-run', 'original': None,
                'target': 1, 'status': 'prepared',
            }],
        }
        with tempfile.TemporaryDirectory(prefix='p0-recovery-test-') as temp:
            journal = Path(temp) / 'state.json'
            before = json.dumps(value)
            journal.write_text(before, encoding='utf-8')

            completed = self.run_action('inspect', '-StatePath', journal)

            self.assertEqual(completed.returncode, 0, completed.stderr)
            self.assertEqual(json.loads(completed.stdout), value)
            self.assertEqual(journal.read_text(encoding='utf-8'), before)

    def test_inspect_rejects_unknown_resource_and_incomplete_intent(self):
        invalid_entries = [
            {'kind': 'proxy', 'resource_id': 'ArbitraryRegistryPath', 'interface_index': 7,
             'owner_pid': 123, 'operation_id': 'test-run', 'original': None,
             'target': 1, 'status': 'prepared'},
            {'kind': 'route', 'resource_id': 'if:42|0.0.0.0/0', 'interface_index': 42,
             'owner_pid': 123, 'operation_id': 'test-run', 'original': None,
             'target': 'gateway', 'status': 'written'},
            {'kind': 'route', 'resource_id': 'if:42|10.999.0.0/24', 'interface_index': 42,
             'owner_pid': 123, 'operation_id': 'test-run', 'original': None,
             'target': '10.0.0.1', 'status': 'prepared'},
            {'kind': 'proxy', 'resource_id': 'ProxyEnable', 'interface_index': 7,
             'owner_pid': 123, 'operation_id': 'test-run', 'original': 0,
             'target': 2, 'status': 'prepared'},
            {'kind': 'dns', 'resource_id': 'if:42', 'interface_index': 42,
             'owner_pid': 123, 'operation_id': 'test-run', 'original': ['10.0.0.2'],
             'target': ['10.0.0.3'], 'status': 'complete'},
        ]
        for entry in invalid_entries:
            with self.subTest(entry=entry):
                with tempfile.TemporaryDirectory(prefix='p0-recovery-test-') as temp:
                    journal = Path(temp) / 'state.json'
                    journal.write_text(json.dumps({'schema_version': 1, 'entries': [entry]}), encoding='utf-8')
                    completed = self.run_action('inspect', '-StatePath', journal)
                    self.assertNotEqual(completed.returncode, 0)

    def test_inspect_rejects_duplicate_resources_and_unknown_fields(self):
        entry = {
            'kind': 'proxy', 'resource_id': 'ProxyEnable', 'interface_index': 7,
            'owner_pid': 123, 'operation_id': 'test-run', 'original': None,
            'target': 1, 'status': 'prepared',
        }
        journals = [
            {'schema_version': 1, 'entries': [entry, dict(entry, operation_id='other')]},
            {'schema_version': 1, 'entries': [dict(entry, unexpected='value')]},
            {'schema_version': 1, 'entries': [dict(entry, status='written')]},
        ]
        for value in journals:
            with self.subTest(value=value):
                with tempfile.TemporaryDirectory(prefix='p0-recovery-test-') as temp:
                    journal = Path(temp) / 'state.json'
                    journal.write_text(json.dumps(value), encoding='utf-8')
                    completed = self.run_action('inspect', '-StatePath', journal)
                    self.assertNotEqual(completed.returncode, 0)

    def test_inspect_accepts_typed_dns_and_specific_route_intents(self):
        entries = [
            {'kind': 'dns', 'resource_id': 'if:42', 'interface_index': 42,
             'owner_pid': 123, 'operation_id': 'dns-run', 'original': ['192.0.2.53'],
             'target': ['10.50.0.53'], 'status': 'prepared'},
            {'kind': 'route', 'resource_id': 'if:42|10.50.0.0/24', 'interface_index': 42,
             'owner_pid': 123, 'operation_id': 'route-run', 'original': None,
             'target': '10.50.0.1', 'status': 'prepared'},
        ]
        with tempfile.TemporaryDirectory(prefix='p0-recovery-test-') as temp:
            journal = Path(temp) / 'state.json'
            value = {'schema_version': 1, 'entries': entries}
            journal.write_text(json.dumps(value), encoding='utf-8')
            completed = self.run_action('inspect', '-StatePath', journal)

            self.assertEqual(completed.returncode, 0, completed.stderr)
            self.assertEqual(json.loads(completed.stdout), value)

    def test_inspect_rejects_noncanonical_route_and_invalid_proxy_types(self):
        base = {
            'kind': 'route', 'resource_id': 'if:42|10.50.1.0/24', 'interface_index': 42,
            'owner_pid': 123, 'operation_id': 'route-run', 'original': None,
            'target': '10.50.0.1', 'status': 'prepared',
        }
        bad_entries = [
            dict(base, resource_id='if:42|10.50.1.9/24'),
            dict(base, resource_id='if:42|0.0.0.0/1'),
            {'kind': 'proxy', 'resource_id': 'ProxyServer', 'interface_index': 7,
             'owner_pid': 123, 'operation_id': 'proxy-run', 'original': [],
             'target': '127.0.0.1:8080', 'status': 'prepared'},
        ]
        for entry in bad_entries:
            with self.subTest(entry=entry):
                with tempfile.TemporaryDirectory(prefix='p0-recovery-test-') as temp:
                    journal = Path(temp) / 'state.json'
                    journal.write_text(json.dumps({'schema_version': 1, 'entries': [entry]}), encoding='utf-8')
                    completed = self.run_action('inspect', '-StatePath', journal)
                    self.assertNotEqual(completed.returncode, 0)

    def test_live_actions_fail_closed_until_recovery_watchdog_is_ready(self):
        for action in ('apply', 'recover'):
            with self.subTest(action=action):
                completed = self.run_action(action, '-StatePath', 'unused')
                self.assertEqual(completed.returncode, 3)
                self.assertIn('disabled', completed.stderr.lower())

    def test_unknown_action_fails_closed(self):
        completed = self.run_action('modify-host')

        self.assertNotEqual(completed.returncode, 0)
        self.assertIn('action', completed.stderr.lower())


if __name__ == '__main__':
    unittest.main()
