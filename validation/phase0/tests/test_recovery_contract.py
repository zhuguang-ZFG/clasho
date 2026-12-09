"""Synthetic tests for the recovery journal model; no system adapters are used."""
import unittest

from validation.phase0 import recovery_contract


class RecoveryContractTests(unittest.TestCase):
    def setUp(self):
        self.journal = recovery_contract.RecoveryJournal()

    def test_intent_is_prepared_before_any_write_acknowledgement(self):
        entry = self.journal.prepare(
            operation_id='run-1', resource_id='dns:adapter-a',
            original=['10.0.0.1'], target=['10.0.0.2'], owner_id='owner-a',
        )

        self.assertEqual(entry.status, 'prepared')
        self.assertEqual(entry.original, ['10.0.0.1'])
        self.assertEqual(entry.target, ['10.0.0.2'])
        self.assertFalse(entry.gate_evidence)

    def test_write_is_acknowledged_only_after_target_readback(self):
        self.journal.prepare('run-1', 'dns:adapter-a', ['10.0.0.1'], ['10.0.0.2'], 'owner-a')

        with self.assertRaises(recovery_contract.ReadbackMismatch):
            self.journal.acknowledge_write('run-1', ['10.0.0.3'])
        self.assertEqual(self.journal.get('run-1').status, 'prepared')

        entry = self.journal.acknowledge_write('run-1', ['10.0.0.2'])
        self.assertEqual(entry.status, 'applied')

    def test_recovery_of_prepared_entry_handles_crash_after_write(self):
        self.journal.prepare('run-1', 'proxy:ProxyEnable', None, 1, 'owner-a')

        decision = self.journal.recovery_decision('run-1', current=1, permitted=True)

        self.assertEqual(decision.status, 'restore_required')
        self.assertTrue(decision.should_write)
        self.assertIsNone(decision.value_to_write)
        self.assertEqual(self.journal.get('run-1').status, 'restoring')

    def test_recovery_preserves_external_change_as_conflict(self):
        self.journal.prepare('run-1', 'dns:adapter-a', ['10.0.0.1'], ['10.0.0.2'], 'owner-a')
        self.journal.acknowledge_write('run-1', ['10.0.0.2'])

        decision = self.journal.recovery_decision('run-1', current=['10.0.0.9'], permitted=True)

        self.assertEqual(decision.status, 'conflict')
        self.assertFalse(decision.should_write)
        self.assertEqual(self.journal.get('run-1').status, 'conflict')

    def test_permission_failure_stays_pending_without_claiming_restoration(self):
        self.journal.prepare('run-1', 'dns:adapter-a', ['10.0.0.1'], ['10.0.0.2'], 'owner-a')
        self.journal.acknowledge_write('run-1', ['10.0.0.2'])

        decision = self.journal.recovery_decision('run-1', current=['10.0.0.2'], permitted=False)

        self.assertEqual(decision.status, 'pending')
        self.assertFalse(decision.should_write)
        self.assertEqual(self.journal.get('run-1').status, 'pending')

    def test_restore_completes_only_after_original_value_readback(self):
        self.journal.prepare('run-1', 'dns:adapter-a', ['10.0.0.1'], ['10.0.0.2'], 'owner-a')
        self.journal.acknowledge_write('run-1', ['10.0.0.2'])
        self.journal.recovery_decision('run-1', current=['10.0.0.2'], permitted=True)

        entry = self.journal.acknowledge_restore('run-1', ['10.0.0.1'])

        self.assertEqual(entry.status, 'restored')
        self.assertFalse(entry.gate_evidence)

    def test_restore_readback_mismatch_stays_pending(self):
        self.journal.prepare('run-1', 'dns:adapter-a', ['10.0.0.1'], ['10.0.0.2'], 'owner-a')
        self.journal.acknowledge_write('run-1', ['10.0.0.2'])
        self.journal.recovery_decision('run-1', current=['10.0.0.2'], permitted=True)

        entry = self.journal.acknowledge_restore('run-1', ['10.0.0.3'])

        self.assertEqual(entry.status, 'pending')
        self.assertFalse(entry.gate_evidence)

    def test_duplicate_operation_or_resource_is_rejected(self):
        self.journal.prepare('run-1', 'proxy:ProxyEnable', 0, 1, 'owner-a')

        with self.assertRaises(recovery_contract.DuplicateIntent):
            self.journal.prepare('run-1', 'dns:adapter-a', None, ['10.0.0.2'], 'owner-a')
        with self.assertRaises(recovery_contract.DuplicateIntent):
            self.journal.prepare('run-2', 'proxy:ProxyEnable', 0, 1, 'owner-a')

    def test_missing_observation_is_blocked_and_boolean_is_not_integer(self):
        self.journal.prepare('run-1', 'proxy:ProxyEnable', 0, 1, 'owner-a')

        with self.assertRaises(recovery_contract.ReadbackMismatch):
            self.journal.acknowledge_write('run-1', True)
        with self.assertRaises(recovery_contract.InvalidObservation):
            self.journal.recovery_decision('run-1', current=recovery_contract.MISSING, permitted=True)


if __name__ == '__main__':
    unittest.main()
