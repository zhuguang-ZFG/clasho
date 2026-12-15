# 2026-12-15 Pi 1.10.0 回环模型映射与恢复

本次 `gateId` 为 `PI-PREVIEW`，整体 `result` 为 `unverified`。测试使用合成档案与回环上游。新增断言是本地回归记录，未加入操作员的放行基线。

## 候选与环境

- `sourceCommit` 为 `394f5cd60679a502db64c771e21f74ea604d63b2`，另有未提交的本地修改。下表给出参与本轮的文件与产物 SHA-256。调试构建没有发行编号。
- Windows x64 10.0.26300.10251，已安装 WebView2 158.0.4370.61。Rust 1.95.0、Node 24.14.0、pnpm 10.12.3。真实 Pi CLI 版本 1.10.0，通过本机 `pi.cmd` 同目录的 `pi-launcher.js` 启动。未运行 WebView2 界面。桌面调试程序与渲染产物独立构建。调试程序构建后仅在 Rust 测试模块补充旧进程断言，最终测试程序包含该断言。
- 接管用例在 `<temp>/<run>/` 建立 `synthetic-source-pi`、`isolated-profile`、`synthetic-app-root`。使用[回环配置](../../../validation/pi-desktop-preview/README.md)及临时端口。子进程清空继承环境后设置隔离 home、应用数据目录与 `PI_CODING_AGENT_DIR`。临时目录由测试回收。真实接管代际为 `1797293215366-72cd00fd623844f9aa5476625fe29498`。

| 文件或产物 | SHA-256 |
|---|---|
| src-tauri/Cargo.lock | 457f1a6516162db3bd652cf6f8283a32a596778356da7e1fff8ba822e7181f76 |
| pnpm-lock.yaml | ff6290edc74336594ba8adf4739fbb77df92fbad7cad779bd72cded1db9bc0d4 |
| agent_gateway.rs | dfcaa25905686bbf2ef5c62f4fe017e32f90874df18e45bfd9daeba3d23269a1 |
| agent_gateway/lifetime_tests.rs | ec218ebfd6ca03bc726c5df0ca04107c494c2fced119530213a3a5931b8c2512 |
| pi_takeover.rs | fa485b941a834ee36aab05b50d2637d99f3e7399cfd021a9375d222bf3a92f42 |
| agent_workbench.rs | 96227cf047f42d46026e53a61790637e93c9c52c1182fe574ffec2c7619f623c |
| PiTakeoverCard.tsx | 4978682eac3e99e3f8b0aa6732e187f0be7254c8735883b2c410e6613663c65f |
| PiTakeoverCard.test.tsx | 73b4f09cc29026561c401ace9ffe4df5dcfeaf2aa882dad5eb76229c297b7975 |
| debug/clasho.exe | e78f7a01cd3de63e617bddec417ef3cee5506f30ffa813b061c9a609dd73200e |
| dist/index.html | feb09dea03e631a1b8369b374754ac225f100f81381e9fb4a74df20f083c30a7 |
| dist/assets/App-C8Gsmmlf.js | c862f03ba5b310bc6a38af04f7c600162a1e50513438d0e729a74f9a0e4de59c |
| cc_switch_lib-2261782bfb6ae15e.exe | 33ff414816d1fbde5d526d23b59045df9df59a0ba3d924b3c070c334ad1f0347 |
| pi.cmd | c56ef3cdd441b3c00d49e6e36d4a163bbcc715bf32e4de3473ece96efd232c4b |
| pi-launcher.js | 249be6707a99f8783dc686eaa4bdca2c59ed51760cd50b99ed576f851109376e |
| node.exe | 63c259c81e5d472b5f11c8d506070130cb04a1ecf84b80377a34ed6ec9048088 |
| 原档 models.json | 2e0f55de6beee846f451087381d6bedb0511a75379e50098adc4aa3a5eacc7ff |
| 会话 models.json | 9425fd853ef8521aa9a6e9582a7b6e7805154ea32a5e64fd91407c7b7257c548 |
| 原档 settings.json | 6e7b75735666b6b9fd11f5f1596fc7529b2d8df090bc1a911f120cd1a9e27b72 |
| 会话 settings.json | 1f03ffd7335d8dc84337d69958a12cc8d9dad037323b1729574866f6cb290bd3 |

