# Zotero Reader 许可准入门槛报告（脱敏）

> `gateId` `ZOTERO-ADMISSION` · 跑次 `20261210T114804Z`
> 结论：**BLOCKED** —— 上游 `pdf-reader` 以 AGPL-3.0 分发，与 Convia 根 `LICENSE`（MIT）的组合发行冲突；子模块 `structured-document-text` 在固定提交上没有任何许可证。两项独立成立，任一未解决都不能合入或分发。
> 决定（2026-12-10）：所有者据此终止 Zotero Reader 路线，不申请许可、不适配、不分发；本报告转为存档，不再是待解除的交付门槛。
> 规格锚点：[原生阅读器契约 §5.1](../../../../docs/superpowers/specs/2026-12-06-clasho-native-reader.md#51-精读范围与当前状态挂起)、[交付契约 §4 审核与对应源码](../../../../docs/superpowers/specs/2026-12-06-clasho-delivery.md#4-windows-候选包与升级门槛)、[移植准入报告](../../../../docs/superpowers/plans/2026-12-09-zotero-reader-admission.md)。
> 本报告是许可与依赖边界的事实核验，不是法律意见；发行前须由项目所有者与律师确认。

## 候选身份

| 字段 | 值 |
|---|---|
| `sourceCommit`（上游） | `zotero/reader@8772b0acd415ae225d5baaf2b87732526ea8a546`（`pdf-reader@2.0.0`） |
| 子模块固定提交 | `pdfjs/pdf.js@5f95f712bc629ac11159cb4859ed8091fdffa87b`、`epubjs/epub.js@e68c8b9c868be6ccb5b9684213117e95e52ef880`、`structured-document-text@7963c11faac4595be3bbe86b7574704a22c67bed` |
| 子模块来源（`.gitmodules`） | `github.com/zotero/pdf.js`、`github.com/zotero/epub.js`、`github.com/zotero/structured-document-text`（后者的 `branch = main` 在上游不存在，实际默认分支为 `master`） |
| `releaseId` | `null`（无 Convia 发行候选；本门槛先于构建） |
| 平台 / 架构 | 与平台无关（许可证只读核验）；宿主 Windows x64 10.0.26300.9974 |
| 构建入口 | 未构建。许可门槛先于构建，未执行 `npm run build:all`／webpack |
| 锁文件摘要 | 上游 `package-lock.json` SHA-256 `366b1092728c0968d69541d6f11006ec76a94e0053cbd5598925907f5cca12c0`（核验一致，lockfileVersion 2） |
| 产物 SHA-256 | 上游源码包 `zotero/reader@8772b0ac…` = `9f77039ec072f14cfdfecf6395134c26bcd8538cae18e29184382f30be3a629b`（3,065,687 字节）；`structured-document-text@7963c11…` = `ea021e5fc686a4558f31f2f2be74d9ed484294e55e112d2b079dbdb6772477d5`（1,783,963 字节）。均为 `codeload.github.com` 生成包，非 Convia 产物 |
| 核验工具 | curl 8.22.0（Schannel），数据源 `raw.githubusercontent.com`、`codeload.github.com`、`api.github.com` |
| 配置代际（脱敏） | 不适用：可用性测试未读取用户配置 |

## 门槛

| 字段 | 值 |
|---|---|
| `gateId` | `ZOTERO-ADMISSION` |
| 计划或规格锚点 | 阅读器计划 Z0／Z1；原生阅读器契约 §5.1；交付契约 §4 与 §5「Zotero 式本地精读」行 |
| 运行环境 | 联网只读核验（GitHub 公开接口），未安装、未执行上游代码 |
| 操作员 | agent，代项目所有者执行 |
| 时间（Asia/Shanghai） | 2026-12-10 19:52 – 19:58 |
| 原始响应 | 同目录 `license-audit.json`（截取的状态码、字节数与许可字段） |

## 用例

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| `Z-01` | 固定提交上存在主项目许可证文件并声明 AGPL-3.0 | `COPYING` HTTP 200，35,180 字节，正文首段为 "pdf-reader is copyright © 2020–2021 Corporation for Digital Scholarship … dist de source code under the GNU Affero General Public License"；`LICENSE`／`NOTICE` 均 404 | `pass` | 本报告 + `license-audit.json` |
| `Z-02` | 包元数据许可证与 `COPYING` 一致 | `package.json` 第 15 行 `"license": "AGPL-3.0"`，`"version": "2.0.0"`、`"name": "pdf-reader"` | `pass` | 同上 |
| `Z-03` | `pdfjs/pdf.js` 固定提交为 Apache-2.0 且带许可证文本 | `LICENSE` HTTP 200，首行 `Apache License` / `Version 2.0, January 2004`；固定 SHA 与上游 gitlink 一致 | `pass` | 同上 |
| `Z-04` | `epubjs/epub.js` 固定提交许可可兼容 | `LICENSE`／`LICENSE.txt`／`LICENSE.md`／`COPYING` 全部 404；`package.json` 声明 `"license": "BSD-2-Clause"`。**该提交只带元数据声明、没有许可证文本文件**（较原准入报告的"BSD-2-Clause"更精确） | `pass`（事实核验） | 同上 |
| `Z-05` | `structured-document-text` 固定提交没有任何许可证 | `LICENSE`／`LICENSE.md`／`COPYING`／`NOTICE` 全部 404；`package.json` 仅 `"name": "structured-document-text"` 与 `"private": true`，无 `license` 字段；`api.github.com/repos/zotero/structured-document-text/license` 返回 404 | `pass`（事实核验；结论为阻断） | 同上 |
| `Z-06` | 固定 SHA 与准入报告一致 | 上游 gitlink 列表：`epubjs/epub.js e68c8b9c…`、`pdfjs/pdf.js 5f95f712…`、`structured-document-text 7963c11f…`，三项与报告一致 | `pass` | 同上 |
| `Z-07` | 上游源码包 SHA-256 可复现 | `codeload` 包 3,065,687 字节，SHA-256 `9f77039e…e3a629b`，与报告一致 | `pass` | 同上 |
| `Z-08` | `structured-document-text` 源码包 SHA-256 可复现 | 1,783,963 字节，SHA-256 `ea021e5f…2477d5`，与报告一致 | `pass` | 同上 |
| `Z-09` | 上游 `package-lock.json` 摘要可复现 | SHA-256 `366b1092…5cca12c0`，与报告一致 | `pass` | 同上 |
| `Z-10` | 上游 AGPL-3.0 代码与 Convia MIT 应用可组合发行 | 未取得 CDS 书面确认，未把 Convia 组合发行改为 AGPLv3，未补齐对应源码／NOTICE／§13 网络源码提供义务 → 组合发行不相容 | **`fail`** | 决策缺口，无外部证据可替代 |
| `Z-11` | 无许可证的 SDT 参与分发有著作权许可 | 无书面许可、无兼容许可证文本；SDT 被 Reader 交付代码静态导入，无法按"开发期依赖"剥离 | **`fail`** | `Z-05` + 准入报告 §2 |
| `Z-12` | 商标使用不造成隶属混淆 | 未取得商标使用方案与法律审查；AGPL 不授予商标权 | `unverified` | 缺所有者决策与法律审查 |
| `Z-13` | 固定候选构建产物摘要与隔离适配（分块输入、CSP、宿主回调） | 未构建、未适配；许可门槛先于构建 | `unverified` | 无候选产物 |

## 负对照

| 断言 | 仪器正向证明 | 本用例对照 | 结论 |
|---|---|---|---|
| 404 检出的是"文件不存在"而不是抓取失败 | `Z-03` 同一抓取方式对 `pdf.js/LICENSE` 返回 200 并取到 Apache 文本；`Z-02` 对 `package.json` 返回 200 | SDT 的四个许可证文件名与 GitHub license API 均为 404，而它的 `package.json` 返回 200 | 成立：SDT 缺的是许可证，不是网络或路径错误 |
| 摘要比对不是空比对 | `Z-09` 锁文件摘要与既有记录逐字符一致，说明同一包内容确实可复现 | `Z-07`／`Z-08` 同样在两次不同日期得到同一摘要 | 成立 |

## 未验证与原因

- `Z-12` 商标与 `Z-13` 构建／适配：缺所有者决策、法律审查与合格候选，未执行。
- 未复制、未集成、未构建、未分发上游任何代码或产物；本跑次只在临时目录保留源码包，用于计算摘要。

## 恢复条件

1. SDT 著作权人给出覆盖再分发、修改与组合发行的书面许可，或该子模块换为明确兼容许可证的版本。
2. 项目所有者书面决定 Convia 的发行许可证，并完成 AGPLv3 合规方案（对应源码、NOTICE、安装信息、§13）。
3. 商标使用方案经法律审查。
4. 重新固定提交、子模块、锁文件与构建工具，重跑本门槛与 P1–P6／R1–R5。

## 失效范围

任一固定提交、子模块指针、许可证文本或 Convia 自身 `LICENSE` 变化时重跑本目录全部用例；旧跑次只作历史，不继承到新候选。
