"""P0-1 launch-plan harness. It never starts a process or certifies a gate."""
from dataclasses import dataclass, field
import hashlib
import json
from pathlib import Path
import re

import importlib.util

_LAB_SPEC = importlib.util.spec_from_file_location('phase0_lab_for_bootstrap', Path(__file__).with_name('lab.py'))
_LAB = importlib.util.module_from_spec(_LAB_SPEC)
_LAB_SPEC.loader.exec_module(_LAB)
readiness = _LAB.readiness
safe_id = _LAB.safe_id

ID = re.compile(r'[A-Za-z0-9][A-Za-z0-9_-]{0,95}\Z')
REF = re.compile(r'(?:vault|secret|credential):[A-Za-z0-9][A-Za-z0-9_.:/-]{0,120}\Z')


@dataclass(frozen=True)
class LaunchSpec:
    argv: tuple
    stdin_required: bool
    candidate_sha256: str
    lock_sha256: str
    vm_id: str
    credential_ref: str = field(repr=False)


@dataclass(frozen=True)
class LaunchPlan:
    status: str
    launch: object = None
    reason: str = 'not_authorized_or_inputs_incomplete'

    def as_dict(self):
        # Credential references are intentionally excluded from printable output.
        return {'status': self.status, 'reason': self.reason,
                'candidate_sha256': self.launch.candidate_sha256 if self.launch else None,
                'lock_sha256': self.launch.lock_sha256 if self.launch else None,
                'vm_id': self.launch.vm_id if self.launch else None}


class ObservationAdapter:
    """Read-only observation hook; foreign process state is never acted upon."""
    def __init__(self, observer=None):
        self._observer = observer

    def record_foreign_listener(self, observation):
        if not isinstance(observation, dict) or observation.get('owner') != 'foreign':
            raise ValueError('invalid foreign-listener observation')
        # Deliberately do not invoke a runner, send credentials, or terminate a PID.
        return {'observed': True, 'action': 'none'}


def prepare_launch(*, lock_path, vm_id, authorized_vm_id, candidate_path,
                   private_root, credential_ref, run_id):
    """Validate a future VM launch plan; no process, socket or evidence is created."""
    try:
        lock_path = Path(lock_path).resolve(strict=True)
        raw = lock_path.read_bytes()
        lock = json.loads(raw)
        if readiness(lock):
            return LaunchPlan('blocked')
        if not isinstance(vm_id, str) or vm_id != authorized_vm_id or vm_id != lock['lab']['vm_id']:
            return LaunchPlan('blocked')
        if not isinstance(credential_ref, str) or not REF.fullmatch(credential_ref):
            return LaunchPlan('blocked')
        run_id = safe_id(run_id)
        root_input = Path(private_root)
        if root_input.is_symlink():
            return LaunchPlan('blocked')
        root = root_input.resolve(strict=True)
        if not root.is_dir() or root.is_symlink():
            return LaunchPlan('blocked')
        evidence = root / 'evidence' / run_id
        if evidence.exists() or evidence.is_symlink():
            return LaunchPlan('blocked')
        candidate_input = Path(candidate_path)
        if candidate_input.is_symlink():
            return LaunchPlan('blocked')
        candidate = candidate_input.resolve(strict=True)
        if not candidate.is_file():
            return LaunchPlan('blocked')
        candidate_hash = hashlib.sha256(candidate.read_bytes()).hexdigest()
        if candidate_hash != lock['measured']['newapi_exe_sha256']:
            return LaunchPlan('blocked')
        # Candidate must be inside this private run root, never a host/global binary.
        try:
            candidate.relative_to(root)
        except ValueError:
            return LaunchPlan('blocked')
        return LaunchPlan('plan_only', LaunchSpec(
            argv=(str(candidate), '--managed-stdin'), stdin_required=True,
            candidate_sha256=candidate_hash,
            lock_sha256=hashlib.sha256(raw).hexdigest(), vm_id=vm_id,
            credential_ref=credential_ref), 'validated_plan_only')
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError):
        return LaunchPlan('blocked')


def assess_observations(gate, observations):
    """Typed observations alone are insufficient; runtime evidence remains blocked."""
    if gate not in ('P0-1', 'P0-2', 'P0-3', 'P0-4'):
        raise ValueError('invalid gate')
    _LAB.validate_observations(observations)
    return 'blocked'
