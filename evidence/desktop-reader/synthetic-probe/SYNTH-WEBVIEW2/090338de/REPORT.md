# WebView2 同窗和随包资源：合成平台探针

对应[原生阅读器契约 §8.1](../../../../../docs/superpowers/specs/2026-12-06-clasho-native-reader.md#81-合成门槛已通过仅证明平台原语)。这是历史跑次的脱敏归档，不是本轮重跑，也不是 `14f341d` 的产品验收。

| 字段 | 值 |
|---|---|
| `gateId` | `SYNTH-WEBVIEW2` |
| `sourceCommit` | 未记录：探针是独立临时工程，不以桌面产品提交替代 |
| `releaseId` | `null` |
| 运行环境 | Windows x64，125% 缩放；WebView2 `158.0.4370.61`；独立临时配置档 |
| 构建入口 | Rust `1.95`，`cargo build --offline --locked --target x86_64-pc-windows-msvc`；PDF.js `5.7.284` |
| 探针 EXE SHA-256 | `090338deb157fb1e898fa4cd17aca186be19c06f337564d8ec4f81ceed6e0d00` |
| 记录时间（UTC） | `2026-12-06T17:46:19.451Z` |

| `caseId` | 预期 | 观测 | 结果 |
|---|---|---|---|
| `same-window-generations` | 在同一原生窗口挂载、销毁两代子 WebView | 两代均从 `https://clasho-reader.localhost` 完成，关闭计数 2；窗口重排后对齐 | `pass` |
| `bundled-worker` | 每代使用包内 worker，资源从同一独立源读取 | worker 请求 2 次，代表性字体、CMap 和解码资源请求 8 次 | `pass` |
| `scoped-acl` | 两个 WebView 各自只触发获准的合成命令 | 主 WebView 命令处理计数 1，阅读器命令 2；跨域调用未增加计数 | `pass` |
| `external-and-unlisted` | 拒绝外部跳转、弹窗、资源请求和未登记资产 | 外部导航拒绝、弹窗拒绝、外部资源拒绝各 2 次；未登记资产返回 404 | `pass` |
| `profile-teardown` | WebView2 释放配置档后可删除，而非以宿主退出代替 | 探针退出后清理成功，耗时 287 ms；此前立即删除曾遇共享冲突 32 | `pass` |

`evidenceRef`：[脱敏计数和产物摘要](./OBSERVATIONS.json)。允许的命令处理和内部资源请求为负对照校准；外部拒绝由探针记录，不以界面没有弹窗作证明。

**未覆盖：** 真实工作台权限、原生文件授权、150% 缩放、托盘、轻量模式、离线与安装包。本报告只证实平台原语；不放行产品 P1–P6。
