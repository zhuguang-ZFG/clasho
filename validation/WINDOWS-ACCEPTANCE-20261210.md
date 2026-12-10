# 待 Windows 本机/VM 验收清单（box 无法执行，2026-12-10）

下列项目都没有勾选。请在指定环境中按步骤执行，把结果按 `evidence/templates/` 落盘。

## 阶段 0（需要授权的可回滚 Windows x64 VM，不要在日常主机上跑）
1. 建 VM 快照、独立账户、专用私网（不出公网）；用实际测量值填写新的 `inputs.lock.json`，运行 `python validation/phase0/lab.py --lock <锁>`，要求 `ready_for_measurement`。
2. 在 VM 用 Go 1.26.10 / Bun 1.4.4 构建打过 `newapi-managed.patch` 的 NewAPI exe，记录 SHA-256。另外在 Windows 上重跑 `go test ./controller ./model -count=1`，确认 12-08 那次 543 秒失败能否复现。
3. P0-1：`python -m unittest discover -s validation/phase0 -p test_bootstrap.py -v`（端口占用负对照、中断重启、Windows 目录 ACL、证书 pinning）。
4. P0-2：配好 Mihomo v1.19.34（核对 ZIP SHA-256 `f6b855de…f488`）和出口 A/B，运行 `test_egress.py`。
5. P0-3：运行 `test_no_replay.py`（四个故障点 + 取消 + 预热连接）。
6. P0-4：`powershell -NoProfile -File validation/phase0/network_recovery.ps1 -Action self-test`，再运行 `test_windows_recovery.py`；包括重启恢复。box 上跳过的 9 项 PowerShell 单测需要在这里跑。

## 首条 Pi 桌面预览（阶段 0 放行后）
7. 用 Windows / WebView2 构建并启动 clasho-public 桌面候选（隔离数据目录），固定 Pi 1.8.0 SHA-256，执行计划任务 0–5，最后跑 `task_verify run`。

## 桌面阅读器
8. Z0（SDT 已经用本地补丁排除）：在 Windows 上
   - 套用 `clasho-public/validation/desktop-reader/z0/patches/zotero-reader-clasho.patch`，按该目录 README 构建，用 `verify-no-sdt.mjs` 复核产物不含 SDT；
   - 在 WebView2 里经 `https://clasho-reader.localhost` 挂载补丁后的阅读器，用原生 `reader_read` FileSource（`data.source`）打开 PDF，记录单次读取不超过 1 MiB、在途不超过 8 MiB、关闭后读取为 0 且文件可替换；
   - 完成打开 / 选区高亮 / 保存失败 / 回原文 / 销毁探针，记录内存和外连计数为 0；
   - 审查 frame / worker / CSP 方案（同源 `pdf/web/viewer.html` iframe、`pdf.worker.mjs`），实测框架拒绝派发计数；
   - 用户确认 AGPLv3 组合与源码分发义务，并逐文件核对 `pdf/`（wasm、cmaps、字体）和 mathjax-fonts 的许可。
9. 任务 1–4 的 Windows 专属项：同窗子 WebView 隔离、托盘与轻量模式迁移、拖放与可信焦点、150% 缩放与跨屏、离线安装包（MSI）、安装后关闭再替换文件、WebView2 版本记录。

## 通用
10. 在 Windows 上重跑 `pnpm typecheck`、`pnpm test:unit`、`cargo test --locked`。box 的 Linux 结果不能替代：`#[cfg(windows)]` 代码（例如 `managed_newapi/private_dir.rs` 的 ACL 分支）在 Linux 上根本没有编译。

## clasho-desktop-reader（box/dev）：Gemini OAuth 凭据
11. Gemini OAuth 凭据不再硬编码在 `src-tauri/src/services/subscription.rs` 里。要启用 Gemini 过期 token 的自动刷新，需要在运行环境设置 `CLASHO_GEMINI_OAUTH_CLIENT_ID` 和 `CLASHO_GEMINI_OAUTH_CLIENT_SECRET`。两个都设置了才会刷新；缺任何一个就跳过刷新、不发网络请求。如果此时也没有可用的旧 token，额度查询会返回「Gemini OAuth client not configured…」错误。请在 Windows 上用真实 Gemini 账号验证：配置后能刷新，未配置时不崩溃、错误信息清楚。
12. 远端 `box/dev-desktop-reader`（`911b61c`）不含 `.github/workflows/` 目录，因为 box 的 GitHub 登录没有 workflow 权限。完整内容在 box 本地 `box/dev`（`6ff170c`）。需要从有 workflow 权限的环境（比如用户本机）补推 workflows，或者接受远端没有 CI 工作流。
