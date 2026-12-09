# 2026-12-08 spec 后续实施记录

本轮完成阅读器资源清单、原生边界回归、Pi／OMP 模型读回、九组设置目录和阶段 0 预检源码。完整产品 spec 仍未完成，托管后端、渠道／授权／归因、Mihomo 和恢复等主链能力不能由这些结果替代。

## 实际改动

- 阅读器构建生成 217 项资产与七项依赖的清单，记录长度、SHA-256、版本、来源、完整性及许可证路径。浏览器 staging 与 Cargo 原生消费方都检查缺失、篡改、worker、CMap、字体／解码器及十项嵌套许可证声明，拒绝 PDF 脚本运行资源。
- 新增八项原生回归，覆盖不可信源拒绝、非法范围零 I/O、全局队列、跨代取消、部分 COM 传输继续占用 8 MiB 预算、摘要去重及公平调度。原有生产预算与断言保持。首次 12/13 的失败源于新测试 `Vec<i32>` 被当字节缓冲传入 COM；修为显式 `Vec<u8>` 后 13/13 通过，原失败日志保留。
- Pi／OMP 显式配置读取增加默认模型，OMP 保留模型 ID 中后续斜杠；空白模型显示未确认。切客户端不读取配置，迟到响应不串值，重读中／失败不显示旧模型，任何配置读回不升级为路由已验证。
- 设置目录固定九组，通用和工具仍进入已有编辑器并遵守未保存拦截。后端、网络、迁移等显示真实不可用原因；芯舟保留停车状态，更新没有检查或上游入口。诊断只展示已传入的构建能力，关于页不编造发行身份。
- `validation/phase0/` 建立固定输入模板、只读预检及脱敏用例记录器，提供锁／产物绑定和防覆盖。实际候选、VM 和私网字段仍为 `null`；预检返回 exit 2、四项 `unverified`。没有运行 P0 门槛或修改主机网络。

## 最终验证

| 检查 | 结果 | 证据 |
|---|---|---|
| 全量前端，最多两个 worker | 368 文件、4959 测试通过 | `frontend-full-tests-bounded.log` |
| 原生阅读器专项 | 13/13 | `reader-cargo-tests-fixed.log` |
| Pi／OMP 原生读回 | 3/3 + 2/2 | `pi-state-cargo.log`、`omp-state-cargo.log` |
| 设置／模型 UI | 5/5 + 6/6，亦在全量内通过 | `settings-tests.log`、`model-readback-tests.log` |
| 资源清单 Node | 5/5 | `reader-assets-tests.log` |
| 实际 Rust 构建辅助程序的清单正／负对照 | 12/12 | `native-manifest-results.json`；源码 `native_manifest_probe.rs/.py` |
| 浏览器交互／迟到身份 | 21/21 + 1/1 | `candidate-runtime/browser-results.json`、`delayed-history.log` |
| 当前调试 EXE Windows 阅读回归 | 14/14，正常退出 0 | `candidate-runtime/native-results.json` |
| MSI 包内 EXE Windows 阅读回归 | 14/14，正常退出 0 | `packaged-runtime/native-results.json` |
| 阶段 0 准备源码单测 | 8/8，实际模板仍拒绝就绪 | `phase0-preflight-tests-parent.log`、`phase0-readiness-parent.json` |
| 最终类型检查／差异空白检查 | exit 0 | `final-typecheck.log`、父代理执行结果 |
| 当前调试 MSI 构建／包内容核对 | 成功 | `final-msi-build.log`、`msi-inspection.json` |

首次默认并发的全量前端有 9 项失败（超时及组件等待），日志 `frontend-full-tests.log` 保留；这些文件以相同断言、原超时低并发复跑 105/105，随后完整 4959/4959。未安装替代测试运行器、修改操作员策略或伪造 `task_verify`。

独立复审：清单两处 P2 和空白模型 P2 均已修复并复审；设置目录和阶段 0 准备源码无遗留重要问题。报告分别在 `manifest-review-round2.md`、`model-readback-review-round2.md`、`settings-review.md`、`phase0-preflight-review.md`。

## 候选身份与边界

`IDENTITY.json` 记录 HEAD、脏工作树文件清单摘要、三个依赖锁、WebView2、构建与产物身份。未提交用户已有改动，未推送或发布。

- MSI：`target\debug\bundle\msi\Convia_4.0.48_x64_en-US.msi`，35,962,880 字节；SHA-256 `89a28735fc67a5ecb425370b4aca738cfd17be01a38b7b434d75de61e17960fa`（2026-12-09 含阅读器缩放修复重建）。
- 包内 EXE：SHA-256 `9a5abdcd92a27a33a19ea23c1a258f27224c4f33a631e74a40800bd2bc9c5673`；构建 EXE SHA-256 `de2e450e85d44940fed8c956aaa8678d63d460ecc6eac7d99e6dcaad62bea9e7`。Tauri 打包时将唯一 `__TAURI_BUNDLE_TYPE_VAR_UNK` 改为 `MSI`；除此以外与构建 EXE 完全一致。嵌入清单逐字节匹配 staging，摘要 `d1bc051760586115b0a7667a9e43466fc5e51df513fb40a7b440343eb0810b19`。
- 包内容通过只读 MSI 数据库与 cabinet 解压核对，没有执行安装动作。包内运行使用专用应用目录／WebView profile，应用 PATH 仅 Windows 系统目录，开发服务器已关闭；测试控制器使用的 Python／Playwright 与应用依赖分开记录。
- 截图 `packaged-runtime/native-workbench-reading.png` 是按实际边界拼合宿主与子 WebView 的图像，不是桌面屏幕捕获。
- 该包为未签名调试候选；未实测安装、升级／卸载、断网隔离、完整 ACL 派发计数、传输内存压力、150%／跨屏或性能对照。P1–P6 及 P0-1～4 均未整项放行；现有证据不替代签名发行或 SumatraPDF 替代声明。