## 用例

| caseId | expected | observed | result | evidenceRef |
|---|---|---|---|---|
| alias | 仅列出同时获授权和映射的别名，按档派发 | 合法调用 1 次，另一档无映射返回 503，越权返回 403，总数仍为 1。只有地址的旧配置返回 503、计数 0，重复映射被拒 | pass | [网关测试](../../../src-tauri/src/agent_gateway.rs) configured_alias、legacy_endpoint、ambiguous_and_invalid |
| association | 伪造或跨档复用 ID 不建立上游归因 | 两个档案同名别名分别路由至 fixture/one 和 fixture/two，各一次。第二次携带第一次的入口 ID，得到不同 ID。两组记录独立，响应重复自报的标识、实际模型和渠道均保持空值 | pass | reused_ids_do_not_join_profiles_or_invent_upstream_attribution、unlinked_response_header_cannot_establish_request_identity |
| publication | 发布被占用时保留原指针 | Windows 文件锁阻止最终替换，原指针、原档、已有会话文件未变，候选目录清理，解除占用后能发布 | pass | [接管测试](../../../src-tauri/src/pi_takeover.rs) failed_pointer_replacement_preserves_previous_launch_and_source |
| restore | Pi 默认路由经接管后回到原档 | 不传模型覆盖。原上游接管前后各收 1 次 original-chat，受管上游只收 1 次 fixture/chat-v2，入口别名为 clasho-chat。原文件逐字节一致，临时文件不含 caller key 值 | pass | installed_pi_cli_110_uses_managed_takeover_and_restores_source_route |
| readback | 恢复读回匹配才提示待重载 | 匹配、不同模型、读回出错三项均通过，后两项提示未确认，均未标记验证成功 | pass | [卡片组件测试](../../../tests/components/PiTakeoverCard.test.tsx) checks the native route after deactivation |
| cli | 文本、工具、失败、取消可复测 | 文本 1 次，工具往返 2 次，拨号前失败 0 次，429 和首事件前后断流各 1 次，主动取消 1 次并在 5 秒内释放响应流。独立文本和工具测试指定了模型，默认选择由 restore 用例验证 | pass | agent_gateway::tests::installed_pi_cli_110_* |
| isolation | 无用户数据访问 | 有合成原档和临时档摘要，未采集独立文件访问跟踪，无法证明零访问 | unverified | isolate_pi_process |
| live_session | 切换期间旧进程持续存活 | 同一真实 Pi RPC 进程在接管前、接管后、恢复后三次响应 get_state，始终返回 original 和 original-chat。测试结束后关闭标准输入，进程自行退出 | pass | check_original_session、restore |
| desktop | 实机操作、键盘、托盘、125% 和 150% 缩放 | Windows 调试入口启动时注册系统深链，当前没有可用于该系统写入的获批隔离账户或 VM。仅构建桌面程序、测试组件和 CLI | unverified | [启动路径](../../../src-tauri/src/lib.rs) register_all |

## 隔离跟踪（2026-12-15 补测）

`isolation` 用例用 MSBuild FileTracker（`Tracker.exe` 4.0.30319，参数 `/e /m /k`，`FileTracker64.dll` SHA-256 `745845ddf45a2393976a23eecaeedc18415cc0efc52fd2abe30ed7dafb74be84`）在测试进程树外记录文件读写。直接运行产品测试程序，不经过 cargo，退出码 0：

    cc_switch_lib-2261782bfb6ae15e.exe agent_gateway::tests::installed_pi_cli_110_uses_managed_takeover_and_restores_source_route --ignored --exact --nocapture

真实安装在 `C:\Users\zhugu\.pi\agent\bin\pi.cmd`（`.pi` 链接到 `D:\zhugu-home\home\.pi`）；本次 `CLASHO_PI_CLI` 指向逐字节副本 `D:\Users\clasho\.tmp-pi-track\runtime\bin\pi.cmd`，`TEMP=D:\temp\User`，测试结果 `1 passed; 0 failed; finished in 3.00s`。

