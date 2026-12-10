# Clasho 首条 Pi 桌面预览 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在阶段 0 四项门槛通过之后，用固定 Windows 桌面候选与隔离 Pi 配置档，跑通「建渠道 → 选模型 → 接管反代 → 真实文本／工具流 → 归因 → 恢复原路由」，并证明越权零转发、超时／取消语义与接管冲突拒写。

**Architecture:** 复用阶段 0 已放行的受管 NewAPI 候选与实验观测手段；在 Clasho 桌面工作树上启用首条 Pi 产品链（非 HTML 原型）。Pi 使用独立 `PI_CODING_AGENT_DIR` 与 Clasho 私有活动代际指针；Caller key 只进受管子进程环境。本计划不验收 OMP、系统代理／TUN 联合、旧工具退役或芯舟。

**Tech Stack:** Windows x64 桌面基线（权威文档树外的实现工作树 `.worktrees/clasho-public`，分支 `feat/clasho-workbench`）；阶段 0 锁定的 NewAPI／观测夹具；固定 [Pi 1.8.0](https://github.com/earendil-works/pi/tree/867444aa64f64a5dd69efe74a620530fa5fd37ea)（`867444aa64f64a5dd69efe74a620530fa5fd37ea`），另记录可执行文件或发行包 SHA-256。Python 3.12 `unittest`、现有 `task_verify` 基线。

**Spec:** [分期交付 · 首条 Pi 桌面预览](../specs/2026-12-06-clasho-design.md#分期交付与放行矩阵)、[Pi／OMP 接管契约](../specs/2026-12-06-clasho-design.md#piomp-接管契约)、[交付声明 · Pi 桌面预览](../specs/2026-12-06-clasho-delivery.md#5-声明与放行)、[工作台 Agent 界面](../specs/2026-12-06-clasho-workbench.md#41-agent)。前置：[阶段 0](2026-12-06-clasho-phase0.md)。不替代 [桌面阅读器](2026-12-06-clasho-desktop-reader.md) 或 [芯舟停车场](2026-12-06-clasho-chipdeck-config-client.md)。

## Global Constraints

- **阶段 0 未放行则本计划整轨 `unverified`**，不得用部分桌面 UI 或上游 CC Switch 代理能力冒充 Pi 预览通过。
- 只使用授权隔离数据目录、隔离 Pi 档与实验／受控上游。禁止切换用户现有 Pi／OMP、生产 NewAPI、真实订阅或本机长期配置。
- 首批只做 **Pi**；OMP、网络联合、渠道试请求、阅读器、芯舟均不在本计划放行范围。
- 接管遵循设计稿：只新增／更新自有 `providers.clasho`；只替换 `defaultProvider`／`defaultModel`；不写 `auth.json`；不原地覆盖非受管文件；冲突、外部修改、同名非自有 provider 一律拒写并保留原档。
- Caller key 不写入 `models.json`／`settings.json`、命令行或全局环境；OMP 相关字面量规则不适用于本 Pi 轨，但仍禁止把占位名称当凭据。
- 验收夹具关闭外层重试（Pi：`retry.provider.maxRetries=0` 等设计稿约束），以入口与上游计数证明无额外生成请求。
- 证据写入 [`evidence/pi-desktop-preview/`](../../../evidence/pi-desktop-preview/)；夹具源码约定 [`validation/pi-desktop-preview/`](../../../validation/pi-desktop-preview/)（创建前视为未就绪）。字段对齐 delivery §2。
- 不修改操作员既有测试策略；新增断言先审查。`task_verify` 未覆盖记 `unverified`。

## Review Focus

1. **阶段 0 证据漂移**：Pi 跑次使用的受管后端／补丁哈希与阶段 0 放行锁不一致 → 整轨无效。
2. **保存 ≠ 已验证**：工作台「已保存」或配置读回不能升级为 Agent「已验证」；须真实客户端请求。
3. **越权与伪造 ID**：错误 caller key、越权模型、伪造／跨实例请求 ID 须零上游转发，且不产生错误渠道归因。
4. **超时相位**：连接前失败、首包前断开、首包后断开、明确上游错误、客户端取消的交付语义与重试边界须可区分；未知结果不重发。
5. **冲突拒写**：预览后原档被改、旧进程仍占用、发布失败时不得留下半截 Clasho 代际指针冒充已接管。

## 固定输入与文件职责

下表是本预览的**起始基线**，不是发版承诺。替换候选须重跑受影响门槛。

| 组件 | 验证基线 | 用途 |
|---|---|---|
| 阶段 0 放行锁 | `evidence/phase0/` 中四项 `pass` 指向的同一 `inputs.lock`／产物哈希 | 受管 NewAPI 与观测前提；缺失则本计划不开始产品断言 |
| Clasho 桌面工作树 | `.worktrees/clasho-public`（记录实际 `sourceCommit`） | 工作台与反代入口 |
| Pi | `867444aa64f64a5dd69efe74a620530fa5fd37ea` + 实测 SHA-256 | 真实客户端 |
| 实验上游／计数 | 阶段 0 同源或经审查的后继夹具 | 文本／工具流、超时、取消、越权计数 |

| 路径 | 职责 |
|---|---|
| `validation/pi-desktop-preview/` | 输入锁、脱敏夹具、Pi 启动封装、计数断言（创建后填入计划执行） |
| `evidence/pi-desktop-preview/<run-id>/` | `gateId=PI-PREVIEW` 报告与用例行 |

## 任务 0：锁定前置与桌面候选身份

- [x] 确认 `evidence/phase0/` 中 P0-1…P0-4 均有 `result: pass`，且指向同一输入锁与候选产物；任一缺失、`unverified` 或哈希不一致则停止，本计划全部保持未验证。2026-12-09 已核对：`final-status` 四项 PASS，同一锁／ISO，`bindings` 16/16；后续桌面候选与 Pi 身份仍按下列任务记录。**已知缺口：P0-4 verifier 46/46 PASS，但 phase0 计划中的独立 proxy-only 与代理命中子断言未验证；本计划可按该缺口继续开发，`PI-PREVIEW` 放行前须关闭或明确接受风险。**
- [x] 记录桌面工作树 `sourceCommit`、前后端锁文件摘要、Windows／WebView2 版本、隔离数据目录与构建入口；确认候选不自动连接生产上游、不读取用户现有 `~/.cc-switch`。2026-12-10：`sourceCommit=e4637b8`，`pnpm-lock=ff6290ed…`，`Cargo.lock=72845c6a…`，Windows `10.0.26300.9974`，WebView2 `158.0.4370.61`；默认数据目录 `~/.clasho`，`default_data_directory_does_not_use_cc_switch_database` 通过，Pi 默认 `baseUrl` 为回环 `127.0.0.1:43921`。**范围：源码／配置层；启动期网络探针未运行。**
- [x] 固定 Pi 可执行文件／包 SHA-256 与 `--version`；准备空的隔离 `PI_CODING_AGENT_DIR` 与无项目级模型覆盖的夹具设置。2026-12-10：Pi `1.8.0`，CLI bundle `e79626f2…`，包树 `aa0b58bf…`；空临时档仅生成 `{}` 的 `auth.json`／`models-store.json`，无 `settings.json` 或模型覆盖。
- [x] 建立或审查 `validation/pi-desktop-preview/` 输入锁；预检仪器：已知合法请求能被上游计数，已知越权路径计数保持 0。2026-12-10：`inputs.lock.json` + `preflight_counter.py`；合法请求上游计数 1，越权模型／路径／缺失 caller key 的上游新增计数均为 0。真实 Pi 流量仍未运行，`PI-PREVIEW` 保持 `unverified`。

## 任务 1：渠道、模型别名与受限 caller key

- [ ] 在隔离受管后端创建一条（或最小集合）渠道与模型映射，发布 Clasho 稳定别名（夹具可用 `clasho-chat`）；生成至少 256 位 caller key，仅绑定该档授权的 `ModelGrant`。
- [ ] 负对照：缺失／撤销 key、越权模型、未支持协议 → 入口失败且上游接收计数为 0；合法授权请求上游恰好可观测到预期次数。
- [ ] 工作台「渠道／Agent」只读展示不含秘密；保存配置后状态为「已保存，待验证」，不得显示「已验证」。

> 2026-12-10 实现进度：新增 `agent_gateway` 调用方网关（256 位一次性 key、模型授权、单次转发、归因证据、无 upstream 时 503 fail closed），Pi 启动路径已改为签发并仅向隔离子进程注入 key；预览／应用／启动均固定校验 `providers.clasho.baseUrl` 为 `http://127.0.0.1:43921/v1`，且启动在复制并校验代际后才签发 key。受管 NewAPI 尚未产生真实渠道／正向流量，故以上验收项不勾选。

## 任务 2：预览接管、冲突拒写与启动隔离

- [ ] 按设计稿对隔离 Pi 档做只读预览 → 暂存完整新代际 → 校验 → 单写者锁下原子发布 Clasho 私有活动代际指针；核对仅改自有 `providers.clasho` 与 `defaultProvider`／`defaultModel`。
- [ ] 冲突用例：预览后修改原档、同名非自有 provider、发布中断、无法取得稳定输入 → 拒写、原档保留、无半截指针。
- [ ] 由 Clasho 启动**新** Pi 进程／会话，注入 caller key 至子进程环境；不传掩盖默认值的 `--model`；不停止仍在运行的旧进程，指针只影响本次显式启动。
- [ ] 工作台显示实际接入方式、路由版本、后端实例；无真实请求前保持待验证。

## 任务 3：真实文本流、工具流、超时与取消

- [ ] 固定候选下跑真实 Pi **文本**请求：助手返回约定 nonce；流式正常完成；入口 `requestId` 可查。
- [ ] 跑真实 **工具**结果回传路径（夹具内无外连危险工具）；确认工具结果回到会话且上游／入口计数符合单次意图。
- [ ] 超时／截断矩阵（与设计稿交付语义一致）：拨号前失败；上游收全请求但首包前断开；首包后断开；明确限流／错误；客户端取消。断言：未知结果不重发；已开始输出与首包前可区分；取消后本地连接回收；备用渠道不因本计划夹具被额外击中（`maxRetries=0`）。
- [ ] 负对照：仪器先证明能数到重放／双发，再断言产品路径无重放。

## 任务 4：归因、零越权与原路由恢复

- [ ] 合法链路：由入口 `requestId` 查到已确认渠道／尝试证据；`AttemptEvidence` 中无证据字段为 `null`，不用当前选中节点或猜测填实际出口。
- [ ] 伪造请求 ID、跨实例同 ID、撤掉后端关联 → 不产生错误渠道归因；仍可返回自有请求标识。
- [ ] 恢复原路由：执行恢复后读回 Pi 原 `defaultProvider`／`defaultModel`（或夹具原值）；Clasho 活动指针不影响原档内容约定；用原路由再发探针证明生效（或明确「已恢复待用户重载」的设计可见状态，且与「已验证」区分）。
- [ ] 接管冲突与在途：存在待恢复／外部冲突时详情展示实际读回与下一步；不提供静默覆盖。

## 任务 5：工作台条目与 task_verify

- [ ] 按实际界面验收与本链相关的工作台条目（Agent 详情、请求与用量跳转、保存／验证分离、错误可见性）；浏览器或静态原型不替代。
- [ ] 最终改动后运行 `task_verify run`，分别记录通过、失败、未验证；新增断言须已审查。
- [ ] 将脱敏报告写入 `evidence/pi-desktop-preview/<run-id>/`，`gateId=PI-PREVIEW`，用例覆盖任务 1–4 的允许与故障场景。

## 首条 Pi 桌面预览放行

- [ ] 任务 0–5 中产品断言均为 `pass`，且阶段 0 锁未漂移；失败项已保留证据并阻断放行。
- [ ] 交付声明「Pi 桌面预览」仅在本 `gateId` 报告齐全时主张；不宣称网络联合、OMP、旧工具退役、试请求或阅读器。
- [ ] 放行后才能启动设计稿下一阶段「网络联合预览」的专项计划；未放行前不切换、停止或卸载用户旧工具。

## 2026-12-10 box（Linux）执行记录（未开始）

- 前置不满足：阶段 0 四项都是 `unverified`，按 Global Constraints 整轨 `unverified`，没有运行产品断言，勾选不改。
- 只做了源码健康检查：clasho-public `cargo test --locked` 中 lib 5497 通过 / 0 失败，integration 242 通过 / 0 失败；vitest 5004 / 5004；`pnpm typecheck` exit 0（Linux）。报告见 `evidence/pi-desktop-preview/PI-PREVIEW/20261210-box/REPORT.md`。
