# 规格计划状态汇总（2026-12-15）

本文把 `docs/superpowers/plans/` 的七份计划逐项归类，说明每一项当前处于哪一种状态，以及支撑该判断的证据位置。**本报告不把「未做」写成「已通过」**，也不把已暂停或已终止的计划重新拉回待办。

判定口径：`已验证` 表示有当前代码树上的可复跑测试或本次实测输出；`外部依赖` 表示缺少隔离环境、真实桌面会话或第三方授权，本机无法完成；`过程缺口` 表示历史红阶段（先写失败测试再实现）无法在当前已实现代码树上重放。

## 1. 七份计划的分类

| 计划 | 状态 | 依据 |
|---|---|---|
| `2026-12-06-clasho-phase0.md` | 历史基线，剩余项全部 `外部依赖` | `specs/2026-12-06-clasho-design.md` 说明阶段 0 网络实验已退出 Pi 前置条件；P0-4 仍缺隔离环境 |
| `2026-12-06-clasho-desktop-reader.md` | Zotero 精读路线**已终止**，其余为历史门槛 | 计划首行「2026-12-10 终止」；`specs/2026-12-06-clasho-native-reader.md` 记载精读挂起 |
| `2026-12-08-clasho-welfare-checkin.md` | **已暂停**，实施代码已删除 | `specs/2026-12-08-clasho-welfare-checkin.md` 首条「2026-12-10 暂停…实施代码已删除」 |
| `2026-12-09-zotero-reader-admission.md` | 决策存档，无待办 | 仅记录 BLOCKED 结论，不含勾选项 |
| `2026-12-07-clasho-markdown-reader.md` | 以执行步骤叙述，无勾选框 | 三步均已在 `modules/document-reader/src/markdown-*.js` 落地，但该计划本身不提供勾选状态 |
| `2026-12-06-clasho-chipdeck-config-client.md` | 全部勾选完成 | 无未勾选项 |
| `2026-12-07-clasho-pi-desktop-preview.md` | **当前唯一的活跃计划** | `specs/2026-12-06-clasho-delivery.md` 将 Pi 本机网关列为当前范围 |

## 2. 本轮完成的已验证项

均为当前工作树上可复跑的测试，命令与计数见下。

### 2.1 Pi 桌面预览（已勾选项的实现侧证据）

- 模型映射 fail-closed、网关自动重试关闭、构建快照网关状态改为 `unknown/not_observed`、活动指针替换失败保留原代际；请求与证据行见 `evidence/pi-desktop-preview/20261215-local-pi110-model-mapping/REPORT.md`。
- 命令 `cargo test --offline --lib agent_gateway` → 42 通过、0 失败；`pi_takeover` → 38/38；`workbench` → 12/12；`agent_workbench` → 11/11。
- 前端 `tests/components/PiTakeoverCard.test.tsx` 与 `Workbench.settings.test.tsx` 共 36 项通过；`pnpm typecheck`、`pnpm build:renderer` 通过。

### 2.2 阅读器边界用例（`desktop-reader` 计划第 112 条及其拆分项）

原条目同时要求多项行为，本轮按实际覆盖拆分，避免把未测分支算作已通过。

| 子项 | 状态 | 证据 |
|---|---|---|
| 精确字节、异代会话、零长度、超 1 MiB、整数溢出、越界零额外读 | 已验证 | `document_reader::tests` 既有用例 |
| 同名替换、关闭后读、第 13 个会话拒绝 | 已验证 | `positioned_reads_stay_on_the_selected_object_and_generation`、`file_count_is_shared_by_reader_generations` |
| 选中后并发写入者被拒 | 已验证 | `sources::an_open_document_denies_writers_and_reads_exact_pinned_bytes`（`FILE_SHARE_READ` → Win32 错误 32） |
| 占位符形态的「文件已不可读」 | 已验证（最终行为） | `sources::a_document_that_turns_into_a_placeholder_revokes_without_positioned_reads` |
| 取消选择 | 已验证（隔离分支） | `tests::a_cancelled_picker_yields_no_grant_and_leaves_every_slot_free` |
| 内容被外部替换（非属性变化） | **`unverified`** | `FILE_SHARE_READ` 使正常路径无法构造，未取得测试缝 |

