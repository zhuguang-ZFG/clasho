# 首条 Pi 桌面预览证据

[2026-12-15 嵌入式终端复验](./20261215-terminal-pane/REPORT.md)记录 125% 缩放下的 Tauri 窗口和 Pi 1.10.0。键盘输入、按钮取消慢流、同一会话错误恢复和显式结束均通过。默认渲染参数与测试用软件模式的摘要分别留存。

状态：`PI-PREVIEW` 保持 `unverified`。[Pi 1.10.0 本机局部跑次](./20261214-local-pi110-text-smoke/REPORT.md)记录真实 Pi 经本机 AgentGateway 到 localhost 假上游的文本单次转发、安全 read 工具往返、首事件前后断流无重发、合成 429 单次转发，以及产品 backend preview/apply/prepare_launch 接管与原路由恢复；请求 ID 与 intent/forwarded 或 upstream_error evidence 关联、上游计数与源配置字节还原均按对应 case 记录。

该跑次不证明完整故障/取消矩阵、真实桌面 UI 交互或 Pi 1.8.0 候选。接管/恢复仅验证产品 backend/session 路径，没有操作真实桌面控件。它使用 Pi 1.10.0 的隔离临时档；没有读取用户 Pi/OMP/CC Switch 配置。目录中的 task 0 文件仍是 2026-12-10 的候选身份、Pi 配置夹具和预检记录。

阶段 0 P0-4 三项计划级子项已于 2026-12-15 在本机独立临时 Windows 用户配置中实测通过（见阶段 0 计划）；它们不由本机 Pi smoke 覆盖，分别按各自证据计。

[2026-12-15 故障矩阵](./20261215-local-pi110-failure-matrix/REPORT.md)补齐真实 Pi 1.10.0 主动取消与拨号前失败，8 项串行测试全部通过。

[2026-12-15 模型映射与恢复](./20261215-local-pi110-model-mapping/REPORT.md)记录同一测试程序的 92 项 Rust 回归和 8 项真实 Pi 1.10.0 测试，另有 27 项组件测试。旧进程在切换前后保持原模型。文件访问隔离已在该报告的「隔离跟踪」节补齐（MSBuild FileTracker，39 个读写日志，真实路径 0 次）；真实桌面交互仍待验收。

[2026-12-15 真实 CLI 冒烟复跑](./20261215-local-pi110-smoke-recheck/REPORT.md)记录 8 条真实 Pi 1.10.0 集成冒烟在当前树全部通过；4 条 failure 用例固定绑定 `127.0.0.1:43921`，需按各自文档单条 `--exact` 运行，否则并行抢占端口。
