# P0-1 launch-plan harness report

## Result

Added a synthetic-only launch-plan validator in `validation/phase0/test_bootstrap.py` and eight tests in `validation/phase0/tests/test_bootstrap.py`. The module does not execute a child process, open a socket, contact a VM, or create evidence. It checks complete `inputs.lock.json` readiness, explicit VM ID agreement, a candidate binary hash matching the lock, candidate placement under the supplied private root, a fresh run ID, a valid opaque credential reference, and readiness-validated port values. It returns a plan-only object; credential references are excluded from argv, printable output, and the dataclass representation. Typed observations always assess as `blocked`; booleans cannot yield a gate pass. Foreign-listener observations are read-only.

## Local verification

- `python -m unittest discover -s validation/phase0/tests -v`: **33 tests passed**.
- `python -m py_compile validation/phase0/test_bootstrap.py validation/phase0/tests/test_bootstrap.py`: passed.
- `git diff --check` scoped to the two new source/test files: no whitespace errors; Git emitted only its configured LF-to-CRLF notices.
- Tests use temporary synthetic fixtures. They do not write `evidence/phase0/` and do not run a candidate.

## Gate status and limits

The repository lock still has null measured candidate hash and null VM authorization, so the real local lock is correctly rejected before producing a launch plan. A plan from synthetic data is not runtime validation and cannot pass P0-1. VM execution, candidate process identity, listener ownership, recovery after interruption, wrong-credential behavior, database preservation, and controlled negative-listener tests remain unverified and require the explicitly authorized, rollback-capable private VM. No evidence was created and no gate status was changed.

The implementation is a preparatory guard only; it deliberately does not provide a process runner. This avoids introducing an unreviewed execution path before a concrete VM execution adapter and its failure/cleanup semantics are specified.
