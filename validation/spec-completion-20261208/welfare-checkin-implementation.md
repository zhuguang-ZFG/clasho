# 公益签到框架实施与验证报告

日期：2026-12-08  
范围：`docs/superpowers/specs/2026-12-08-clasho-welfare-checkin.md` 与对应 8 任务计划  
状态：**框架已实现，未添加真实站点 connector，不宣称任何公益站签到可用。**

## 已实现

| 区域 | 实现 |
|---|---|
| 书签导入 | 原生文件选择器（仅 `Bookmarks` / `*.json`）；普通文件、reparse/symlink、8 MiB 上限检查；Chrome Bookmarks JSON 解析；20,000 节点、32 层、标题 256、URL 4096 限制；非 http(s)、带凭据、query/fragment、loopback/私网/保留地址拒绝 |
| 预览与确认 | 预览只驻留内存 5 分钟、一次性；确认只接收 `preview_id` 与索引；renderer 不能提交 URL/origin；确认前不保存、不启用 |
| 私有存储 | `get_app_config_dir()/welfare-checkin/sites.json`；原子私有写入；单写锁；重复 origin 拒绝；运行记录与 `site_id + local_date` 幂等键持久化；损坏文件拒绝覆盖 |
| 凭据库 | `CredentialVault` 抽象；Windows Credential Manager `CredWriteW/CredReadW/CredDeleteW`；读写回验；secret 缓冲 zeroize；非 Windows 返回 `vault_unavailable`，无明文 fallback；命令 DTO 不含凭据引用 |
| Connector | 默认注册表为空；固定 origin、路径允许列表、DNS 解析后固定地址、私网/保留地址拒绝、禁止跨 origin redirect、15 秒超时、响应体上限；仅显式幂等 connector 可重试；`Retry-After` 上限 24 小时。fake transport 断言请求 URL 保留原 hostname、连接地址使用已校验的固定 IP |
| 调度 | 应用内专用线程 + 当前线程 Tokio runtime；默认本地 09:00；IANA 时区；DST 缺失时刻顺延、重复时刻取最早；每站单并发；启动当天补跑；进程退出时 join；不安装系统服务/计划任务 |
| Tauri 命令 | 5 个命令全部检查 main WebView；固定错误字符串；无 arbitrary URL/凭据/JS 参数；应用启动管理服务，退出停止调度 |
| 工作台 UI | 第 10 个设置分组；导入预览、勾选确认、候选缺失 connector 时显示 `unsupported`；站点状态/reason/当地时间/时区；无 connector 时启用按钮禁用并说明；删除与清理状态；不显示 secret |
| i18n | 8 个 locale 全部补齐 welfare 文案与拒绝原因，key 集合一致 |

## 验证证据

| 检查 | 结果 |
|---|---|
| `cargo test welfare_checkin --lib` | **58 passed, 0 failed, 1 ignored**；忽略项为需显式运行的真实 Windows Credential Manager 集成测试 |
| `cargo test welfare_checkin::vault::tests::system_vault_round_trip_windows --lib -- --ignored` | **1 passed**；一次性 synthetic secret 已删除并读回 `NotFound` |
| `cargo test welfare_checkin::connector::tests::tls_hostname_is_kept_while_the_resolved_address_is_pinned --lib` | **1 passed**；TLS 使用原 hostname，连接使用固定校验地址，不联网 |
| `npx vitest run tests/components/WelfareCheckinPane.test.tsx tests/lib/api/welfareCheckin.test.ts tests/components/Workbench.settings.test.tsx` | **21 passed / 3 files** |
| `npx tsc --noEmit` | exit 0 |
| `jq` 8 locale 解析与 key parity | 全部通过，无 key 差异 |
| `rustfmt --check`（welfare 相关 8 个 Rust 文件） | exit 0 |
| `cargo fmt --check`（`src-tauri`） | exit 0；先对既有未格式化 Rust 文件执行纯格式化，无行为改动 |
| `cargo check --lib` | exit 0 |
| `task_verify plan` | `verification-baseline-unavailable`，本仓库未配置可执行基线，未获得自动检查证据 |

测试全部使用合成书签、fake connector/transport、fake clock 和临时目录，不向公网发送请求，不读取用户 Chrome profile。

## 未验证/未放行

- 未注册任何真实站点 connector；所有导入站点保持 `unsupported`，调度器发出的站点请求数为 0。
- 真实 Windows Credential Manager 写入/读取/删除测试已显式运行并通过（见上表）。
- 未启动桌面应用做真实 UI/托盘交互验收；UI 证据来自组件测试与 TypeScript 检查。
- 两处 TDD 红阶段（parser 缺失、按钮未实现）无法在当前已实现树上回放；现有测试为绿，但保留为过程证据缺口。
- 未提交、未发布。

## 站点 adapter 准入结论

任何具体站点仍需逐站完成源码/协议固定、许可与条款确认、credential storage、授权、幂等、DNS pin、TLS、MFA/验证码暂停、限速及真实成功/失败证据后单独放行。本报告不构成真实签到能力声明。
