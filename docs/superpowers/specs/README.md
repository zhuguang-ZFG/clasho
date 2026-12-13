# Convia 项目规格

目标是一个原创 Windows 桌面工作台：管理 Agent 模型与渠道，并在同一窗口阅读本地 PDF 和 Markdown。2026-12-10 起网络代理与公益站签到暂停，移出当前交付范围。不用多个旧客户端拼接，也不把 CC Switch 的现有界面重新着色当作新工作台。

## 权威树与工作树副本

- **权威规格/计划树**：`docs/superpowers/`（本目录所属树）。项目根说明见 [`../../../README.md`](../../../README.md)。
- **桌面工作树镜像**：`.worktrees/clasho-public/docs/superpowers/` 的产品范围、行为要求和验收条件须与权威树一致。改规格先改权威树，再同步镜像。发布镜像允许把本机绝对路径换成占位符、移除本地 Agent 执行提示语，并按仓库属性规范化行尾；这些变换不得改动产品要求，差异记录在 `.spec-sync/`。
- 根目录 `<workspace-root>` 本身没有 `.git`；桌面源码在 worktree 中。worktree 根 `README*.md` 已按交付契约 §3 换成 Convia 说明，保留 CC Switch 的 MIT 署名；上游 README、徽章、赞助页与发行链接不再随仓库发布。

| 规格 | 定义与验收归属 |
|---|---|
| [产品总规格](./2026-12-06-clasho-design.md) | 产品边界、Agent／NewAPI／Mihomo、请求交付与归因、迁移恢复、芯舟及旧工具退役。 |
| [工作台界面契约](./2026-12-06-clasho-workbench.md) | 当前四区导航、首次启动、状态与操作身份、单一 Agent 网关状态、阅读器挂载区和 Windows 交互验收；网络与请求页面条款仅作恢复目标。 |
| [Windows 原生阅读器契约](./2026-12-06-clasho-native-reader.md) | 同窗子 WebView／ACL、只读文件会话、精读存储／版本关联／导出、基础 P1–P6 与精读 R1–R5。 |
| [内置 NewAPI 集成契约](./2026-12-06-clasho-newapi-integration.md) | 托管实例的固定分发与私有数据、一次性管理员初始化、启动身份与就绪核验、外部实例边界与状态机。 |
| [公益站签到与书签导入（暂停）](./2026-12-08-clasho-welfare-checkin.md) | 站点适配器框架与站点准入、Chrome 书签候选导入、逐站授权与凭据、每日幂等调度、状态机与首版排除项。 |
| [交付与验收契约](./2026-12-06-clasho-delivery.md) | 合入顺序、证据口径、源码公开、Windows 包、独立模块与发行门槛。 |

实施计划：[阶段 0](../plans/2026-12-06-clasho-phase0.md) · [首条 Pi 桌面预览](../plans/2026-12-07-clasho-pi-desktop-preview.md) · [桌面阅读器](../plans/2026-12-06-clasho-desktop-reader.md) · [Markdown 阅读](../plans/2026-12-07-clasho-markdown-reader.md) · [公益站签到（暂停）](../plans/2026-12-08-clasho-welfare-checkin.md) · [Zotero Reader 移植准入（已终止，存档）](../plans/2026-12-09-zotero-reader-admission.md) · [芯舟配置客户端（近期准备，分阶段门槛）](../plans/2026-12-06-clasho-chipdeck-config-client.md)。

2026-12-10 阅读器方向修订：所有者终止 Zotero Reader 移植路线，PDF 保持基础只读阅读与隔离底座；精读（高亮／批注／笔记／摘录）挂起、无候选、不排期，R1–R5 全部 `unverified`。终止依据：[移植准入报告](../plans/2026-12-09-zotero-reader-admission.md)判定上游 `zotero/reader@8772b0ac`（`pdf-reader@2.0.0`）为 AGPL-3.0，与 Convia 的 MIT 组合发行冲突，子模块 `structured-document-text` 没有任何许可证；逐项取证见 [`ZOTERO-ADMISSION`](../../../evidence/desktop-reader/ZOTERO-ADMISSION/20261210T114804Z/REPORT.md)。不复制、不集成、不分发该候选。

证据落盘：[`../../../evidence/`](../../../evidence/)；验证夹具约定：[`../../../validation/`](../../../validation/)。

[工作台交互原型](../prototypes/clasho-agent-diagnostics.html)中的请求和状态都是演示，不是运行验收证据。