- 39 个读/写 `.tlog`（135270 字节），时间 17:57:44–17:57:46，覆盖测试进程与 5 个 node PID（12312、2716、27332、45456、47072）：`pi-launcher.js --version`、两次 `--print`、`--mode rpc --no-session`，以及各自的 `cli.js` 子进程。
- 正向对照：副本 runtime 路径出现 225 次；隔离 `synthetic-source-pi` 的 `models.json`/`settings.json` 与 `synthetic-app-root` 的 launch 文件出现在读日志。说明跟踪器确实捕获了测试与 Pi 子进程的文件访问。
- 负向：全部日志中 `C:\Users\zhugu` 与 `D:\zhugu-home` 均出现 0 次；本跑次 PATH 为 `C:\Program Files\nodejs;C:\Windows\System32;C:\Windows`，不含真实 `.pi\agent\bin`。既有桌面探针跑次曾记录读取该目录的 `fd.exe`/`rg.exe`；本跑次未出现该命中，也未重新归因其触发条件。若未来跑次的 PATH 或解析路径包含真实 bin，结论应收窄为“未读配置/状态，但读取了工具二进制”。
- 测试程序 SHA-256 `805caec69ea42bed7ea8226ccc3c5de73db6acfa39352cfd27fbc09aaa29c8a9`；副本 `pi.cmd` `c56ef3cdd441b3c00d49e6e36d4a163bbcc715bf32e4de3473ece96efd232c4b`，`pi-launcher.js` `249be6707a99f8783dc686eaa4bdca2c59ed51760cd50b99ed576f851109376e`。
- 边界：FileTracker 拦截文件 API，不是 ETW 抽样，也没有丢事件计数器；正向对照用于验证覆盖。它覆盖被跟踪进程树，脱离该树的进程不在覆盖内。副本运行避免读取真实安装的程序文件，不证明从真实安装路径启动时的访问集合；只覆盖该测试的一次运行。原始 tlog 留在本机 `.tmp-pi-track/trace-iso`，未入库。原表保留当时结论。

## 2026-12-15 当前用户隔离桌面跑次（Pi 28/43 部分）

按用户指示改用当前用户 + 隔离目录，不再创建一次性账户。候选：HEAD `6caa487`，debug `clasho.exe` SHA-256 `cb330f65930d39168b9782cdc24f1cc5e6e856342172241fdd2b99d40a1c2180`，Vite 7.3.0 在 `localhost:3000` 提供当前 checkout 的 renderer；同一 checkout 的 `dist` 为 index `812172f5…`、App `833f3ed5…`。环境：`HOME`/`USERPROFILE`/`APPDATA`/`LOCALAPPDATA`/`TEMP`/`CC_SWITCH_TEST_HOME`/`WEBVIEW2_USER_DATA_FOLDER` 均指向 `D:\Users\clasho\.tmp-pi-track\run4-1797332553`，`PI_CODING_AGENT_DIR` 初始为 `...\source`；应用由 MSBuild FileTracker 包裹。Vite 是独立于 Tracker 的进程，其读取工作树源码不计入 app/WebView 的隔离证据；本跑次是 dev-server 跑次，不等同于嵌入 `dist` 的独立候选。