命令 `cargo test --locked --manifest-path Cargo.toml --lib document_reader` → 38 通过、0 失败；`cargo test --locked ... --lib document_reader::tests` → 16 通过；`cargo fmt --check` 通过。

### 2.3 阅读器纯谓词与协议边界的补充用例

以下用例都在无窗口环境下可复跑，只证明所列函数本身的判定，不证明 WebView 或 IPC 派发：

| 覆盖对象 | 用例 | 证据形式 |
|---|---|---|
| 固定源与入口、Origin 头表、原生 IPC 标记头 | `tests::only_the_published_reader_origin_and_entry_are_trusted`、`file_ipc::tests::only_the_native_marker_header_is_admitted` | 断言 + 变异（去掉判定后用例失败，已还原） |
| 协议资源允许清单 | `asset_responses_refuse_everything_outside_the_allowlist` | 403/405（`Allow: GET, HEAD`）/404 与安全头、CSP；变异验证 |
| 打包资产正对照 | 同用例 `--features bundled-reader` | `assert!(!ASSETS.is_empty())` 后 GET 精确字节、HEAD 空 body |
| 对外错误形态 | `failures_expose_only_the_documented_error_code` | 12 个变体只序列化 `{code}`，不含路径样 token |
| 位置历史 HMAC 派生契约 | `history::tests::*` | 固定向量、稳定、无填充 base64url、卷/文件身份/内容摘要/密钥分离 |
| `close` 的在途未排空 | `close_reports_unreleased_while_a_lease_is_held_then_releases_on_retry` | `{revoked:true,released:false}` → 释放后 `released:true` 且重命名成功；变异验证 |
| 窗口销毁/卸载处理器本体 | `window_destroyed_revokes_every_open_session_and_clears_the_binding`、`unmount_marks_destroying_and_revokes_every_open_session` | 会话全部撤销、绑定清空、epoch+1；变异验证 |
| 身份漂移校验 | `verify` 相关用例 | 合成 `Opened` 快照的 file_id/大小漂移被判 `FileUnreadable` |

Pi 侧新增的 PTY 级证据：`agent_workbench::pty::tests::a_real_child_prints_the_managed_pi_environment` 用产品函数 `pi_environment` 在 ConPTY 下启动惰性 PowerShell，断言真实子进程收到 `PI_CODING_AGENT_DIR` 与 `CLASHO_CALLER_KEY`；变异验证（改注入值后失败）。它只证明 PTY 传递环境，不证明工作台启动路径。

反向验证记录（证明断言承重，而不是恒真）：
- 把 `file_ipc::accept_selection` 的取消分支改为返回某个路径后，取消用例失败（`SourceNotLocal`）。
- 关掉 `attributes()` 的离线/占位分支后，占位符用例**仍通过**，说明 `FileUnreadable` 来自 `file_id`/`state` 比对等其他校验。因此该条目只声明「不可读 → 撤权」的最终行为，不声明具体是哪一处校验触发。

## 3. 仍未完成项：全部为外部依赖或过程缺口

| 计划 | 未完成项 | 归类 | 缺失前提 |
|---|---|---|---|
| Pi 预览 第 15 条 | 隔离 Pi 配置 + 不读写用户既有 Pi/OMP/CC Switch 数据 | 外部依赖 | 需要独立文件访问跟踪（如 ProcMon）；仓库内已有的 Pi 1.10.0（`~/.pi/agent/bin/pi.cmd` 经 `install/current-version` 解析，哈希与既有证据一致）可用于隔离目录内的冒烟，但**不得**以读取真实 `~/.pi`、`~/.omp` 内容代替访问跟踪——该做法本身就在读用户数据，已否决 |
| Pi 预览 第 28 条 | 仅显式操作启动、不覆盖 `--model`、caller key 只进子进程环境 | 混合 | 代码护栏已验证（`pi_start_still_rejects_model_overrides`、`isolated_pi_environment_*`）；另有 PTY 级真实子进程环境证据（见 §2.3）。**工作台实际启动的子进程 argv/env 观测仍未做** |
| Pi 预览 第 43 条 | 真实桌面操作 Agent 详情、接管、取消、错误恢复、托盘、键盘、125%/150% 缩放 | 外部依赖 | 需要可交互的桌面会话；CLI 或单元测试不能替代 |
| 阶段 0 P0-4 三项 | 仅系统代理接管、非 AI 客户端命中代理、经代理回环连通 | 外部依赖 | 计划要求在同机独立临时 Windows 用户配置或获批隔离 VM 运行；当前执行身份是日常登录用户。离线 `self-test` 10/10、`loopback-test` 1/1 命中已复跑，但 `system_proxy_verified=false` |
| 阶段 0 许可证 | NewAPI/Mihomo/Wintun 分发与可复现构建审查 | 外部依赖 | NewAPI 已移出产品范围；其余需发行前法务与构建审查 |
| 公益签到 2 条 | 解析器与组件的历史红阶段 | 过程缺口 | 代码已删除，无法在当前树上重放先失败后实现的顺序 |

