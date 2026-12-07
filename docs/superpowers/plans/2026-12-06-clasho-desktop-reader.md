# Clasho Windows 桌面阅读器实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 Clasho 同一主窗口中打开、搜索并关闭真实本地 PDF，证明隔离的阅读界面不能访问其他文件、外部服务或主工作台命令。

**Architecture:** 复用现有 PDF.js 阅读器，不复制 UI 或解析器。Windows 主窗口为「文档」页挂载独立的低权限子 WebView，原生文件层持有用户授权的只读句柄。阅读器和 worker 从独立源加载随包资产，不启动本地 HTTP 服务。

**Tech Stack:** CC Switch 桌面底座 `73ce411e2c987dca21628678e731b947eb91b4b3`，以其锁文件为起点：Tauri `2.10.3`、tauri-build `2.5.6`、tauri-plugin-dialog `2.6.0`、wry `0.54.3`。阅读模块保留现有 npm 锁：PDF.js `5.7.284`、`@noble/hashes` `2.0.1`、Vite `7.3.8`、Node.js 24；原生摘要沿底座已有 `sha2`。Windows x64 / WebView2 是本计划唯一首验平台。

**Spec:** [Clasho 设计稿 · 本地文档阅读](../specs/2026-12-06-clasho-design.md#本地文档阅读)。既有 [浏览器模块](../../../modules/document-reader/README.md) 可运行，不构成 Windows 文件隔离或打包证据。

## Global Constraints

- 一个主窗口、一个安装包；新增「文档」页，不能另开 SumatraPDF、浏览器窗口或常驻监听端口。
- 本计划只验收 PDF，不加打印、批注、OCR 或系统文件关联。[Markdown 阅读](2026-12-07-clasho-markdown-reader.md)共用文档页，按独立计划验收。不发送文档给 Agent，不接触现有服务配置、系统代理、生产凭据或真实敏感文档。
- 独立于 [阶段 0](2026-12-06-clasho-phase0.md) 和[芯舟客户端](2026-12-06-clasho-chipdeck-config-client.md)；不能用本计划的结果放行模型或网络功能。
- 已有浏览器预览继续走浏览器 `File` 对象；不把原生桥暴露给浏览器版本，不把 WebView DOM 文件选择当作桌面权限证据。
- 测试、执行入口及策略遵循操作员基线。新用例先走审查；未获认可或 `task_verify run` 未实际覆盖，单列未验证。关闭权限控制来跑通测试不是通过。

## Review Focus

1. 同一个 Windows 窗口不意味着两个 WebView 应有同一命令权限。任务 1 在真实候选验证能力不叠加。
2. 同名文件替换、未知文件源、错会话和越界读取不能读到另一文档。任务 2 验读回及零越权访问。
3. 慢读、解析失败或重建 WebView 后迟到的结果不能污染另一标签。任务 2–3 验撤销、清理与独立标签。
4. 开发服务器成功不能证明发行包离线可用。任务 4 用无开发依赖的 Windows 候选单独验证所需资产和网络行为。
5. 浏览器找回位置不等于窗口销毁释放了文件锁。任务 4 实测关闭后可替换文件，并验证新版不沿用旧位置。

## 文件与接口

桌面底座位于仓库根目录的 `src/` 和 `src-tauri/`，独立浏览器阅读模块位于 `modules/document-reader/`。下表区分底座文件与规划中的接入文件；不要另造第二个产品入口。

| 文件 | 职责 |
|---|---|
| `src-tauri/Cargo.toml`、`Cargo.lock`（在同目录）、`build.rs`、`tauri.conf.json`、`capabilities/default.json` | 固定运行时、登记完整的应用命令 ACL，主页面权限按 WebView 标签而非原生窗口继承。 |
| `src-tauri/src/document_reader.rs`、`src-tauri/src/document_reader/`、`src-tauri/capabilities/document-reader.json` | 独立源、原生选择／拖放、会话、二进制读与最小权限。 |
| `src/components/workbench/{Workbench,ReaderPane}.tsx` | 同窗导航、内容区边界、挂载销毁与焦点落点。 |
| `modules/document-reader/src/{app,pdf-session,positions,file-source}.js`、`src/lib/api/nativeReaderFiles.ts` | 两种文件来源，复用一套界面、懒加载和阅读历史。 |
| `modules/document-reader/scripts/stage-pdf-assets.mjs`、`src-tauri/{tauri.windows.conf.json,reader_assets_build.rs}` | Windows 构建嵌入阅读资源、许可证及解码依赖；保留独立浏览器构建。 |

共享前端契约：`FileSource` 提供 `name: string`、`size: number`、`read(offset, length, signal): Promise<Uint8Array>`、`identity(signal): Promise<string>`、`close(): Promise<void>`。读取每段 `1..1_048_576` 字节且 `offset + length <= size`。桌面 `read` 用有界二进制回执，不把文件编码进 JSON；浏览器适配器继续对已选文件分段读。身份由各自运行环境产生，只有本地阅读位置使用，不跨环境迁移。

桌面协议和文件调用以[原生阅读器实现契约](../specs/2026-12-06-clasho-native-reader.md#4-类型化文件接口)为准：`reader_pick`、`reader_read`、`reader_identity`、`reader_close` 和仅向活动阅读器发出的 `reader-drop`。不得信任前端文件路径；`reader_close` 的 `released` 字段区分撤销与释放。对外诊断不含实际路径或文档内容。

桌面适配器用 `version` 与 `index` 组成 `FileSource.identity()` 的本地历史键。`FileSource.close()` 只有在原生回执确认释放后才成功完成；`released: false` 维持清理待确认，沿原会话查询，不重新授权或打开文件。

## 任务 0：建立可复现桌面基线

- [ ] 在 Clasho 项目内建立来自固定 CC Switch 提交的隔离产品工作树，保留现有模块和文档；不在旧运维仓或已安装程序里开发。记录 Git 提交和前后端依赖锁、Windows 版本、WebView2 精确版本及受控数据目录，先确认可以构建且不会启动生产连接。此任务执行后才有桌面和测试基线，当前不初始化 Git 或拉取源码。
- [ ] 使用底座 `pnpm install --frozen-lockfile`、`pnpm typecheck` 与现有 Windows 构建入口，验证原工作台能在隔离配置启动。记录二进制和前端资源摘要；源树路径、工具链缺失或隔离配置不可确认，标为受阻，不在华丽原型上假接壳。

## 任务 1：证明同窗隔离与随包资源可行

独立探针已在 Windows WebView2 的 125% 缩放下验证同窗两代子 WebView、包内 PDF worker 与合成 ACL；以下仍为真实产品验证，探针不接主工作台、托盘或文件 IPC。

- [ ] 按[原生阅读器迁移契约](../specs/2026-12-06-clasho-native-reader.md#3-现有底座迁移区域阻断项)迁移主窗口查找、轻量模式、托盘和几何。通过真实工作台以 `https://clasho-reader.localhost` 挂载独立 `document-reader-*` 子 WebView，确认关闭再打开使用新代际，实际缩放、导航和准许的资源行为成立。
- [ ] 为应用命令使用 `AppManifest::commands` 及精确 capability，权限按 WebView 匹配，不能由父窗口继承。专用传输核对固定源与当前代际，只允许四个文件命令，不开放通用 IPC。`dist-desktop/` 从锁定源码生成，将清单内资源嵌入 Windows 可执行文件；运行时不接受磁盘路径。分别约束文档和 worker，禁止外部请求、导航、弹窗及下载。
- [ ] 用真实候选的两类页面验证：主工作台已有无副作用的配置查询仍成功，阅读器调用同命令明确被拒且原生处理次数为零；主页面或已销毁的阅读器代际也不能消费该阅读器会话。使用独立无副作用测试样本核对外部链接和资源请求不离开阅读器。若专用源、worker 或 ACL 无法在锁定 Windows 基线上同时成立，停止并修设计，不共享主工作台权限或改绑定回环服务。

## 任务 2：原生文件授权、分段读与撤销

- [ ] 在 `document_reader::tests` 登记边界用例：用两份实际临时 PDF 验精确字节；无授权、异代会话、零长度、超过 1 MiB、整数溢出及越界都不得产生额外读取。加入同名替换、文件已不可读、关闭后读、取消选择和第 13 个会话拒绝；操作用独立数据目录，不动生产文件和系统策略。
- [ ] 通过原生选择回执，或当前阅读器的本机文件拖放事件接收文件；在读内容前验证本机普通文件及路径和句柄身份。只有选中的文件获授权；使用只读句柄并阻止常规并发写入或替换，不通过字符串前缀判断信任。无法证明是本机文件（含网络、重解析、离线占位、设备或非普通文件）时拒绝。按文件长度、会话代际与所属 WebView 查找，按位置读原句柄；单次读取上限在后端独立校验。用有界后台读取，摘要按同一句柄计算；不得因为摘要把整份文档堆到前端内存。
- [ ] 验证取消与释放：撤销标记先于清理，不再接受后续请求；在途读完成后不向已关闭会话交付结果。阅读页销毁或退出时撤销全部所属会话，不依赖前端最后一次 `close`。运行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib document_reader::tests`；预期全部指定用例通过，且打开只读原文件、关闭后能独立重新打开或替换。

## 任务 3：接入现有阅读交互

- [ ] 在 `file-source.js` 提供浏览器和桌面实现；只重构 `app.js` 的打开、关闭和错误处理，以及 `pdf-session.js` 的范围读取和 `positions.js` 的身份来源。浏览器和桌面复用同一组标签、目录、缩略图、搜索及密码 UI。桌面以原生选择／拖放回执创建标签，密码留在阅读会话，不传给 Clasho 管理页面，不持久化。
- [ ] `ReaderPane.tsx` 在「文档」激活时按内容区和 DPI 布局挂载阅读器，离页销毁并撤销文件会话；再进入能重新打开原文件恢复位置，不自动重新取得授权。窗口内多个文件仍用同一阅读器的标签。保持光标焦点、窄窗导航及目录抽屉，关闭后迟到的渲染、缩略图或身份结果不得复活标签。渲染器只在打开文档后加载；桌面读取失败的报告不得掩盖其他已打开文件的状态。
- [ ] 运行 `npm --prefix modules/document-reader run build` 和底座 `pnpm typecheck`，再以实际页面分别验证浏览器预览及 Windows 阅读页。检查冷打开、第二个标签、中文搜索、目录与缩略图跳页、缩放、锁定 PDF 错密/正确/取消、扫描件、损坏文件、拖放和清空历史。同版恢复，换内容不复用；关闭长文档时从另一标签正常继续。单独记录浏览器与 Windows 结果。

## 任务 4：离线包与发行门槛

- [ ] 把现有锁定阅读构建及资源放入同一 Clasho 候选包；打包前验证 staging 完整、无 PDF 脚本运行资源，记录 `PDF.js` 和其他随包资源版本、摘要、许可证及来源。用底座 `pnpm build` 构建候选，在独立 Windows 环境无 Node/npm、Vite 或测试数据目录依赖地运行；不靠安装独立阅读器使测试通过。
- [ ] 在隔离 Windows 候选中停用三个后台模块并断外网，打开带中文文本、目录、扫描、加密、损坏及跨组缩略图的真实 PDF。记录实际图像、键盘交互和资源加载；对允许的内部请求与受控外连计数分别取证，确认无外连、无意外启动后台。验证 125% / 150% Windows 缩放、关闭最后一份文件后 worker 和原生句柄释放、退出重开后的历史行为。实际签名和安装验收仍按核心发行规范记录，不以免安装调试包代替。
- [ ] 使用相同机器、文档和缓存条件，先固定对照样本和阈值，再比较 SumatraPDF 的首次可读页、长文档翻页和私有工作集峰值。默认不改变文件关联；仅当用户必需的功能均通过对照时才可声明替代，否则只声明已经验证的只读 PDF 范围。
- [ ] 在最终改动后运行 `task_verify run`，分别记录配置检查通过、失败与未验证；新增断言需经审查再进入基线。汇总候选哈希、Windows / WebView2 版本及各场景结果。未完成真实桌面权限和离线包验证时，不放行「内置阅读器」声明；不影响核心阶段 0 或芯舟开发。

## 参考边界

- [固定 CC Switch Cargo 锁文件](https://github.com/farion1231/cc-switch/blob/73ce411e2c987dca21628678e731b947eb91b4b3/src-tauri/Cargo.lock)、[原默认 capability](https://github.com/farion1231/cc-switch/blob/73ce411e2c987dca21628678e731b947eb91b4b3/src-tauri/capabilities/default.json)。
- [Tauri 固定子 WebView 源码](https://github.com/tauri-apps/tauri/blob/tauri-v2.10.3/crates/tauri/src/window/mod.rs)、[自定义资源协议](https://github.com/tauri-apps/tauri/blob/tauri-v2.10.3/crates/tauri/src/app.rs)、[应用命令权限](https://github.com/tauri-apps/tauri-docs/blob/v2/src/content/docs/security/capabilities.mdx)。源码与文档仅支撑候选路线，不能代替计划中的 Windows 实测。
