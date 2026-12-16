# Bundled 阅读器调试候选桌面验证（部分）

> 2026-12-16 单机验证。候选为非 dev Tauri 构建（嵌入 frontendDist 与
> bundled-reader 资产），非安装包；P6 与签名/安装门槛不在本跑次范围。

候选身份：sourceCommit `6327230`，平台 Windows x64 / WebView2 158.0.4370.61，
构建 `tauri build --debug --no-bundle --features bundled-reader`，
产物 SHA-256 `d640ce7b4b2d84c106a52ff4cc74144b6757e099abf46b1c65298a0096d8d7fd`。
下述 F6 双向转移行使用其后重建的含 `focus.rs` 诊断日志的二进制（源码状态对应 `2194a4a`），
该 exe 已被后续重建覆盖、哈希不可恢复，单独标身份 unverified，不归属上列候选；
其余行适用上列 `d640ce7b` 候选。
主窗口 URL 为 `http://tauri.localhost/`（嵌入前端，非 devUrl）。

| gateId | caseId | expected | observed | result |
|---|---|---|---|---|
| READER-CANDIDATE | P1-MOUNT | 文档页挂载独立子 WebView，固定源 | 子目标 `https://clasho-reader.localhost/index.html`，UI 显示文档/仅本地·不上传 | pass（子集） |
| READER-CANDIDATE | P2-PICKER-RENDER | 原生选择器打开合成 PDF 并渲染文本 | 选择文件→原生打开对话框→正文含约定文本 `ReaderSmoke` 与页码控件 | pass（子集） |
| READER-CANDIDATE | P2-PIN | 打开期间外部重命名被拒 | 重命名 errno 13（拒绝） | pass |
| READER-CANDIDATE | P4-UNMOUNT-RELEASE | 切回 Agent 卸载后句柄释放 | 重命名成功；reader 目标关闭（TargetClosedError） | pass（子集） |
| READER-CANDIDATE | F6-HANDOFF | F6 焦点进入阅读器 | OS 级 SendInput F6 后端日志记录 `main -> document-reader` 与 `Shift+F6` 的 `document-reader -> main` 双向转移，返回后 `Ctrl+1` 切回 Agent；此前 DOM/HWND 观察单独不构成证明（本行跑次 exe 哈希不可恢复，候选身份 unverified，行为证据对应 `2194a4a` 源码状态） | pass（子集） |
| READER-CANDIDATE | P3-ACL | 阅读器调用主命令被拒、主调用仍成功 | 主页面返回 OK；阅读器页以存储结果轮询探测：invoke 后 ≥30s 仍 `pending`（不解析、不拒绝），主页面同调用秒回；静态核对：`document-reader` capability 仅授 `reader-commands`，`main-commands` 仅授 `main` | unverified |
| READER-CANDIDATE | P1-DUALGEN | 双代际挂载/销毁循环 | gen1 打开→卸载（重命名成功）→重挂为新 Page 对象→重开渲染→重命名再被拒 | pass（子集） |
| READER-CANDIDATE | P2-PAGES | 多页文档渲染与翻页 | 20 页合成 PDF 显示总页数 `/ 20`，点下一页后正文出现 `Page02` | pass（子集） |
| READER-CANDIDATE | P5-CORRUPT | 损坏 PDF 错误态 | 损坏文件打开失败且显示「无法打开 PDF：文件损坏、加密格式不支持或解析未完成」，既有文档标签保留、应用不崩溃 | pass（子集） |
| READER-CANDIDATE | P5-OFFLINE | 断网真实文档 | 未跑 | unverified |
| READER-CANDIDATE | P6-PACKAGE | Windows 候选包重复 P1–P5 | 未跑（需签名/安装门槛） | unverified |

失效范围：候选或前端/资产变更后本报告不继承。脚本与原始日志留存于
本机临时目录，不入库原文；上表仅含脱敏计数与可见文本结论。
