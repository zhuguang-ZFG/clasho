# 桌面阅读器 Z0 · 本地补丁移除 structured-document-text 后复核（box，2026-12-10）

> 接着 `../20261210-box/REPORT.md`（许可受阻）。用户决定用本地补丁把 SDT 从 PDF 路径移除。本跑次在 Linux box 上用 headless Chrome 156 实测，不是 Windows / WebView2。Z0 仍未整体放行。

## 候选身份

| 字段 | 值 |
|---|---|
| Zotero Reader 基线 | `8772b0acd415ae225d5baaf2b87732526ea8a546` |
| 本地补丁 | `clasho-public/validation/desktop-reader/z0/patches/zotero-reader-clasho.patch`，sha256 `f658968017be3218403f3f517351905bd3bc55470435390de48260a016cbd167`；能干净套用到基线 |
| 构建 | `npx webpack --config-name web`（pdf.js 用固定子模块 `5f95f712` 的 generic 构建），Node v22.20.0、webpack 5.99.9；构建时 `structured-document-text/` 为空目录 |
| 产物 | `build/web` 共 238 个文件，清单 `build-web-manifest.sha256`；`reader.js` sha256 `3275be11ea705d6790f189526e10e7a2172fcd975369de5a05aba182714eecd5` |
| 运行环境 | Linux x86_64，Google Chrome 156.0.8078.47 headless，本机 127.0.0.1 临时静态服务 |

## 补丁做了什么

1. `webpack.config.js`：所有构建都加一个 NormalModuleReplacementPlugin，把指向 `structured-document-text/` 的导入全部改指 `clasho-patches/sdt-disabled.js`。
2. `clasho-patches/sdt-disabled.js`：原创的 fail-closed 替身。只导出名字相同的常量和函数，函数一旦被调用就抛 `Clasho build: structured-document-text is not included (...)`，不猜测结果。
3. `src/common/reader.js`：忽略宿主传入的 `getSDTPack`，SDT 不会启动；另加 `onSourceError` 回调透传给 PDFView。
4. `src/pdf/pdf-view.js`：新增 `data.source`（Clasho FileSource）路径。通过 pdf.js 的 `PDFDataRangeTransport` 按需读取，关闭 autoFetch 和 stream；`destroy()` 时 abort。
5. `clasho-patches/file-source-transport.js`：原创的有界读取器。单次读取不超过 1 MiB，同时在途不超过 8 MiB；abort 后取消读取且不再交付；读到的字节数不足时报 `file_unreadable`，不交付残缺数据。

## 移除的能力（影响）

- PDF / 快照的「阅读模式」（SDT 覆盖视图）。web 平台工具栏原本就不显示这个按钮，本次实测 `#readingMode` 不存在。
- 基于 SDT 的朗读（Read Aloud）分句、语义覆盖层、SDT 搜索。PDF 搜索仍走 pdf.js 自身的文本层。
- EPUB / 网页快照视图里依赖 SDT 的辅助函数会触发替身并抛错。Clasho 只做 PDF，这两种格式不在首版范围。

## 用例

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| `Z0-bundle-neg-control` | 未打补丁的构建能被检测到含 SDT | 未打补丁：stats 里 51 个 SDT 模块条目，23 处 SDT 独有字面量命中，检查脚本 exit 1 | `pass`（仪器有效） | `verify-no-sdt.mjs` |
| `Z0-bundle-no-sdt` | 产物不含 SDT | 打补丁且 SDT 目录为空：962 个模块中 SDT 为 0，核对 57 条 SDT 独有字面量命中 0，无缺失导出警告，exit 0 | `pass` | 同上 |
| `Z0-runtime-neg-control` | 未打补丁时 getSDTPack 会被调用 | 未打补丁构建：`sdtPackCalls=3` | `pass`（仪器有效） | `probe.mjs` |
| `Z0-runtime-no-sdt` | 打补丁后 SDT 不启动、替身不触发 | `sdtPackCalls=0`、`getSDTReader()=null`、替身抛错 0、页面异常 0 | `pass` | `probe.mjs` |
| `Z0-createReader-api` | 初始 annotations、set/unset、onSave、onDelete、onAddToNote、视图状态、navigate | 初始 1 → setAnnotations 后 2 → unsetAnnotations 后 1；修改后 onSave 收到 `CLSH0001`；删除后 onDelete 收到 `CLSH0001`，剩 0；navigate 到第 14 页，onChangeViewState 上报 pageIndex 13；鼠标选区弹出选区菜单 → 点 Add to note，onAddToNote 1 次 → 再选区点颜色，新建 highlight 并经 onSave 交付 | `pass`（Linux headless Chrome） | `probe.mjs` |
| `Z0-filesource-unit` | 1 MiB / 8 MiB 预算、取消、短读 | `node --test` 6/6 通过 | `pass`（单测） | `file-source-transport.test.mjs` |
| `Z0-filesource-runtime` | 不传整文件 buf，按需分块读 | 1,016,315 字节的 PDF：读取 5 次，单次最大 65,536 字节，在途峰值 65,536，共读 295,419 字节（约 29%），能渲染并跳到末页；销毁后读取 0 次 | `pass`（浏览器内 FileSource，非原生） | `probe.mjs --source` |
| `Z0-external-requests` | 受控外连为 0 | 两种模式下非 127.0.0.1 请求都是 0；唯一的 404 是探针服务器的 `/favicon.ico` | `pass` | `probe.mjs` |
| `Z0-upstream-tests` | 上游测试不因补丁回归 | 补丁后的树（SDT 源码在场）`npm test`：218/218 | `pass` | — |
| `Z0-native-filesource` | Tauri `reader_read` 原生分块接入 | 未做（需要 Windows 桌面） | `unverified` | — |
| `Z0-frame-csp` | iframe / worker / CSP 方案经审查 | 已列出依赖并写好方案（见 lock.json 和下文），尚未审查 | `unverified` | — |
| `Z0-license-full` | 所有实际分发依赖许可明确 | SDT 已排除；31 个打包 npm 包许可都明确（MIT 18、Apache-2.0 7、ISC 4、MIT/GPL 双许可 1、MIT AND Zlib 1）；`pdf/`（含 wasm、cmaps、字体）和 mathjax-fonts 还没逐文件核对；AGPLv3 组合与源码分发义务待用户确认 | `unverified` | `bundled-npm-licenses.json` |
| `Z0-min-candidate-windows` | Windows 最小候选：打开 / 高亮 / 保存失败 / 回原文 / 销毁，记录内存 | 未做（Windows 专属） | `unverified` | — |

## frame / worker / CSP 现状（待审查）

- 阅读器在主文档内插入同源 iframe `pdf/web/viewer.html`（pdf.js viewer），并依赖 `pdf/build/pdf.worker.mjs` 这个 module worker、`pdf/web/wasm/*`、`cmaps/`、`standard_fonts/`。现行契约禁止 frame。
- 方案草案：只允许同源 `https://clasho-reader.localhost/pdf/web/viewer.html` 这一个 frame，不给它任何 Tauri 命令权限；worker 只允许同源 `pdf.worker.mjs`；`connect-src` 只允许同源；禁 eval（补丁前已有 `isEvalSupported=false`）。需要按计划另行审查，并在真实 WebView 上测框架拒绝派发计数。

## 汇总

- pass：9（含 2 项仪器负对照）
- fail：0
- unverified：4
- 是否放行 Z0：**否**（第 1、3、4、5 项未完成）
