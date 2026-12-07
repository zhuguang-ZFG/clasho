# Clasho 本地文档阅读器

选择或拖入本机 PDF、`.md`、`.markdown`，可在同一窗口切换标签。PDF 支持翻页、目录、缩略图、搜索及密码；扫描件不运行 OCR。Markdown 支持标题目录、文内链接、脚注、表格、任务列表、代码高亮及搜索。两种格式均支持缩放、复制文本和恢复同版文件的阅读位置。下列浏览器预览不等同于 Windows 安装包。

在项目根目录执行（Node.js 24）：

```sh
npm --prefix modules/document-reader ci
npm --prefix modules/document-reader run build
npm --prefix modules/document-reader run preview -- --base ./
```

在浏览器打开终端输出的本机地址，不直接以 `file:` 打开构建输出。安装依赖需要联网；阅读所需的解析、字体和解码资源都在构建产物内。PDF 上限为 256 MiB、20,000 页；Markdown 上限为 2 MiB，支持 UTF-8 和带 BOM 的 UTF-16。同窗口最多 12 个文档标签。

原始 HTML 只显示为文本。外链、远程图片和绝对路径引用不会加载；相对路径插图可逐张选择本机 PNG、JPEG、GIF 或 WebP，单张最多 8 MiB。阅读器不改写源文件；历史只存版本化索引、位置和缩放，不保存已选插图。

Markdown 使用 [Marked](https://github.com/markedjs/marked)、[marked-footnote](https://github.com/bent10/marked-extensions)、[DOMPurify](https://github.com/cure53/DOMPurify)、[highlight.js](https://github.com/highlightjs/highlight.js) 和 [image-size](https://github.com/image-size/image-size)。版本以锁文件为准，许可随构建资源分发。

桌面文件句柄与权限隔离、安装包、性能对照和 SumatraPDF 退役不在浏览器模块的验收范围内；以[本地文档设计](../../docs/superpowers/specs/2026-12-06-clasho-design.md#本地文档阅读)为准。

## 更新 Windows 桌面资源

Windows 构建使用 Node.js 24。从工作区根目录运行 `pnpm install --frozen-lockfile`、`npm --prefix modules/document-reader ci` 和 `pnpm build`。Tauri 在编译前会构建并嵌入阅读器；安装后的程序不需要 Node.js、Vite 或开发服务器。

裸 `cargo check` / `cargo test` 不嵌入阅读器资源。检查带阅读器的 Windows 构建时，先运行 `npm --prefix modules/document-reader run build:desktop`，再向 Cargo 传入 `--features bundled-reader`。原生构建会拒绝与源文件不匹配的产物。两个构建目录均不提交。
