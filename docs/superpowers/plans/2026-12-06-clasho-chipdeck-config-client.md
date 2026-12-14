# Clasho 芯舟配置客户端：本机只读预检计划

> 状态：本机只读阶段实现/验证完成，业务读写仍禁用。已完成候选身份核对、版本检查与两项帮助可达性检查；不实现 workspace 查询、业务配置读取或任何写入。

**目标：** 在本机建立一个安全的芯舟 CLI 候选检查面板，确认候选身份与版本，并检查两个帮助命令是否可达；将业务契约未验证项展示给用户。此阶段不连接业务 workspace，不读取或更改芯舟配置，不调用推理端点。

**范围与边界：** Convia 仅对用户明确选定的 CLI 执行结构化 argv 调用。允许的调用仅为 `--version`、`help --command model.manage` 和 `help --command task.status`；不得传入 `--data-root`、workspace ID、配置路径、输入文件、凭据或业务 action。不得启动旧 WPF 入口、访问内部 Host 通道、写入芯舟文件/数据库，或探测外部模型服务。业务查询与业务写入 UI 均保持 disabled。

## 本机预检实施

- [x] 核对用户选择的路径、全运行文件 SHA-256 和版本输出。manifest 只证明完整性，不证明官方来源/签名；本机预览包来源未认证时显示 blocker，仍允许上述非业务检查。路径/文件变化使旧结果失效。
- [x] 通过不经 shell 的参数数组分别调用 `model.manage` 与 `task.status` 的帮助入口；命令超时、退出状态和安全解析出的版本均记录为脱敏本机诊断；不保存或展示原始帮助输出，不得把帮助中声明的 action 当作已实现能力。
- [x] 只核验 `help --command model.manage` 与 `help --command task.status` 两项帮助命令是否可达，并记录各自退出状态；不得依据帮助文本推断任何业务能力。公开契约版本、workspace 身份路由、业务 schema、支持动作和权威状态来源均作为 `unverified` blocker 展示，不用业务命令补测。
- [x] 验证文件选择器取消后保留当前候选和有效报告；实际路径变化、清除选择（若界面提供该动作）或面板卸载时，使旧结果失效并抑制迟到回执。另验证超时、无效编码、非零退出和异常大输出均安全结束；UI 不提供执行中取消按钮，后台按 deadline 结束。仅使用隔离临时夹具验证，不读取或哈希用户真实配置库。真实候选只运行版本与帮助命令；未做文件访问/网络 trace，均记为 `unobserved boundary`，不据此宣称零读取或零网络。
- [x] UI 显示两个帮助命令的可达状态，并将业务动作与接口验收显示为 `unverified`；所有业务读写操作保持禁用，不能以 CLI 单独通过宣称桌面接入完成。

## 本机只读契约

### 命令签名与返回契约

桌面命令为 `check_chipdeck_candidate { executablePath: string }`，仅在用户显式点击检查后调用。返回包含候选路径、版本检查、`model.manage`/`task.status` 两项帮助检查、只读状态与 `blockers`；不得包含业务配置、凭据或工程内容。实际进程参数只允许 `--version`、`help --command model.manage`、`help --command task.status`，help 不支持 `--json`，不得追加该参数。

`executablePath` 为空、不是允许的本机程序、完整性校验失败或程序在检查中被替换时拒绝执行并显示对应 blocker。`.cmd` 仅接受严格匹配的已知 shim，随后直接调用 bundle 的 `runtime/node.exe` 与 `app/bin/embit.mjs`，不经 shell，不解析任意脚本。每命令 deadline 为 5 秒，每输出流最多 64 KiB，严格解码 UTF-8；非零退出、超时、非法编码或输出超限按该项失败记录。文件选择器取消时保留当前候选和有效报告；只有选定路径实际变化、显式清除选择（若界面提供该动作）或面板卸载才使旧报告失效，卸载后的迟到回执不得更新界面。业务读写固定 disabled；blockers 明确列出公开契约版本、workspace 身份路由、业务 schema、支持动作与权威状态来源均未验证，以及业务操作禁用。

正确：选定候选后显式运行上述三个非业务命令，只报告两个帮助命令的可达状态及固定未验证 blockers。错误：为获得 JSON 给 help 加 `--json`，或从帮助声明推断任何业务能力已交付。

