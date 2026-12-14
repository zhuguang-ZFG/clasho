# PI-PREVIEW Partial Run: Local Pi 1.10.0 Gateway, Tool, Failure, and Restore Smokes

**Status:** Both recorded local Pi 1.10.0 cases pass. The overall `PI-PREVIEW` gate remains `unverified`.

## Candidate and environment

- `gateId`: `PI-PREVIEW`
- `caseId`: `pi110_local_text_gateway_evidence`
- Run date: 2026-12-14 (Asia/Shanghai)
- Pi candidate: `@earendil-works/pi-coding-agent` 1.10.0, selected launcher `…/.pi/agent/bin/pi.cmd`
- Pi launcher SHA-256: `c56ef3cdd441b3c00d49e6e36d4a163bbcc715bf32e4de3473ece96efd232c4b`
- Pi launcher implementation SHA-256: `249be6707a99f8783dc686eaa4bdca2c59ed51760cd50b99ed576f851109376e`
- Pi package manifest SHA-256: `ab92bd8e2927d7e19cae49ab1193430cf8482f924b08aa6f2b670f9d79bfdd7f`
- Pi CLI entry (`dist/bundle/cli.js`) SHA-256: `e79626f2dd6f94aa45d30f3fa63cd84319a6eefcd150b353cfaf274366926774`
- Node runtime SHA-256: `63c259c81e5d472b5f11c8d506070130cb04a1ecf84b80377a34ed6ec9048088`
- Convia base commit: `036852e80c6fd0675f6e9b25aa641e78b9d1e17b`; working tree had uncommitted changes, so this is not claimed as the complete candidate identity.
- `src-tauri/Cargo.lock` SHA-256: `ef3e50bb7b261e5f6bb992e0a3aa397b6e9904ad9d3464691a6ec91c44c11f86`
- Text-smoke `src-tauri/src/agent_gateway.rs` SHA-256: `62183b6409268b10b1fbf593856830e0ce89bcefdbbaf164ade3854161f743ae`
- Test executable SHA-256: `98129d4dc5c0d7c024cc35ede4a8d3d5c428289f1f9d6a598791ab45292e55cf`
- Tool-smoke test executable SHA-256: `617f9e15da52bdb2b8f4ebc88ab87b113ec1fb039092aefd6a462af0f65c9b8`
- OS: `Microsoft Windows NT 10.0.26300.0`. This headless Rust integration test did not use WebView2.
- Pi data directory, profile, models/settings files, and evidence root were newly created under an OS temporary directory and removed by the test's temporary-directory guard. The child environment was cleared and `PI_CODING_AGENT_DIR`, `HOME`, `USERPROFILE`, `APPDATA`, and `LOCALAPPDATA` were redirected to temporary paths. The generated `models.json` contained `$CLASHO_CALLER_KEY`, not the key value; the caller key was passed only in the Pi child environment.
- AgentGateway and the fake upstream listened on loopback. No external model/backend was configured. No filesystem/network trace was collected, so this run does not claim a traced zero-access boundary.

## Case result

| Field | Value |
|---|---|
| Expected | Pi 1.10.0 sends one `clasho/clasho-chat` text request through the local gateway; receives `LOCAL_PI_SMOKE_OK`; the generated gateway request ID joins exactly one persisted intent row and one forwarded row; attempt count is 1. |
| Observed | Test passed. Pi stdout contained `LOCAL_PI_SMOKE_OK`; fake upstream count was 1; captured model was `clasho-chat`; the same request ID matched one `intent` row and one `forwarded` row with `attemptCount=1`, `requestedModel=clasho-chat`, and `profileId=default`. |
| Result | `pass` for this case only. |
| Evidence reference | `src-tauri/src/agent_gateway.rs::agent_gateway::tests::installed_pi_cli_110_routes_through_local_gateway`; command below. |

```powershell
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib agent_gateway::tests::installed_pi_cli_110_routes_through_local_gateway -- --ignored --exact --nocapture
```

Observed result: 1 passed, 0 failed, 0 ignored; 1.03 seconds. The selected candidate was supplied only to this test process through `CLASHO_PI_CLI`.

