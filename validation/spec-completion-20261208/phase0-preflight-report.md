# Phase-0 preparation slice — 2026-12-08

Scope: authoritative `validation/phase0/` only. No product source, network settings, processes, listeners, trust store, VM or existing service configuration was changed by this implementation. No phase-0 runtime acceptance or product gate was claimed.

Implemented:

- `inputs.lock.json`: exact four reference source commits and published Mihomo ZIP digest, separated from null measured source/artifact/patch/toolchain inputs and null VM/snapshot/authorization/private network details. It deliberately remains incomplete.
- `lab.py`: deterministic read-only schema/readiness checks with stable known paths and no supplied-value echo; exact source pins, candidate/patch/recovery/source hashes, tool versions, Windows x64 rollback/account boundary, RFC1918 subnet, distinct direct/A/B addresses, lab CA/firewall hashes and distinct bounded ports.
- `EvidenceWriter`: validates four gate identities and per-gate artifact binding; freezes exact input-lock bytes by SHA-256; incomplete locks permit only blocked records; typed observation allowlist rejects arbitrary objects/text/URLs/paths/secret fields. Complete fsynced JSON publishes through a same-directory exclusive hard link; duplicate cases and link/junction directory traversal are rejected.
- `tests/test_lab.py`: eight synthetic unit tests. Covers incomplete baseline, exact pin drift, actual source/rollback absence, nonprivate/indistinguishable network, no secret echo, all-four lock/artifact binding and changed-lock refusal, pass prerequisites, typed field rejection, path traversal and duplicate evidence preserving original bytes.
- `README.md`: reproduction, actual pending items and explicit diagnostic-vs-acceptance boundary; documents that schema checks do not verify authorizations, physical artifact identities, firewall operation or supplied observation truth.

Validation:

1. Initial test run failed on absent `lab.py`, before implementation.
2. `python -m unittest discover -s validation/phase0/tests -v`: **8 passed**, exit 0. `phase0-preflight-tests.log`. Runtime was installed development Python 3.13; actual experiment input is still unfilled and schema requires planned Python 3.12.
3. `.../python.exe validation/phase0/lab.py`: expected **exit 2**, status `unverified`, all four gates `unverified`, with concrete missing source/artifact/toolchain/VM/network paths. `phase0-readiness.json`.

Limitations: preflight is preparation, not a protected backend build or authenticated live instrumentation. The writer stores caller-supplied typed facts and cannot prove they are measurements; mandatory true fields do not establish a gate pass. No origin, bootstrap, egress, no-replay or recovery fake has been added. Actual `origin.py`, owned-process lifecycle, protected NewAPI patch, VM network recovery implementation, controlled private lab, authorized Windows VM and four measured gate suites remain absent. New assertions await independent review and operator-baseline recognition; no `task_verify` substitute or runtime evidence was generated.

No commits or subagents were created.
