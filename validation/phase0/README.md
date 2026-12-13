# 阶段 0 实验准备源码

> 下文记录 2026-12-08 准备源码的状态，未运行的说明只适用于该阶段。2026-12-09 的隔离 VM 已通过四个 verifier，详见[阶段 0 证据](../../evidence/phase0/README.md)。仅系统代理接管、非 AI 客户端实际命中代理和经该代理验证连通性仍为 `unverified`。本目录的模板与离线单测不能复现那次实测。

当前实现输入预检、脱敏用例记录器、HTTPS 计数源，以及 bootstrap、egress、no-replay 和 Windows 恢复的离线 harness。恢复候选的 `network_recovery.ps1 self-test` 覆盖模拟值比较和临时目录中的原子 journal 往返；live 路径 `apply` / `recover` / `watchdog` 仅在同时提供隔离适配器 allowlist（`-AllowlistPath`）等参数时运行，否则保持 fail-closed（exit 3），且 live 路径尚未在本机或 VM 实测。**没有运行或放行 P0-1～P0-4**。这些 harness 只验证候选计划或调用方提供的观测，不运行 NewAPI/Mihomo，不修改网络、不启动常驻进程、不建立监听、不读取现有系统网络配置或改变证书信任。

在项目根目录运行：

```powershell
python validation/phase0/lab.py
python -m unittest discover -s validation/phase0/tests -v
powershell.exe -NoProfile -File validation/phase0/network_recovery.ps1 -Action self-test
```

提交的 `inputs.lock.json` 是未完成模板。`reference` 固定原计划核对过的四个源码提交和发布方 Mihomo ZIP 摘要；`measured` 的实际检出提交、受管候选、补丁、恢复组件、验证源码和工具版本均保持 `null`。`lab` 中授权、VM、回滚快照、隔离账号和私网信息也未填写。预检因此返回 **exit 2 / `unverified`**，逐项列出已知字段路径，不输出输入值。缺文件或无效 JSON 同样非零退出。完整输入仅可得到 `ready_for_measurement`；四项门槛仍分别是 `unverified`。

以后只能在原计划明确授权的可回滚 Windows x64 VM 上，把真实测量值填入**新的运行输入锁**，使用 `python lab.py --lock <本次锁>` 核对。预检只验证格式和固定约束，不能独立证明授权真实性、摘要对应的实际文件、隔离策略已生效或工具已运行。源码检出、候选二进制、私密日志和凭据放在 VM 自有的 `CLASHO_P0_ROOT`；不把实际配置或秘密添加到此模板。变更固定输入需先修订原计划及校验常量，不能为了变绿填写合成值。

`EvidenceWriter(lock_path, evidence_root, run_id).capture(gate, case, status, artifact_sha256, observations, elapsed_ms)` 仅存储调用方提供的事实：

- `gate` 限定 `P0-1`～`P0-4`，`status` 限定 `pass/fail/blocked`。输入未完整时只能记录 `blocked`，需给出固定枚举的受阻原因；不得把没有观测的用例写为 `fail/pass`。
- 每条用例绑定读取时的**输入锁原始字节 SHA-256**。锁在记录前变化即拒绝；前三项的产物摘要必须对应锁中受管 NewAPI，P0-4 对应恢复组件。锁本身同时绑定 Mihomo、补丁、验证源码及实验环境身份。
- 观测仅接受 `lab.py` 中逐项列明的布尔、非负计数、状态枚举和不透明标识。拒绝未知字段、任意文字、嵌套对象、URL、路径、正文及认证字段。调用方仍负责把原始标识替换为不含秘密的实验标识；允许列表不能识别被误放进标识字段的所有秘密。
- `pass` 要求完整锁及相应类型化观测字段为真；**字段为真不替代真实仪器、负对照和门槛断言**。此存储函数不是验收判定器，不能据此自动打开 Pi 产品链。
- 每次运行使用新的自有证据目录。运行／用例标识拒绝分隔符、冒号和点号路径；目录不得穿过链接或 Windows junction。完整 JSON 先写入同目录临时文件并 `fsync`，再以不覆盖目标的硬链接发布，清理临时文件。重复用例拒绝，底层文件系统不支持硬链接时失败，不降级为覆盖写。操作员应保持该目录私有且无其他写者；不承诺抵御并发恶意目录替换或突然断电后的目录持久性。