### Safe read-tool round trip

| Field | Value |
|---|---|
| Expected | Pi invokes only its built-in `read` tool on a synthetic file in the test's temporary directory; the tool result returns to the loopback fake upstream in a second request; the final response is `LOCAL_PI_TOOL_RESULT_OK`; each gateway request ID joins exactly one intent row and one forwarded row. |
| Observed | Passed. Pi read the synthetic fixture, sent its tool result in the second request, and returned the expected final response. The loopback upstream received exactly two requests with distinct request IDs; both IDs matched one intent and one forwarded evidence row. Only `read` was enabled; shell, network, edit, and write tools were not enabled. |
| Result | `pass` for this case only. |
| Evidence reference | `src-tauri/src/agent_gateway.rs::agent_gateway::tests::installed_pi_cli_110_executes_safe_read_tool_through_local_gateway`; command below. |

```powershell
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib agent_gateway::tests::installed_pi_cli_110_executes_safe_read_tool_through_local_gateway -- --ignored --exact --nocapture
```

Observed result: 1 passed, 0 failed, 0 ignored; 0.93 seconds. The Pi executable was supplied only to this test process through `CLASHO_PI_CLI`. The tool-smoke source SHA-256 for `src-tauri/src/agent_gateway.rs` was `7d6d451687c7c743f28c519f80d35419fac43553abc160a73403f81518d97057`.

### Synthetic 429 no-retry case

| Field | Value |
|---|---|
| Expected | Real Pi 1.10.0 sends one request through the product gateway; the loopback fake upstream returns a synthetic HTTP 429; Pi does not retry; the route is restored after the run. |
| Observed | Passed. The fake upstream received exactly one request. Its request ID joined one intent row and one `upstream_error` row; terminal evidence recorded `httpStatus=429`, `attemptCount=1`, and `requestedModel=clasho-chat`. Takeover state was `None` after cleanup. |
| Result | `pass` for this case only. |
| Evidence reference | `src-tauri/src/agent_gateway.rs::agent_gateway::tests::installed_pi_cli_110_does_not_retry_local_rate_limit`. |

The test used synthetic temporary configuration and a loopback fake upstream. The Pi candidate is the same 1.10.0 launcher identified above; the test received its path through `CLASHO_PI_CLI`. Command:

```powershell
$env:CLASHO_PI_CLI = Join-Path $env:USERPROFILE ".pi/agent/bin/pi.cmd"
cargo test --manifest-path src-tauri/Cargo.toml --offline installed_pi_cli_110_does_not_retry_local_rate_limit -- --ignored --nocapture
```

Observed result: 1 passed. This demonstrates the local 429 no-retry case; it does not cover the remaining injected failure and cancellation matrix.

### Product takeover and route restoration case

| Field | Value |
|---|---|
| Expected | Exercise the product `preview → apply → prepare_launch` path with a generation-bound caller grant, send one request through the managed route, restore the source route, and prove traffic returns to the source route without further managed-route traffic. |
| Observed | Passed. The source route received one request before takeover; the managed generation received one request; after restore, the source route had received two requests total and the managed upstream remained at one. The managed request ID joined its intent and `forwarded` evidence rows. Source `models.json` and `settings.json` bytes were restored exactly; takeover state returned to `None`. |
| Result | `pass` for this backend/session case only. |
| Evidence reference | `src-tauri/src/agent_gateway.rs::agent_gateway::tests::installed_pi_cli_110_uses_managed_takeover_and_restores_source_route`. |

The case used temporary synthetic configuration and loopback fake upstreams; the generation-bound caller grant was passed only to the managed Pi child. It did not exercise desktop UI controls. Command:

```powershell
$env:CLASHO_PI_CLI = Join-Path $env:USERPROFILE ".pi/agent/bin/pi.cmd"
cargo test --manifest-path src-tauri/Cargo.toml --offline installed_pi_cli_110_uses_managed_takeover_and_restores_source_route -- --ignored --nocapture
```

