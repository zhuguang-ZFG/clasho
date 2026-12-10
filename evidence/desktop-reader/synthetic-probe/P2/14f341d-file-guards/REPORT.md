# Windows 本机文件检查：P2 诊断

从合并提交 `14f341d3405dd5c8728b19e7d1b798237a3403c3` 对应的源树单独编译 `src-tauri/src/document_reader/files/windows.rs`，用锁定的 `windows-sys 0.61.2` 在 Windows x64 上打开自建临时样本。源文件 SHA-256：`0bee176c597e1aaf31d3194586b6dc30a54d8c864924988b8dcc351369506a7d`；诊断 EXE SHA-256：`534e6ed9e5ed4a9d5c1ca68505f4ef7ac765883ab47c00bde06dcb94129892fd`。不是产品候选 EXE，未启动 Clasho 或 WebView2。

| 用例 | 实测结果 |
|---|---|
| 本机普通文件 | 只读打开后读出预期的 PDF 文件头，文件身份复核成功。 |
| 扩展名为 `.pdf` 的目录、实际 NTFS 命名流 | 均返回 `NotRegularFile`；普通文件 API 能读到命名流的合成内容，证明样本存在。 |
| UNC 和设备路径形式 | 均返回 `SourceNotLocal`；未联系网络共享，也未创建或访问设备。 |
| NTFS 目录联接 | 普通文件 API 能经联接读到对照文件；原生授权层返回 `ReparseRejected`。 |
| `FILE_ATTRIBUTE_OFFLINE` | 标记存在时返回 `PlaceholderRejected`；移除标记后同一文件可授权。 |
| PDF 文件尺寸 | 恰好 268,435,456 字节可授权并复核身份；多 1 字节返回 `LimitExceeded`。 |

首轮把不存在的路径误用作目录样本，得到 `FileUnreadable`。创建真实目录并确认其类型后重跑，所有诊断断言通过，未修改生产源码或固定测试。已移除自建联接和临时样本。

**P2 仍为 `unverified`。** 这里没有验证映射网络卷、真实云占位召回、WebView2 派发/读取计数，也没有运行暂缓的传输压力测试。这与规格 §8.1 的平台探针是不同证据。