- **接管**：卡内模型 ID 填 `clasho-chat` 后预览成功：「预览：original / original-chat → clasho / clasho-chat」；应用后 状态=已生效、已保存=是、验证=此切片中未验证、路由版本=`3c442f873a3f930e637ae987a5d3e187b9b94063934808e66d5a9314a1c1c170`、配置来源=隔离 source、来源摘要=`e920e4895133`。恢复后 状态=未应用、默认值回到 original/original-chat，并提示「已恢复，待重载」。
- **显式启动与实际子进程**：UI 选择项目 `...\project`、工具 `Pi`、共用目录，点「启动会话」；会话运行，Pi v1.10.0，状态行 `(clasho) clasho-chat`。子进程 argv：PID 50752 `node ...\runtime\bin\pi-launcher.js`、PID 34904 `node ...\pi-coding-agent\...\cli.js`，无 `--model`、`--agent-dir` 或其它参数。读取两进程实际环境：`PI_CODING_AGENT_DIR=...\home\.clasho\pi-profiles\default\launches\<session>`、`HOME`/`USERPROFILE`/`CC_SWITCH_TEST_HOME=...\home`、`PI_MANAGED_INSTALL_ROOT=...\runtime\install`；`CLASHO_CALLER_KEY` 存在（len 43，未打印值），argv 中不存在。
- **真实请求**：通过 `agent_workbench_input` IPC 向会话注入 `Reply exactly DESKTOP_FIXTURE_OK.`；fixture 收到 1 次 `fixture/chat-v2`，终端显示 `DESKTOP_FIXTURE_OK`。这是 backend→PTY→Pi 集成观测，不是 UI 键盘输入链。网关监听 43921，应用为 Pi 子进程的父进程。
- **错误恢复与结束**：三次 prompt 均通过 `agent_workbench_input` IPC 注入。fixture 切 500 后注入，终端显示 `Error: 502 ... upstream_rejected ...`，会话仍运行；切回 ok 后注入 `Recover now.` 得到 `DESKTOP_FIXTURE_OK`。点「结束会话」弹确认，确认后会话 `已退出 · 1`，Pi 进程退出。这是 idle 会话停止，不是活动请求取消。
- **文件访问跟踪**：FileTracker 仅记录到 app/WebView（54 个 `.tlog`，90,580 字节）；真实 `C:\Users\zhugu\.pi`、`D:\zhugu-home\home\.pi`、`C:\Users\zhugu\.omp`、`com.ccswitch.desktop` 前缀均 0 次；宽泛 `C:\Users\zhugu` 79 次为 PATH/工具发现目录（如 `C:\USERS\ZHUGU\`、TENCENT WETYPE 目录）。**缺口**：Pi 子进程未被 Tracker 记录，终端出现 `FTK2009 路径太长: \\?\...\home`；因此不能把「Pi 子进程零访问」写成已跟踪。Pi 子进程的隔离 env 配置已观测（`PI_CODING_AGENT_DIR` 指向隔离 launch），但其实际文件访问未验证。
- **未验证**：键盘输入链（UI→终端→Pi）、活动请求取消（in-flight）、Pi 子进程实际文件访问跟踪、托盘图标/面板（UIA 只见到任务栏按钮，未找到托盘项）与 150% 缩放；当前桌面仍为 125%（AppliedDPI=120）。真实 `.pi/agent/auth.json` mtime 仍为 2026-11-09；但真实 CC Switch 实例同时运行，不能据此断言其全部数据未变。

## 2026-12-15 当前用户隔离桌面跑次补充（run5：旧进程、键盘输入、活动取消尝试）

同一候选（HEAD `6caa487`，exe `cb330f65…`，Vite 7.3.0），改用短隔离根 `D:\r5`（`h`/`source`/`project`/`rt`/`trace`），FileTracker 不再出现 FTK2009。

- **旧进程存活（Pi 28）**：先在隔离 source 启动旧 Pi RPC（`node D:\r5\rt\bin\pi-launcher.js --mode rpc --no-session`，PID 10848/21788，`PI_CODING_AGENT_DIR=D:\r5\source`，环境无 `CLASHO_CALLER_KEY`）。UI 预览/应用接管（路由版本 `6bdd76bb…`）后，UI 选择项目 `D:\r5\project`、工具 Pi、共用目录并点「启动会话」；新 Pi（PID 40024/45984）运行，旧 Pi 10848/21788 在应用后、启动后及清理前均存活。
- **新会话子进程**：新 Pi argv 无 `--model`/`--agent-dir`；实际 env `PI_CODING_AGENT_DIR=D:\r5\h\.clasho\pi-profiles\default\launches\a8d4a6f9-...`、`HOME`/`USERPROFILE`/`CC_SWITCH_TEST_HOME=D:\r5\h`，`CLASHO_CALLER_KEY` 存在（len 33，未打印）；旧 Pi env 为 source 且无 key。对 launch 目录（4 个文件）与 source（4 个文件）按 key 值搜索命中 0；argv 无 key。
- **键盘输入链**：聚焦 xterm 后通过 CDP `Input.dispatchKeyEvent` 逐键输入 `Keyboard desktop probe.` 并 Enter；终端显示 `DESKTOP_FIXTURE_OK`，fixture 收到 `fixture/chat-v2` 请求。这是 UI→终端→Pi 的键盘输入链（CDP 输入事件，不是直接 IPC）。
- **活动请求取消尝试**：fixture 切 `slow`（首块后 sleep 8s）；在流中对 UI「中断（Ctrl+C）」点击，网关 evidence 显示该请求 8s 后 `completed`（无 `client_cancelled`）；再次用键盘 Ctrl+C，另一请求同样 8s 后 `completed`。因此活动请求取消在桌面未通过；idle「结束会话」仍不是活动取消。
- **访问跟踪**：短根后 FileTracker 记录 31 个 `.tlog`（54,188 字节），无 FTK2009；仅 app/WebView（无 node/Pi tlog）；真实 `.pi`、`.omp`、`ccswitch` 前缀 0 次，`user_zhugu` 48 次为 PATH/工具发现目录。Pi 子进程实际文件访问仍未验证。
- **未验证**：托盘、150%（当前 125%）、活动请求取消（本跑次尝试未成功）、Pi 子进程文件访问跟踪。

## 2026-12-15 run6 桌面补测（Escape 活动取消）

复用 `D:\r5` 短隔离根与已生效接管状态，在 UI 启动新 Pi 会话（`D:\r5\project`，状态行 `(clasho) clasho-chat`）。fixture 为 slow 模式（首块后 8s），通过 CDP 键盘事件输入 `Escape cancel test.` 并 Enter，1s 后按 Escape：

- 终端显示 `Operation aborted`，会话保持运行。
- 网关 evidence 请求 `d979ba9f-ea93-4f34-bfe0-3e71885c6249` 在 intent/forwarded 后记录 `outcome=client_cancelled`、`attemptCount=1`、`delivery=cancelled`。
- fixture 在 8s 后记录 `closed: ConnectionAbortedError`。
- 对照：UI「中断（Ctrl+C）」按钮与键盘 Ctrl+C 均未取消（run5：8s 后 `completed`、无 `client_cancelled`）。Pi 自带的提示为 `escape interrupt`；桌面活动取消需按 Escape，按钮标签/行为不一致。
- run6 的 fixture 没有 500 模式，键盘错误恢复未重跑；错误恢复仍以 run4 的 IPC 注入 500 → 502 → 恢复为准。

## 2026-12-15 run7 托盘面板与缩放约束

- 托盘图标位于 Windows 溢出区，UIA 名称为「Agent 网关: 未确认」；打开溢出后右键该图标，出现 `http://localhost:3000/tray-panel.html` 页面与独立 Tauri 窗口（rect 723,48,1343,808）。面板显示 配置/用量 tab、应用列表（含「Pi 已添加 1 家」）、轻量模式/打开主窗口/退出；点击「用量」后内容切换为当天/近 7 天/近 30 天/全部与「暂无数据」；点击「打开主窗口」后 panel `vis=False`，主窗 `vis=True`（rect 208,106,1342,814）。
- 关闭到托盘：向主窗发送 `WM_CLOSE`，应用日志「关闭请求已处理：最小化到托盘」，主窗 `vis=False`。随后在溢出区左键托盘图标：1 秒时主窗仍 `vis=False`，稍后窗口枚举显示可见，但日志没有左键唤回事件；**左键唤回未确证**，不记通过。右键面板与面板内动作是已通过的独立路径。
- 显示缩放：用户明确要求不改电脑设置；此前 `SPI_SETLOGICALDPIOVERRIDE` 返回 true 但 GET 仍 -1、`AppliedDPI=120`，未生效；Settings 选择未保留。当前仍 **125%**（`AppliedDPI=120`、`SPI_GETLOGICALDPIOVERRIDE=-1`）。150% 未验证，且不再尝试。

