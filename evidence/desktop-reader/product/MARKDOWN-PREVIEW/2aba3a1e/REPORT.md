# Markdown 阅读：Windows 调试预览的历史证据

对应[Markdown 阅读计划](../../../../../docs/superpowers/plans/2026-12-07-clasho-markdown-reader.md)。以下为历史跑次实测，不继承到其他候选，也不放行离线安装版。

| 字段 | 值 |
|---|---|
| `sourceCommit` | 未绑定干净提交；该预览使用开发工作树和隔离配置覆盖 |
| `releaseId` | `null` |
| 平台与环境 | Windows x64 调试 EXE，独立应用数据与 WebView2 配置；原生拖放观察到 125% 缩放，未单独记录运行时版本 |
| EXE SHA-256 | `2aba3a1e9ff1aefcb78d2135d0d1960eaa8028e2d7e1ba686f7360135a8e2b3a` |
| 记录 | 2026-12-07；运行中复核候选文件摘要和子 WebView 的独立源 |

| 用例 | 实际观测 | 状态 |
|---|---|---|
| 原生选择与格式 | 原生选择器打开 Markdown；隔离阅读页显示表格、禁用的任务复选框、代码高亮和脚注 | `pass` |
| 桌面文件拖放 | 真实 Windows OLE 文件拖放返回 `Copy`，下方阅读器创建并渲染 Markdown 标签 | `pass` |
| PDF 混合标签 | 随包 PDF worker 渲染；从 Markdown 切回时 PDF 仍在第 2 页 | `pass` |
| 文本编码与长度 | 大写扩展名的 UTF-16 文件可读；恰好 2 MiB 的文档跨两个原生读取块并显示末尾；超限不新增标签，编码无效的文件可随后改名 | `pass` |
| 图片显式授权 | 取消选择不显示图；无效图片被拒；原生选择的 PNG、JPEG、GIF、WebP 可显示、移除并释放文件 | `pass` |

`evidenceRef`：同次运行的原生选择和 OLE 返回状态、隔离页的可见 DOM 以及文件释放读回。观察来自实际预览，未运行正式安装包、隔离 VM 离线矩阵，也未执行操作员配置检查。合并候选的独立观测见 [Windows 125% 生命周期报告](../../P4/14f341d-125dpi/REPORT.md)；它只覆盖自身列出的用例。
