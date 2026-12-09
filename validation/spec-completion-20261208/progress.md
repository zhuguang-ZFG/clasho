# Spec execution ledger — 2026-12-08 continuation

Authority: `docs/superpowers/plans/2026-12-06-clasho-desktop-reader.md`, `2026-12-06-clasho-phase0.md`, and workbench spec. Product: `.worktrees/clasho-public` on `feat/clasho-workbench`; existing dirty changes preserved. This resumes previous execution rather than restarting completed PDF work.

| Work | State | Evidence / next action |
|---|---|---|
| Reader resource inventory | Implementation and independent round-2 review complete | 217 assets, seven dependencies, ten nested notices; five Node tests; 12 actual native build-helper acceptance/rejection cases. Browser and desktop staging rebuilt. |
| Native resource-budget/source regressions | Verified 13/13 | Initial 12/13; failure was a test-only `Vec<i32>` pointer destination; fixed to `Vec<u8>` without changing assertions or production budgets. |
| Pi/OMP default-model readback | Implemented and reviewed | Six renderer tests and five native tests pass. Blank-model P2 fixed and re-reviewed. No managed chain enabled. |
| Nine settings groups | Implemented and reviewed | Five focused tests pass; actual preferences/tools owners and dirty-leave guard preserved; unavailable modules retain reasons. |
| Current candidate/MSI | Rebuilt and inspected | 35,962,880-byte unsigned debug MSI (2026-12-09, with the reader resize fix); EXE/embedded inventory verified; current debug and extracted MSI EXEs each 14/14 native cases; packaged resize storm 3/3 and drag pass. No installation or release acceptance. |
| Phase 0 | Preparation + counting origin + protected initialization patch prepared; no gate passed | Template/preflight/evidence writer reviewed; controlled origin source passes 25 phase0 synthetic tests. Fixed NewAPI patch applies/reverses at pinned HEAD and round-2 review found no P1/P2. Focused Go tests main/controller/model passed. Earlier full controller+model run failed after543s without failure detail; it remains failed. Inputs template exit2/unverified. No candidate build/server/VM/endpoint/listener run. Transparent transport retry, client certificate pinning, ACL, listener identity/collision and double-start remain for authorized VM. P0-4 recovery and authorized rollback VM required. No host network changes permitted. |
| Final renderer regression | 368 files /4959 tests pass | Default-parallel9 failures preserved; seven failed files rechecked105/105, final full run bounded to2workers all pass without assertion/timeout changes. |

Execution choices: retain the inherited subagent model because explicit model dispatch failed twice; keep browser-only `file-source.js` in the authority module and native adapter in the desktop worktree. No commit, push, installation, release or upstream update is authorized by this continuation.

The complete spec remains unfinished. Diagnostic tests are separate from the absent operator `task_verify` gate.

No NewAPI executable or service was started in this continuation. The sole broad `go test ./controller ./model` attempt failed after approximately 543 seconds without a captured failing test name; focused managed tests passed later. Keep the broad-suite status visible and do not translate it into a pass.

## 2026-12-08 末次复核

| Work | State | Evidence |
|---|---|---|
| Welfare | 58 Rust passed / 1 ignored；real Credential Manager 1/1；Vitest 21/21；fmt/tsc/i18n pass | `welfare-checkin-implementation.md`；TLS fake transport added |
| Reader | `document_reader` 21/21；focus 3/3；build 217 assets；typecheck 0 | this ledger |
| Phase 0 | unchanged blocked | no VM/private network/CA; P0-1～4 unverified |
| ChipDeck | unchanged parking | no same-version CLI/workspace |

## 2026-12-09 阅读器缩放回归修复

| Work | State | Evidence |
|---|---|---|
| 缩放后阅读器被关闭 | 根因已定位并修复 | 窗口快速缩放 3/3 复现；终止通知为 `unmounting → released`，无 `failed`，说明是前端 layout catch 主动关闭 |
| 根因 | 同一 geometry epoch 下 `layout_invalid` | 缩小时 CSS viewport 落后于原生 `inner_size`，`ReaderArea::bounds` 越过物理边界；前端把同 epoch 失败当终止 |
| 修复 | `ReaderPane.tsx` 同 epoch `layout_invalid` 在 1s 内重新测量重试；成功或 epoch 被取代时清零预算 | 新增 `tests/components/ReaderPane.test.tsx`：旧代码 1 次 `updateArea` 后关闭并显示失败，修复后 2 次且不 `unmount`；`pnpm typecheck` exit 0 |
| 运行时复核 | 通过 | 以 Tauri CLI 重建 MSI（`--debug --bundles msi -- --locked`）；候选 14/14、包内 14/14 正常退出 0；包内缩放风暴 3/3 全部 `mounted`（epoch 2–8），包内拖放复跑通过并加载 `reading.pdf` 18 页 |
| 候选产物 | 已重建并复核 | MSI 35,962,880 字节 SHA-256 `89a28735…60fa`；构建 EXE `de2e450e…a9e7`；包内 EXE `9a5abdcd…5673`；只读解包确认仅差 bundle type 标记；`IDENTITY.json` 已更新 |
| `task_verify` | unverified | `project-or-git-baseline-unavailable`；新增回归测试待评审纳入基线 |

Phase 0 与正式 Windows 验收状态不变：无 VM/私网/CA，P0-1～4 仍未验证。

### OpenVMM TPM 产物核对（2026-12-09）

| Work | State | Evidence |
|---|---|---|
| 同提交带 TPM resolver 的 Windows 产物 | 不存在 | 上游 `build_openvmm` 仅在 `x86_64-linux-gnu` / Linux-musl 的 vmm-tests 构建中启用 `tpm` feature；Windows/Mac 因 TPM 依赖 OpenSSL 而不构建 TPM（`check_clippy.rs` 注释）。默认 Windows 二进制保留 `--tpm` CLI 但不注册 resolver，`no resolver for chipset_device_handle:tpm` 与源码一致；换同提交产物不能绕过，须等授权环境。 |