## 2026-12-15 run8 托盘左键唤回（消息级）与取消按钮标签

- 左击唤回在消息级确证：隔离实例关闭到托盘后，向其 `tray_icon_app` 宿主窗发送 Explorer 老协议回调（消息 6002、wParam=uID 2、lParam=`WM_LBUTTONUP`），主窗恢复可见并获得前台焦点；右键回调（`WM_RBUTTONUP`）创建并定位了托盘面板窗。这证明点击处理器与唤回路径（`handle_tray_icon_event` → `show_main_window`）本身工作。此前溢出窗合成鼠标点击未确证左击，是共享桌面上合成输入落点污染（期间主窗收到一次非预期 `WM_CLOSE`），不记为产品失败。
- 局限：物理鼠标点击仍未在干净桌面单独确证；150% 缩放未测（用户要求不改电脑设置）；桌面 Pi 子进程文件访问跟踪仍未完成。本条保持未勾选。
- 取消按钮标签已修复：Pi 会话的「取消请求」标签改为「取消请求（Esc）」（8 语言同步），与其他工具的「中断（Ctrl+C）」区分；Esc 发送行为不变（run6 与嵌入式终端复验已在桌面确证）。组件测试 `TerminalPane.test.tsx` 与语言一致性测试通过。桌面复验脚本 `terminal_smoke.py` 的按钮选择器同步为新标签后实跑通过（`result=pass`：慢流取消→同进程续接模拟 500→成功请求，上游计数 3，源配置未变）。

