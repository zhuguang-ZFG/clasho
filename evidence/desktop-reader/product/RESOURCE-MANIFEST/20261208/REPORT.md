# 阅读器资源清单与当前候选验证

详细执行记录：[本轮报告](../../../../../../validation/spec-completion-20261208/REPORT.md)；候选、依赖锁和工作树身份：[IDENTITY.json](../../../../../../validation/spec-completion-20261208/IDENTITY.json)。此前 READING-UX 跑次的产物身份保持不变。

当前 Windows 调试 MSI 成功构建。217 项资产、七项依赖和十项嵌套资源许可证纳入清单及原生构建校验；Node 清单测试 5/5，实际 Rust 构建辅助程序正／负对照 12/12，原生阅读器专项 13/13。包数据库及 cabinet 检查确认 EXE 嵌入清单与 staging 完全一致；包内 EXE 和构建输出只差 Tauri 包类型标记。

当前调试 EXE 和 MSI 提取 EXE 分别使用独立配置重复 Windows 阅读交互，均为 14/14，通过后正常退出。提取 EXE 的应用 PATH 仅保留 Windows 系统目录，开发服务器关闭；这证明该跑次不依赖 Node/Vite，未执行安装或断网隔离验收。截图为宿主和子 WebView 按实际边界的合成图像。

该 MSI 未签名，未安装、发布或执行升级／卸载。完整 ACL 派发计数、传输压力阈值、150%／跨屏、受控断网和性能对照仍未覆盖；P1–P6 均未整项放行，不能据此声明正式离线发行或替代 SumatraPDF。
