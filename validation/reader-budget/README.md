# 阅读器资源预算（111）

代码阈值（`src-tauri/src/document_reader/files.rs`、`files/schedule.rs`）：

- `MAX_SESSIONS = 12`（全局会话文件槽位）
- `CHUNK = 1 MiB`（单块）
- `BUDGET = 8 * CHUNK`（读+摘要共享的在途缓冲预算）

已覆盖的准入行为（`files/schedule/tests.rs`，生产准入模型、非第二套调度器）：

- 预算满后后续读/摘要保持 `Pending`（排队），不超额发放；
- 每次执行授予断言 `bytes <= 8 * CHUNK`，且存在达上限的正对照，
  证明计数器真实承重；
- 取消（会话关闭）后在途块仍计费直至工作结束，结束后才释放；
- 慢消费者下摘要 FIFO 不被持续前台读饿死。

仍缺（候选级）：在签名候选内以真实 PDF 与慢消费方测量进程级内存
（RSS）随在途块数的变化，并与 SumatraPDF 对照样本比较；该测量需
固定候选与阈值，不能由单元测试替代。111 保持未勾选。