## 2026-12-15 run9 托盘物理点击确证与文件跟踪根因

- 物理点击确证：隔离实例关闭到托盘后，以 DPI 感知（PerMonitorV2）的真实鼠标移动+按下/抬起点击溢出窗内「Agent 网关: 未确认」图标中心，主窗恢复可见并获得前台焦点。此前合成点击失败的原因是点击进程非 DPI 感知、坐标被虚拟化；产品左击唤回路径本身无故障。
- 桌面 Pi 子进程文件访问跟踪的漏捕获根因已定位：产品以 `CREATE_SUSPENDED` + `PROC_THREAD_ATTRIBUTE_JOB_LIST` 将 Pi 分配到独立 Job 后手动恢复（`agent_workbench/pty.rs`），MSBuild FileTracker 按被跟踪进程树与 Job 跟踪，必然漏掉该子树（run5 的 31 个 tlog 无 node 与此一致）；测试程序直启路径的子进程则可被跟踪（既有证据）。改用 ETW/ProcMon 连续跟踪需管理员权限，当前执行身份非提升且无 ProcMon，故桌面路径的实际文件访问仍未跟踪，保持未验证。

## 复验

在桌面工作树运行。先将 `CLASHO_PI_CLI` 指向已核对的本机 Pi 启动器。最终同一测试程序串行执行两组筛选，第一组 92 项通过，另 8 项在第二组显式启用并全部通过。组件 27 项通过，类型检查、渲染构建、Rust 格式和 Windows 调试构建通过。Vite 提示部分分块较大、浏览器数据过期。`task_verify` 无可执行入口或可识别基线，未运行。

```powershell
cargo test --locked --offline --manifest-path src-tauri/Cargo.toml --lib -- agent_gateway:: pi_takeover:: agent_workbench::tests:: agent_workbench::pty::tests::environment services::pi_state::tests:: --test-threads=1
cargo test --locked --offline --manifest-path src-tauri/Cargo.toml --lib installed_pi_cli_110 -- --ignored --test-threads=1 --nocapture
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo build --locked --offline --manifest-path src-tauri/Cargo.toml --bin clasho
node_modules/.bin/vitest.cmd run tests/components/PiTakeoverCard.test.tsx tests/components/Workbench.readback.test.tsx
pnpm typecheck
pnpm build:renderer
```