`tests/test_lab.py` 的完整锁和值均为明确标注的**合成单测夹具**，只写临时目录，不进入 `evidence/phase0/`，不代表真实候选、授权或运行结果。当前开发机使用 Python 3.13 运行单测，原计划的实际实验版本仍要求 Python 3.12；未以开发机版本冒充 VM 输入。

`origin.py` 提供后续 VM 实验可调用的 HTTPS Chat Completions 计数源，不会在导入或单测时监听。只有完整实际输入锁、匹配 `CLASHO_P0_AUTHORIZED_VM`、私有 `CLASHO_P0_ROOT`、该根目录中的锁／用例计划／证书／私钥、明确 `--authorized-private-vm`、精确锁定 RFC1918 绑定地址和端口全部通过后才创建 socket。建议先复制并审查 [`case-plan.example.json`](case-plan.example.json)，再在授权 VM 私有目录生成实验用例与证书；示例本身不是证据或证书。

```powershell
$env:CLASHO_P0_ROOT = '<VM-owned private run directory>'
$env:CLASHO_P0_AUTHORIZED_VM = '<inputs.lock.json lab.vm_id>'
python validation/phase0/origin.py --lock "$env:CLASHO_P0_ROOT/inputs.lock.json" `
  --plans "$env:CLASHO_P0_ROOT/cases.json" --cert "$env:CLASHO_P0_ROOT/origin.crt" `
  --key "$env:CLASHO_P0_ROOT/origin.key" --ca "$env:CLASHO_P0_ROOT/lab-ca.crt" `
  --bind '<locked lab origin_address>' --port <locked origin_port> `
  --evidence "$env:CLASHO_P0_ROOT/evidence/origin-run" --run-id '<opaque-run-id>' `
  --authorized-private-vm
```

请求按已配置 TCP 对端地址记到 direct/A/B 桶，不信任 `X-Forwarded-For` 等头。路径中的 probe 只用于哈希去重；原始路径、正文、头、IP 和 TLS 路径不进入日志或汇总。案例预设正常 JSON/SSE、完整请求后无响应头、首个 SSE 事件后截断、显式 429 及限时 SSE。读锁和用例文件/私钥、evidence 目标必须位于私有运行目录；客户端慢读写有 10 秒超时，最多 16 个并发连接。Ctrl+C 后写新的聚合摘要，未写出的异常/强制关停跑次不得视为有效仪器结果。

汇总会把用例标签散列，并区分已解析请求、源端响应字节写入、源端主动半关闭及写失败。`write()` 成功只证明字节交给本地 socket 缓冲；它不证明客户收到首包或事件。`hold_sse` 是有界延迟，不会伪称客户端取消；取消观察需结合该客户端和出口侧证据。该 HTTPS 源站没有实现两个代理出口，VM 中仍须以独立出站地址及可信负对照验证同域路由；本机 handler 单测不能替代 TLS/出口运行测量。

P0-1 的受管初始化准备补丁已基于计划锁定的 NewAPI commit 生成：[patch](patches/newapi-managed.patch)；[实施与复核](../spec-completion-20261208/newapi-patch-report.md)。它只在父进程私有管道提供凭据、数据库事务创建或核验管理员、匿名 setup 被拒，并要求回环 TLS listener。该源码候选**未在 VM 运行**，不可据此放行 P0-1。仍待客户端证书 pinning、Windows 目录 ACL、进程启动身份/端口归属、端口占用负对照、事务中断及双启动的 VM 验收；跨进程启动互斥依赖外层 app 的单实例与数据目录所有权。

NewAPI 同步产生的设置按“` RetryTimes=0`”运行覆盖，持久值不被改写；固定版 Go `net/http` 带可重放 body/幂等标记的透明传输重试还没有完成固定候选和仪器审计。因此 P0-3 不能仅由这一补丁的路由重试设置宣告通过。端口只绑定 IP/port，虽然禁止未知占用并能阻止随后劫持，实际进程 socket ownership 仍需启动器读回验证。

已实现但尚未实测和审查：恢复意图持久化（journal 仍只接受 `prepared`，live 进度在 `<StatePath>.progress.json`）、受 allowlist 限制的代理/DNS/路由写入与读回、独立 watchdog、登录恢复入口（`-Action install-logon`）、连通性检查。缺少 allowlist 时 live 动作继续拒绝运行；仍待四项门槛测试和隔离环境上的故障、重启及恢复测量，离线决策单测不构成恢复组件实测。完整范围以[阶段 0 计划](../../docs/superpowers/plans/2026-12-06-clasho-phase0.md)和[交付契约](../../docs/superpowers/specs/2026-12-06-clasho-delivery.md)为准。
