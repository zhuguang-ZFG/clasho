# 固定 NewAPI 托管初始化补丁

候选源码：临时隔离检出 `<temp>\clasho-newapi-fixed-clone`，基线精确为 `04dfcbb7128982d78b63a2ecb15f6d20c7305f44`（NewAPI v1.0.0-rc.52）。改动未写入 Convia 产品工作树、未提交，也没有生成或运行 NewAPI 可执行文件。

补丁文件：[newapi-managed.patch](../../phase0/patches/newapi-managed.patch)。用 Python 从固定 HEAD 与候选工作树生成，涵盖新增的受管初始化和重试约束代码及回归测试。末次生成后对候选运行 `git diff --check` 和 `git apply --reverse --check`，均通过。

## 变更

- 受管模式只能由 `CLASHO_MANAGED_MODE=1` 启用。启动要求显式回环 IP、显式 `PORT`、私有目录内的 TLS 证书与密钥；证书 SAN 必须匹配监听 IP，最低 TLS 1.2。证书和密钥文件必须是位于私有目录内的普通文件。
- 管理员材料只从继承的 stdin 管道读取：最多 16 KiB、严格单个版本 1 JSON、拒绝未知字段与尾随文档。受管模式拒绝普通文件／控制台 stdin。命令行、环境变量和日志不承载密码。
- 启动在数据库初始化前验证配置并绑定受管回环 socket；端口冲突时不进入数据库初始化。socket 在迁移和凭据检查期间保持打开，但不会接受请求；只有初始化成功后才以 TLS 服务。此模式禁用独立明文 pprof 与 Pyroscope 启动。
- `/api/setup` 在受管模式下拒绝匿名操作。数据库启动检查对“root 已存在、setup 记录缺失”的状态只读，不再在凭据核对前补写 setup 行。
- 服务迁移完成后，进程内无路由初始化器在数据库事务中处理凭据：首次创建只允许空用户表且没有 setup 记录；一个 root 账户存在时只验证相同用户名和密码，从不重设密码。若有效凭据对应已存在 root 而 completion marker 缺失，则只补 completion marker。查询错误、只有普通用户、空密码、验证失败或其他不一致状态均拒绝。首次用户、两个 setup option 与 completion marker 原子写入。
- 受管运行时将 retry policy 中的 `RetryTimes` 强制为 0，并拒绝受管请求将其重新设为非零。已有数据库选项值只覆盖于运行时快照，不改写持久设置。

## 验证

Go 1.26.10（与锁定 `go.mod` 版本相符），Windows amd64；使用 `GOFLAGS=-tags=nomsgpack` 运行，避免此 Windows 验证环境中 sonic/CGO 默认标签路径。

命令：

```powershell
go test -v . ./controller ./model -run 'Test(ReadManagedBootstrap|ManagedListener|ManagedBootstrapRequiresInheritedPipe|ManagedSetup|ManagedModeRejectsAnonymousSetupRoute|ManagedRetryPolicy)' -count=1
go vet . ./controller ./model
git diff --check
git apply --reverse --check validation/phase0/patches/newapi-managed.patch
```

最终针对性用例通过：main 包 5 项、controller 包 4 项、model 包 1 项；`go vet`、空白检查及反向补丁校验通过。测试覆盖输入大小／格式／版本／额外字段／尾随 JSON、显式回环要求、管道 stdin、匿名 setup 无 DB 写入、首次管理员一次性创建、同凭据重启、错密码和现存普通账户拒绝、缺表读错误、managed retry runtime 夹紧和持久选项保留。

一次早期全量 `go test ./controller ./model -count=1` 失败，耗时约 543 秒；父代理收到该失败通知，但未保存出可核对的具体失败用例。此后父代理针对 `go test ./controller -run 'TestManaged|TestPostSetup' -count=1 -timeout=45s` 报告通过，我随后对精确范围重跑并取得上表结果。没有把这次早期全量失败记成通过。

## 验收边界

此补丁还不是 P0-1 运行证据，也不应仅凭源码宣告托管初始化通过。尚未在受控 VM 运行固定候选；还没有验证进程启动身份、Windows 私有目录 ACL、客户端证书固定／服务端证书信任、端口占用负对照、事务中断恢复与并发双启动。

`RetryTimes=0` 约束 NewAPI 自己的渠道切换循环，并非完整的 HTTP 传输不重放证明。Go `net/http` 对带幂等标记及可重放 body 的透明重试路径仍需在固定候选和源站仪器下审计、负对照与测量；本补丁不对该路径作通过声明。上游现有管理员初始化和恢复所需的数据库迁移仍先于凭据校验运行，不能把本补丁描述为“错误密码令整个磁盘完全零变化”。

结论限于：当前候选源具备一条可审查的私有启动输入、启动前端口绑定、事务式管理员创建／验证路径，等待经许可的实验 VM 测量。不能启用 Convia Pi 产品链，也不改变阶段 0 的四项门槛状态。