Observed result: 1 passed. The `agent_gateway.rs` source SHA-256 for these follow-up cases was `EB0CD81549D38962B3B608F1AEC163C88BE50A7AAB3C252727E040DF483BA414`.

## Related local regressions

- `cargo test --offline --manifest-path src-tauri/Cargo.toml --lib agent_gateway::tests`: 25 passed, 0 failed, 2 ignored. Covers loopback authorization/rejection, forwarding count, timeout/error semantics, cancellation evidence, and request-ID association. The ignored cases are the explicit real-Pi text and safe-read-tool smokes recorded above.
- `cargo test --offline --manifest-path src-tauri/Cargo.toml --lib pi_takeover::tests`: 29 passed, 0 failed, 0 ignored. Covers isolated preview/apply/restore state, source-change and provider conflicts, generation integrity, concurrency, and recovery behavior.
- `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`: passed.

## Remaining gate cases

| Case | Expected | Observed | Result |
|---|---|---|---|
| Pi through product takeover and restore UI | Explicit operation updates only the managed provider/default, launches the new session, then restores the original route. | Real Pi 1.10.0 exercised the product preview/apply/prepare_launch/restore backend path and restored source bytes; desktop UI interaction remains untested. | `unverified` for the UI case |
| Real-Pi injected failure/cancel matrix | Pre-send failure forwards zero times; post-send uncertainty is not retried; cancellation is propagated and resources are reclaimed. | The synthetic 429 case passed with one upstream request and `attemptCount=1`; disconnects before and after the first event also passed. Pre-connect failure and client cancellation remain open for real Pi. | `unverified` for the full matrix |
| Real desktop interaction | Agent details, takeover, cancellation, recovery, tray, keyboard, and 125%/150% scale operate in the Windows desktop build. | Not exercised by the headless Rust integration test. | `unverified` |
| Locked Pi 1.8.0 baseline | Repeat the required cases on the originally locked candidate. | This machine's tested candidate is 1.10.0; prior local inventory found no 1.8.0 install. | `unverified` for 1.8.0; 1.10.0 result does not transfer. |
| Phase 0 P0-4 system-proxy subchecks | Proxy-only takeover, non-AI client proxy hit, and proxy-path connectivity pass in the approved isolated environment or are explicitly risk-accepted. | Not run in this Pi smoke. | `unverified` |

`task_verify` has no recognized runnable baseline in this repository. This partial smoke does not release the overall Pi preview.

## Repository regression checks

- With Git Bash on the test process PATH, node node_modules/vitest/vitest.mjs run --maxWorkers=6 --minWorkers=1 --testTimeout=20000 --reporter=dot passed 5,014 tests across 374 files. The first run lacked Bash and had UI timeouts.
- cargo test --manifest-path src-tauri/Cargo.toml --offline --lib --quiet -- --test-threads=5 passed 5,420 tests with 19 ignored. The run set NO_PROXY for loopback. After making the remaining proxy server test clients independent of environment proxies, the server and HTTP client suites passed all 43 tests without that override.
- pnpm typecheck, pnpm build:renderer and cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check passed. The renderer build does not cover desktop interaction.

## 2026-12-15 real Pi disconnect checks

With CLASHO_PI_CLI pointing to the same 1.10.0 launcher, run the cases serially because each binds port 43921.

    cargo test --manifest-path src-tauri/Cargo.toml --offline --lib installed_pi_cli_110_does_not_retry -- --ignored --test-threads=1

All three cases passed. Each expected a failed Pi command, exactly one captured upstream request, matching intent and outcome by request ID, attemptCount 1, unchanged source files and successful restore. All assertions passed.

| Case | Expected and observed gateway evidence |
|---|---|
| Upstream read the request and closed before the first SSE event | unknown, HTTP 502 |
| Upstream emitted a content delta then closed without completion | stream_interrupted, HTTP 200 already sent |
| Rate limit | upstream_error, HTTP 429 |

The first combined test encountered a port conflict during teardown. Separate serial tests passed. Source SHA-256 for src-tauri/src/agent_gateway.rs was 2F33390C93EB39AEA364AE821BAAA852FF230F96A37D3C8A8265625E1279452F.
