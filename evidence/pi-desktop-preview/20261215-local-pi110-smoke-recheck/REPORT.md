# 2026-12-15 Pi 1.10.0 真实 CLI 冒烟复跑

本次 `gateId` 为 `PI-PREVIEW`，整体 `result` 为 `unverified`。这里只记录在当前代码树上复跑已勾选项所引用的 `agent_gateway` 真实 Pi CLI 集成测试的结果；不改变任何桌面/工作台验收条目的状态。

## 候选与环境

- `sourceCommit` 为 `eeba578b2e37c840676c3b9a1ab5d2fbca7d7676`，工作树干净（排除未跟踪的 `.tmp-ablation-probe/`）。
- Windows x64 10.0.26300.10251；Rust 1.95.0；Node v24.14.0；`CLASHO_PI_CLI=C:\Users\zhugu\.pi\agent\bin\pi.cmd`。
- Pi 版本由 launcher 的 `install/current-version` 文件解析为 `1.10.0`；测试内同样断言 `--version` 输出含 `1.10.0`。

| 文件 | SHA-256 |
|---|---|
| pi.cmd | c56ef3cdd441b3c00d49e6e36d4a163bbcc715bf32e4de3473ece96efd232c4b |
| pi-launcher.js | 249be6707a99f8783dc686eaa4bdca2c59ed51760cd50b99ed576f851109376e |
| @earendil-works/pi-coding-agent 1.10.0 package.json | ab92bd8e2927d7e19cae49ab1193430cf8482f924b08aa6f2b670f9d79bfdd7f |
| node.exe | 63c259c81e5d472b5f11c8d506070130cb04a1ecf84b80377a34ed6ec9048088 |

## 隔离保证（测试源内）

- 每条测试在 `tempdir()` 下新建 `isolated-profile`、`pi-agent`／`synthetic-source-pi`、`synthetic-app-root`、`evidence` 目录。
- 子进程环境由 `isolate_pi_process` 仅对子进程设置 `PI_CODING_AGENT_DIR` 与 caller key，不读取或改写操作员的 `~/.pi/agent` 数据。
- 网关与假上游只监听回环地址；没有外部模型或后端。

## 用例结果

| 用例 | 结果 |
|---|---|
| `installed_pi_cli_110_routes_through_local_gateway` | pass（1 次回环请求，nonce 命中，证据行关联） |
| `installed_pi_cli_110_executes_safe_read_tool_through_local_gateway` | pass |
| `installed_pi_cli_110_does_not_retry_local_rate_limit` | pass |
| `installed_pi_cli_110_uses_managed_takeover_and_restores_source_route` | pass |
| `installed_pi_cli_110_rejects_before_dial` | pass（单条 `--exact`） |
| `installed_pi_cli_110_does_not_retry_disconnect_before_event` | pass（单条 `--exact`） |
| `installed_pi_cli_110_does_not_retry_disconnect_after_event` | pass（单条 `--exact`） |
| `installed_pi_cli_110_aborts_live_stream` | pass（单条 `--exact`） |

## 并行执行观察

一次用过滤名同时运行全部 `installed_pi_cli_110_*` 时，4 条 failure 用例失败在 `agent_gateway.rs` 的 `.expect("bind the product's managed gateway endpoint")`：这些用例都固定绑定 `127.0.0.1:43921`，默认并行测试相互抢占端口。按各用例文档逐条 `--exact` 重跑全部通过（上表）。这是测试并行资源冲突，不是产品回归。

## 命令

```powershell
$env:CLASHO_PI_CLI='C:\Users\zhugu\.pi\agent\bin\pi.cmd'
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib agent_gateway::tests::installed_pi_cli_110_routes_through_local_gateway -- --ignored --exact
# 其余各条同理，以各自的 agent_gateway::tests::installed_pi_cli_110_* 全名 --exact 运行
```

## 结论与范围

真实 Pi 1.10.0 的 8 条集成冒烟在当前树上全部通过。这仅确认此前已勾选的文本／工具／故障矩阵条目仍然成立；Pi 计划中仍打开的隔离配置、工作台显式启动与桌面验收（任务 0/2/4 的对应条目）不在本次覆盖范围。
