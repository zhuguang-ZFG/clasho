# Managed NewAPI patch review — round 2

2026-12-08. Read-only follow-up on the stable candidate and updated patch/report. Candidate checkout: `<temp>/clasho-newapi-fixed-clone`; report: `validation/spec-completion-20261208/newapi-patch-report.md`; candidate patch: `validation/phase0/patches/newapi-managed.patch`. No changes were made to either source tree. Parent reports tests/vet completed; this review did not run them or start NewAPI.

## Exact-base patch check

Candidate `git rev-parse HEAD` is exactly `04dfcbb7128982d78b63a2ecb15f6d20c7305f44`. I created a temporary detached Git worktree at that object, applied the checked-in patch with `git apply --check`, applied it, compared the resulting changed/untracked source file set and diff stat with the reviewed candidate, then ran `git apply --reverse --check`. All succeeded. Temporary worktree was removed. The resulting file set matches the candidate, including three new test files and `managed_bootstrap.go`/`common/managed_mode.go`.

This validates that the submitted patch applies cleanly and represents the current candidate source against its pin. It does not independently reproduce the report's Python generator, inspect a production package or verify a runtime artifact SHA; none is claimed as built.

## Report/source reconciliation

- The report says the socket is bound before database initialization and is not served until setup succeeds; this matches `main.go`.
- `controller/setup.go` wording now correctly says before the listener starts serving requests, resolving the prior comment mismatch.
- Test command matches the new test names and scopes. Source contains five matching main tests, four matching controller tests and one matching model test; the report's package counts and described scenarios reconcile. `go vet`, whitespace check and reverse patch-check are reported as passed, while no NewAPI executable was built or run.
- It accurately records the early unrelated/full package run failure, later focused run, and does not promote the failure to a pass.
- It explicitly limits the result: no P0-1 gate pass, VM ACL/process-identity/client TLS trust/port-conflict/transaction-interruption/cross-process proof, and no complete NewAPI transport no-replay proof. In particular it calls out Go `net/http` retry behavior for later instrumented testing.

## Source scope recheck

No material change since round 1 beyond the clarified comment/report. Setup remains a no-route pre-serve initializer; the anonymous managed setup handler rejects before parsing or DB access; the bounded pipe and strict envelope remain unchanged; TLS paths stay under the named private directory; setup mutations remain one transaction with verify-only existing-root recovery; retry policy remains runtime-clamped without updating the persisted option. No new listener or plaintext fallback appeared.

No P1/P2 source or patch-integrity finding. The report is suitably scoped to code-level preparation and targeted Go checks. Future P0 evidence must still exercise the fixed executable and surrounding launcher/client under the authorized isolated VM, particularly Windows pipe inheritance and ACLs, certificate pinning, bind collision, interrupted startup and observed request replay behavior.
