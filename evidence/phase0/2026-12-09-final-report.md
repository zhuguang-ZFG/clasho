# Phase 0 最终报告 — 2026-12-09 20:55 +08

## 结论

**P0-1～P0-4 四个门禁全部 PASS；四个门禁来自同一 ISO 与同一输入锁。**
每个门禁另有独立 verifier；本轮新增的四套固定 unittest 也都在 guest 内实际运行并通过。

| 门禁 | 结论 | 检查 | 用例 | Guest 固定单测 |
|---|---|---|---|---|
| P0-1 | PASS | 30 / 30 | — | `test_bootstrap.py` 8/8 |
| P0-2 | PASS | 15 / 15 | 14 / 14 | `test_egress.py` 6/6 |
| P0-3 | PASS | 7 / 7 | 8 / 8 | `test_no_replay.py` 8/8 |
| P0-4 | PASS | 46 / 46 | — | `test_windows_recovery.py` 9/9 |

- 输入锁：`28f24474a606b679c34639171f983576521abfefee7824258f4069c2726585d1`
- Payload ISO：`3aedf0bd3bc9a4bd43ba546428aa2291889a040a25b54455b0fb943e3be9ef5b`
- 证据快照：`out/run-final-3aedf/`
- `SHA256SUMS`：54 个条目全部校验通过；快照共 55 个文件（含清单自身）。
- 交叉绑定：`bindings.json` 16 项全部 true。

## P0-1 — 托管初始化与实例身份

证据：`p0-1.json`、`p0-1-tests.json`、`p0-1.verdict.json`（PASS 30/30）。

- 监听器为本次探针子进程所有，仅绑定回环；TLS 证书 pin 验证通过。
- 匿名 `/api/setup` 被拒，未写入管理员；错误凭证被拒。
- 两个中断样本均通过：`db`（事务进行中）与 `admin`（管理员已提交）重启后均为 1 个 root、1 个 user，原凭证登录成功，`owner_is_child=true`。
- 端口占用者未被停止、未收到凭证；外来监听器未被当作候选；单管理员成立。
- 凭证未出现在 argv、日志或公开响应中。
- `exe_sha256=595b173e…` 与输入锁 `measured.newapi_exe_sha256` 一致。
- Guest 内固定测试：`test_bootstrap.py`，8 tests，exit 0。

## P0-2 — 同域双出口与切换期间旧流

证据：`p0-2.json`、`origin-summary-p02.json`、`p0-2-tests.json`、`p0-2.verdict.json`（PASS 15/15；14/14 cases）。

- A/B 渠道使用同一模型 `clasho-probe`，各自渠道、令牌和代理绑定可区分；直达计数为 0。
- 监听器错误认证被拒；有效认证成功；A 绑定、恢复绑定均读回 `:18090`。
- 未确认的 `PUT /api/channel/`：`acknowledgement=not_observed`，暂停 A 新请求（暂停期间 0 次），保留新旧监听；读回解析为 `new`（`:18091`），随后按读回恢复 A。
- 受控 SSE：旧流终止为 `done`，`old_events=4`，`old_elapsed_ms=765`，旧 A 出口请求 1 次；新请求在 B 出口 1 次；`post_switch_before_done_count=1`，证明旧流在 B 请求前仍在飞。
- 负对照有效；固定消费者接受结果。
- Guest 内固定测试：`test_egress.py`，6 tests，exit 0。

## P0-3 — 交付边界与防重放

证据：`p0-3.json`、`origin-summary-p03.json`、`p0-3-tests.json`、`p0-3.verdict.json`（PASS 7/7；8/8 cases）。

- `rate`：client 429，`Retry-After: 3`；主渠道 1 次、备用 0 次；无重放。
- `dial`：源站 0 次；`noheaders`/`ssecut`：主渠道各 1 次、备用 0 次；首个事件与“未返回头”阶段可区分。
- `cancel`：客户端取消被独立观测；备用 0 次。
- `replay-control` 能捕获重复请求；预热连接用例通过。
- Guest 内固定测试：`test_no_replay.py`，8 tests，exit 0。

## P0-4 — 真实 TUN、Mihomo 崩溃恢复与重启

证据：`p0-4-*.json`、`p0-4-tests.json`、`tun-mihomo.out`、`recovery-tests.out`、`p0-4.verdict.json`（PASS 46/46）。

- 真实 Wintun 适配器 `ClashoP0` 起网：`adapter_up=true`，`route_via_tun=true`。
- DNS 前：`tun-proof.clasho.test` → `10.77.0.99`；TUN 接管后 → `10.77.0.10`，证明 DNS 经 TUN 路径。
- TCP 探针在崩溃前可达；用例结束的是独立 Mihomo 进程，不是 PowerShell apply/watchdog。
- watchdog 观察并记录：`mihomo_exited`、`adapter_gone`、`routes_gone`、`routes_gone_after_cleanup`、`dns_restored`、`probe_after_recovery` 全部 true，终态 `complete`。
- 写前停止、写后确认前停止、活动时仅停止启动器、冲突保留外部值、权限不足保持 `pending`、guards 均通过；无关进程未停止。
- 重启阶段：计划任务存在、结果为 0，`all_restored=true`。
- Guest 内固定测试：`test_windows_recovery.py`，9 tests，exit 0。

