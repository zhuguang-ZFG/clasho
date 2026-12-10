# Convia 本地文档阅读器

这是独立的浏览器阅读模块，不是 Windows 安装包。选择或拖入本机 PDF、`.md`、`.markdown`，可在同一窗口切换标签。PDF 支持翻页、目录、缩略图、搜索及密码；扫描件不运行 OCR。Markdown 支持标题目录、文内链接、脚注、表格、任务列表、代码高亮及搜索。两种格式均支持缩放、复制文本和恢复同版文件的阅读位置。

PDF 默认连续滚动，可切换单页阅读。工具栏提供适合宽度／页面、缩放按钮及旋转；调整窗口或侧栏时自动重新适配。目录可折叠，缩略图按当前页切换分组，窄窗使用导航抽屉。`Ctrl+F` 搜索，`Esc` 清空搜索或收起抽屉；阅读区内 `← / →` 翻页、`Home / End` 到首末页、`R` 旋转、`Ctrl+＋ / −` 缩放、`Ctrl+0` 适合宽度。`PageUp / PageDown` 在连续模式滚动一屏、单页模式翻页。

在项目根目录执行（Node.js 24）：

```sh
npm --prefix modules/document-reader ci
npm --prefix modules/document-reader run build
npm --prefix modules/document-reader run preview -- --base ./
```

在浏览器打开终端输出的本机地址，不直接以 `file:` 打开构建输出。安装依赖需要联网；阅读所需的解析、字体和解码资源都在构建产物内。PDF 上限为 256 MiB、20,000 页；Markdown 上限为 2 MiB，支持 UTF-8 和带 BOM 的 UTF-16。同窗口最多 12 个文档标签。

原始 HTML 只显示为文本。外链、远程图片和绝对路径引用不会加载；相对路径插图可逐张选择本机 PNG、JPEG、GIF 或 WebP，单张最多 8 MiB。阅读器不改写源文件；历史只存版本化索引、位置和缩放，不保存已选插图。

Markdown 使用 [Marked](https://github.com/markedjs/marked)、[marked-footnote](https://github.com/bent10/marked-extensions)、[DOMPurify](https://github.com/cure53/DOMPurify)、[highlight.js](https://github.com/highlightjs/highlight.js) 和 [image-size](https://github.com/image-size/image-size)。版本以锁文件为准，许可随构建资源分发。

构建生成 `reader-manifest.json`，列出随包资源的长度、SHA-256，以及七项依赖的精确版本、来源、完整性和许可证路径。构建会拒绝缺少字体／解码器声明、CMap、worker 或出现 PDF 脚本运行资源的产物；`npm --prefix modules/document-reader test` 检查清单的篡改与缺失场景。桌面 Cargo 构建还会独立核对该清单与锁文件。

桌面文件句柄与权限隔离、安装包、性能对照和 SumatraPDF 退役不在浏览器模块的验收范围内；以[本地文档设计](../../docs/superpowers/specs/2026-12-06-clasho-design.md#本地文档阅读)为准。
