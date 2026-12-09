# NewAPI 产品集成进度 — 2026-12-08

## 产品方向

NewAPI 是 Clasho 安装包内由桌面应用管理的服务组件，不是要求用户另行安装或打开管理台的外部依赖。固定 NewAPI 源码副本与阶段 0 补丁用于建立和验证受管候选；它们本身不是产品集成。产品契约见 [`2026-12-06-clasho-newapi-integration.md`](../../docs/superpowers/specs/2026-12-06-clasho-newapi-integration.md)。

## 本轮已实现

- 新增 `src-tauri/src/managed_newapi.rs`：从显式资源根解析固定 `newapi/` 目录；拒绝链接/危险相对路径；验证 EXE、源码归档、补丁的哈希及长度和 strict manifest；要求 manifest 明确声明 runtime/package 已接受，否则返回 unavailable。模块提供生命周期状态转换、由 runtime preflight 生成的 opaque 启动授权和一次性 32-byte 凭据私有 stdin writer；当前不创建进程或 socket。
- 新增 `scripts/stage-managed-newapi.mjs` 及测试：只接受固定元数据、PE32+ x64 文件、源码归档和补丁；新目录原子暂存，产物可复验且不覆盖既有输出。它不运行候选，生成的 acceptance 永远是 `staged_only`。
- 新增 Tauri `managed_newapi_status` 只读命令、Agent 页资源状态卡和“后端与渠道”设置说明页。页面进入只校验资源清单，不启动 NewAPI；托管服务缺 process supervisor 时显示不可启动，外部实例显示不支持连接/管理，不提供假的启停/连接按钮。状态命令仅允许 main WebView。
- 工作台设置页已显示托管 NewAPI 与外部 NewAPI 的不同状态，不提供虚假的启停/连接入口；可从后端设置页回到 Agent 区查看资源状态。
- Tauri resource config **当前未接入 NewAPI 资源**。此前曾临时映射本机暂存候选以验证 Tauri 路径解析，路径验证后已移除此映射；干净构建不会携带 `staged_only` 候选。正式发行资源路径、安装包对应源码交付和许可审批均未完成。

## 本机产物与检查

候选由固定源码 HEAD `04dfcbb7128982d78b63a2ecb15f6d20c7305f44` 在 Windows x64 构建，Go 1.26.10、`CGO_ENABLED=0`、`nomsgpack`；版本标识 `v1.0.0-rc.52`。EXE SHA-256 为 `9b160c0776c55add7814498bec487aa37bf1d91b81a8896aba571831aa66ecb7`，字节数 144,611,328。该 EXE **未启动**。

候选、源码归档和补丁暂存至 `validation/spec-completion-20261208/candidate-runtime/newapi/`。manifest 的状态明确为 `staged_only`，`runtimeEnabled=false`、`packageAccepted=false`；Rust 解析器拒绝将它报告为可启动后端。

- Rust `cargo test managed_newapi::tests --lib`：6 项通过。
- NewAPI staging `node --test scripts/stage-managed-newapi.test.mjs`：7 项通过。
- 工作台卡片/设置/状态 API Vitest：2 + 2 + 6 + 13 项通过；TypeScript `tsc --noEmit` 通过。状态解析明确拒绝用有效哈希推断服务处于 stopped/ready：真实 process supervisor 尚未实现时，资源有效也只报告 `runtime_supervisor_not_implemented`。
- 阶段 0 本机 harness 最近总计 73 项通过；该计数只包含离线/合成测试，不构成 P0 门槛证据。
- `git diff --check` 通过（仅报告现有文件行尾提示）。

## 尚未完成

没有 NewAPI 子进程 supervisor、启动身份/端口归属、私有目录 ACL、受保护凭据持久化、stdin 子进程管道、loopback TLS/证书 pin 验证实现、管理 API 客户端、渠道 UI、显式启停流程、退出/崩溃恢复或独立 watchdog。没有运行 NewAPI、没有真实监听器/端口负对照、没有控制器全量套件成功证据；此前固定候选完整 controller/model 运行约 543 秒失败且未定位具体失败用例，定向用例不能覆盖该失败。

阶段 0 的 P0-1 至 P0-4 仍全部 `unverified`，readiness 模板仍按设计 exit 2。当前 Tauri 发行/Windows config 不包含 NewAPI 资源；即使临时资源目录通过 manifest 校验也不构成后端 `ready`。Pi 产品链仍受阶段 0 放行条件约束。NewAPI 是 AGPL-3.0；实际发布仍需对所分发候选、补丁、对应源码和构建说明完成许可审核。
