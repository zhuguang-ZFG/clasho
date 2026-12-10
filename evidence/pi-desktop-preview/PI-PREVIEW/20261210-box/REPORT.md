# 首条 Pi 桌面预览 · 2026-12-10 box 跑次：未开始（前置未满足）

计划任务 0 第一条要求 `evidence/phase0/` 中 P0-1～P0-4 都是 `pass`。目前四项全是 `unverified`（见 `../../../phase0/LINUX-SOURCE-CHECK/20261210-box/REPORT.md`），所以按计划「整轨 unverified」，没有运行任何产品断言。

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| `T0-phase0-gate` | P0-1～P0-4 均 pass 且同一输入锁 | 四项 unverified | `unverified` | phase0 报告 |

box 上实际做的、与本轨相关的源码检查（不是门槛证据）：clasho-public `cargo test --locked` 中 lib 5497 通过 / 0 失败 / 12 忽略，integration 242 通过 / 0 失败（含 `pi_takeover`、`agent_gateway`、`managed_newapi` 模块单测），Linux。
