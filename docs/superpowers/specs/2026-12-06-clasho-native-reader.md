# Clasho Windows 原生阅读器实现契约

> 状态：实现与验收契约。Windows 工作台已接入隔离阅读页和原生只读文件会话。独立合成探针只证明 125% 缩放下的两代子 WebView、自定义源、PDF worker 与合成 ACL；调试候选不替代 P1–P6 发行验收。

关联：[产品设计稿 · 本地文档阅读](./2026-12-06-clasho-design.md#本地文档阅读)、[桌面阅读器实施计划](../plans/2026-12-06-clasho-desktop-reader.md)。本文细化「同窗子 WebView + 原生文件授权」的跨层契约；产品范围、格式边界和替代条件以上述设计稿为准。

## 1. 目标与不变量

1. 阅读器是 `main` 顶层原生窗口内的**一个按需子 WebView**，不是第二个顶层窗口、不是侧车进程、不是回环 HTTP 服务。
2. 子 WebView 的已发布源固定为 `https://clasho-reader.localhost`。主工作台与阅读器**不同源**；阅读器绝不加载主工作台路由。
3. 文件权限只来自原生文件选择器回执或落到**该阅读器 WebView** 的系统拖放事件。前端 URL、拖入文本、自报路径和标签名都不授予访问。
4. 每个挂载代际使用全新的子 WebView 标签。标签只用于路由，不当作授权凭据；调用方身份由原生 WebView 句柄、代际和会话归属共同核对。
5. 阅读器只获得四个文件命令、定向拖放回执和最小事件能力；不获得设置、网关、终端、文件系统、Shell、对话框或进程能力。
6. 解析工作线程与渲染进程都不是权限边界；边界在原生 WebView 标签、ACL、源过滤和原生文件句柄。

## 2. 原生窗口与子 WebView

### 2.1 挂载形态

- `main` 是唯一主工作台顶层原生窗口。现有窗口配置继续作为原生创建入口；默认尺寸、最小尺寸与工作区收缩规则以[工作台窗口契约](./2026-12-06-clasho-workbench.md#2-窗口导航与视觉结构)为准，不沿用底座的最小尺寸。
- 「文档」页激活时，以 `Window::add_child(WebviewBuilder, position, size)` 将子 WebView 挂到 `main` 的原生窗口；离开「文档」、窗口销毁、轻量模式或退出时销毁子 WebView。不得用隐藏代替销毁。
- `tauri` 依赖必须启用 `unstable` 特性（`Window::add_child` 与 `get_webview` 受其约束；`get_webview_window` 不受该特性约束，但受 §3 的兄弟 WebView 判定影响），并在基线记录实际锁定版本。当前锁文件为 `tauri 2.10.3`、`wry 0.54.3`、`tauri-plugin-window-state 2.4.1`。
- 同一 `main` 窗口同时最多一个活动阅读器代际。重新挂载必须先确认旧代际已销毁；旧代际的标签、会话和迟到回执立即失效。

### 2.2 标签与调用方绑定

- 原生分配标签 `document-reader-<generation>`。代际由进程内单调递增计数器分配，在本次进程生命周期内不复用；`ReaderMountId` 另按工作台契约生成。ACL 匹配子 WebView 标签前缀 `document-reader-*`，不是父窗口标签。标签与 `mountId` 都不是文件授权凭据。
- 原生维护唯一绑定表项：

```text
ReaderBinding {
  label, mountId, generation, native_window_label = "main",
  origin = "https://clasho-reader.localhost",
  mounted_at, state: Mounting | Active | Destroying
}
```

- 命令从 Tauri 传入的调用方 `Webview` 取得实际标签和所属原生窗口，在原生 IPC 分派边界读取框架验证的请求来源；请求体不得承载调用方身份。原生在命令前检查 IPC 源，并在打开或提交结果时核对当前 WebView URL 和活动绑定，防止导航或销毁时使用旧授权。Tauri 对已注册协议的 `Local` 分类不是精确源证明；仅比较 `webview.url()` 也不代替传输源与 ACL 校验。任何支持的传输无法在该边界提供可信来源即禁止使用，不可退回只检查当前页面。
- 子 WebView 注册的拖放回执、事件投递和错误提示只发往该标签；不使用全局 `emit` 广播到其他 WebView。

### 2.3 已发布源与资源过滤

- 只在阅读器子控制器上拦截固定的 HTTPS 源。先创建空白 WebView，装好原生资源、导航、下载、外部协议与弹窗拦截，再导航到 `https://clasho-reader.localhost/index.html`；任一步失败都中止挂载。不注册应用级阅读器处理器，不给工作台或失效代际提供该源。
- 开发构建仍使用该控制器的随包资源，不用 `WebviewUrl::App`、`devUrl` 或回环 HTTP 加载阅读页面。Windows Tauri 构建启用 `bundled-reader`；不含该资源的构建报告 `capability_missing`，不挂载阅读器。
- 协议处理器只服务构建期生成的相对路径清单（HTML、JS/MJS、CSS、worker、字体、CMap、WASM 解码器、图标）。按以下顺序拒绝：非 `GET`/`HEAD`；空路径；含 `\`、NUL、`..` 段、绝对盘符、UNC 前缀、重复编码后的穿越；不在清单内的路径；扩展名不在 MIME 白名单内。响应带确定的 `Content-Type`、`Content-Length` 和 `Content-Security-Policy`；不读磁盘任意路径，不做目录列表，不回退到应用资源包或 `asset:` 协议。
- 文档和 worker 由协议响应提供 CSP。共同默认 `default-src 'none'`，脚本、worker 和样式只取 `'self'`；图片和字体仅允许同源及渲染所需的 `blob:`／`data:`。文档 `connect-src 'self'`，worker 只允许访问同源 `/pdf-resources/`。WASM 只使用 `'wasm-unsafe-eval'`；不允许内联脚本、frame、表单或自改 base。
- 初始空白页只用于配置；随后仅允许固定文档入口及其同文档片段，不让脚本、文档或渲染内容成为新顶层文档。拒绝所有弹窗、下载、外部协议与跨源导航；不把拒绝变成在系统浏览器中打开。
- 原生 WebView2 资源筛选在导航前安装，覆盖文档和 worker。只在该控制器内服务资源清单和文档的专用文件请求；不放行 WebMessage、通用 IPC 源、`asset:`、工作台源或外网。验证外部请求必须证明受控上游实际收到零次。

### 2.4 能力与拒绝顺序

- `src-tauri/build.rs` 用 `AppManifest::commands` 登记应用的完整命令集，包括现有主/托盘命令、挂载控制命令及 `reader_pick`、`reader_read`、`reader_identity`、`reader_close`。启用应用清单后不能遗漏既有调用者；没有清单时应用命令不会默认被原生 ACL 隔离。
- 阅读器 capability 同时限制 `document-reader-*` 标签和 `https://clasho-reader.localhost` 源，只授予四个文件命令。主能力使用 `webviews: ["main"]`，托盘仅匹配其自身；不按窗口继承。拖放与焦点通知由原生向目标 WebView 定向投递，不开放通用事件 API。阅读器无通用窗口、对话框、文件、进程或剪贴板插件权限。
- 拒绝顺序：控制器、固定源和当前代际 → Tauri 命令 ACL（拒绝即未派发）→ 专用传输及会话归属 → 范围和容量 → 文件操作。主工作台与阅读器越界调用的对应 Rust 处理器计数必须为零。

## 3. 现有底座迁移区域（阻断项）

子 WebView 一旦挂载，Tauri 2.10.3 的 `get_webview_window(label)` 只在窗口内所有 WebView 标签都等于窗口标签时返回。注册 `document-reader-*` 后，`get_webview_window("main")` 返回 `None`，`webview_windows()` 不再包含 `main`。继续依赖旧查找会跳过托盘唤回、轻量模式重建和退出保存。

迁移契约：原生窗口操作使用 `app.get_window("main")`（`Window`）；仅需渲染器操作时使用 `app.get_webview("main")`（`Webview`）；`get_webview_window("main")` 不得再作为主路径。两者都在绑定校验之后使用，并在返回 `None` 时记录一次可见错误，不静默降级。

| 文件 | 现有调用点 | 迁移要求 |
|---|---|---|
| `src-tauri/src/lib.rs` | 单实例唤回、深链聚焦、首个页面加载后的 `fit_to_work_area`、退出前窗口状态保存、`ExitRequested` | 以 `get_window("main")` 取原生窗口；需要向主渲染器发事件时用 `get_webview("main")`。退出保存不得依赖 `webview_windows()`。 |
| `src-tauri/src/tray.rs` | `show_main_window`、`reveal_main_window`、最小化到托盘 | 拆为「原生窗口显示/隐藏/任务栏/焦点」与「主渲染器导航事件」；阅读器挂载期间仍能唤回窗口。 |
| `src-tauri/src/lightweight.rs` | 进入时销毁主窗口、退出时按配置重建 | 用 `get_window("main")` 销毁原生窗口；销毁前撤销全部阅读会话。重建后重新建立绑定，不复用旧标签或旧子 WebView。 |
| `src-tauri/src/window_fit.rs` | `fit_to_work_area(&WebviewWindow)` 及物理像素矩形 | 只接收 `&Window` 并继续在物理像素工作；阅读器挂载、DPI 变化和窗口恢复后重新计算子 WebView 矩形，不对子 WebView 做二次缩放。 |
| 窗口状态 | `app_handle.save_window_state(...)` 遍历 `webview_windows()` | `main` 改用原生 `Window` 读写几何；底座旧记录可只读迁移一次。主几何只由一个路径写入，插件的自动保存/恢复不再管理 `main`；辅助阅读器标签从不持久化。 |

退出前主几何保存不得依赖插件枚举；调用 `get_window("main")` 获取原生尺寸、位置与最大化状态；恢复后继续应用工作区收缩规则。

### 3.1 几何与 DPI

- `ReaderArea` 提交 CSS 像素（工作台布局缩放固定为 `1.0` 时等同 DIP），相对 `main` 客户区；用一次可信原生 `window.scale_factor()` 分别转换两端坐标并取整，再以端点之差求尺寸。`geometryEpoch` 来自原生并按工作台挂载契约传回；`layoutRevision` 仅为挂载内顺序标识，两者都不提供 DPI 权威值。阅读器内容自己的 PDF 缩放不参与此换算。
- 监听原生 `ScaleFactorChanged`、`Resized` 和容器 `ResizeObserver`。拒绝旧代际、旧序号、非有限值及超过客户区 1 个物理像素的区域。CSS 视口取整造成的 1 像素差裁到原生客户区，不扩大覆盖面。零可见面积或 DPI 更新期间隐藏子 WebView；有效布局恢复后显示，期间不撤销文件会话。
- 原生子 WebView 的每条边与「文档」的实际挂载区误差 ≤ 1 物理像素，而不是与整个工作台客户区重合。Windows 125% 和 150% 均为发行验收，其他布局组合随工作台矩阵验证。
- 最小化/最大化/全屏由系统处理；`window_fit` 只修正原生窗口，修正完成后触发一次子 WebView 重排。窗口几何变化产生的迟到回调在代际销毁后丢弃。

## 4. 类型化文件接口

四个命令通过专用同源 `POST /__reader/ipc/<command>` 异步调用，经 Tauri ACL，不开放通用 IPC。结构化错误只含 `code`；文件读取回执为 `application/octet-stream`，不把文件编码进 JSON。会话 ID 为 128 位随机不透明值。

```text
reader_pick({ kind?: "document" | "image" }) -> { sessionId, displayName, byteLength } | null
reader-drop (native -> current reader only) -> { opened: FileGrant[]; rejected: ReaderError[]; overflow: number }
reader_read({ sessionId, offset, length }) -> binary
reader_identity({ sessionId }) -> { index, version, byteLength }
reader_close({ sessionId }) -> { revoked: true, released: bool }
```

### 4.1 选择与原生拖放

- `reader_pick({})` 打开一个 PDF / Markdown 文件选择器，`reader_pick({kind: "image"})` 打开一个图片选择器，均只授权用户确认的一个文件。取消返回 `null`，不创建会话或改变历史。原生层按文件类别核对后缀；后缀不代表选中的文件内容可以解析。
- 原生拖放只接受 PDF、`.md`、`.markdown`，按落下顺序在同一 12 会话总额内返回 `opened` 和脱敏 `rejected`。文件授权来自实际系统事件，不接受 DOM 发来的路径、URL 或文本。引用图片不走拖放或自动发现，须单独通过原生选择器授权。
- 从可信本机卷逐个核对路径组件和最终对象，拒绝 UNC、映射网络卷、设备、目录、命名流、重解析点、离线和会召回内容的占位文件。用非跟随的文件打开方式和句柄属性复核；任何检查与打开之间的不一致均拒绝，不以绝对路径字符串、扩展名或盘符作为证明。未验证前不得读数据。
- 会话槽在打开前预留，失败即释放。按已选类别检查非空和上限（PDF 256 MiB、Markdown 2 MiB、图片 8 MiB），再打开只读数据句柄。允许共享读、不允许共享写或删除；不能取得则拒绝，不按路径重开。PDF 的 20,000 页上限在解析元数据后且渲染前执行。
- 只有该阅读器获得 `FileGrant = {sessionId, displayName, byteLength}`；`displayName` 是不含目录的文件名，不向工作台、诊断或历史披露。
- 不支持的扩展名返回 `unsupported_type`；超过本类别上限返回 `limit_exceeded`；Markdown 编码不合法时由阅读页提示并撤销该授权。读图后即释放文件句柄；图片按实际格式和尺寸验证后显示，不接受 SVG。图片临时资源不写入阅读历史，移除图片或关闭文档时释放。

### 4.2 `reader_read`

- 仅接受 `{sessionId, offset, length}`。未知、错误归属、已撤销或关闭的会话统一 `session_closed`；合法会话上长度 `1..=1048576`、无符号整数偏移和经 `checked_add(length)` 不超过 `byteLength`，否则 `range_invalid`。末尾恰好相等是有效读取。错误不读文件，也不透露另一会话是否存在。
- 单次读取从原句柄定位读取，不跟随路径替换，不自动改读其他文件，不重试到另一会话。并发读取只共享只读句柄，不缓存整份文档；每次响应后释放该块缓冲。
- 文件在会话期间被截短、读取返回短读、句柄失效或内容身份变化：撤销会话、返回 `file_unreadable`，该标签显示「文件已不可读」并允许重新选择；其他标签继续。

### 4.3 `reader_identity`

- 阅读器先确认 `numPages` 未超过上限再请求此命令。后台对同一只读句柄分块计算内容摘要，再用仅当前用户可读的本地随机密钥和 `reader-history/v1` 域标识，对结构化的卷身份、文件身份与内容摘要计算 HMAC-SHA-256。返回 `{index, version: 1, byteLength}`；`version` 是索引契约版本，不是明文内容哈希。保留同一文件对象同内容时的历史；无法可靠获取身份时不写历史。
- 异步完成，不阻塞首屏。业务回执只含上表字段；原生完成前核对调用方和会话，前端用本地闭包的代际、会话与任务序号丢弃过时结果，不把标识附到原始二进制缓冲。
- 摘要失败不撤销可读状态，但该文件不写历史；错误为 `identity_failed`。

### 4.4 `reader_close`

- 先把该会话标为撤销，同步阻止新的 `read`/`identity`；取消身份任务，已开始的读取不再交付。正常完成后关闭句柄；排空超过 1 秒先返回 `released: false`，继续异步清理。重复查询同一 `reader_close` 在当前代际的有界关闭回执表中确认，不重新打开文件。
- `released: true` 只表示句柄确已释放，可立即重命名或删除文件。最后一个标签释放后停止 PDF worker，但空阅读页仍可保持挂载以接收下一次选择。
- 关闭单个标签只撤销自身会话；离开「文档」、销毁 WebView、进入轻量模式或退出，才由原生撤销所属代际所有文件，不依赖前端最后一次通知。普通关窗到托盘不销毁窗口，保留阅读会话。

## 5. 生命周期、迟到结果与历史

- **挂载/销毁**：进入「文档」创建新代际；离开即销毁子 WebView 并撤销会话。再次进入必须重新选择文件，不能自动重新取得授权。托盘隐藏保留活动会话（窗口和 WebView 仍存活）；轻量模式、窗口销毁和退出全部清理。
- **渲染进程崩溃/销毁**：标记代际 `Destroying`，撤销全部会话，移除绑定，销毁子 WebView，显示可重试错误；重新挂载使用新标签。主工作台、托盘和其他后台模块不受影响。
- **迟到结果**：原生按绑定和会话状态决定可否完成请求；阅读器以当前本地任务序号和该标签捕获的会话丢弃已经开始关闭、被替换或不再活跃的结果。不得复活旧标签。
- **历史**：当前用户的阅读器源只存最多 100 项 `{index, version, page, zoom}`，按最近写入保留；其中 `index` 已绑定内容版本和本地文件身份。清空仅删除阅读历史，不同步、不导出、不写诊断，不记录文件名、路径或密码。
- **密码**：只存在于本次阅读会话与渲染内存；错误可重输，取消关闭本次打开；不写历史、日志或支持包。
- **键盘**：`Ctrl+O` 选择文件，`Ctrl+W` 关闭当前标签，`Ctrl+F` 搜索，`PageUp/PageDown` 翻页，`Esc` 关闭抽屉/搜索；焦点在阅读器内形成闭环，工具栏在 125%/150% 下可见、可键盘到达。子 WebView 未挂载时这些快捷键不改变主工作台行为。
- **拖放**：只认落到活动阅读器原生区域的系统文件事件；超量或不合格项逐项说明。主工作台或普通 DOM 拖放不能授予任何文件访问。

## 6. 可见错误

错误码至少覆盖 `access_denied`、`source_not_local`、`not_regular_file`、`reparse_rejected`、`placeholder_rejected`、`file_unreadable`、`range_invalid`、`session_closed`、`limit_exceeded`、`identity_failed`、`busy`。PDF 错误在阅读器另区分 `invalid_pdf`、`password_required` 和 `invalid_password`。选择取消返回 `null`，不当错误。公开提示不含路径、正文、密码或内部句柄。

## 7. 硬性测试契约

以下用例属于实现任务，进入受审的测试基线后才能算通过；本文不新增或修改测试文件。

### 7.1 拒绝先于派发

- 主工作台 WebView 调用四个 `reader_*` 命令：返回 ACL 拒绝，命令体内的打开计数、会话分配计数、读取计数均为 0。
- 阅读器调用任一主工作台命令（如托盘、设置、退出）：ACL 拒绝，处理器计数为 0。
- 伪造身份字段、旧代际、已销毁标签，以及 HTTP、错误主机或非 443 有效端口：ACL 或绑定层按顺序拒绝，文件与摘要计数为零。规范化后的显式 `:443` 与省略端口是同一 HTTPS 源。
- 不存在、异属或已撤销的 `sessionId` 统一 `session_closed`，底层 `open`/`seek`/`read` 调用为零。

### 7.2 请求与边界

- 两份可控临时 PDF 用精确偏移读取，逐字节一致；同一会话的并发读取互不串页。
- `length = 0`、`length = 1 MiB + 1`、加法溢出、越界一字节均拒绝且读取计数为零；最后一个字节和恰好读到末尾应成功。超过 256 MiB 的文件不读字节；20,001 页文件读取必要元数据后撤销，呈现和索引计数为零。
- 第 12 个会话成功、第 13 个在 `open` 前被拒；关闭一个后可再开一个，但会话 ID 不复用。
- 同名文件在会话期间被替换、删除或截短：原会话继续读到原句柄内容或明确失败，绝不切换到新文件。

### 7.3 释放与迟到结果

- `close` 后等待在途读取结束，回执 `released: true`；在 Windows 上能立刻重命名或删除原文件。若在途未排空，回执 `released: false`，界面不得显示「已关闭」，排空后重试成功。
- 关闭子 WebView、轻量模式与退出后，通过读回确认旧标签不存在且原文件可重命名；已撤销会话不再交付。显式观察控制器和 IPC 释放，不能用宿主进程退出代替临时 WebView2 profile 缓存解锁；实验清理应等待浏览器资源释放且有界。
- 关闭标签或销毁代际后到达的结果丢弃；重新挂载不得消费旧会话或自动授权同路径。
- 不持久化文档内容、文件名、路径或密码，仅保留历史索引字段。文件代理分块且限定在途缓冲；开 256 MiB 文件不允许为代理预读/拼接等大的缓冲，12 个尚未读取的会话仅增加固定数量的句柄和元数据。PDF.js 渲染自身的内存另依总规格对照实测。
- 12 个会话打开并关闭后重复三轮，无句柄累积、无会话表增长、无控制器泄漏；进程可继续正常工作。

### 7.4 源、导航与 ACL 证据

- 协议处理器的请求计数显示：只请求清单内资产；路径穿越、编码穿越、反斜杠、UNC、未知扩展名均被拒绝；`main` 源无法通过该协议读取阅读器资产。
- 固定入口以外的顶层导航、弹窗、下载、外部链接、`file:` 和外部 `http(s):` 资源均被拒绝；专用资源源和框架内部 IPC 仍按清单与权限放行。受控外连计数为 0；测试文档中的脚本和远程资源引用不产生执行或联网。
- 子 WebView 的实际 `webview.url()` 记录为 `https://clasho-reader.localhost/...`；伪造源或改成开发服务器时挂载被中止。

### 7.5 几何

- 按工作台矩阵在 125%/150% 缩放下重排后，子 WebView 四条边相对实际文档挂载区误差 ≤ 1 物理像素；跨屏、最小化再恢复时仍成立。
- 阅读器挂载期间，托盘唤回、单实例聚焦、退出保存和轻量模式重建均实际生效；状态记录包含 `main`，不含 `document-reader-*`。

## 8. 证据分级与放行

### 8.1 合成门槛（已通过，仅证明平台原语）

独立探针已在 125% 缩放下验证：两代子 WebView 可创建/销毁；隔离自定义源可加载；真实打包资产的 PDF worker 可运行；独立 ACL 的合成命令可分别放行和拒绝。它不接触 `main` 原生窗口、产品阅读页、真实文件 IPC、离线发行或托盘/轻量模式，因此**不能**作为阅读器产品验收证据。

### 8.2 产品验收（发布阻断）

| 编号 | 场景 | 可观察通过条件 |
|---|---|---|
| P1 | 同窗挂载与源 | 在真实 `main` 窗口中挂载/销毁两个代际；`webview.url()` 为固定源；主工作台与阅读器互不导航；125%/150% 布局正确。 |
| P2 | 文件授权与边界 | 选择、拖放各打开真实 PDF；256 MiB/20,000 页/12 会话/1 MiB 边界按 §7.2 通过；非本机、重解析、占位、目录、命名流全部拒绝。 |
| P3 | 拒绝先于派发 | §7.1 的 ACL 与绑定计数为 0；主工作台不能读阅读器会话，阅读器不能调用主工作台命令。 |
| P4 | 生命周期与释放 | 离开/重进、托盘隐藏/唤回、轻量模式进入/退出、退出应用；关闭长文档后可重命名原文件；迟到结果不复活标签；历史仅在同版文件恢复。 |
| P5 | 离线与真实文档 | 断网并停止 Agent 网关、网络内核和 NewAPI 后，打开中文文本、扫描、加密、损坏和长 PDF；搜索/翻页/缩放/键盘可用；外连计数为 0，后台模块未被启动。 |
| P6 | 发行包 | 在上述场景下使用无 Node/Vite/测试目录依赖的 Windows 候选包重复 P1–P5；记录候选哈希、Windows/WebView2 版本与场景结果。 |

P1–P6 全部通过前，发行说明不得写「内置阅读器」；P5/P6 未过不得声称离线可用。SumatraPDF 替代仍按设计稿单独验收必需格式、打印、批注与文件关联，不因阅读器通过而自动成立。任一 P 项失败只阻塞阅读器声明，不阻塞核心 Agent/网络链路的既有放行。
