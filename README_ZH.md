# Convia

Windows 桌面工作台，用于管理 AI 网关和阅读本地文档。网络代理仍是暂停中的产品目标。本仓库是**开发源码快照**，不是可安装版本。

[English](README.md) · **简体中文** · [繁體中文](README_ZH-TW.md) · [日本語](README_JA.md) · [한국어](README_KO.md) · [Türkçe](README_TR.md) · [Русский](README_RU.md) · [Deutsch](README_DE.md) · [更新日志](CHANGELOG.md)

## 当前状态

- **已证实**：独立 Windows x64 调试底座可启动、显示托盘项，并能在临时账户下安装／卸载；文档阅读器的浏览器模块可在独立探针中运行。
- **阶段 0**：四个 verifier 门禁已于 2026-12-09 基于同一输入锁通过。P0-4 三项计划级检查仍为 `unverified`：独立的仅系统代理接管、非 AI 客户端实际命中代理，以及通过该代理命中验证连通性。补测可在这台电脑上的获批隔离 Windows VM 中进行，不要求第二台实体电脑。
- **Pi 预览**：尚无真实 Pi 流量的运行记录；`PI-PREVIEW` 仍为 `unverified`。
- **未交付**：Windows 候选安装包、托管 NewAPI 运行时集成、同窗阅读器，以及任何经审核的公益站签到连接器。
- **暂停（2026-12-10）**：网络代理与公益站签到移出当前范围；导航、状态与设置入口已删除。
- 原型、截图与探针运行都是演示，不构成产品验收；没有门槛报告即视为 `unverified`。

## 产品

Convia 在一个 Tauri 窗口内保留这些界面：

- 管理 AI 渠道、令牌与用量的工作台；
- 网络代理与路由目标（暂停，移出当前范围）；
- 托管 NewAPI 的生命周期与诊断；
- 本地 PDF 与 Markdown 阅读的文档页。

边界是一个安装包、一个主窗口、一个托盘入口；常驻服务由应用驱动，不再开第二个界面。精读（高亮、批注、笔记、摘录）已挂起：Zotero Reader 移植因许可问题关闭，PDF 页保持基础只读。这里不向网络上传任何文档。

## 仓库结构

- `src/` —— React/TypeScript 渲染层：工作台、设置分组、浏览器文档阅读器。
- `src-tauri/` —— Tauri 2 宿主：窗口、托盘、命令与原生文件会话。
- `modules/document-reader/` —— 浏览器构建使用的阅读器包。
- `docs/superpowers/` —— 权威规格与实施计划（中文）。
- `evidence/`、`validation/` —— 门槛报告与运行日志；没有报告即未验证。

## 从源码构建

要求：Windows 10/11（含 WebView2）、Node 20+、pnpm 10.12.3、Rust 1.95（见 `rust-toolchain.toml`）。

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri 开发窗口
pnpm dev:renderer   # 只启动渲染层，用浏览器打开
pnpm typecheck
pnpm test:unit
```

## 来源与许可

Convia 是在 [CC Switch](https://github.com/farion1231/cc-switch)（MIT，Copyright (c) 2025 Jason Young）之上的衍生作品。上游名称、徽章、赞助计划与发行渠道归其作者所有；本仓库与上游无隶属关系，不作上游版本声明，也不分发任何二进制。Convia 自身改动沿用同一 MIT 许可——见 `LICENSE`。

## 文档

- [规格索引](docs/superpowers/specs/README.md)与[交付契约](docs/superpowers/specs/2026-12-06-clasho-delivery.md)。
- [工作台界面契约](docs/superpowers/specs/2026-12-06-clasho-workbench.md)与[原生阅读器契约](docs/superpowers/specs/2026-12-06-clasho-native-reader.md)。
- [实施计划](docs/superpowers/plans/)：阶段 0、首条 Pi 桌面预览、桌面阅读器、公益站签到。
- 门槛证据在 `evidence/`；没有报告的运行一律 `unverified`。
