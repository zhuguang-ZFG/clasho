# Clasho 证据落盘约定

本目录存放**可复验的门槛报告与脱敏观测**，对应 [交付与验收契约 §2](../docs/superpowers/specs/2026-12-06-clasho-delivery.md)。

规格目标、计划勾选、源码存在、HTML 原型、浏览器模块和口头结论，都不能代替此处的报告。

## 目录

| 路径 | 用途 |
|---|---|
| `templates/` | 报告与用例行模板；新跑次先复制再填 |
| `phase0/` | 阶段 0（P0-1…P0-4）脱敏报告 |
| `pi-desktop-preview/` | 首条 Pi 桌面预览门槛报告 |
| `desktop-reader/synthetic-probe/` | 平台合成探针报告（仅证明原语，≠ 产品 P1–P6） |
| `desktop-reader/product/` | 阅读器产品验收 P1–P6 报告 |
| `windows-package/` | Windows 包的安装与卸载证据（按候选区分）；[历史 MSI 读回](windows-package/MSI-LIFECYCLE/b54576c6/REPORT.md) |

跑次建议子目录命名：`<gateId>/<run-id>/`，`run-id` 可用 UTC 日期时间或候选短哈希。例如 `phase0/P0-2/2026-12-07T120000Z/`。

## 必填字段（对齐 delivery §2）

每份门槛报告至少包含：

- **候选身份**：`sourceCommit`、`releaseId`（仅发行候选）、平台与架构、构建入口与锁文件摘要、组件版本、产物 SHA-256；运行用例另记 Windows／WebView2／Agent 版本与配置代际（脱敏）。
- **用例行**：`gateId`、`caseId`、`expected`、`observed`、`result`（`pass` / `fail` / `unverified`）、`evidenceRef`。
- **负对照**：对「不重发、不直连、拒绝先于派发」等负面断言，先证明仪器能看到正向行为，再对照指定操作与计数。
- **失效范围**：组件、环境或契约变更时标出受影响用例并重验；旧结果不继承。

禁止写入：用户数据、请求正文、认证头、密钥、订阅链接、实验私密日志、文档路径／正文。

阶段 0 计划中的 `blocked` 在入库报告里映射为 `result: unverified`，并保留缺少的授权、环境或能力说明。

## 与 validation/ 的分工

- [`validation/`](../validation/)：验证**源码、夹具、锁文件**（例如计划中的 `validation/phase0/`）。
- 本目录：那次运行产出的**脱敏报告与计数摘要**。私密原始日志留在授权 VM 的 `CLASHO_*_ROOT`，不入库。

## 合成探针（阅读器）

[原生阅读器契约 §8.1](../docs/superpowers/specs/2026-12-06-clasho-native-reader.md#81-合成门槛已通过仅证明平台原语) 对应的脱敏观测见[同窗 WebView2 合成平台探针](desktop-reader/synthetic-probe/SYNTH-WEBVIEW2/090338de/REPORT.md)。它只证明平台原语，不作为产品 P1–P6 的证据。
