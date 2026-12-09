# 阶段 0 源码准备（非运行证据）

阶段 0 输入预检仍返回 `unverified`；P0-1～P0-4 全部未放行。合成仪器测试和补丁源代码测试不写入门槛证据目录。

本轮源站计数器 25/25 Python 合成测试通过。固定 NewAPI commit `04dfcbb7128982d78b63a2ecb15f6d20c7305f44` 的受管初始化补丁通过聚焦 Go main 5、controller 4、model 1 项和独立二轮源码复审；完整 controller/model 测试曾运行约 543 秒后失败，具体失败用例未知，保留为失败，未声称全量通过。补丁源码和测试仍待授权 VM 构建候选及真实故障用例验证。

尚未具备真实输入锁、授权回滚 VM、私有 CA/出口观测、Windows 进程身份与端口占用控制。还未解决/实测 Go HTTP 传输层透明重试、客户端证书 pinning、Windows 目录 ACL、事务中断、双进程启动及独立网络恢复。没有启动实验 listener、NewAPI、Mihomo 或改变系统网络。

[完整准备及边界报告](../../validation/spec-completion-20261208/REPORT.md) · [NewAPI 补丁报告](../../validation/spec-completion-20261208/newapi-patch-report.md) · [复核](../../validation/spec-completion-20261208/newapi-patch-review-round2.md)
