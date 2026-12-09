"""Pure, in-memory compare-and-restore model for phase-0 recovery tests.

This module has no operating-system adapter and cannot read or write networking.
Its results describe decisions from supplied observations, never gate evidence.
"""
from copy import deepcopy
from dataclasses import dataclass
import json
import re


_ID = re.compile(r'[A-Za-z0-9][A-Za-z0-9_.:-]{0,127}\Z')
_MISSING = object()
MISSING = _MISSING


class RecoveryContractError(ValueError):
    """Base class for invalid journal operations or observations."""


class DuplicateIntent(RecoveryContractError):
    """An operation or resource already has a journal entry."""


class InvalidObservation(RecoveryContractError):
    """A required observation is missing or is not a safe JSON value."""


class ReadbackMismatch(RecoveryContractError):
    """The observed write value did not equal the durable target intent."""


def _copy_json(value, *, allow_missing=False):
    if value is _MISSING and allow_missing:
        return _MISSING
    try:
        encoded = json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False)
        return json.loads(encoded)
    except (TypeError, ValueError):
        raise InvalidObservation('value must be a finite JSON-compatible value') from None


def _same(left, right):
    """Compare JSON values exactly; Python's True == 1 must not blur CAS."""
    return (type(left) is type(right) and
            json.dumps(left, sort_keys=True, separators=(',', ':'), allow_nan=False) ==
            json.dumps(right, sort_keys=True, separators=(',', ':'), allow_nan=False))


@dataclass
class RecoveryEntry:
    operation_id: str
    resource_id: str
    original: object
    target: object
    owner_id: str
    status: str = 'prepared'

    @property
    def gate_evidence(self):
        return False


@dataclass(frozen=True)
class RecoveryDecision:
    status: str
    should_write: bool
    value_to_write: object = None
    gate_evidence: bool = False


class RecoveryJournal:
    """Small in-memory journal enforcing intent/readback/CAS transitions."""

    def __init__(self):
        self._entries = {}

    def prepare(self, operation_id, resource_id, original, target, owner_id):
        for name, value in (('operation_id', operation_id),
                            ('resource_id', resource_id), ('owner_id', owner_id)):
            if not isinstance(value, str) or not _ID.fullmatch(value):
                raise RecoveryContractError(f'invalid {name}')
        if any(entry.operation_id == operation_id or entry.resource_id == resource_id
               for entry in self._entries.values()):
            raise DuplicateIntent('operation or resource already has an intent')
        original_copy = _copy_json(original, allow_missing=True)
        target_copy = _copy_json(target, allow_missing=True)
        if original_copy is _MISSING or target_copy is _MISSING:
            raise InvalidObservation('intent values must explicitly include null for unset values')
        if _same(original_copy, target_copy):
            raise RecoveryContractError('target must differ from the original value')
        entry = RecoveryEntry(operation_id, resource_id, original_copy, target_copy, owner_id)
        self._entries[operation_id] = entry
        return deepcopy(entry)

    def get(self, operation_id):
        try:
            return deepcopy(self._entries[operation_id])
        except KeyError:
            raise RecoveryContractError('unknown operation') from None

    def acknowledge_write(self, operation_id, observed):
        entry = self._entry(operation_id)
        if entry.status != 'prepared':
            raise RecoveryContractError('write acknowledgement requires prepared intent')
        observed_copy = _copy_json(observed)
        if not _same(observed_copy, entry.target):
            raise ReadbackMismatch('target was not observed; intent remains prepared')
        entry.status = 'applied'
        return deepcopy(entry)

    def recovery_decision(self, operation_id, *, current, permitted):
        entry = self._entry(operation_id)
        if entry.status not in ('prepared', 'applied', 'pending', 'restoring'):
            raise RecoveryContractError('entry is not recoverable in its current state')
        if type(permitted) is not bool:
            raise InvalidObservation('permission observation must be boolean')
        current_copy = _copy_json(current, allow_missing=True)
        if current_copy is _MISSING:
            raise InvalidObservation('current value must be observed, including explicit null')
        if _same(current_copy, entry.original):
            entry.status = 'restored'
            return RecoveryDecision('restored', False)
        if not _same(current_copy, entry.target):
            entry.status = 'conflict'
            return RecoveryDecision('conflict', False)
        if not permitted:
            entry.status = 'pending'
            return RecoveryDecision('pending', False)
        entry.status = 'restoring'
        return RecoveryDecision('restore_required', True, deepcopy(entry.original))

    def acknowledge_restore(self, operation_id, observed):
        entry = self._entry(operation_id)
        if entry.status != 'restoring':
            raise RecoveryContractError('restore readback requires a restore decision')
        observed_copy = _copy_json(observed)
        if _same(observed_copy, entry.original):
            entry.status = 'restored'
            return deepcopy(entry)
        entry.status = 'pending'
        return deepcopy(entry)

    def _entry(self, operation_id):
        try:
            return self._entries[operation_id]
        except KeyError:
            raise RecoveryContractError('unknown operation') from None