后续在本轮继续补了阶段 0：同域计数源的 25 项合成测试通过，并提供固定 NewAPI 源码补丁，其 main 5 项、controller 4 项、model 1 项定向 Go 用例通过，`go vet` 通过且精确 HEAD 二轮复审无 P1/P2。补丁由独立工具命令确认可应用，独立审阅验证反向应用后候选源文件清单与实现一致。此处仍无 NewAPI 可执行候选和实际服务运行；一轮完整 controller/model 测试约 543 秒后失败且未定位用例，不能当作通过。透明传输重试、Windows pipe/ACL、证书 pinning、端口归属负对照、双启动以及恢复均需授权 VM 验收。阶段 0 readiness 保持 exit2/unverified，四门槛均未放行。下一步是在锁定 VM 与私网准备真实输入锁，再实现/实测剩余门槛；不得以本机端点或合成证据替代。

本轮未构建 NewAPI 可执行文件，也未运行任何 NewAPI 实例。一次 `go test ./controller ./model` 全量尝试约 543 秒后返回失败，但该命令结果没有保留下具体失败用例；后续只重跑了 managed 专项（main 5、controller 4、model 1），不能据此抹去全量失败。独立 NewAPI diff review round 2 核实干净固定提交上的补丁应用/反向应用与变更文件清单，无 P1/P2。其结论仍是代码准备，未覆盖完整控制器回归或运行门槛。

## 2026-12-08 末次复核

- 公益签到：`welfare_checkin::*` Rust **58 passed / 1 ignored**；真实 Credential Manager 集成测试另行 `--ignored` 运行 **1 passed**；Vitest **21 passed / 3 files**；`cargo fmt --check`、`tsc --noEmit`、8 locale key parity 均通过。TLS hostname fake transport 回归已补齐，仍不联网。
- 阅读器：`cargo test --locked --lib document_reader` **21 passed**；`document_reader::focus` **3 passed**；`npm --prefix modules/document-reader run build` 通过并验证 **217 assets / 7 licenses**；`pnpm typecheck` exit 0。
- 阶段 0：仍未取得授权 VM、私网、CA、固定候选与回滚快照，P0-1～P0-4 保持 `unverified`；没有运行实验 listener、NewAPI 或 Mihomo。
- 芯舟：本机仍无同版可安装 `chipdeck` CLI 和可核验隔离工作区；按计划保持停车场，不实现绑定假定协议的客户端。

## 2026-12-09 候选重建（阅读器缩放修复）

- 修复 `ReaderPane` 把窗口缩放时同 epoch 的 `layout_invalid` 当终止的问题；`tests/components/ReaderPane.test.tsx` 在旧码失败、新码通过，`pnpm typecheck` exit 0。
- 以 `node node_modules/@tauri-apps/cli/tauri.js build --debug --bundles msi -- --locked` 重建；新 MSI 35,962,880 字节，SHA-256 `89a28735fc67a5ecb425370b4aca738cfd17be01a38b7b434d75de61e17960fa`；构建 EXE `de2e450e85d44940fed8c956aaa8678d63d460ecc6eac7d99e6dcaad62bea9e7`；包内 EXE `9a5abdcd92a27a33a19ea23c1a258f27224c4f33a631e74a40800bd2bc9c5673`。
- 只读解包复核：包内 EXE 与构建 EXE 仅差 bundle type 标记；候选 14/14、包内 14/14，均正常退出 0（`candidate-runtime/native-run-reader-resize.log`、`packaged-runtime/native-run-reader-resize.log`）。
- 包内缩放风暴 3/3 全部 `mounted`（epoch 2–8）、无关闭（`.worktrees/clasho-public/validation/spec-completion-20261208/reader-install-20261208/packaged-storm-results.json`）；包内拖放首轮未触发、同配置复跑通过，`reading.pdf` tab 加载 18 页正文（同目录 `packaged-drag-results.json`）。
- 仍未执行安装、签名、断网/ACL、150% DPI；阶段 0 的 VM/私网/CA 门槛和 P0-1～4 状态不变。
- OpenVMM TPM 核对：上游仅对 Linux 目标构建 `tpm` feature（Windows/Mac 因 OpenSSL 限制不构建），Windows 默认产物保留 `--tpm` CLI 但不含 resolver，故现有失败与源码一致，无同提交 Windows 产物可替换；该路线保留待授权。
