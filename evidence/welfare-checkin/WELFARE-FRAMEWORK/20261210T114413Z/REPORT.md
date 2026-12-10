# 公益签到框架门槛报告（脱敏）

> `gateId` `WELFARE-FRAMEWORK` · 跑次 `20261210T114413Z`
> 结论：**框架层面（书签解析、私有存储、凭据库、连接器边界、调度状态机、命令 ACL、工作台面板）通过既有测试；没有任何真实站点 connector，因此不存在可用的签到或额度能力，真实端点与真机证据保持 `unverified`。**
> 规格锚点：[公益站签到规格 §模块与测试](../../../../docs/superpowers/specs/2026-12-08-clasho-welfare-checkin.md#模块与测试)、[工作台 §4.8](../../../../docs/superpowers/specs/2026-12-06-clasho-workbench.md#48-公益签到暂停)、[交付契约 §2](../../../../docs/superpowers/specs/2026-12-06-clasho-delivery.md#2-证据格式与可复验性)。

## 候选身份

| 字段 | 值 |
|---|---|
| `sourceCommit` | `deafb3e823765ed19819077c29cbb238006858aa`（`main`，2026-12-10 的文档提交；签到代码自 `85d8b9c` 起未变） |
| 工作树偏差 | 5 个已修改 + 3 个未跟踪路径，全部位于 `src-tauri/src/{agent_gateway,managed_newapi,pi_takeover}` 与 `Cargo.toml`／`Cargo.lock`；不在本门槛作用域内，但改变了编译单元，故单列 |
| `releaseId` | `null`（非发行候选） |
| 平台 / 架构 | Windows x64 10.0.26300.9974（开发者工作站，非隔离 VM） |
| 构建入口 | `cargo test --locked --lib welfare_checkin`（`src-tauri/`）；前端 `npx vitest run tests/components/WelfareCheckinPane.test.tsx tests/lib/api/welfareCheckin.test.ts tests/components/Workbench.settings.test.tsx` |
| 锁文件摘要 | `Cargo.lock` SHA-256 `cc63fd5f5709a79203bc6a6b0759290136b7bd2819841177ed17a395bed93fda`（工作树）；HEAD 版本 `c9bfe21f4b67fe7d5ab84c012165f5554d000b7acb9fdcd33fc4b31f07ad00d7`。`package-lock.json`／`pnpm-lock.yaml` 未参与本轮 |
| 产物 SHA-256 | 测试二进制 `cc_switch_lib-d8b349b5c9d026ec.exe` = `3de1857a8a916c19f59a880f849aa4fc16930828578d6cad8a58cf7df7256215` |
| 工具链 | rustc 1.95.0 (59807616e)、cargo 1.95.0 (f2d3ce0bd)、Node v24.14.0 |
| Windows / WebView2 / Agent 版本 | 单元与组件测试不加载 WebView2，也不启动 Agent；本行对 P1–P6 类运行证据不适用 |
| 配置代际（脱敏） | 无：未启动应用，未读写用户配置目录；测试使用临时目录与 fake vault |

## 门槛

| 字段 | 值 |
|---|---|
| `gateId` | `WELFARE-FRAMEWORK` |
| 计划或规格锚点 | 签到规格 §模块与测试／§每日调度语义／§产品边界；工作台 §4.6、§4.8 |
| 运行环境 | 开发者工作站（Windows x64），非隔离 VM；无真实站点凭据、无公网站点请求 |
| 操作员 | agent，代项目所有者执行（本机只读测试，无系统设置变更） |
| 开始 / 结束（Asia/Shanghai） | 2026-12-10 19:44 / 19:47 |
| 原始日志 | 同目录 `cargo-test-welfare.log`、`cargo-test-vault-real.log` |

## 用例

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| `W-01` | 只解析 Chrome `Bookmarks` JSON；条目数、深度、标题与 URL 长度受限；Netscape HTML 与错误根结构被拒 | 6 个 bookmarks 用例通过，含 `enforces_input_size_node_count_and_depth_limits`、`rejects_netscape_html_and_wrong_json_root` | `pass` | `cargo-test-welfare.log` |
| `W-02` | 只接受 http(s)；带凭据、`javascript:`／`file:`、本机／私网／保留地址、query／fragment 一律拒绝，且不回显值 | `rejects_unsupported_and_credential_bearing_urls_without_echoing_values`、`rejects_local_private_and_reserved_ip_literals_and_local_domains` 通过 | `pass` | 同上 |
| `W-03` | 预览一次性；确认只接受预览 ID 与索引；确认后站点仍为禁用 | `preview_is_one_time_and_confirm_keeps_sites_disabled`、`confirms_reject_duplicate_or_out_of_range_selection` 通过 | `pass` | 同上 |
| `W-04` | 存储按规范化 origin 去重；损坏文件拒绝覆盖；失败写入保留旧文件；运行状态不落盘为秘密 | `duplicate_origins_are_not_added_twice`、`corrupt_store_is_rejected_without_overwriting`、`failed_write_preserves_previous_file`、`runtime_state_never_leaks_into_the_file_as_a_secret` 通过 | `pass` | 同上 |
| `W-05` | 每日幂等键：同站同当地日期只认领一次；重启后 stale `running` 不重放 | `run_claim_is_idempotent_and_stale_running_is_not_replayed`、`stale_run_is_not_replayed` 通过 | `pass` | 同上 |
| `W-06` | 生产连接器注册表为空；注册时校验 ID、版本、精确 origin 与路径白名单 | `empty_registry_and_validation`、`registry_matches_by_id_or_origin` 通过；`WelfareCheckinService::new()` 传入空 `ConnectorRegistry` | `pass` | 日志 + `src-tauri/src/welfare_checkin/mod.rs:51` |
| `W-07` | 路径不在白名单、DNS 解析为私网、跨 origin 重定向、响应体超限时，在任何请求发出前拒绝 | `unlisted_path_never_calls_the_client`、`private_dns_never_calls_the_client`、`redirects_are_rejected`、`oversized_body_is_rejected` 通过 | `pass` | 日志 |
| `W-08` | TLS 按原主机名校验，连接使用已校验的固定解析地址 | `tls_hostname_is_kept_while_the_resolved_address_is_pinned`、`request_keeps_declared_origin` 通过 | `pass` | 日志 |
| `W-09` | 调度：停用站点跳过；无 connector 站点标 `unsupported` 且不发请求；缺凭据或凭据不可用标 `needs_user` 且不认领；DST 缺口顺延、重叠取最早；时区按站点；`Retry-After` 上限 24 小时；仅显式幂等失败重试一次 | 13 个 `scheduler::tests` 全部通过 | `pass` | 日志 |
| `W-10` | 真实 Windows Credential Manager 写入、读回、删除，且删除后读回 `NotFound` | 显式 `--ignored` 运行 `welfare_checkin::vault::tests::system_vault_round_trip_windows` → 1 passed | `pass` | `cargo-test-vault-real.log` |
| `W-11` | 5 个命令只接受 `main` 标签；选择器只接受 `Bookmarks`／`*.json`；目录与超限文件被拒；渲染进程不能提交 URL／origin | 4 个 `commands::welfare_checkin::tests` 通过 | `pass` | `cargo-test-welfare.log` |
| `W-12` | 设置面板含 10 个分组；导入预览→勾选→确认；无 connector 时启用禁用并说明；不显示 secret | `vitest`：`WelfareCheckinPane.test.tsx`、`welfareCheckin.test.ts`、`Workbench.settings.test.tsx` 共 3 文件 21 用例通过 | `pass` | 见"前端运行记录" |
| `W-13` | 8 个 locale 的签到文案 key 集合一致 | `workbench.welfare` 81 个 key，8 个 locale 无缺失、无多余 | `pass` | 本轮 node 校验（见"复核命令"） |
| `W-14` | 每个已启用站点在固定候选上完成授权、幂等签到、限速与 `needs_user` 分支 | 不存在已审核 connector；生产注册表为空，任何导入站点都停在 `unsupported` | `unverified` | 缺：站点许可／条款审查与 connector 实现 |
| `W-15` | 真实网络请求证据：DNS pin、禁跨 origin 重定向、禁代理失败直连在活体站点上可观察 | 本轮零活体请求；仅有 fake transport 断言 | `unverified` | 缺：已审核站点与受控出站观测 |
| `W-16` | 安装候选上验证面板与托盘交互、125%／150%、键盘可达 | 未构建／未启动本候选安装包 | `unverified` | 缺：Windows 候选安装与真机运行 |
| `W-17` | 书签导入与预览期间外连计数为 0（运行期计数） | 未运行网络计数仪器；解析路径不含 HTTP 客户端，测试亦使用临时文件，但这是静态与测试层证据，不是运行计数 | `unverified` | 缺：带出站计数的运行环境 |

前端运行记录：`Test Files 3 passed (3)`、`Tests 21 passed (21)`、`Duration 4.14s`，输出含一条 React `act(...)` 警告（测试包装问题，不影响断言结果）。

复核命令：

```text
cargo test --locked --lib welfare_checkin                       # 58 passed; 0 failed; 1 ignored
cargo test --locked --lib welfare_checkin::vault::tests::system_vault_round_trip_windows -- --ignored   # 1 passed
npx vitest run tests/components/WelfareCheckinPane.test.tsx tests/lib/api/welfareCheckin.test.ts tests/components/Workbench.settings.test.tsx  # 21 passed
node -e '…workbench.welfare key 集合比对…'                        # locales=8 welfare_keys=81 PARITY_OK
```

## 负对照

| 断言 | 仪器正向证明 | 本用例对照 | 结论 |
|---|---|---|---|
| 拒绝先于外连 | `request_keeps_declared_origin` 证明 fake transport 会记录真实发起的请求 | 白名单外路径、私网 DNS、跨 origin 重定向下同一 transport 记录 0 次 | 成立：拒绝发生在请求之前 |
| 未审核站点不签到 | `retries_idempotent_network_failure_once` 证明注册 connector 时确实会产生调用 | 生产注册表为空 → `sites_without_a_connector_are_marked_unsupported`；停用站点 `disabled_sites_are_skipped` | 成立：未审核站点零调用 |
| 凭据不落明文 | 真实 vault 往返证明写入后可读回同一 secret | `runtime_state_never_leaks_into_the_file_as_a_secret`、`secret_bytes_enforces_bounds_and_redacts_debug`、`test_vault_maps_failures_without_leaking_bytes` | 成立：文件与错误路径均不含 secret |
| 每日不重复 | `schedule_and_status_round_trip` 证明认领会被持久化 | 同站同当地日期二次认领被拒；stale `running` 不重放 | 成立 |

## 未验证与原因

- 没有任何真实站点 connector：无站点许可／条款审查记录，无授权凭据，无逐站安全评估。按规格，未审核站点在任何版本都不可启用，因此 `W-14`～`W-17` 不能转为 `pass`。
- 未启动桌面应用做托盘与真实窗口交互；UI 结论只到组件测试层。
- 本报告不构成"签到可用""额度可读"或"某站点受支持"的声明。

## 失效范围

签到相关 Rust 文件、前端面板、i18n key 集合、`Cargo.lock`／`package-lock` 或测试基线变化时，重跑 `cargo test --lib welfare_checkin`、被 `--ignored` 的真实 vault 用例与三个前端测试文件，并更新本目录；旧跑次只作历史。
