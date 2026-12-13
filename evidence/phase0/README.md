# 阶段 0 验收证据

状态：**验证器 4/4 PASS（2026-12-09）**；**计划级放行未完成**：P0-4 的独立仅系统代理接管、非 AI 客户端实际命中代理、以及通过该代理命中的连通验证三项仍未验证。P0-1～P0-4 四个门禁在同一 ISO 与同一输入锁上完成 VM 实测；交叉绑定 16/16 为 true。完整快照的外部清单已复核：55 个文件、`SHA256SUMS` 54/54 通过，四套 guest 固定单测共 31/31 通过。

## 最终结果

| 门禁 | 结果 | 检查 | Guest 固定单测 |
|---|---|---:|---:|
| P0-1 托管初始化 | PASS | 30/30 | 8/8 |
| P0-2 同域双出口 | PASS | 15/15 + 14/14 cases | 6/6 |
| P0-3 防重放 | PASS | 7/7 + 8/8 cases | 8/8 |
| P0-4 TUN/恢复/重启 | PASS | 46/46 | 9/9 |

- 输入锁：`28f24474a606b679c34639171f983576521abfefee7824258f4069c2726585d1`
- Payload ISO：`3aedf0bd3bc9a4bd43ba546428aa2291889a040a25b54455b0fb943e3be9ef5b`
- 交叉绑定：`bindings.json` 16/16 true；P0-1 候选 exe 与锁一致。
- VM：Windows `10.0.26300`，可回滚快照 `installed`，`public_egress_allowed=false`。
- 快照已脱敏：42 处 URL userinfo 密码/令牌替换为 `***`；未掩码 userinfo 计数为 0；脱敏后四个 verifier 全部重跑 PASS。

## P0-4 未验证子项

`p0-4-reboot.json` 的恢复读回包含 `ProxyServer`、`ProxyEnable`、route 和 DNS 的 `restored` 条目；但连通检查只有 `direct_tcp`、`route_removed`、`dns_resolution`。没有“仅系统代理接管”的独立跑次，没有非 AI 客户端经代理命中的流量证据，也没有基于该代理命中的连通验证。因此：

- 不得把 `ProxyEnable`/`ProxyServer` 设置读回当作代理命中。
- 计划中“仅系统代理接管与 TUN 分离”“非 AI 客户端实际命中代理”“基于代理命中的连通验证”三项保持未验证。
- P0-4 verifier 46/46 PASS 仍然有效；它证明 TUN、恢复和重启，不证明上述三项代理断言。

脱敏副本已同步到本目录：

- [2026-12-09-final-report.md](2026-12-09-final-report.md)
- [2026-12-09-final-status.json](2026-12-09-final-status.json)
- [2026-12-09-bindings.json](2026-12-09-bindings.json)

原始 55 文件快照和私有证据不进入公开仓库；报告中的 `<PHASE0_SHARE_SNAPSHOT>` 与 `<PHASE0_PRIVATE_EVIDENCE>` 是外部路径占位符。复核时使用外部快照的 `SHA256SUMS` 和 `bindings.json`，不要把本目录的 3 个脱敏副本拼成运行快照。

## 开放项

- **P0-4 代理子项**：独立的仅系统代理接管、非 AI 客户端实际命中代理、以及通过该代理命中的连通验证仍未完成。需在获批隔离 VM 逐项补跑，或由操作员明确接受风险；接受风险的子项仍标记为 `unverified`，Phase 0 不能宣称全项完成。
- **许可证/构建风险**：NewAPI AGPL-3.0、Mihomo GPL-3.0 与 Wintun provenance 的产品分发、源码提供义务和可复现构建审查仍未完成。它不阻塞已启动的 Pi 预览开发，但阻塞发行。
- **产品级未覆盖项**：真实 Pi/OMP SDK 重试/取消、安装卸载升级、服务生命周期、性能/长时间运行/网络抖动、真实证书固定与用户配置迁移、真实代理/驱动兼容性、DPI 与信任库；均未由 Phase 0 证明。
- `task_verify` 未提供可识别基线，结果仍为 `unverified`，不以快照证据替代。

## 历史记录

- 2026-12-08 的[准备源码](../../validation/phase0/README.md)与输入模板保留为历史记录；其中“尚无运行报告”的表述已被 2026-12-09 VM 结果取代。
- 失败快照 `run-final-067a` / `run-final-88a6` 的 P0-2 结论已撤回，原始文件仅在实验机私有目录保留，不进入公开证据。
