# 桌面阅读器 Z0 · Zotero Reader 许可与适配准入：**受阻**

> 2026-12-10 在 Linux box 上实际核对。结论：`structured-document-text` 没有可确认的授权，而且它被 PDF 主路径直接导入，现状无法从构建中排除。按计划「未解决则移植准入受阻」，Z0 不通过，后续 Zotero 移植任务不开始。

## 候选身份

| 字段 | 值 |
|---|---|
| Zotero Reader | `8772b0acd415ae225d5baaf2b87732526ea8a546`，COPYING 声明 AGPLv3 |
| pdf.js 子模块 | `5f95f712bc629ac11159cb4859ed8091fdffa87b`，LICENSE 为 Apache-2.0 |
| epub.js 子模块 | `e68c8b9c868be6ccb5b9684213117e95e52ef880`，license 为 BSD-2-Clause（FuturePress） |
| structured-document-text | `7963c11faac4595be3bbe86b7574704a22c67bed`，**未找到任何许可** |
| 锁文件 | `clasho-public/validation/desktop-reader/z0/zotero-reader.lock.json` |
| 平台 | Linux x86_64，Node v22.20.0（不是 Windows / WebView2） |

## 用例

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| `Z0-license-sdt` | 有效授权，或证明完全排除 | 子模块里没有 LICENSE/COPYING；package.json 写的是 `private: true`，没有 license 字段；src 下没有许可头。GitHub API 显示上游仓库 `license: null`，main 分支根目录同样没有许可文件 | `fail` | lock.json `SDT-NO-LICENSE` |
| `Z0-sdt-excludable` | 能从 PDF 构建中完全排除 | src 下有 20 个文件导入它，其中包括 `src/common/reader.js`、`src/common/view.js`、`src/pdf/pdf-view.js` | `fail` | lock.json `SDT-NOT-EXCLUDABLE-AS-IS` |
| `Z0-web-build` | 固定候选能构建 | `npm ci && npm run build` exit 0，产出 build/web、zotero 等目录 | `pass`（仅构建，不是准入） | — |
| `Z0-createReader-api` | 运行时验证 annotations/set/unset/onSave/onDelete/onAddToNote/navigate | 只确认这些标识出现在 build/web/reader.js 中，没有运行时探针 | `unverified` | — |
| `Z0-chunked-filesource` | 分块读取适配，保持 1 MiB / 8 MiB 预算 | 未做 | `unverified` | — |
| `Z0-frame-csp` | 核对 iframe/worker/CSP | 未做 | `unverified` | — |
| `Z0-min-candidate` | Windows 最小候选探针 | 未做（Windows 专属） | `unverified` | — |

## 解阻选项（需要用户决定）

1. 向 Zotero（Corporation for Digital Scholarship）书面确认 structured-document-text 的授权；
2. 或审查一个本地补丁：从 PDF 路径移除 SDT 导入，并用打包清单证明没有 SDT 模块进入产物。

## 汇总

- pass：1（仅构建）
- fail：2
- unverified：4
- 是否放行 Z0：**否**
