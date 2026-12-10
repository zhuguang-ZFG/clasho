# Zotero Reader 移植准入报告（2026-12-09）

> **2026-12-10 更新：所有者决定终止该路线。** 不再申请书面许可、不再适配、不再排期。本报告转为决策与许可事实的存档；门槛状态仍为 BLOCKED，但不再是待解除的交付门槛。逐项复核见 [`ZOTERO-ADMISSION` 门槛报告](../../../evidence/desktop-reader/ZOTERO-ADMISSION/20261210T114804Z/REPORT.md)。

**结论：BLOCKED，不接收、不集成、不分发。** 当前候选同时存在 AGPLv3 与 Convia MIT 的发行冲突，以及一个没有任何许可证的上游子模块。未取得书面许可或完成重新许可前，继续适配或打包都会把未授权代码带入 Convia。

本报告只做许可证与依赖边界审查，不构成法律意见；发行前须由项目所有者与律师确认。

## 1. 固定候选

| 项 | 固定值 |
| --- | --- |
| 上游 | `https://github.com/zotero/reader` |
| 提交 | `8772b0acd415ae225d5baaf2b87732526ea8a546`（2026-12-04） |
| 包 | `pdf-reader@2.0.0`，`license: AGPL-3.0` |
| 源码包 SHA-256 | `9f77039ec072f14cfdfecf6395134c26bcd8538cae18e29184382f30be3a629b` |
| `package-lock.json` SHA-256 | `366b1092728c0968d69541d6f11006ec76a94e0053cbd5598925907f5cca12c0` |
| 锁版本 | lockfileVersion 2；Node 侧构建工具版本由该锁固定 |

`COPYING` 明确写明 pdf-reader 由 Corporation for Digital Scholarship 以 GNU Affero General Public License v3 分发。GitHub 仓库的许可证元数据同样是 AGPL-3.0。

### 子模块

| 路径 | 提交 | 许可证 | 结论 |
| --- | --- | --- | --- |
| `pdfjs/pdf.js` | `5f95f712bc629ac11159cb4859ed8091fdffa87b` | Apache-2.0（保留 NOTICE/LICENSE） | 可兼容，但不是整个 Reader 的许可证 |
| `epubjs/epub.js` | `e68c8b9c868be6ccb5b9684213117e95e52ef880` | BSD-2-Clause | 可兼容 |
| `structured-document-text` | `7963c11faac4595be3bbe86b7574704a22c67bed` | **无** | **阻断** |

`structured-document-text` 的 `package.json` 只有 `"private": true`，没有 `license` 字段；仓库没有 `LICENSE`、`COPYING` 或 `NOTICE`；GitHub license API 返回 404。无许可证即保留全部权利，不能复制、修改或再分发，除非取得著作权人的书面许可。源码包 SHA-256 为 `ea021e5fc686a4558f31f2f2be74d9ed484294e55e112d2b079dbdb6772477d5`。

## 2. 依赖边界

SDT 不是开发期或可选工具。Reader 的交付代码直接导入该子模块：

- `src/common/reader.js` 导入 `SDTView`、`SDTDocumentSession`，并导入 `structured-document-text/src/read.js`。
- `src/common/view.js`、`src/dom/sdt/*`、`src/common/sdt/*` 依赖 SDT schema、range、parts、pages 与 position mapper。
- `src/pdf/pdf-view.js`、`src/pdf/semantic-overlays.mjs`、`src/pdf/sdt-search.mjs` 依赖 SDT 的 page、decode、pack 与 range。
- `src/common/read-aloud/sdt-segments.ts` 与 `src/worker-client.dev.js` 也依赖 SDT。

SDT README 将“Reading mode with text annotations”“Text layer for the Zotero Reader PDF viewer”列为用途。即使 Convia 关闭朗读或阅读模式，上述静态导入仍会进入打包产物；要移除只能修改上游并重新证明 PDF 选区、批注和文本层路径，不能把 SDT 当作可忽略的开发依赖。

## 3. 与 Convia 的许可证冲突

Convia 根目录 `LICENSE` 是 MIT（Copyright 2025 Jason Young）。当前集成方案把 Reader 资源嵌入同一 Tauri 应用与 WebView，属于面向用户的组合发行，而不是两个独立程序的聚合。该形态下：

