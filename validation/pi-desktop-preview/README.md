# Pi 桌面预览验证夹具

本目录只服务 [首条 Pi 桌面预览计划](../../docs/superpowers/plans/2026-12-07-clasho-pi-desktop-preview.md) 的任务 0：锁定桌面候选、Pi 身份、隔离目录和计数仪器。它不替代真实 Pi 文本／工具流、归因或恢复证据；`PI-PREVIEW` 放行状态仍为 `unverified`。

## 隔离边界

- 桌面配置：使用 `CC_SWITCH_TEST_HOME` 指向临时 home，默认数据目录为 `<temp>/.clasho`。Tauri Store 的 `app_paths.json` 另由 `APPDATA`／`LOCALAPPDATA` 指向同一临时根目录，避免读取操作员现有 store。
- Pi 配置：每次运行创建新的空目录，并只通过 `PI_CODING_AGENT_DIR` 注入。禁止写操作员现有 `~/.pi/agent`。
- 旧数据：`src-tauri/src/config.rs` 的 `default_data_directory_does_not_use_cc_switch_database` 明确断言默认目录不读取 `~/.cc-switch/cc-switch.db`。
- 上游：夹具只使用回环 HTTP。产品默认 `baseUrl` 为 `http://127.0.0.1:43921/v1`，源码中没有内置生产模型上游。
- Caller key：不写入 `models.json`、`settings.json`、命令行或全局环境；只由启动器注入受管子进程环境。
- 调用方网关：`AgentWorkbench` 启动 Pi 前在本机 `127.0.0.1:43921` 打开调用方网关，签发 256 位一次性 key，并在会话结束时撤销。网关只接受 `/v1/chat/completions` 与 `/v1/models`，按 key 的模型授权拒绝越权请求；没有受管 upstream 时 fail closed。
- 路由固定：预览只接受 `http://127.0.0.1:43921/v1`；预览、应用和启动都会校验 `providers.clasho.baseUrl` 等于该地址，否则拒绝，避免把 caller key 发给其他主机。启动时先复制并校验代际，再签发 key。
- 验证夹具：在隔离配置目录写入 `agent-gateway/upstream.json`（`schemaVersion: 1`、`upstreamBaseUrl` 指向回环 HTTP）后才会有真实转发。该文件只是验证夹具，不是受管 NewAPI 已就绪的证据。

## 身份与运行环境

实际值记录在 [`inputs.lock.json`](inputs.lock.json)，证据在 [`evidence/pi-desktop-preview/20261210-task0-identity.json`](../../evidence/pi-desktop-preview/20261210-task0-identity.json)。摘要：

| 项 | 值 |
|---|---|
| 桌面候选 | `e4637b809c0c484a287e85b1b4cdd7379573783e` |
| 平台 | Windows x64 `10.0.26300.9974` |
| WebView2 | `158.0.4370.61` |
| Pi | `1.8.0`（`@earendil-works/pi-coding-agent`） |
| Pi CLI bundle SHA-256 | `e79626f2dd6f94aa45d30f3fa63cd84319a6eefcd150b353cfaf274366926774` |

## 命令

```powershell
# 计数仪器预检：合法请求上游计数 1；越权模型／路径／缺失 key 的上游新增计数保持 0
python validation/pi-desktop-preview/preflight_counter.py

# 空 Pi 档预检：确认版本、隔离写入和没有项目级模型覆盖
python validation/pi-desktop-preview/prepare_agent_fixture.py `
  --pi "$env:USERPROFILE\.pi\agent\bin\pi.cmd"

# 阶段 0 固定输入复核
python validation/phase0/lab.py --lock validation/phase0/inputs.lock.json
```

`prepare_agent_fixture.py` 使用临时目录并在结束时删除；若需要保留观察结果，加 `--keep` 并读取输出的 `agentDir`。

仓库内的 `validation/phase0/inputs.lock.json` 是未完成模板，`lab.py` 对其返回 exit 2 / `unverified`；阶段 0 的真实运行锁在私有 VM 目录，公开证据只引用其发布摘要。

## 结论边界

任务 0 只证明身份、隔离和仪器可用。真实 Pi 请求、工具流、超时／取消、零越权转发、归因和原路由恢复必须由任务 1–4 在受控上游上重新记录；配置读回或“已保存”不能升级为已验证。