| 项目 | 允许行为 | 禁止行为 |
|---|---|---|
| 进程启动 | 用户显式选择候选；结构化 argv；有界超时/输出 | shell 拼接、自动发现后执行、启动旧 UI/服务 |
| 命令 | `--version`、`help --command model.manage`、`help --command task.status` | list/inspect/effective/validate/test/publish/bind/rollback 等业务 action |
| 文件与数据 | 读取候选程序身份所需的元数据 | `--data-root`、workspace 数据、配置文件/数据库读写、临时业务输入文件 |
| 网络 | 不发起网络请求 | workspace 服务、上游 API、管理 API 或其他端点探测 |
| 结果 | 只显示候选身份、版本和帮助命令可达状态，并列明业务契约的 `unverified` blockers | 把 help、版本、退出码或本地任务账本冒充业务能力/权威回执 |

## 本机验证记录（2026-12-14）

本机显式选定候选的脱敏标识为 `embit.cmd`（仅记录文件名，未记录绝对路径），版本输出为 `embit 0.1.0-alpha.1`，候选包 SHA-256 为 `1e2177bc5cb8af1245479181c5e97050976990efbbd91d01346814540cd5b4a3`。该 alpha 是本机候选，不能称作公开发行版本。候选 smoke 为 1 passed，只执行 `--version`、`help --command model.manage`、`help --command task.status`，并确认报告保留 `public_contract_version_unverified` 与 `supported_actions_unverified` blockers、配置读写均为 false。脱敏记录见[本机候选 smoke 报告](../../../evidence/chipdeck/20261214-local-candidate-check/REPORT.md)。

`cargo test chipdeck::tests`：8 passed、0 failed、2 ignored；显式候选 smoke 是独立的 1 passed 跑次，不与该套件计数合并。前端 ChipDeck 组件/API 共 18 项、Workbench settings 14 项、locale coverage/parity 共 51 项通过；typecheck、format、rustfmt、`git diff --check`、`pnpm build:renderer` 通过。

候选官方来源/签名认证、公开业务契约、workspace 身份路由、同版 schema 与权威操作回查仍是 blocker；配置读取与写入保持 disabled。本次使用隔离临时夹具验证，不读取或哈希用户真实配置库。未运行候选文件访问或网络 trace，属于 `unobserved boundary`；不将其表述为已证明零读取或零网络。
## 后续准入条件（不属于本阶段）

只有芯舟发布同版公开契约后，才另行修订规格并评估业务查询或写入。后续各阶段必须分别证明：workspace 身份隔离和未知 workspace 拒绝；同版请求/响应 schema；操作权限与预览语义；远端权威 `OperationId` 回查、幂等及恢复；隔离测试 workspace 的读写与回滚。不能证明的能力继续禁用。单机 Windows 可用本机隔离账户、独立临时目录、回环假上游和可恢复测试数据完成对应验证；仅真实远端权威账本等确实需要外部服务的证据，才单项标为 `unverified`。

## 历史预检记录（2026-12-14）

本机复制包 `embit 0.1.0-alpha.1` 的 `chipdeck` 兼容入口版本与帮助命令可运行；复制包 222 个文件哈希核对通过，但它不是公开发行包，不能与源码中的 `runtime/product.json` `0.1.0-1` 混为同一候选。此前曾运行带未知 workspace 的只读 `model.manage list`，发现它仍读取 `--data-root/ModelConfiguration` 本地目录；`task.status` 只查本地任务账本，且 `effective`、写动作未实现。该旧探测未创建当时不存在的数据目录，也未改配置或发起模型请求。该行为是历史发现，不构成本阶段允许传 `--data-root` 或继续执行业务 action 的授权。

## 验收

- [x] 使用候选身份变化、帮助成功/失败、文件选择器取消时保留候选与有效报告、路径变化/清除选择（若支持）/面板卸载后的迟到结果抑制、超时、畸形输出和超大输出做本机测试；仅使用隔离临时夹具验证，不读取或哈希用户真实配置库。真实候选只运行版本与帮助命令；未做文件访问/网络 trace，均记为 `unobserved boundary`，不据此宣称零读取或零网络。
- [x] 用固定 argv 测试确认没有 `--data-root`、workspace 参数或业务 action。真实候选只运行版本与帮助命令；未做文件访问/网络 trace，均记为 `unobserved boundary`，不据此宣称零读取或零网络，测试替身不能代替真实候选能力。
- [x] 界面只呈现候选身份、版本、帮助命令可达状态及 `unverified` blockers；业务查询、预览和写入全部禁用。
- [x] 记录候选路径脱敏标识、版本、SHA-256、命令、退出状态、超时与验证结果；不收集凭据、工程内容或业务配置。
