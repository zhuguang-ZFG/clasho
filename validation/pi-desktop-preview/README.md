# Pi 桌面预览验证夹具

本目录包含[首条 Pi 桌面预览计划](../../docs/superpowers/plans/2026-12-07-clasho-pi-desktop-preview.md)的任务 0 身份与计数预检，以及任务 4 的嵌入式终端验证。两者使用不同的 Pi 候选，各自记录版本。`PI-PREVIEW` 总状态仍为 `unverified`。

## 隔离边界

- 桌面配置：使用 `CC_SWITCH_TEST_HOME` 指向临时 home，默认数据目录为 `<temp>/.clasho`。Tauri Store 的 `app_paths.json` 另由 `APPDATA`／`LOCALAPPDATA` 指向同一临时根目录，避免读取操作员现有 store。
- Pi 配置：每次运行创建新的空目录，并只通过 `PI_CODING_AGENT_DIR` 注入。禁止写操作员现有 `~/.pi/agent`。
- 旧数据：`src-tauri/src/config.rs` 的 `default_data_directory_does_not_use_cc_switch_database` 明确断言默认目录不读取 `~/.cc-switch/cc-switch.db`。
- 上游：夹具只使用回环 HTTP。产品默认 `baseUrl` 为 `http://127.0.0.1:43921/v1`，源码中没有内置生产模型上游。
- Caller key：不写入 `models.json`、`settings.json`、命令行或全局环境；只由启动器注入受管子进程环境。
- 工作台仅在显式启动的 Pi 会话具有受管路由时初始化 `127.0.0.1:43921` 网关，签发会话专用 key，并在会话结束时撤销。网关只接受 `/v1/chat/completions` 与 `/v1/models`。
- 路由固定：预览只接受 `http://127.0.0.1:43921/v1`；预览、应用和启动都会校验 `providers.clasho.baseUrl` 等于该地址，否则拒绝，避免把 caller key 发给其他主机。启动时先复制并校验代际，再签发 key。

## 本机 OpenAI-compatible 上游

在隔离应用数据目录的 `agent-gateway/upstream.json` 中指定回环地址和映射。示例中的端口须换成当次假上游的监听端口。网关首次启动时读取配置，变更后需重启隔离应用。

```json
{
  "schemaVersion": 1,
  "upstreamBaseUrl": "http://127.0.0.1:15721/v1",
  "modelMappings": [
    { "profileId": "default", "alias": "clasho-chat", "model": "fixture/chat-v2" }
  ]
}
```

同一配置档中的别名必须唯一。网关仅列出该档已授权且已映射的别名。调用时先核对授权，再将请求体中的别名替换为对应的上游模型。旧配置若仅有地址，模型列表为空，已授权的推理请求返回 503，上游收到零次请求。此夹具不需要上游凭据。不要将 caller key 写入该文件。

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

## Windows 原生终端验证

`terminal_smoke.py` 在中文 Windows 交互桌面上操作真实 Tauri 窗口和“选择文件夹”对话框。测试需要 Python 3.11+、pywin32、psutil 6+、Playwright Python、WebView2、PATH 上的 Node.js 和可用的回环端口 3000、43921。请关闭其他 Convia 实例后再执行。使用读取 `http://localhost:3000/` 的本地 Tauri 调试程序和当前 Vite 产物。

在桌面工作树下运行。将 `$exe` 设为调试程序，`$runtime` 指向只含启动器和发行文件的隔离 Pi 1.10.0 副本。该副本应包含 `bin/pi.cmd`、`bin/pi-launcher.js`、`install/current-version` 和 `install/releases/`。输出目录必须全新且私有。

```powershell
python -B -m unittest discover -s validation/pi-desktop-preview -p test_terminal_smoke.py
node_modules/.bin/vite.cmd build
$exe = 'D:\cargo-target\debug\clasho.exe'
$runtime = 'D:\lab\pi-runtime'
$output = Join-Path $env:TEMP ("convia-terminal-" + [guid]::NewGuid())
python -B -X utf8 validation/pi-desktop-preview/terminal_smoke.py --exe $exe --dist dist --runtime $runtime --output $output
```

默认保留 WebView2 的渲染配置，仅为测试进程启用本地调试并禁用后台联网。若 GPU 子进程无法启动，可更换输出目录并追加 `--software`，仅向该实例传入 `--disable-gpu --single-process`。两种结果单独记录。脚本不改系统缩放。

脚本创建合成配置、空项目和回环上游，执行预览、应用、启动、放大还原、搜索和键盘输入。慢流出现后点击“取消请求”，再模拟 HTTP 500 和成功响应。脚本检查同一 Pi 进程、网关每次仅一次尝试、上游断流与请求计数、恢复后的源配置摘要，以及结束会话后的进程退出与关闭窗格。成功时只归档 `summary.json`。原始日志、网关事件、WebView2 数据和临时配置均留在私有输出目录。

## 结论边界

任务 0 只证明身份、隔离和仪器可用。真实 Pi 请求、工具流、超时／取消、零越权转发、归因和原路由恢复必须由任务 1–4 在受控上游上重新记录；配置读回或“已保存”不能升级为已验证。
