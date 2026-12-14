# ChipDeck CLI Candidate Check

Product scope and acceptance are owned by [`docs/superpowers/plans/2026-12-06-clasho-chipdeck-config-client.md`](../../../docs/superpowers/plans/2026-12-06-clasho-chipdeck-config-client.md). This code spec records the executable cross-layer contract. The command is a local read-only preflight; it does not enable ChipDeck business operations.

## 1. Scope / Trigger

The settings view starts this check only after an explicit user action on a selected candidate. It establishes candidate integrity, version output, and reachability of two help entries. Help output is not evidence that the described business action exists. Configuration reads and writes remain disabled, and this command must not contact a model endpoint or a remote service.

## 2. Signatures

Rust/Tauri command:

```rust
#[tauri::command]
async fn check_chipdeck_candidate(
    executable_path: String,
) -> Result<ChipDeckCandidateReport, String>
```

TypeScript bridge:

```ts
checkChipDeckCandidate(executablePath: string): Promise<ChipDeckCandidateReport>
```

The command is registered as `check_chipdeck_candidate`; the UI must not invoke it automatically on mount or path selection.

## 3. Contracts

Successful response fields use camelCase:

| Field | Contract |
|---|---|
| `executablePath` | Canonical selected candidate path returned by the backend. UI may display it, but saved evidence uses only a redacted path identifier. |
| `sha256` | 64-character lowercase SHA-256. A packaged bundle digest covers all relative paths and file digests; a direct executable candidate hashes that file. This proves identity/integrity consistency, not publisher authenticity. |
| `version` | Parsed candidate version, or `null` when version output is invalid or does not match the manifest. |
| `checks` | Exactly three unique entries in order: `version`, `model_help`, `task_help`; each has `status` and nullable `exitCode`. |
| `blockers` | String keys from the backend report. Must include origin, public contract version, workspace routing, configuration schema, supported actions, authoritative operation lookup, and `business_actions_disabled` blockers. Failed preflight adds `candidate_checks_failed`. |
| `configurationReadEnabled`, `configurationWriteEnabled` | Literal `false` for every successful response. |

The only child arguments, in order, are:

```text
--version
help --command model.manage
help --command task.status
```

An `.exe` candidate is accepted only under the recognized Embit/ChipDeck executable names. A packaged `.cmd` must match the known shim text after CRLF-to-LF normalization and removal of trailing LF characters; the backend then directly launches package `runtime/node.exe` with `app/bin/embit.mjs` and the fixed arguments, without starting a shell or evaluating arbitrary batch content. The packaged manifest must identify `embit` or `chipdeck`, use schema version 1, include required runtime/entry/shim files, and match the full bundle inventory.

Each command has a 5-second deadline and each stdout/stderr stream is capped at 64 KiB. Bundle inventory is capped at 8,192 files and 512 MiB; a file is capped at 192 MiB and the manifest at 1 MiB. Symlinks, path traversal, reparse escapes, bundle mutation during inspection, and manifest/hash mismatches fail closed. The returned digest is not a signature or source-authentication claim.

## 4. Validation & Error Matrix

| Condition | Result |
|---|---|
| Empty, relative, missing, linked, or otherwise invalid selected path | Reject with `invalid_candidate_path`; do not spawn a process. |
| Unsupported filename or non-exact `.cmd` shim | Reject with `unsupported_candidate`; do not invoke a shell. |
| Missing/invalid manifest, required entry, or manifest schema | Reject with `invalid_candidate_manifest`. |
| Bundle digest mismatch, unsafe bundle path, symlink, or inventory limit exceeded | Reject with `candidate_integrity_failed`. |
| Candidate changes between initial identity check and post-probe recheck | Reject with `candidate_changed`; do not return a successful report. |
| Another check is already active | Reject with `check_busy`. |
| Tauri blocking task cannot be joined | Reject with `check_failed`. |
| Child exits nonzero, reaches deadline, emits invalid UTF-8/output, or exceeds output limit | Record the affected check as `failed`, `timeout`, `invalid_output`, or `output_limit`; include `candidate_checks_failed`. |
| Version text is malformed or conflicts with manifest | Record version check as `invalid_output`; set `version` to `null`. |
| Help command is reachable but describes an unverified business capability | Check may pass as reachability; retain the relevant `unverified` blocker and keep business operations disabled. |

## 5. Good / Base / Bad Cases

- **Good:** A user selects an intact known candidate and clicks Check. All three fixed commands pass within bounds; the report returns version, digest, checks, blockers, and literal-false read/write flags.
- **Base:** A valid bundle has a failing or unparseable help/version check. Return a completed report with the failed check and `candidate_checks_failed`; preserve business blockers and false read/write flags.
- **Bad:** A candidate is replaced during probing, a manifest path escapes the bundle, a shim contains extra commands, or a child exceeds limits. Reject or fail that check; never execute an arbitrary shell command and never present a successful identity report for a changed candidate.

## 6. Tests Required

Rust tests in `src-tauri/src/chipdeck.rs` must assert:

- only exact known shims pass; fixed argv contains no workspace, data-root, configuration, credential, or business-action arguments;
- path traversal, symlink escape, manifest mismatch, omitted imports, and candidate replacement cannot produce a trusted report;
- process timeout, nonzero exit, invalid encoding, output overflow, and Windows descendant cleanup map to bounded failures;
- base blockers always contain `public_contract_version_unverified` and `supported_actions_unverified`;
- the opt-in real-candidate smoke runs exactly three checks, returns a 64-character digest, keeps both capability flags false, and retains both blockers.

TypeScript tests in `tests/lib/chipdeck.test.ts` must reject malformed reports, unknown statuses/commands, duplicate or missing checks, non-64-character hashes, and any read/write flag other than `false`; locale assertions must cover every blocker in all supported locales. Component tests in `tests/components/ChipDeckSettings.test.tsx` must prove blockers are visible, the command runs only on explicit click, stale responses cannot overwrite a newer selection, and a rejected picker preserves the current valid report.

The real-candidate smoke is opt-in through `CLASHO_CHIPDECK_TEST_CANDIDATE`, must use a selected local candidate and must never invoke business commands. Fixture tests do not substitute for that smoke. Neither one proves zero file access or zero network traffic without an instrumented trace.

## 7. Wrong vs Correct

**Wrong:** A help screen mentions `model.manage`, so the settings view enables configuration listing and treats the command as product-verified.

**Correct:** The view reports only that `help --command model.manage` was reachable, displays `supported_actions_unverified`, and leaves configuration read/write disabled until a separately versioned public contract and its local acceptance suite exist.

**Wrong:** Execute a selected `.cmd` through `cmd.exe` and append arguments parsed from user-controlled content.

**Correct:** Accept only the exact known shim bytes, resolve its packaged Node runtime and entrypoint, and launch the three fixed argument vectors directly without a shell.
