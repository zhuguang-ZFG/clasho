# 2026-12-15 嵌入式终端局部复验

本次 `gateId=PI-PREVIEW`，总结果 `unverified`。候选为 `clasho-public` 基线 `b30a26c` 加本次工作区终端及八种语言改动。环境为 Windows，浏览器夹具运行实际 React 工作台会话组件与 xterm，使用合成会话及替代的 Tauri 命令接口。Pi 测试使用隔离目录、真实 Pi 1.10.0 和本机回环上游。没有改变系统缩放。

| caseId | expected | observed | result |
| --- | --- | --- | --- |
| TERM-INPUT | 按工具 ID 选择中断键，焦点返回，退出后不可取消 | Pi 仅发一次 27，Codex 及名为 Pi 的自定义工具发 3，均未调用结束操作。新建成功后焦点进入终端 | pass |
| TERM-SEARCH | 退出搜索后焦点回到输入区，不向 Pi 发取消 | 浏览器中搜索并按 Escape，焦点为 `xterm-helper-textarea`，输入记录仅含之前按钮点击的 27 | pass |
| TERM-LAYOUT | xterm 全部行列在测量区域内，分屏放大还原保留会话 | 1120×700 普通 30 行，左右分屏各 28 行，放大 35 行。720×480 普通 14 行，纵向分屏各 8 行，滚动可达。1580×860 分屏各 38 行。修复前普通与小窗口末行各越界 8 px，修复后六种布局均无行列越界 | pass |
| TERM-PI-CANCEL | 点击取消产生的字节经产品 ConPTY 中止慢流，同一 Pi 进程可再发请求 | 浏览器点击产生单字节 27，夹具把该值转交给直接编入产品 `pty.rs` 的独立程序。在第一段 `FIRST_PART` 后 Pi 报 aborted，上游记录 ConnectionAbortedError。原进程再问得到 `RECOVERED_OK`。两次意图，上游共两次 `fixture/chat-v2`。此项未经过 Tauri IPC 和 AgentGateway | pass |
| TERM-GATEWAY | 真实 Pi 通过网关完成取消等回归 | 工作树现有 Rust 测试程序串行复跑 8 个 `installed_pi_cli_110`，全部通过。取消使用 Pi RPC，与上一行独立 | pass |
| TERM-DESKTOP | 在 Tauri 窗口取消慢流，同一 Pi 在错误后恢复，结束会话后退出 | 默认渲染参数两次与测试专用软件模式一次均通过。每次上游收到 3 次请求，第一次断开，第二次返回 500，第三次成功。恢复后源配置摘要一致，结束后 Pi 退出 | pass |

## 原生桌面证据

Windows 10.0.26300 AMD64，WebView2 158.0.4370.61，系统缩放 125%。使用既有 Tauri 调试程序加载本次工作树构建的 `dist`，由本机 3000 端口提供。调试程序、Pi 1.10.0 启动器和 `index.html` 的 SHA-256 见摘要。未验证安装包。早期启动遇到 GPU 子进程退出，后续两个全新目录均在未指定渲染选项时通过，未检查硬件加速是否实际启用。

| caseId | expected | observed | result | evidenceRef |
| --- | --- | --- | --- | --- |
| TERM-DESKTOP | 终端获得焦点，搜索退出不取消，放大还原不丢行，请求各转发一次，结束会话后无残余 Pi | 普通 30 行，放大 35 行，还原 30 行。三次分别为 `client_cancelled`、`upstream_error`、`completed`。Pi 进程保持不变，显式结束后退出，关闭窗格后显示空会话页 | pass | [默认渲染参数，第二次](summary.json) |
| TERM-DESKTOP 软件模式 | 同上 | 加入 `--disable-gpu --single-process` 后行数、焦点、进程、请求和恢复检查均通过 | pass | [仅此测试实例](summary-software.json) |

通过真实预览、应用和项目选择启动会话。Playwright 经 CDP 向 xterm 发送键盘事件，产品 Tauri IPC 和 ConPTY 连接真实 Pi，再经 AgentGateway 转发到回环夹具。Ctrl+F、Enter、Escape 后焦点回到终端。首段输出后点击“取消请求”，Pi 显示 `Operation aborted`，上游观察到第 1 条流断开。第 2 条模拟 HTTP 500，终端显示 `upstream_rejected`。第 3 条返回 `RECOVERED_OK`。脚本核对三个不同请求的完整网关记录，每条 `attemptCount=1`，映射均为 `fixture/chat-v2`。恢复后核对原始 `models.json`、`settings.json` 的字节摘要。

脚本与运行条件见[验证夹具说明](../../../validation/pi-desktop-preview/README.md)。未补验系统 150% 缩放、该桌面路径的 Pi 文件访问跟踪和托盘左键唤回，整体预览仍为 `unverified`。

## 浏览器夹具截图

[普通窗口](normal.png) · [分屏](split.png) · [放大](zoom.png) · [小窗口](small.png)

## 复验命令

在桌面工作树执行。原生测试使用 `CLASHO_PI_CLI` 指向隔离 Pi 启动器，另行设置临时目录。浏览器尺寸与 ConPTY 联合观测使用本机临时夹具，未加入常规测试套件。

```powershell
node_modules/.bin/vitest.cmd run tests/components/TerminalPane.test.tsx tests/components/Workbench tests/components/PiTakeoverCard.test.tsx tests/config/localeParity.test.ts
node_modules/.bin/tsc.cmd --noEmit
node_modules/.bin/vite.cmd build
src-tauri/target/debug/deps/cc_switch_lib-2261782bfb6ae15e.exe installed_pi_cli_110 --ignored --test-threads=1
```

前端 6 个文件共 98 项通过，类型检查、构建通过。构建有浏览器兼容数据过期和部分分块大于 500 kB 的提示。

## SHA-256

| 输入 | 摘要 |
| --- | --- |
| TerminalPane.tsx | `8EA9BFA7BFD4AD1F7BF5AC2C6A4ED5765005014166643079DCC1FFE2EFF8B776` |
| AgentWorkbenchPane.tsx | `D01EAE29F7BA0070B8C9B9D3A756B22BF65639278A2F66472E2AF0BC4F027BFA` |
| agent-workbench.css | `554EF0B6B2A8E4C0A5686DB0745D90BD28CE2EC66F6A0B129B231486B34C299E` |
| agent_workbench/pty.rs | `9BAFF1FFAF43451D22016C789B0C391B3BBC5AE37D2BB056B70601B1A3EE87C5` |
| pnpm-lock.yaml | `FF6290EDC74336594BA8ADF4739FBB77DF92FBAD7CAD779BD72CDED1DB9BC0D4` |
| 既有 Rust 测试程序 | `B90857FE646084FBEB20EAA47DFBFC36BA035F01346374F2D51BD4920E703B05` |
