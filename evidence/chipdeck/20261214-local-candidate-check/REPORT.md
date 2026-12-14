# ChipDeck Local Candidate Check

**Date:** December 14, 2026 (Asia/Shanghai)
**Scope:** Explicitly selected local CLI candidate; read-only identity and help reachability checks. This is a local candidate result, not a public release acceptance.

## Candidate identity

- Redacted selected name: `embit.cmd` (absolute path intentionally omitted)
- Version output: `embit 0.1.0-alpha.1`
- Candidate SHA-256: `1e2177bc5cb8af1245479181c5e97050976990efbbd91d01346814540cd5b4a3`

## Real candidate smoke

The opt-in `real_candidate_read_only_smoke` passed once. It ran exactly these candidate commands:

```text
--version
help --command model.manage
help --command task.status
```

The report contained three passed checks and retained `public_contract_version_unverified`, `supported_actions_unverified`, and `business_actions_disabled`. `configurationReadEnabled` and `configurationWriteEnabled` were both `false`. No business operation was invoked. The exact local candidate path was supplied only to the test process and is not recorded here.

## Related local checks

- `cargo test chipdeck::tests`: 8 passed, 0 failed, 2 ignored. This unit-test result is separate from the opt-in real-candidate smoke above.
- ChipDeck component/API tests: 18 passed.
- Workbench settings tests: 14 passed.
- Locale coverage/parity checks: 51 passed.
- TypeScript typecheck, formatting, Rust formatting, `git diff --check`, and `pnpm build:renderer`: passed.

## Boundaries

The candidate is not authenticated as an official publisher build. The same-version public contract, workspace identity routing, business schema, supported operations, and authoritative operation lookup remain blockers. Business reads and writes stay disabled. No candidate filesystem-access or network trace was collected, so zero file access and zero network access are `unobserved`; this report does not claim either.
