# 本机测试结果 — 2026-12-08

本轮请求的本机源码／单元／前端回归已执行。没有启动任何 NewAPI 或 HTTPS 实验源站进程，也没有改动 DNS、路由、系统代理、防火墙或证书信任。

| 检查 | 本机结果 |
|---|---|
| NewAPI 固定版本 Go 定向启动／管理初始化／重试测试 | 10 项通过：main5、controller4、model1；日志 `newapi-managed-tests-final-parent.log`。Windows Go1.26.10 使用 `-tags=nomsgpack`。 |
| NewAPI `go vet . ./controller ./model` | 通过；日志 `newapi-vet-parent.log`。 |
| NewAPI 完整 controller/model 测试 | 有一次完整运行约543秒后失败，未获取具体失败用例，保留为失败，不计为通过。后续只运行上述定向用例。 |
| 阶段0预检／计数器 Python 合成测试 | 25/25 通过；日志 `local-phase0-tests.log`。真实模板运行预检返回 exit2、`unverified`，P0-1～4 全未放行；结果 `local-phase0-readiness.json`。 |
| 工作台设置与 Pi/OMP 读回前端 | 11/11 通过；日志 `local-workbench-tests.log`。 |
| 现有 App Pi 集成用例 | 1 项通过，29 项筛选未运行；日志 `local-app-pi-tests.log`。 |
| 原生阅读器 Rust 专项 | 13/13 通过；日志 `local-reader-cargo.log`。 |
| Pi／OMP Rust 读回 | 3/3 + 2/2 通过；日志 `local-pi-cargo.log`、`local-omp-cargo.log`。 |
| PDF 资产清单 | 5/5 Node 测试通过；见本轮 `reader-assets-tests.log`。 |

NewAPI 源码补丁已独立核验可应用在锁定 commit `04dfcbb7128982d78b63a2ecb15f6d20c7305f44` 并可反向应用；实施/限制及复审见 `newapi-patch-report.md` 和 `newapi-patch-review-round2.md`。这一补丁不是二进制运行结果。

仍无法从本机单测证明阶段0的进程身份和端口归属、真实 TLS 证书 pinning、同域双出口及直连负对照、NewAPI/Go 传输透明重试、防重放、Windows 设置崩溃恢复、安装包 ACL 与真实进程/网络门槛。输入预检缺少真实 VM 快照/授权、锁定产物摘要、CA/专网信息，因此四项 gate 保持 `unverified`。