## 绑定与证据保留

- `bindings.json` 校验：锁哈希、ISO 哈希、P0-1 候选哈希、P0-2/P0-3 verdict 锁哈希、四套固定单测、P0-2 旧流切换、P0-4 TUN 与重启，全部 true。
- P0-2/P0-3 verifier 同时要求 origin summary 的 `inputs_lock_sha256` 等于输入锁哈希，才接受 guest 观测。
- P0-4 的 Wintun/恢复源码/配置哈希记录在输入锁；P0-1 候选 exe 哈希与锁一致。
- 当前最终快照的 P0-2/P0-3 guest JSON 含实验代理 URL userinfo；**公开快照已脱敏**：42 处密码替换为 `***`，主机和端口保留。脱敏后重新运行四个 verifier，仍全部 PASS。
- 另做了结构等价校验：把私有原始 `p0-2.json`/`p0-3.json` 的 URL userinfo 密码同样替换为 `***` 后，与公开副本逐字段完全相等；证明脱敏只改了密码段，没有改动或丢失证据。
- 当前最终运行的未脱敏原始证据仅保留在 WSL 私有目录 `<PHASE0_PRIVATE_EVIDENCE>`（权限 700）。
- **更正历史导出面**：失败快照 `run-final-067a`（47 文件；`p0-2.json` 26 处、`p0-3.json` 16 处，共 42 处未掩码 URL userinfo）和 `run-final-88a6`（50 文件；25 + 16，共 41 处）此前曾被导出到 `<PHASE0_SHARE_SNAPSHOT>`，与“原始证据仅存于 WSL”的旧表述冲突。现已用 `diff -qr` 核对并移入 `<PHASE0_PRIVATE_HISTORICAL>/`，分别以 47/50 条私有 SHA-256 清单复核；Windows 导出副本随后删除。旧失败证据仍保留，但不在共享面。
- `SHA256SUMS` 覆盖 54 个文件，`sha256sum -c` 全部 OK。

公开共享范围仅限 `run-final-3aedf/`、`FINAL-REPORT.md`、`final-status.json`；`<PHASE0_SHARE_SNAPSHOT>` 已无其他快照或开发产物。

## 撤回的旧结论

- `88a6` 的 P0-2 PASS 无效：未确认更新指向已死端口，且未观察旧流终态。
- `067a` 的 P0-2 PASS 也不计入最终结果：按本轮新增的 `stream_switch_before_terminal` 检查，它不能证明旧流在 B 请求前仍在飞。
- 本轮 `3aedf/28f244` 是唯一计入的 P0-2 结果；P0-1、P0-3、P0-4 均在同一 ISO 上重跑。

## 未覆盖的产品级检查

以下项目不属于 Phase 0 四门禁的通过条件，但**未验证**，不得据此宣称产品可发布：

- 真实 Pi/OMP 客户端的 SDK 重试、取消和 Agent 入口行为；本阶段只证明受控请求路径。
- 产品安装/卸载/升级、服务生命周期、旧工具停用与回滚。
- 性能、并发、长时间运行与网络抖动。
- 产品级客户端证书固定、真实用户配置迁移、真实代理/驱动兼容性。
- 许可证与分发：NewAPI 为 AGPL-3.0，Mihomo 为 GPL-3.0；本阶段仅使用实验二进制，未完成产品分发、源码提供义务或构建可复现性审查。Wintun DLL 仅来自实验机 Tailscale 安装，未做产品分发审查。
- 宿主网络、驱动、DPI、信任库未被修改；TPM/Secure Boot 未被禁用。

## 验证命令与结果

- Guest 内固定测试：4/4 套通过，共 31 tests。
- 四个 verifier 在脱敏快照上重跑：P0-1 30/30、P0-2 15/15 + 14/14、P0-3 7/7 + 8/8、P0-4 46/46。
- `sha256sum -c SHA256SUMS`：54/54 OK。
- 导出面清点：`<PHASE0_SHARE_SNAPSHOT>` 仅剩 `run-final-3aedf/`、`FINAL-REPORT.md`、`final-status.json`；全目录未掩码 URL userinfo 为 0。
- 私有历史快照清单：`run-final-067a` 47/47、`run-final-88a6` 50/50 校验通过；目录权限仅 root 可读。
- `task_verify`：项目未提供可识别的基线检查，结果为 `unverified`；不以该结果替代上述实测证据。
