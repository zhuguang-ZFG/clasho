# Clasho 首条 Pi 桌面预览：本机验证计划

> 2026-12-14 修订：NewAPI 与阶段 0 网络实验已退出当前前置条件。本计划使用本机真实 Pi、Convia AgentGateway 与回环受控假上游，不连接 NewAPI、不创建渠道、不触碰用户现有配置。历史阶段 0 报告不能代替当前链路证据。

**目标：** 在当前一台 Windows 电脑上，以独立 Pi 配置跑通「配置通用 provider → 接管 → 真实文本/工具流 → 请求证据 → 恢复原路由」，验证鉴权、模型授权、失败语义与取消。

**结构：** 真实 Pi → 本机回环 AgentGateway → 受控回环假上游。假上游实现约定的兼容协议、nonce、工具结果和故障注入，并独立计数。全程使用隔离 `PI_CODING_AGENT_DIR`、临时合成数据和非生产凭据。Caller key 仅注入受管子进程环境，不写入模型/设置文件、命令行或全局环境。

**关联：** [产品总规格](../specs/2026-12-06-clasho-design.md)、[工作台 Agent 契约](../specs/2026-12-06-clasho-workbench.md#41-agent)、[交付与验收](../specs/2026-12-06-clasho-delivery.md)。不验收暂停的网络接管、NewAPI、渠道、用量、芯舟业务操作或旧工具替代。

## 任务 0：固定本机输入与仪器

- [x] 记录桌面源码/构建身份、锁文件摘要、Windows/WebView2 版本和临时数据目录；当前工作目录无 Git 元数据时记录文件摘要及构建产物身份，不编造提交。候选及临时目录见[2026-12-15 模型映射与恢复](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。
- [x] 固定真实 Pi 可执行文件路径、版本与 SHA-256。原基线为 Pi 1.8.0；使用其他本机版本时单独记录，不能继承原版本结论。Pi 1.10.0 本机 smoke 只证明该跑次链路，不替代完整放行矩阵。本机实际跑次固定 `@earendil-works/pi-coding-agent` 1.10.0 与 launcher/hash，脱敏记录见[PI-PREVIEW 局部跑次](../../../evidence/pi-desktop-preview/20261214-local-pi110-text-smoke/REPORT.md)；1.8.0 未安装，不能继承其结论。
- [x] 准备无项目级覆盖的隔离 Pi 配置；记录原档和临时档摘要，确认不读取或改写用户现有 Pi/OMP/CC Switch 数据。**2026-12-15 独立跟踪**：MSBuild FileTracker 覆盖测试进程树与 Pi 的 version/print/rpc 子进程，39 个读/写日志中 `C:\Users\zhugu` 与 `D:\zhugu-home` 均为 0 次；副本 runtime 与合成档为正向对照。见[模型映射与恢复报告的隔离跟踪节](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。
- [x] 启动回环假上游，固定协议和模型映射；以正向/负向仪器自检证明能记录请求与双发。所有计数只含合成请求标识，不记录秘密。本机真实 Pi 文本 smoke 记录 1 次回环请求；AgentGateway 定向测试验证拒绝路径为 0 次派发和成功路径恰为 1 次派发，见局部跑次报告。

## 任务 1：模型授权与通用 endpoint

- [x] 通过通用自定义 OpenAI-compatible provider 配置假上游 endpoint 与模型，发布稳定模型别名；没有上游映射时 fail closed。回环配置文件实测 clasho-chat → fixture/chat-v2，缺映射返回 503 且零派发。见[2026-12-15 模型映射与恢复](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。
- [x] 缺失/撤销 caller key、越权模型和不支持协议均在入口被拒，上游增量计数为 0；合法授权只到达指定 endpoint 一次。`cargo test --offline --lib agent_gateway::tests` 通过 25 项；真实 Pi 1.10.0 smoke 另证明合法调用恰好到达指定回环上游一次。见局部跑次报告；这里只验本机 gateway/fake upstream，不代表真实业务后端。
- [x] 工作台显示 provider/model、路由版本与待验证状态；配置保存或读回不能标“已验证”，不显示渠道/用量或管理 API 能力。已核对 PiTakeoverCard 的 defaultsAfter、activeGeneration、savedNotVerified 及其组件测试。

## 任务 2：接管、冲突与恢复

- [x] 对隔离 Pi 档预览 → 暂存新代际 → 校验 → 单写者锁下发布自有活动指针；仅改自有 `providers.clasho` 和默认 provider/model，不写 `auth.json`。
- [x] 预览后改档、同名非自有 provider、发布中断或不能取得稳定输入时拒写，原档和用户进程保持完整，无半截活动指针。Windows 拒绝替换活动指针时保留原代际，解锁后发布成功。旧 Pi 会话三次 RPC 读回保持原路由。见[2026-12-15 模型映射与恢复](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。
- [x] 仅由显式操作启动新 Pi 会话；不以 `--model` 覆盖待验默认值，不结束旧进程。caller key 只进该子进程环境。接管探针未指定模型，旧进程存活且新会话配置不含 key 值。工作台显式启动及实际子进程环境仍待桌面验收。**2026-12-15 部分证据**：`agent_workbench::pty::tests::a_real_child_prints_the_managed_pi_environment` 用产品 `pi_environment` 覆盖在 ConPTY 下启动惰性 PowerShell，仅打印两项环境变量，断言子进程实际收到 `PI_CODING_AGENT_DIR` 与 `CLASHO_CALLER_KEY`（反向验证改掉注入值后用例失败并已还原）；`agent_workbench::tests::an_isolated_pi_start_keeps_the_caller_key_out_of_argv` 断言 key 不在 argv 且 `--model`／`--agent-dir` 重定向被拒。**仍缺**：工作台 UI 显式启动路径与实际子进程 argv/env 的桌面观测及旧进程存活，本条保持未勾选。**2026-12-15 桌面部分证据**：以一次性本地用户（进程属主核实为 `朱光\clashoui312508`，我的真实应用数据目录 mtime 未变）在真实桌面启动调试版；「新建会话」流程为显式两段式：文案「选择项目目录和本机工具，点击「启动会话」后才会运行」，需先选项目目录、命令行工具或可执行文件，再点「启动会话」；「名称与启动参数」默认折叠、展开后是空的可选参数框（每行一个），UI 未提供模型选择项。**注意**：空参数字段只说明默认不覆盖，不能据此推断运行期 argv；「key 不进 argv、`--model`／`--agent-dir` 被拒」由后端用例 `an_isolated_pi_start_keeps_the_caller_key_out_of_argv` 单独证明。**仍缺**：工作台点击「启动会话」后的实际子进程 argv/env 观测与旧进程存活，需该一次性用户内安装 Pi 才能进行。**2026-12-15 当前用户隔离桌面证据**：按用户指示改用当前用户 + 隔离目录（不再创建一次性账户）；UI 选择项目/工具并点「启动会话」后，Pi 1.10.0 会话运行，状态行 `(clasho) clasho-chat`。实际子进程 argv 为 `node ...\runtime\bin\pi-launcher.js` 与 `node ...\pi-coding-agent\...\cli.js`，无 `--model`、`--agent-dir` 或其它参数；读取实际环境得到隔离的 `PI_CODING_AGENT_DIR=...\home\.clasho\pi-profiles\default\launches\<session>`、`HOME`/`USERPROFILE`/`CC_SWITCH_TEST_HOME=...\home`、`PI_MANAGED_INSTALL_ROOT=...\runtime\install`，`CLASHO_CALLER_KEY` 仅在该子进程环境（len 43，未打印值），argv 中不存在。旧进程存活与 key 不进配置由既有 CLI 用例与本条前述证据覆盖。见[桌面跑次](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。**仍缺**：桌面跑次没有保留一个旧 Pi 进程做启动前后的存活核验；本条保持未勾选。**2026-12-15 run5 桌面证据**：短隔离根 `D:\r5` 下先启动旧 Pi RPC（PID 10848/21788，source 配置，env 无 `CLASHO_CALLER_KEY`）；UI 预览/应用接管后选择项目与 Pi 工具启动新会话，新 Pi（PID 40024/45984）argv 无 `--model`/`--agent-dir`，env 为隔离 launch 目录且含 `CLASHO_CALLER_KEY`（len 33，未打印）；旧进程在应用后、启动后及清理前均存活，旧 env 无 key；launch/source 文件按 key 搜索 0 命中。见[run5 桌面跑次](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。本条现勾选。
- [x] 恢复后读回原默认 provider/model，并以原路由探针证明恢复；如设计需要用户重载，准确显示“已恢复，待重载”，不能宣称已验证。原路由前后共收到两次请求，受管上游仅一次。卡片组件验证匹配、不同及读取失败三种结果。见[2026-12-15 模型映射与恢复](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。
- [x] Pi 1.10.0 本机 backend/session 子项：使用产品 `preview → apply → prepare_launch` 和绑定 generation 的 caller grant，托管路由恰收 1 次请求；恢复后原路由累计 2 次、托管上游仍为 1 次，`models.json` 与 `settings.json` 字节还原且 takeover state 为 `None`。这不覆盖桌面 UI 操作。见[局部跑次](../../../evidence/pi-desktop-preview/20261214-local-pi110-text-smoke/REPORT.md)。

## 任务 3：真实流量与故障矩阵

- [x] 真实 Pi 文本请求返回约定 nonce、流正常结束，入口请求标识与假上游计数可关联。Pi 1.10.0 本机 smoke 通过，stdout 含 `LOCAL_PI_SMOKE_OK`，回环计数为 1，同一 request ID 关联唯一 intent/forwarded evidence 行；完整 PI-PREVIEW 仍未放行。见[PI-PREVIEW 局部跑次](../../../evidence/pi-desktop-preview/20261214-local-pi110-text-smoke/REPORT.md)。
- [x] 真实 Pi 工具调用与工具结果回传完成（Pi 1.10.0 本机局部 smoke）：只启用内置 `read` 读取临时合成夹具，两次回环上游请求分别关联独立 request ID 及 intent/forwarded evidence，工具结果回传后得到约定回复；没有启用 shell、网络、编辑或写入工具。见[PI-PREVIEW 局部跑次](../../../evidence/pi-desktop-preview/20261214-local-pi110-text-smoke/REPORT.md)。这仅通过该工具往返用例，不能替代接管/恢复和桌面验收。
- [x] 分别注入拨号前失败、收齐请求但首包前断开、首包后断开、明确错误/限流和客户端取消。预发送失败上游计数 0；其余每次意图最多接收一次；结果未知不重发，取消传播并回收连接。
- [x] 真实 Pi 1.10.0 的合成 429 子项：上游恰收 1 次；同一请求 ID 关联 intent 与 `upstream_error`，终态为 429 且 `attemptCount=1`，恢复后 takeover state 为 `None`。
- [x] 2026-12-15 真实 Pi 首个 SSE 事件前后分别断流，均报告失败且上游只收到 1 次请求。首事件前记为 unknown，首事件后记为 stream_interrupted。主动取消和拨号前失败也已通过，见[故障矩阵](../../../evidence/pi-desktop-preview/20261215-local-pi110-failure-matrix/REPORT.md)。见[局部跑次](../../../evidence/pi-desktop-preview/20261214-local-pi110-text-smoke/REPORT.md)。
- [x] 关闭客户端/上游自动重试；伪造请求 ID、丢失关联或跨配置重用 ID 不产生虚假 provider/model 归因，缺失证据字段保持未知。已关闭网关 HTTP 自动重试，实测跨档复用入口 ID 及重复响应标识不产生归因。见[2026-12-15 模型映射与恢复](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。

## 任务 4：本机桌面与证据

**2026-12-15 嵌入式终端复验**见[原生桌面报告](../../../evidence/pi-desktop-preview/20261215-terminal-pane/REPORT.md)。125% 缩放下默认渲染参数两次、软件模式一次通过。Pi 1.10.0 的“取消请求”按钮发送 Escape，慢流取消后同一进程能继续处理模拟 500 和下一条成功请求。已确认显式结束会话后进程退出。系统 150% 缩放、桌面 Pi 子进程文件访问跟踪仍未确认；托盘左键唤回已物理确证（run9，针对指定隔离实例的图标，桌面上同存其他托盘图标），任务保留未勾选。

- [ ] 在真实桌面操作 Agent 详情、接管、取消、错误恢复与托盘；检查键盘及 125%/150% 缩放。HTML 原型或仅 CLI 结果不能替代桌面验收。**2026-12-15 桌面部分证据**：同一一次性用户下实测：Agent 页渲染「本机会话 0 个运行中 · 共 0 / 16 个会话」、Agent 网关「未确认」、Pi 配置接管卡显示 状态=未应用、已保存=否、基础 URL=`http://127.0.0.1:43921/v1`、模型/默认供应商/路由验证=未确认，并有 预览/应用/恢复 三个按钮；键盘 Ctrl+1/2/3 在 Agent、文档、设置之间切换成功；关闭主窗口后进程仍存活（任务栏按钮仍在、进程未退出）；**托盘图标与托盘面板交互未验证**。缩放：本机实际为 **125%**（`AppliedDPI=120`，物理 1920×1200、逻辑 1536×960），上述界面均在该缩放下渲染正常。**仍缺**：接管/取消/错误恢复的真实操作（需一次性用户内已安装 Pi）、托盘图标与面板交互、**150%** 缩放未测；文档区显示「此版本不包含隔离的原生阅读器」，故该调试构建不能用于阅读器桌面验收。**2026-12-15 当前用户隔离桌面补充**：按用户指示改用当前用户 + 隔离目录，在真实桌面实测：接管卡预览→应用→恢复（状态/默认值/路由版本见报告）；选择项目与 Pi 工具后点「启动会话」，Pi 1.10.0 运行在 `(clasho) clasho-chat`；经 `agent_workbench_input` IPC 注入的请求返回 `DESKTOP_FIXTURE_OK`（backend→PTY→Pi 集成观测，不是键盘输入链）；fixture 切 500 触发 `502 upstream_rejected`，切回后恢复 `DESKTOP_FIXTURE_OK`；「结束会话」确认后会话 `已退出 · 1`。子进程 argv/env 见[桌面跑次](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)。三次 prompt 均通过 `agent_workbench_input` IPC 注入，不是终端键盘桌面输入；「结束会话」是在 idle 状态停止会话，不是活动请求取消。**仍缺**：键盘输入链（UI→终端→Pi）、活动请求取消（in-flight）、Pi 子进程实际文件访问跟踪、托盘图标/面板、150% 缩放；本条保持未勾选。**2026-12-15 run5 桌面补充**：CDP 键盘事件逐键输入 prompt+Enter 触发真实请求并返回 `DESKTOP_FIXTURE_OK`，键盘输入链通过；活动请求取消尝试失败：慢流中对「中断（Ctrl+C）」与键盘 Ctrl+C 均未取消，网关 evidence 8s 后 `completed`、无 `client_cancelled`。Pi 子进程文件访问仍未跟踪（31 个 tlog 无 node）；托盘、150% 仍未测。本条保持未勾选。**2026-12-15 run6 桌面补测**：慢流中按 Escape 触发 `Operation aborted`，网关 evidence 记录 `client_cancelled`（attemptCount 1），fixture 记录 `ConnectionAbortedError`，会话保持运行；活动请求取消通过（正确键为 Escape，UI「中断（Ctrl+C）」按钮与键盘 Ctrl+C 未取消，属按钮标签/行为不一致）。仍缺：Pi 子进程实际文件访问跟踪、托盘、150%；本条保持未勾选。**2026-12-15 run7 托盘补充**：右键溢出区托盘图标打开 `tray-panel`，用量 tab 切换与「打开主窗口」（panel 隐藏、主窗 visible）通过；关闭到托盘后左键唤回未确证（1 秒时仍 hidden，后短暂可见但无左键事件日志），不记通过。用户要求不改电脑设置；显示缩放仍 125%（AppliedDPI=120、override=-1），150% 保持未验证且不再尝试。仍缺：150%（用户要求不改电脑设置，不再尝试）、Pi 子进程实际文件访问跟踪；本条保持未勾选。**2026-12-15 run8 补充**：Pi 取消按钮标签已改为「取消请求（Esc）」与 Escape 行为对齐（8 语言同步，组件测试通过）；向托盘宿主窗发送 Explorer 左击回调消息后主窗恢复可见并获焦，左击唤回路径消息级确证（见[模型映射与恢复报告 run8](../../../evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md)）。**2026-12-15 run9 补充**：DPI 感知的真实鼠标物理点击溢出窗图标后主窗恢复可见并获焦，托盘左键唤回物理确证（消息级之外的独立证据，见报告 run9）；桌面 Pi 文件跟踪漏捕获根因已定位（`CREATE_SUSPENDED`+Job 分配逃逸 FileTracker 进程树），ETW/ProcMon 连续跟踪需管理员权限、当前身份非提升且无 ProcMon，保持未验证。
- [x] 修改完成后执行仓库实际可用且与变更相关的测试/类型检查/构建；记录命令、结果与缺口。不存在可识别 `task_verify` 基线时明确该项未运行，仍完成其余可执行检查。结果见局部跑次的仓库回归记录。
- [x] 将 `gateId=PI-PREVIEW` 的脱敏局部跑次保存到 `evidence/pi-desktop-preview/20261214-local-pi110-text-smoke/`，包含候选身份、各已运行用例的 expected/observed/result、请求计数与证据引用。尚未运行的完整矩阵仍逐项保留为 `unverified`。

## 放行

本机可以完成的项必须实测，不能因只有一台电脑而整体留空。仅确实依赖隔离 VM、真实外部后端或当前不具备的客户端版本的具体项可记 `unverified`，同时写明依赖、已做的本机替代检查及不能替代的部分。关键文本/工具流、鉴权零越权转发、防重放、取消、接管/恢复和真实桌面操作缺项时，不宣称完整 Pi 桌面预览通过；单次 smoke 按实际版本和范围单独报告。