1. **AGPLv3**：分发组合作品时，整个组合作品须按 AGPLv3 提供相应源码与许可证文本；若用户通过网络与修改版交互，还须按 AGPLv3 §13 提供源码获取方式。仅保留 Convia 的 MIT `LICENSE` 不足以覆盖 Reader 部分。
2. **SDT 无许可证**：无论 AGPL 问题如何解决，只要发行包含 SDT 代码或由其衍生的产物，就缺少著作权许可。这是独立的、更硬的阻断项。
3. **商标**：Zotero 是 Corporation for Digital Scholarship 的注册商标。AGPL 不授予商标权；衍生产品不能以 Zotero 名义发布或造成隶属混淆。Convia 只能做事实性归属说明，且需法律审查。
4. **PDF.js**：Apache-2.0 允许商用与修改，但必须保留许可证/NOTICE，并标明修改。它不能替代 Reader 整体的 AGPL 授权。

可选路径（均需所有者决策与法律审查）：

- **停止该路线**，继续使用 PDF.js（Apache-2.0）自建阅读与批注，保持 Convia MIT；这是当前唯一不需要新增上游授权的工程路径。
- 取得 SDT 的书面再分发/修改许可，并取得 CDS 对 AGPL 组合发行的书面确认；同时把 Convia 组合发行整体改为 AGPLv3、补齐源码与网络源码提供义务，并处理商标。
- 若坚持独立程序边界，须证明 Reader 以独立进程/独立发行物运行、仅通过稳定公开接口通信，且不构成组合作品；该边界须律师确认，不能由工程侧自行认定。

## 4. 未执行项

- 未构建上游候选，未产出可分发产物，因此没有候选产物摘要；许可证门槛先于构建。
- 未把 Reader、SDT 或其构建产物复制进 Convia 仓库。
- 未修改 Convia 的 MIT 许可证、产品名或发行配置。

## 5. 恢复条件

只有满足以下全部条件，才可重新打开 Z1 适配：

1. SDT 著作权人给出覆盖再分发、修改和组合发行的书面许可，或许可证文本明确为兼容许可证。
2. 项目所有者书面决定 Convia 的发行许可证，并完成 AGPLv3 合规方案（源码、NOTICE、§13、安装信息）。
3. 商标使用方案经法律审查，产品与文档不造成 Zotero 隶属混淆。
4. 重新固定提交、子模块、锁文件、构建工具和产物摘要，重跑 P/R 门槛。

## 6. 2026-12-10 复核

准入结论不变（**BLOCKED**）。本轮把报告中的事实逐项复核，`gateId` `ZOTERO-ADMISSION`，跑次 `20261210T114804Z`，报告与机器可读记录在 [`evidence/desktop-reader/ZOTERO-ADMISSION/20261210T114804Z/`](../../../evidence/desktop-reader/ZOTERO-ADMISSION/20261210T114804Z/REPORT.md)。

| 项 | 复核结果 |
|---|---|
| 三个子模块固定 SHA | 与本文 §1 一致（上游 gitlink 列表核对） |
| `pdf-reader` 许可证 | `COPYING` 200（35,180 字节，AGPL 文本）；`package.json` `license` = `AGPL-3.0` |
| `pdfjs/pdf.js` | `LICENSE` = Apache-2.0 |
| `epubjs/epub.js` | **更正**：该提交只有 `package.json` 的 `BSD-2-Clause` 声明，`LICENSE`／`LICENSE.txt`／`LICENSE.md`／`COPYING` 均为 404——不声称已附许可证文本 |
| `structured-document-text` | `LICENSE`／`LICENSE.md`／`COPYING`／`NOTICE` 404，`package.json` 无 `license` 字段（`private: true`），GitHub license API 404 |
| 源码包摘要 | 上游 3,065,687 字节 `9f77039e…`、SDT 1,783,963 字节 `ea021e5f…`，与本文 §1 一致 |
| `package-lock.json` | `366b1092…`，与本文 §1 一致 |

仍未执行：构建、隔离适配、商标审查（对应 `Z-12`、`Z-13`，`unverified`）。