## 4. 范围外的遗留分支

- PR #54 `feat/channel-trial-send`（`c803791`）实现的是「受管 NewAPI 渠道试请求」。`specs/2026-12-06-clasho-design.md` 明确 2026-12-14 起把 NewAPI 托管/外部集成、渠道管理、用量、令牌引用、试请求移出当前范围；`main` 上 `38f38ab` 已整体删除该模块，当前不存在任何 `managed_channel` 命令。
- rebase 到 `main` 时 18 个冲突文件全部指向已删除的 NewAPI 基础。因此**不合入、不改写**，分支保留为历史记录。
- 关闭该 PR 需要仓库写权限：当前 GitHub token 对评论与状态修改均返回 `403`，未做任何绕过，也未假定其已关闭。

## 5. 可复跑命令

```bash
# 全部命令都从仓库根执行：Cargo 清单在 src-tauri/Cargo.toml，仓库根没有 Cargo.toml。
# Rust 使用本机 rustup 工具链，需把 rustc 放进 PATH。
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib agent_gateway
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib pi_takeover
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib workbench
cargo test --offline --manifest-path src-tauri/Cargo.toml --lib agent_workbench
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib document_reader
cargo test --locked --manifest-path src-tauri/Cargo.toml --features bundled-reader --lib asset_responses
cargo fmt --manifest-path src-tauri/Cargo.toml --check

# 真实 Pi 1.10.0 集成矩阵。八条用例都带 #[ignore]，必须加 `-- --ignored`，否则全部被跳过。
# `--test-threads=1` 用于避开四条 failure 用例固定绑定 127.0.0.1:43921 的端口冲突。
CLASHO_PI_CLI="$HOME/.pi/agent/bin/pi.cmd" cargo test --offline --manifest-path src-tauri/Cargo.toml --lib installed_pi_cli_110_ -- --ignored --test-threads=1

# 前端
pnpm typecheck
pnpm vitest run tests/components/PiTakeoverCard.test.tsx tests/components/Workbench.settings.test.tsx
pnpm build:renderer
# 计划文本改动后清单必须重新生成（--write 需要显式输出路径，只写 --write 只会打印到 stdout）
node scripts/audit-agent-text.mjs --write validation-agent-text-audit.json
node --test scripts/audit-agent-text.test.mjs   # 7/7

# 阶段 0 探针（离线，不写注册表、不联网）
powershell -NoProfile -ExecutionPolicy Bypass -File validation/phase0/local_proxy_only_probe.ps1 -Action self-test
powershell -NoProfile -ExecutionPolicy Bypass -File validation/phase0/local_proxy_only_probe.ps1 -Action loopback-test
```

## 6. 结论

当前范围内可执行且可证据化的项已完成：Pi 网关/接管实现侧、阅读器边界用例、审计清单。**整体「所有 spec 计划」并未全部通过**：仍有 47 个未勾选条目（`desktop-reader` 39、`pi-preview` 3、`phase0` 3、`welfare` 2），全部依赖隔离环境、真实桌面会话或第三方授权；另有已暂停与已终止计划的项按原状态保留，不回填、不改写。

本版据此更新了 §2.1/§2.2 的实测计数、新增 §2.3 的纯谓词用例清单，并更正 Pi 第 15 条的缺失前提表述（本机确实存在 Pi 1.10.0，缺的是独立访问跟踪）。
