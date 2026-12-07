# Clasho 项目规格

目标是一个原创 Windows 桌面工作台：管理 Agent 模型与渠道、网络代理与请求归因，并在同一窗口阅读本地 PDF 和 Markdown。不用多个旧客户端拼接，也不把 CC Switch 的现有界面重新着色当作新工作台。

| 规格 | 定义与验收归属 |
|---|---|
| [产品总规格](./2026-12-06-clasho-design.md) | 产品边界、Agent／NewAPI／Mihomo、请求交付与归因、迁移恢复、芯舟及旧工具退役。 |
| [工作台界面契约](./2026-12-06-clasho-workbench.md) | 六区导航、首次启动、状态与操作身份、双状态托盘、阅读器挂载区和 Windows 交互验收。 |
| [Windows 原生阅读器契约](./2026-12-06-clasho-native-reader.md) | 同窗子 WebView、源和 ACL、原生只读文件会话、DPI 对齐、离线候选 P1–P6。 |
| [交付与验收契约](./2026-12-06-clasho-delivery.md) | 合入顺序、证据口径、源码公开、Windows 包、独立模块与发行门槛。 |

实施计划：[阶段 0](../plans/2026-12-06-clasho-phase0.md) · [桌面 PDF 阅读器](../plans/2026-12-06-clasho-desktop-reader.md) · [Markdown 阅读](../plans/2026-12-07-clasho-markdown-reader.md) · [芯舟配置客户端](../plans/2026-12-06-clasho-chipdeck-config-client.md)。[工作台交互原型](../prototypes/clasho-agent-diagnostics.html)中的请求和状态都是演示，不是运行验收证据。
