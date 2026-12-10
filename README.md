# Convia

原创 Windows 桌面工作台：在同一个安装包、主窗口和托盘里管理 Agent 反代与模型渠道、网络代理与请求归因，并在同窗阅读本地 PDF 和 Markdown。目标不是把多个旧客户端并排放进一个窗口，也不是给 CC Switch 换皮。

## 权威规格在哪里

**唯一权威文档树是本目录下的：**

`D:\Users\clasho\docs\superpowers\`

| 位置 | 内容 |
|---|---|
| [`docs/superpowers/specs/`](docs/superpowers/specs/) | 产品总规格、工作台契约、原生阅读器契约、交付与验收 |
| [`docs/superpowers/plans/`](docs/superpowers/plans/) | 阶段 0、首条 Pi 桌面预览、桌面阅读器、芯舟（停车场） |
| [`docs/superpowers/prototypes/`](docs/superpowers/prototypes/) | 交互/品牌演示；**不是**运行验收证据 |
| [`evidence/`](evidence/) | 门槛报告与脱敏证据落盘（见该目录 README） |
| [`validation/`](validation/) | 验证夹具/源码约定（见该目录 README） |
| [`modules/document-reader/`](modules/document-reader/) | 独立浏览器文档模块（交互基线，≠ Windows 文件隔离验收） |

规格索引：[`docs/superpowers/specs/README.md`](docs/superpowers/specs/README.md)。

本根目录 **没有** `.git`。请把 `docs/superpowers` 当作文档权威源；改规格先改这里，再同步到桌面工作树副本。

## Worktree 怎么用

桌面实现不在本根目录，而在本地 Git worktree：

| 路径 | 分支（记录时点） | 用途 |
|---|---|---|
| `.worktrees/clasho-public` | `feat/clasho-workbench` @ `ab3fcc25bf9ca5768bbcd72c346e5d306bd53a91` | **当前产品桌面工作树**：工作台、`document_reader*`、托盘等 |
| `.worktrees/clasho-desktop-reader` | `clasho/desktop-reader` @ `73ce411e2c987dca21628678e731b947eb91b4b3` | 较早底座参考；**未见**产品 `document_reader` 模块，不作阅读器实现权威 |

工作树内也有一份 `docs/superpowers/` **镜像副本**，须与本根权威树保持一致。发现 DIFF 时以本根为准同步进 `clasho-public`（若 worktree 有独有有效内容，先合并再覆盖）。

上游 CC Switch 的多语言 `README*.md`、发行说明与功能列表描述的是 **CC Switch**，不是 Convia。公开或对内说明 Convia 能力时，只引用本树规格与已通过门槛的 evidence，不要把上游 README、版本号或发行页写成 Convia 已交付功能（见交付契约 §3）。

## 何为「已验证」

- 规格正文里的目标 **不等于** 已交付。各稿页眉「状态」行区分目标与已测探针。
- 只有 [`evidence/`](evidence/) 中符合 [`delivery` §2](docs/superpowers/specs/2026-12-06-clasho-delivery.md) 的门槛报告（含 `gateId` / `caseId` / `expected` / `observed` / `result`）才能支撑放行声明。
- HTML 原型、浏览器阅读模块、独立平台合成探针、源码存在本身，都不能代替对应产品门槛。
- 勾选计划任务前，须能在本机核实步骤已完成；未核实保持 `- [ ]`。

## 近期主线与停车场

1. [阶段 0](docs/superpowers/plans/2026-12-06-clasho-phase0.md) → 2. [首条 Pi 桌面预览](docs/superpowers/plans/2026-12-07-clasho-pi-desktop-preview.md) → 其后按设计稿「分期交付与放行矩阵」推进网络联合与核心稳定。
- [桌面 PDF 阅读器](docs/superpowers/plans/2026-12-06-clasho-desktop-reader.md)与 [Markdown 阅读](docs/superpowers/plans/2026-12-07-clasho-markdown-reader.md)共用文档页，不阻塞也不放行核心 Agent / 网络。
- [芯舟配置客户端](docs/superpowers/plans/2026-12-06-clasho-chipdeck-config-client.md) **停车场**：依赖芯舟公开命令就绪前，不进入近期主线，不拖累 Convia 主闭环。
