# Convia Windows 本地精读阅读器实施计划

> **2026-12-10 终止：** 所有者决定不再移植 Zotero Reader（准入 BLOCKED：AGPL-3.0 与 MIT 组合发行冲突、子模块 `structured-document-text` 无许可证）。本计划的 Z0 与任务 5–6 的 Zotero 接入路径作废，仅作历史存档；PDF 保持基础只读阅读，精读挂起。当前状态以[原生阅读器契约 §5.1](../specs/2026-12-06-clasho-native-reader.md#51-精读范围与当前状态挂起)为准。
>
> 2026-12-09 修订（已被上条取代）：用户确认采用 Zotero 式 PDF 精读，原 PDF 只读、批注／笔记独立本地保存，不引入完整文献库或云同步。本轮仅修订规格；新增任务与 R1–R5 均未实现、未验证。12 月 8 日勾选项只记录旧候选，不能继承为移植完成。

**Goal:** 在同一主窗口完成「授权 PDF → 高亮／评论 → 插入笔记 → 摘录整理与搜索 → 回原文 → 本地导出」，原 PDF 零写入，已保存内容重启不丢，源文件变化不串批注；保留既有 PDF 基础阅读与 Markdown 回归。

**Architecture（已作废，见顶部终止说明）:** 以 Zotero Reader 的阅读／批注组件替代现有简化 PDF UI，保留低权限子 WebView、固定私有源和原生只读文件层。Convia 原生层是精读数据的唯一写者，阅读器内管理笔记摘录与保存状态，主工作台只处理挂载。不运行独立 Zotero 客户端、本地 HTTP 服务或同步服务。

**Tech Stack:** 现有 Windows x64 / WebView2、Tauri/Rust 桌面与 Markdown 栈保持为起点，实际依赖取当前锁文件与候选清单，不把历史版本当新锁。Zotero Reader 及其 PDF.js 分支按下方 Z0 固定提交与子模块；不得直接用现有 `pdfjs-dist 5.7.284` 替换其分支，也不在依赖关系未查清前删除原 PDF 引擎。完成接入后只保留实际需要的 PDF 运行路径，构建、许可和重复资源随候选核对。

**Spec:** [Clasho 设计稿 · 本地文档阅读](../specs/2026-12-06-clasho-design.md#本地文档阅读)。既有 [浏览器模块](../../../modules/document-reader/README.md) 可运行，不构成 Windows 文件隔离或打包证据。

## Global Constraints

- 一个主窗口、一个安装包；新增「文档」页，不能另开 SumatraPDF、浏览器窗口或常驻监听端口。
- 本计划验收 PDF 本地精读，不改写原 PDF，不加打印、OCR、EPUB、文献库、Zotero 账户同步、云同步或系统文件关联。[Markdown 阅读](2026-12-07-clasho-markdown-reader.md)共用文档页，保留原计划与回归，不在首版加入其锚定批注。不发送文档或笔记给 Agent，不接触现有服务配置、系统代理、生产凭据或真实敏感文档。
- 独立于 [阶段 0](2026-12-06-clasho-phase0.md)、[首条 Pi 桌面预览](2026-12-07-clasho-pi-desktop-preview.md) 和[芯舟配置客户端（近期准备）](2026-12-06-clasho-chipdeck-config-client.md)；不能用本计划的结果放行模型或网络功能。
- 产品门槛报告写入[权威树 `evidence/desktop-reader/`](../../../evidence/desktop-reader/)；合成探针与产品报告分目录，禁止互相替代。证据不随桌面文档镜像复制，本计划中的证据链接指向权威原件。
- 已有浏览器预览继续走浏览器 `File` 对象；不把原生桥暴露给浏览器版本，不把 WebView DOM 文件选择当作桌面权限证据。
- 测试、执行入口及策略遵循操作员基线。新用例先走审查；未获认可或 `task_verify run` 未实际覆盖，单列未验证。关闭权限控制来跑通测试不是通过。

## Review Focus

1. 同一个 Windows 窗口不意味着两个 WebView 应有同一命令权限。任务 1 在真实候选验证能力不叠加。
2. 同名文件替换、未知文件源、错会话和越界读取不能读到另一文档。任务 2 验读回及零越权访问。
3. 慢读、解析失败或重建 WebView 后迟到的结果不能污染另一标签。任务 2–3 验撤销、清理与独立标签。
4. 开发服务器成功不能证明发行包离线可用。任务 4 用无开发依赖的 Windows 候选单独验证所需资产和网络行为。
5. 浏览器找回位置不等于窗口销毁释放了文件锁。任务 4 实测关闭后可替换文件，并验证新版不沿用旧位置。

## 工作树与现状（2026-12-07 核对）

| 位置 | 角色 |
|---|---|
| `<workspace-root>` | **权威文档树** + 浏览器模块 `modules/document-reader/`；根目录无 `.git` |
| `.worktrees/clasho-public` | **当前产品桌面工作树**；分支 `feat/clasho-workbench`；记录时点提交 `ab3fcc25bf9ca5768bbcd72c346e5d306bd53a91`（执行时以 `git rev-parse HEAD` 为准） |
| `.worktrees/clasho-desktop-reader` | 较早底座参考；分支 `clasho/desktop-reader` @ `73ce411e2c987dca21628678e731b947eb91b4b3`；**未见** `src-tauri/src/document_reader*` 产品模块，不作本计划实现权威 |

在 `clasho-public` 中已存在与本计划对应的实现路径（存在 ≠ 产品验收通过）：

- `src-tauri/src/document_reader.rs`、`src-tauri/src/document_reader/`（含 `file_ipc`、`files`、`webview2`、`focus`、`transport`、`tests` 等）
- `src-tauri/capabilities/document-reader.json`
- `src/components/workbench/Workbench.tsx`、`ReaderPane.tsx`
- 工作树内 `modules/document-reader/`（与权威树模块应对齐；构建与浏览器验收仍以权威树模块说明为准）

**证据分层（勿混淆）：**

1. [原生阅读器契约 §8.1](../specs/2026-12-06-clasho-native-reader.md) 所述**独立合成门槛**（两代子 WebView、隔离源、打包 PDF worker、合成 ACL）——历史跑次按探针产物摘要归档在 `evidence/desktop-reader/synthetic-probe/`，只证明平台原语。
2. **产品 P1–P6** 与本计划任务 1–4——仍未放行；主工作台挂载、原生文件 IPC、离线发行等以契约 §8.2 为准。
3. 浏览器模块可预览 ≠ Windows 文件隔离或安装包证据。

## 文件与接口

下列路径均相对 **`.worktrees/clasho-public`**（产品桌面工作树），除非写明权威树。变更目录结构时先更新本表，不另造第二个桌面入口。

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

## Z0：Zotero Reader 许可与适配准入（已终止，仅存档）

> **2026-12-10：该路线终止。** 以下准入条目与任务 5–6 的 Zotero 接入路径作废，不执行、不排期。

以下只读调研身份截至 2026-12-09，不是已经采用或验收的依赖：

| 项目 | 调研提交／条款 | 准入要求 |
|---|---|---|
| Zotero Reader | [`8772b0acd415ae225d5baaf2b87732526ea8a546`](https://github.com/zotero/reader/tree/8772b0acd415ae225d5baaf2b87732526ea8a546)，主体 AGPLv3 | 核对 COPYRIGHT／COPYING 与各文件声明、Convia 组合与对应源码分发义务。 |
| 其 PDF.js 子模块 | `5f95f712bc629ac11159cb4859ed8091fdffa87b`，Apache-2.0 | 锁定分支补丁与实际资产，不以 npm 同名版本替代。 |
| 其 EPUB.js 子模块 | `e68c8b9c868be6ccb5b9684213117e95e52ef880`，BSD-2-Clause | EPUB 不在本版功能范围；仍须确认是否进入实际构建与分发。 |
| structured-document-text 子模块 | `7963c11faac4595be3bbe86b7574704a22c67bed`，本次未找到明确根许可 | 先确认有效授权，或证明从构建／运行依赖中完整排除；未解决则移植准入受阻。 |

- [ ] 保存经过审查的精确上游／子模块／依赖锁、构建工具、许可证与资产清单；记录本地补丁及后续更新方式，不跟随浮动 HEAD。上表有任一实际分发依赖许可不明则停止合入／发行，不以仓库公开代替授权。
- [ ] 验证 `createReader(options)` 的固定候选 web 构建：初始 `annotations`、增量 `setAnnotations/unsetAnnotations`、`onSaveAnnotations`、`onDeleteAnnotations`、`onAddToNote`、视图状态与 `navigate`。读存储、更新、删除、失败回滚和回原文由 Convia 适配，不把宿主能力当组件自带。原 PDF 只读靠原生文件层保证，不设置会一并禁止批注编辑的上游 `readOnly` 来代替。
- [ ] 原生分块接入探针：当前上游 PDF 入口使用 `data.buf/url`，尚未证明能直接消费现有 `FileSource`。在固定私有源证明经审查的最小范围读取适配，保留 1 MiB/8 MiB 预算、取消与释放；不以整文件 `buf` 拷贝绕过限制。接口有必要变化时先修契约及负对照，不降低预算冒充通过。
- [ ] 核对实际 iframe、worker、PDF 脚本与 CSP 依赖；现契约禁止 frame，若必须保留受限同源 frame，先提交精确源／角色／权限方案供另行审查，确认框架拒绝派发计数，不直接改成允许所有 frame、脚本或网络。能力无法在边界内成立即保持 `unverified`。
- [ ] 在独立数据目录构建并运行最小候选，实际完成打开／选区高亮／保存失败／回原文／销毁探针；记录内存和受控外连零计数。浏览器成功不代替 Windows；此准入仅允许后续实现，不放行 R1–R5。

当前执行顺序：**核对任务 0 的实际基线 → Z0 → 任务 1–2 的新候选隔离／只读输入 → 任务 5 精读存储 → 任务 3 与 6 的交互接入 → 任务 7 故障回归 → 任务 4 包内发行验收**。历史编号保留便于追溯，新增项均未勾选。

## 任务 0：核对可复现桌面基线

产品工作树已在 `.worktrees/clasho-public`；本任务是**核对与记录身份**，不是从零拉仓。未完成下列核验前，不得把源码存在当作 P1–P6 通过。

- [x] 记录 `clasho-public` 的分支、`sourceCommit`、前后端依赖锁摘要、Windows 版本、WebView2 精确版本及受控数据目录；确认不在旧运维仓或已安装程序里开发；确认 `document_reader*` 与 `ReaderPane` 路径仍与上表一致。`clasho-desktop-reader` 仅作底座对照，不把其 HEAD 当作阅读器实现提交。见下方 2026-12-08 执行记录及身份清单。
- [x] 使用该工作树底座 `pnpm install --frozen-lockfile`、`pnpm typecheck` 与现有 Windows 构建入口，在隔离配置启动原工作台。记录二进制和前端资源摘要；工具链缺失或隔离配置不可确认，标为受阻，不在原型上假接壳。2026-12-08 已用专用应用配置／WebView profile 启动，未使用已安装程序；这不等于任务 4 的独立 Windows 安装环境。

## 任务 1：证明同窗隔离与随包资源可行

独立探针已在 Windows WebView2 的 125% 缩放下验证同窗两代子 WebView、包内 PDF worker 与合成 ACL；以下仍为真实产品验证，探针不接主工作台、托盘或文件 IPC。

- [ ] 按[原生阅读器迁移契约](../specs/2026-12-06-clasho-native-reader.md#3-现有底座迁移区域阻断项)迁移主窗口查找、轻量模式、托盘和几何。通过真实工作台以 `https://clasho-reader.localhost` 挂载独立 `document-reader-*` 子 WebView，确认关闭再打开使用新代际，实际缩放、导航和准许的资源行为成立。**2026-12-16 部分证据**：bundled 调试候选（嵌入前端）真实挂载固定源子 WebView 并渲染合成 PDF，双代际循环已跑（卸载→重挂新 Page 对象→重开渲染、重命名再被拒，见[候选报告](../../../evidence/desktop-reader/product/20261216-bundled-reader-debug/REPORT.md)）；150% 未跑，本条保持未勾选。
- [ ] 为应用命令使用 `AppManifest::commands` 及精确 capability，权限按 WebView 匹配，不能由父窗口继承。专用传输核对固定源与当前代际；四个只读文件命令和原生契约 §5.2 的九个精读命令逐项登记和验证，不开放通用 IPC。`dist-desktop/` 从锁定源码生成，将清单内资源嵌入 Windows 可执行文件；运行时不接受磁盘路径。分别约束文档和 worker，禁止外部请求、导航、弹窗及下载。**2026-12-15 部分证据**：固定源、入口页、Origin 头与原生 IPC 标记的纯校验已单测——`tests::only_the_published_reader_origin_and_entry_are_trusted` 断言 `page_url` 只接受 `https://clasho-reader.localhost/index.html`（拒 http、:444、查询串、userinfo、仿冒主机与 IP），`trusted_origin` 只接受精确 Origin 或 `:443` 同源并拒重复/缺失/伪造头，`transport::reader_uri` 只接受固定源；`file_ipc::tests::only_the_native_marker_header_is_admitted` 断言缺失、伪造或错放的原生标记头均返回 `access_denied`（反向验证把两处校验改成恒真值后两条用例均失败，已还原）；`tests::asset_responses_refuse_everything_outside_the_allowlist` 断言 `asset_response` 对不允许或非固定源返回 403、非 GET/HEAD 返回 405（`Allow: GET, HEAD`）、带查询串／`..`／编码穿越／编码反斜杠／双斜杠／未知扩展名均 404，并核对 worker CSP 与 `no-store`/`nosniff`/`same-origin`/`no-referrer` 头（反向验证去掉源检查后该用例失败，已还原）；以 `--features bundled-reader` 运行同一用例通过，覆盖 `ASSETS` 非空时 GET 返回资产字节与 HEAD 空 body；`tests::failures_expose_only_the_documented_error_code` 断言 12 个 `FileError` 变体经 `Failure` 序列化后只有 `snake_case` 的 `code` 字段（覆盖规格 §6 的 11 个码加 `unsupported_type`），不含路径、正文、密码或句柄字段。**仍缺**：`AppManifest::commands` 的实际 capability、WebView 级拒绝计数与当前代际绑定需真实工作台；本条保持未勾选。
- [ ] 用真实候选的两类页面验证：主工作台已有无副作用的配置查询仍成功，阅读器调用同命令明确被拒且原生处理次数为零；主页面或已销毁的阅读器代际也不能消费该阅读器会话。使用独立无副作用测试样本核对外部链接和资源请求不离开阅读器。若专用源、worker 或 ACL 无法在锁定 Windows 基线上同时成立，停止并修设计，不共享主工作台权限或改绑定回环服务。**2026-12-16 部分证据**：主页面无副作用命令 `get_workbench_snapshot` 秒回 OK；阅读器页面同调用以存储结果轮询探测 ≥30s 仍 `pending`（不解析、不拒绝），未取得拒绝回执与原生处理计数，P3 不记通过，本条保持未勾选。

## 任务 2：原生文件授权、分段读与撤销

- [ ] 按[原生资源预算](../specs/2026-12-06-clasho-native-reader.md#45-并发队列与缓冲预算)落实每会话/全局执行数、队列、摘要去重及公平调度；应用可控文件块和响应副本共用 8 MiB 硬预算，覆盖清理中的旧代际。确认传输完成信号，另为正常/慢消费/取消的进程内存压力场景事先固定阈值。登记队列满、等待超时、持续读取时摘要推进及关闭取消的验收用例；未进入受审基线前保持未验证。**2026-12-15 部分证据**：约束已在源码（`MAX_SESSIONS=12`、`BUDGET=8*CHUNK`、`CHUNK=1 MiB`），四个指定验收用例均有测试——队列满 `response_stream_holds_read_capacity_and_revocation_rejects_unread_bytes`（满时 `Busy`）、等待超时 `queued_read_deadline_does_not_release_an_in_flight_response`（4 999 ms 仍 `Pending`，+1 ms 得 `Busy`）、持续读取时摘要推进 `finite_digests_complete_fifo_under_continuous_foreground_reads`、关闭取消 `cancelling_digest_waiters_keeps_live_blocks_charged_until_drop`；8 MiB 硬预算由 `eight_mib_of_held_responses_is_not_released_by_close_or_partial_delivery` 覆盖。**仍缺**：正常／慢消费／取消三种进程内存压力场景需先固定阈值并实测；本条自述「未进入受审基线前保持未验证」，故不计为通过。
- [x] 在 `document_reader::tests` 登记边界用例（不含取消选择与文件已不可读）：用两份实际临时 PDF 验精确字节；无授权、异代会话、零长度、超过 1 MiB、整数溢出及越界都不得产生额外读取。加入同名替换、关闭后读和第 13 个会话拒绝；操作用独立数据目录，不动生产文件和系统策略。已覆盖：精确字节与异代会话、零长度/超 1 MiB/整数溢出/越界零额外读取、同名替换、关闭后读、第 13 个会话拒绝，以及选中后并发写入者被拒（`sources::an_open_document_denies_writers_and_reads_exact_pinned_bytes` 断言 `FILE_SHARE_READ` 导致 Win32 错误 32，读仍返回精确字节、关闭后零定位读）；`cargo test --offline --lib document_reader` 38/38 通过，夹具均为独立临时目录。
- [x] 文件已不可读的边界用例（占位符形态）：选中后文件被标记为离线占位符时，定位读返回 `FileUnreadable`、会话被撤权、后续读取返回 `SessionClosed` 且定位读计数不增加（`sources::a_document_that_turns_into_a_placeholder_revokes_without_positioned_reads`）。经反向验证：把 `attributes()` 的离线/占位分支关掉后该用例仍通过，说明失败来自其他校验（重解析/设备/目录位或 `file_id`/`state` 比对），本条只证明「不可读→撤权」的最终行为，不证明具体是哪一处校验触发。
- [ ] 文件内容被外部替换的边界用例：选中后原句柄内容/身份变化（非属性变化）时定位读返回 `FileUnreadable` 并撤权。**部分已验（2026-12-15）**：`files::windows::tests` 四项直接证明 `verify()` 对身份（`FileId`）、大小与时间戳任一漂移都返回 `FileUnreadable`，且未漂移的正对照返回 `Ok`；反向验证把该比对改为 `false` 后三项全部失败，说明断言承重。**仍缺**：经真实句柄端到端诱导漂移——`FILE_SHARE_READ` 使同进程无法改动已固定文件，本条保持 `unverified`。
- [x] 取消选择的边界用例：把对话框之后的选择交接抽成 `file_ipc::accept_selection(Arc<Files>, Option<PathBuf>, PickKind)`，`reader_pick` 原样调用，行为不变。`tests::a_cancelled_picker_yields_no_grant_and_leaves_every_slot_free` 断言 `Ok(None)`、`READ_CALLS` 不增、12 个槽位全部仍可开合；`tests::an_accepted_selection_opens_one_session_without_reading` 作为正对照证明该接缝确实会开会话。反向验证：把取消分支改成返回一个路径后该用例失败（`SourceNotLocal`），说明断言承重。`native_dialog` 本身仍需真实窗口，未做 GUI 级验证。
- [ ] 通过原生选择回执，或当前阅读器的本机文件拖放事件接收文件；在读内容前验证本机普通文件及路径和句柄身份。只有选中的文件获授权；使用只读句柄并阻止常规并发写入或替换，不通过字符串前缀判断信任。无法证明是本机文件（含网络、重解析、离线占位、设备或非普通文件）时拒绝。按文件长度、会话代际与所属 WebView 查找，按位置读原句柄；单次读取上限在后端独立校验。用有界后台读取，摘要按同一句柄计算；不得因为摘要把整份文档堆到前端内存。**2026-12-15 部分证据**：本机普通文件/路径/句柄校验与拒绝（网络、重解析、离线占位、设备、非普通文件、不支持类型、超限、0 长度）由 `sources::rejected_sources_never_read_bytes_or_leak_session_slots` 覆盖；只读句柄拒绝写入者由 `sources::an_open_document_denies_writers_and_reads_exact_pinned_bytes` 覆盖；按位置读原句柄、异代会话与关闭后重开由 `positioned_reads_stay_on_the_selected_object_and_generation` 覆盖；单次读取上限与越界/溢出零定位读由 `limits::invalid_ranges_never_reach_positioned_io_even_when_capacity_is_full` 覆盖；摘要/身份并发预算由 `files::schedule::tests` 覆盖；§4.3 的 HMAC 索引导出（`reader-history/v1` 域、卷 + 文件身份 + 内容摘要、无填充 base64url）由 `files::history::tests::history_index_is_stable_opaque_and_domain_separated` 覆盖，含与独立实现一致的固定向量及四类输入分离；`Key::load_or_create` 经 Windows 凭据管理器取随机密钥仍未单测（无隔离凭据环境）。**2026-12-16 部分证据**：真实原生选择对话框在候选内打开合成 PDF 并渲染（选择回执链路成立）；拖放投递与 `active()` 运行时绑定未验，本条保持未勾选。
- [x] 验证取消与释放（撤销机制部分，不含销毁钩子本身）：撤销标记先于清理，不再接受后续请求；在途读完成后不向已关闭会话交付结果。运行 `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib document_reader::tests`；预期全部指定用例通过，且打开只读原文件、关闭后能独立重新打开或替换。**2026-12-15 实测**：该命令 16/16 通过（`document_reader` 全模块 38/38）。逐条对应：撤销标志与逐会话撤销同在 `entries` 锁内完成，期间无法插入新的 `open_as`/`session`，故「不再接受后续请求」是原子保证；`tests::revoking_the_generation_releases_every_open_session_without_a_close` 在三个会话全开、一次 `close` 都不调的前提下 `revoke()`，断言 `drained()` 为真、三个会话均 `SessionClosed`、且新选择被拒——反向验证只撤销一个会话时该用例失败（「every slot returns on revoke alone」）。在途结果不交付由 `response_stream_holds_read_capacity_and_revocation_rejects_unread_bytes` 与 `queued_read_deadline_does_not_release_an_in_flight_response` 覆盖。关闭后可独立重开或替换由 `positioned_reads_stay_on_the_selected_object_and_generation` 覆盖（打开期间重命名报 Win32 32，关闭后重命名成功、重开得到新会话）。
- [x] 在途读未排空时关闭回执 `released: false`，排空后重试成功：`files::close_tests::close_reports_unreleased_while_a_lease_is_held_then_releases_on_retry` 先持 `session.lease()` 再 `close(id)`，断言回执 `revoked:true, released:false` 且文件仍被钉住（重命名报 Win32 32）；释放租约后重试 `close` 得到 `revoked:true, released:true`，随即重命名成功。反向验证：把 `released` 改成恒 `true` 后该用例失败（`assert!(!first.released)`）。界面不得显示「已关闭」的文案表现未在 UI 上验，保持 `unverified`。
- [ ] 阅读页销毁／退出钩子确实触发整代撤销：需证明窗口 `Destroyed` 与卸载 `Phase::Destroying` 两条路径真的调用 `files.revoke()`，不依赖前端最后一次 `close`。**2026-12-15 部分已验**：把两条处理逻辑从 `AppHandle` 里抽成纯函数——`.on_event` 的 `Destroyed` 分支现直接调用 `handle_window_destroyed(&Store)`，`revoke_current` 改为调用 `revoke_binding(&Store)`；`tests::window_destroyed_revokes_every_open_session_and_clears_the_binding` 与 `tests::unmount_marks_destroying_and_revokes_every_open_session` 各自构造带两个已开会话的 `Binding`，断言全部会话变为 `SessionClosed`、绑定被清除、阶段变为 `Destroying`——反向验证把 `handle_window_destroyed` 里的 `files.revoke()` 去掉后该用例失败（`left: None, right: Some(SessionClosed)`）。**仍缺**：Tauri 是否真的把 `RunEvent::WindowEvent{Destroyed}`（`label == LABEL`）投递进插件闭包，以及 `release_for_window`／`main_page_load` 触发 `revoke_current` 的运行时路径——需要真实窗口／AppHandle，无窗口测试缝，本条保持 `unverified`。2026-12-16 补充：候选内经文档页卸载（切回 Agent）后句柄释放（重命名成功）且 reader 目标关闭，卸载路径有桌面证据；窗口 `Destroyed` 投递仍未单独确证。

## 任务 3：接入现有阅读交互

- [ ] 按[工作台跨 WebView 焦点契约](../specs/2026-12-06-clasho-workbench.md#81-跨-webview-键盘焦点)接入原生 F6/Shift+F6 交接；不扩大阅读器命令权限。用键盘从搜索框、工具栏、空页返回主导航再进入，确认会话保留；切到其他页才销毁，模态关闭和旧代际回调不抢焦点。**2026-12-16 部分证据**：CDP 合成 F6 后 DOM `activeElement` 为 reader=BODY（观察级）；OS 级 `SendInput` F6 前后 `GetGUIThreadInfo` 前台线程 `hwndFocus` 未变化（同为顶层窗口），原生焦点交接未确证；完整往返（搜索框/工具栏/空页返回）未跑；第二轮 `Shift+F6` 后 DOM 仍不能证明返回（reader 保留 BUTTON）；第四轮行为探测：`Shift+F6` 后 `Ctrl+1` 未切回 Agent（阴性），本条保持未勾选。
- [ ] 保留 `file-source.js` 的浏览器／桌面输入边界，在 `app.js`、`pdf-session.js` 与阅读样式接入经 Z0 核验的 Zotero Reader 适配；不再限制为仅改旧工具栏。统一文件标签、目录、缩略图、搜索与密码交互，Markdown 仍走自身渲染器。桌面以原生选择／拖放回执创建标签，密码只留会话；浏览器演示不获得桌面持久化权限，也不被记为 R 门槛通过。
- [ ] `ReaderPane.tsx` 在「文档」激活时按内容区和 DPI 布局挂载阅读器，正常离页先完成精读保存握手，再销毁并撤销文件会话；再进入可管理已保存笔记，原文件须重新选择后恢复位置，不自动重新取得授权。窗口内多个文件仍用同一阅读器的标签。保持光标焦点、窄窗导航及目录抽屉，关闭后迟到的渲染、缩略图或身份结果不得复活标签。渲染器只在打开文档后加载；桌面读取失败的报告不得掩盖其他已打开文件的状态。
- [ ] 运行 `npm --prefix modules/document-reader run build` 和底座 `pnpm typecheck`（**2026-12-15 复跑通过**：build 输出「Verified 217 packaged reader assets and 7 dependency licenses」，模块测试 9/9，`pnpm typecheck` exit 0），再以实际页面分别验证浏览器预览及 Windows 阅读页。检查冷打开、第二个标签、中文搜索、目录与缩略图跳页、缩放、锁定 PDF 错密/正确/取消、扫描件、损坏文件、拖放和清空历史。同版恢复，换内容不复用；关闭长文档时从另一标签正常继续。单独记录浏览器与 Windows 结果。

## 任务 4：离线包与发行门槛

- [ ] 把通过 Z0、任务 5–6 及任务 7 包前检查的锁定精读构建放入同一 Convia 候选包；打包前验证 staging 完整、无 PDF 脚本运行资源，记录 Zotero Reader、其 PDF 引擎／子模块和其他实际随包资源版本、摘要、许可证与对应源码。用底座 `pnpm build` 构建候选，在独立 Windows 环境无 Node/npm、Vite 或测试数据目录依赖地运行；不靠安装独立阅读器使测试通过。
- [ ] 在隔离 Windows 候选中停用三个后台模块并断外网，打开带中文文本、目录、扫描、加密、损坏及跨组缩略图的真实 PDF。记录实际图像、键盘交互和资源加载；对允许的内部请求与受控外连计数分别取证，确认无外连、无意外启动后台。验证 125% / 150% Windows 缩放、关闭最后一份文件后 worker 和原生句柄释放、退出重开后的历史行为。实际签名和安装验收仍按核心发行规范记录，不以免安装调试包代替。
- [ ] 使用相同机器、文档和缓存条件，先固定对照样本和阈值，再比较 SumatraPDF 的首次可读页、长文档翻页和私有工作集峰值。默认不改变文件关联；仅当用户必需的功能均通过对照时才可声明替代，否则只声明已经验证的只读 PDF 范围。
- [ ] 在最终改动后运行 `task_verify run`，分别记录配置检查通过、失败与未验证；新增断言需经审查再进入基线。汇总候选哈希、Windows / WebView2 版本及各场景结果。未完成真实桌面权限和离线包验证时，不放行「内置阅读器」声明；不影响核心阶段 0 或芯舟开发。**2026-12-15 已记录本轮 `task_verify` 结果**：`task_verify run` 与 `task_verify plan` 均返回 `{"status":"unverified","reason":"project-or-git-baseline-unavailable","checks":[]}`，即本仓库当前没有操作员配置的检查基线，因此本轮改动一律按「未验证」记录，不把直接跑的 `cargo`/`node` 测试当作 `task_verify` 通过。本条仍缺：候选哈希、Windows/WebView2 版本与各场景结果的汇总。

## 任务 5：本地精读存储与受限原生接口（R2–R4）

建议实现归属：在现有 `src-tauri/src/document_reader/` 内增加独立精读存储／命令职责；契约以原生规格 §5 为准，不在本次规格修订创建代码、依赖或数据库。现有四文件命令不得获得写原文档能力。

- [ ] 先登记受审测试：用户私有域、结构校验、内容绑定与跨文档拒绝、同 mutationId 去重、revision 冲突、写前／提交后回执前中断。覆盖最后一条被并发删除且源文件缺失时，按文档查询空列表仍返回元信息／revision，保留草稿并经确认恢复编辑；整文档已删除不得静默重建。固定“源 PDF 前后摘要相同”和已确认记录不丢的断言；测试发现数量为零须失败，未配置操作员检查则记未验证。
- [ ] 实现 documents／entries／mutations 的原子存储与一致快照；明确结构版本与迁移，目录 ACL 拒绝、磁盘满和损坏不能触发清库。移植数据库方案和依赖前核对项目现有持久化能力，不引入 Zotero 整库。
- [ ] 实现 `attach/list/mutate/receipt/locate/rename` 和有限载荷校验，全部来自 §5.2 明列命令；由授权文件句柄计算内容版本，普通阅读不建记录，未授权不能创建锚点；同内容移动／副本再次显式选择可关联，版本不符零覆盖。
- [ ] 实现受限导出与整文档删除确认；原生选择本机目标、拒绝源文件／链接／路径替换，原子输出 Markdown／JSON。取消零写入，导出失败保留已有目标；不通过浏览器下载或通用文件权限实现。
- [ ] 区分位置历史和精读数据；清历史不删笔记，删除高亮不删笔记内来源快照；删除整文档不删 PDF。加密文件摘录提示、私有恢复快照与诊断排除可验证。

## 任务 6：Zotero 交互、笔记与摘录管理（R1、R2）

实现归属为现有 `modules/document-reader/` 的阅读器宿主与受审上游资源；`ReaderPane.tsx`／`Workbench.tsx` 仅调整挂载与保存阻断，不持有正文。上游回调到 §5.2 命令的映射在适配器内，不透传任意 callback 参数到原生。

- [ ] 接入选区高亮、颜色、评论编辑／删除和只读来源批注；中文、多页选区、旋转／缩放后锚点正确。扫描件允许页级笔记但不伪造文字摘录，未知上游批注类型不自动写入本地模型。
- [ ] 实现文档笔记及「添加到笔记」，保留引文与页码的来源快照；同文档多摘录可组合，正文仅作安全 Markdown。实现「我的摘录」的文档／颜色／标签筛选、搜索、排序、分页及选定范围导出。
- [ ] 实现回原文：有匹配的当前授权会话直接定位，没有则显式重新选择，版本不符或锚点失效明确拒绝。源文件缺失时已保存笔记仍可管理，不自动扫描磁盘或记住路径重开。
- [ ] 保存适配等待原生事务回执才向上游确认；保存／删除失败保留草稿或恢复已保存视图，不让上游乐观状态冒充持久化。回执未知按原 ID 查询，两个标签编辑同记录时冲突可见，不静默覆盖。
- [ ] 单标签关闭先在阅读器处理该标签草稿并核对回执，再调用 `reader_close`；失败或取消保留会话，断言撤销发生在保存边界之后。宿主离页／轻量模式／正常退出另接原生保存握手，失败留在文档页，确认放弃仅作用未提交草稿；窗口强制销毁仍释放句柄，重启核对所有已确认记录。主工作台只收到脱敏状态，不扩大正文访问。
- [ ] 窄窗、125%／150%、高对比度与键盘路径完成同一流程，笔记编辑不触发正文翻页；F6 往返导航不丢草稿。保留 Markdown 搜索／图片授权／历史与 PDF 基础阅读回归。

## 任务 7：新候选故障、隐私与回归证据（P1–P6、R1–R5）

- [ ] 逐项将原生 §5.6、§7、§8.3 与工作台 §11.1 映射到受审用例；记录正常和负对照数量、候选摘要与失败日志，不只写“回归通过”。
- [ ] 新增每个精读命令的错源／主工作台／旧代际拒绝计数，以及正文不进主工作台、日志／支持包／通用导出的观测；恶意笔记 HTML、外链和导出路径边界均有负对照，源文件零写入。
- [ ] 在隔离 Windows 候选运行保存失败、进程中断、回执丢失、并发 revision、内容变更、缺失文件、迁移失败、导出取消／失败和批注删除等 R1–R4 场景，未授权环境不转到生产数据重试。
- [ ] 固定大量批注与笔记样本及阈值后，记录搜索／保存／回跳响应和全部相关进程内存；保留基础阅读对照。许可、权限或资源变化使旧候选受影响用例失效，必须以新候选重跑 P/R 与 Markdown 回归。
- [ ] 任务 4 完成后在 `evidence/desktop-reader/product/DEEP-READING/<run-id>/` 记录真实包内 P1–P6、R1–R5 结果；`task_verify` 缺入口／未覆盖仍记未验证，不自造绿色门槛。全部必要项通过前不宣称精读已交付。

## 2026-12-08 执行记录：阅读体验与实际桌面回归（历史基线）

权威历史证据：`READING-UX` 跑次 `20261208` 的报告与身份清单（本地证据树 `evidence/desktop-reader/product/READING-UX/20261208/`）；该跑次不随公开源码树发布，因此不在此处提供链接。当前候选基于 `aa7c6c1e` 加未提交改动，不把 HEAD 单独当作候选身份。

- [x] 连续阅读默认启用，保留单页模式；缩放按钮、适合宽度／页面、窗口重排、旋转和阅读区快捷键已实现。
- [x] 折叠目录、当前页缩略图分组、窄窗抽屉、搜索清除／Escape、损坏文件重新选择入口已实现。
- [x] 工作台去除重复标题和外围留白；在 Windows 125% 下实测阅读区与子阅读页均为 `1056 × 646` CSS 像素。
- [x] 修复页码编辑被异步渲染覆盖、旋转跳页、侧栏收起时缩略图分组滞后、键盘滚动被迟到身份恢复覆盖；独立复核与针对性回归完成。
- [x] 浏览器交互 21 / 21，延迟身份专项 1 / 1；实际 Windows 原生文件／阅读交互 14 / 14，原生边界单测 5 / 5；分别记录结果，未互相替代。
- [x] Rust、Node 24、Git Bash 和 gh 环境可用；既有 CI 工作流测试 32 / 32，依赖锁不变，类型检查和最终 Windows 调试候选构建通过。
- [ ] 任务 1–4 中尚未覆盖的可信焦点／拖放、权限派发计数、压力、150%／跨屏、离线安装和性能对照继续按原门槛验收；`task_verify` 执行入口当前不存在，不生成替代门槛证据。

## 2026-12-08 后续执行：资源清单与包内回归

- [x] 为浏览器和桌面产物生成资源／依赖清单；217 项资产、七项依赖及十项嵌套许可证声明均纳入检查。原生 Cargo 独立核对锁定版本、来源、完整性、资源长度和摘要；五项 Node 用例及十二项实际构建辅助程序的正／负对照通过，独立复审无遗留重要问题。
- [x] 新增源拒绝、零 I/O 边界、全局队列、部分传输保持 8 MiB 占额、摘要去重和公平调度回归；原生阅读器测试合计 13 / 13 通过。一次测试缓冲区类型错误保留失败日志，修复后重跑，不调整生产预算或原断言。
- [x] 当前改动构建 Windows MSI 成功，读取包数据库／解压 cabinet 核对包内 EXE 及嵌入清单；包内 EXE 与构建输出仅有 Tauri 包类型标记差异。独立配置运行包内 EXE，在应用 PATH 无 Node、无开发服务器的条件下重复阅读交互 14 / 14，通过后正常退出。
- [ ] 上述为调试候选和包内文件检查；未执行安装、签名、断网隔离、150%／跨屏及完整 P1–P6，仍不放行发行声明。详细日志与候选身份见 `validation/spec-completion-20261208/`。

## 2026-12-08 自动复核（从工作树合并的历史记录）

- [x] 工作树原记录：`cargo test --locked --lib document_reader` **21 passed / 0 failed**，`document_reader::focus` **3 passed**；`positioned_reads_stay_on_the_selected_object_and_generation` 覆盖只读原文件、关闭、改名替换后独立重开，`response_stream_holds_read_capacity_and_revocation_rejects_unread_bytes` 覆盖关闭后撤销与未读字节拒绝。
- [x] 工作树原记录：`npm --prefix modules/document-reader run build` 通过，验证 **217 项资产、7 项依赖许可证**；`pnpm typecheck` exit 0。
- [ ] 仅保留原候选的源码／构建复核事实，不代替完整产品验收，也不升级为 Zotero 精读通过。任务 1–4 受影响项与 R1–R5 须在移植后的固定候选重跑；本次未执行上述命令。

## 参考边界

- [固定 CC Switch Cargo 锁文件](https://github.com/farion1231/cc-switch/blob/73ce411e2c987dca21628678e731b947eb91b4b3/src-tauri/Cargo.lock)、[原默认 capability](https://github.com/farion1231/cc-switch/blob/73ce411e2c987dca21628678e731b947eb91b4b3/src-tauri/capabilities/default.json)。
- [Tauri 固定子 WebView 源码](https://github.com/tauri-apps/tauri/blob/tauri-v2.10.3/crates/tauri/src/window/mod.rs)、[自定义资源协议](https://github.com/tauri-apps/tauri/blob/tauri-v2.10.3/crates/tauri/src/app.rs)、[应用命令权限](https://github.com/tauri-apps/tauri-docs/blob/v2/src/content/docs/security/capabilities.mdx)。源码与文档仅支撑候选路线，不能代替计划中的 Windows 实测。
