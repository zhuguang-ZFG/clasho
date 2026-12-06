# Clasho 本地 PDF 阅读器

这是独立的浏览器阅读模块，不是 Windows 桌面安装包。它只打开浏览器文件选择或拖放显式授权的 PDF；不启动 Agent、NewAPI、Mihomo 或芯舟。打开后支持多标签、目录、按组加载缩略图、翻页、缩放、文档内搜索、文本选择复制和阅读位置。受保护的文档要求输入密码；扫描件不运行 OCR。

在项目根目录执行（Node.js 24）：

```sh
npm --prefix modules/document-reader ci
npm --prefix modules/document-reader run build
npm --prefix modules/document-reader run preview -- --base ./
```

用浏览器打开命令输出的本机地址。安装依赖需要联网；构建后的字体、字符映射和解码资源均在 `dist/` 内，阅读时不访问外部服务。不直接以 `file:` 打开构建输出；本地预览会为页面和解析 worker 设置限制外部请求的响应策略。文件上限为 256 MiB、20,000 页，同窗口最多 12 个文件标签。阅读位置只以文件名和内容共同计算的摘要及页码、缩放保存在当前浏览器中；文件内容变化后不复用位置。关闭文档不会修改原文件。

桌面文件句柄与权限隔离、安装包、性能对照和 SumatraPDF 退役不在浏览器模块的验收范围内；以[本地文档设计](../../docs/superpowers/specs/2026-12-06-clasho-design.md#本地文档阅读)为准。
