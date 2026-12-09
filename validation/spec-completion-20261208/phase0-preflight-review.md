# Phase-0 preparation review — 2026-12-08

Read-only review of root `validation/phase0/{inputs.lock.json,lab.py,tests/test_lab.py,README.md}` against the authoritative phase-0 implementation plan. Scope is input preflight and redacted record storage only. No product changes, builds/tests, processes, network operations, system settings or subagents were invoked by this review. Parent reports eight synthetic unit tests passing and owns rerunning them.

## Findings

No material defect found in the scoped preparation slice. It does not implement or evaluate a phase-0 gate, and does not claim to.

## Pins and readiness

- All four reference commits and the Mihomo ZIP SHA-256 match the plan exactly. Measured NewAPI/Mihomo source commits and measured ZIP digest must match those references; executable, patch, recovery and validation-source hashes remain separate fields.
- Go 1.26.10, Bun 1.4.4 and Python 3.12 match the current plan's tool baseline. Windows x64, dedicated account, available rollback, no host-data mount and no public egress are explicit typed requirements.
- The checked-in template leaves measured identities/hashes/tool versions and lab authorization/VM/rollback/private-network values unset. By inspection it necessarily produces errors, `unverified` and exit 2. Complete synthetic format validation yields only `ready_for_measurement`; the CLI always emits all four gates as `unverified`.
- Unknown object fields reject readiness without echoing field names or supplied values; errors consist of known schema paths and stable codes. Bad types, missing fields, public subnet/address, indistinguishable origin/direct/A/B addresses, duplicate/invalid ports and unsafe lab booleans cannot silently produce readiness.
- Source code imports no subprocess/socket/HTTP/system-configuration API and performs only argument parsing, local file/hash/JSON/schema handling and requested record writes. No implicit backend initialization, listening, certificate trust or proxy/DNS operation is present.

## Evidence privacy and binding

- Observation fields are allowlisted as exact booleans, bounded nonnegative integer counts, restricted opaque IDs or fixed enums. Booleans cannot pass as integer counts. Arbitrary strings, nested objects, unknown fields, URL/path/body/authorization fields and invalid enum values reject with value-free errors.
- Gate, case and run identifiers reject path separators, colons, periods, whitespace and traversal. Observations are copied to JSON only after type checks; the raw input lock, addresses, credentials and arbitrary diagnostics are not embedded in records.
- The writer hashes the raw lock bytes read at initialization and checks that same lock path still hashes identically before each record. Each record contains the digest. Non-blocked records require a complete lock and the correct gate-specific artifact hash: managed NewAPI for P0-1/2/3, recovery candidate for P0-4. The lock digest additionally commits the remaining candidate/environment identity fields.
- Incomplete inputs permit only blocked records; blocked records require a fixed blocked-reason enum and allow absent artifact identity. A non-null blocked artifact must still be a valid hash, though it is not asserted to be measured/passing. Pass records additionally require instrumentation, negative-control and gate-specific typed observations. This is appropriately described as validating supplied storage data, not independently determining that observations are true.
- Opaque IDs remain the caller's redaction responsibility: a syntactically valid secret could fit the restricted identifier grammar. README explicitly acknowledges this limit rather than promising automated secret recognition. The writer is an internal recorder, not a public arbitrary-input publishing interface.

## Paths and overwrite behavior

- The evidence root plus every ancestor is checked for symlinks and Windows junctions both at initialization and before directory creation/write. Case/run values cannot construct alternate paths or Windows streams.
- A same-directory temporary file receives the full JSON, is flushed and fsynced, then is linked to the final path with `os.link`. An existing target, including an existing link, causes exclusive publication to fail; no replace/overwrite fallback is used. The `finally` cleanup removes the temporary pathname. Unsupported hard links fail rather than downgrading to an unsafe write.
- README requires a fresh owned private run directory with no other writers and expressly excludes malicious concurrent directory replacement and sudden-power-loss directory durability. The implementation is consistent with this boundary; this preparation slice is not claiming a hostile shared-directory transaction service.

## Synthetic tests

The eight tests use clearly marked invented values and temporary directories only. They cover incomplete template and exact pins, complete synthetic format acceptance and reference drift, invalid private network/egress isolation, no secret echo, missing source/rollback, per-gate lock/artifact binding, changed lock refusal, incomplete/wrong-artifact/missing-observation pass rejection, typed observation/path refusal and duplicate-record preservation with temporary-file cleanup. They do not write synthetic pass records into `evidence/phase0/`.

CLI exit/result behavior, junction/symlink rejection and lower-level hard-link failure are presently established here by inspection rather than dedicated unit cases. Parent-reported unit success is separate from this review. None of these synthetic checks proves candidate binaries, real authorization, firewall/CA effectiveness, process identity, actual gate instrumentation or Windows recovery.

## Scope conclusion

The README accurately separates preparation-source completion from the still-missing later harness/candidate/VM measurements. Those deferred components are not defects in this narrow slice. No gate is released and managed Pi remains dependent on four real phase-0 passes. The existing operator baseline is not replaced or enlarged by these new synthetic assertions.
