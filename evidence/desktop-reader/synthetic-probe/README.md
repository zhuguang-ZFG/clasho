# 桌面阅读器独立探针

以下报告分别记录平台原语和原生文件层的独立诊断，不替代产品验收。

- [规格 §8.1 · 同窗 WebView2 合成平台探针](./SYNTH-WEBVIEW2/090338de/REPORT.md)：两代挂载及销毁、独立源、随包 PDF worker 与合成 ACL。
- [P2 · `14f341d` 原生文件检查](./P2/14f341d-file-guards/REPORT.md)：本机文件、目录、命名流、联接、离线属性及 256 MiB 尺寸边界。不是规格 §8.1 观察，也不放行 P2。
- [Chromium · `14f341d` 浏览器边界](./BROWSER-BOUNDARIES/14f341d/REPORT.md)：文档及图片上限、跨标签额度、同版历史恢复与清除；不替代 Windows 产品验收。
