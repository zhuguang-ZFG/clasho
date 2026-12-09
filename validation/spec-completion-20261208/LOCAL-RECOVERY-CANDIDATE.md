# 本机恢复候选实现记录 — 2026-12-08

新增 `validation/phase0/network_recovery.ps1`，包含离线 compare-and-restore 决策函数、受限 journal schema 校验、同目录原子 JSON 创建/更新 helper、只读 `inspect` 和离线 `self-test`。另新增 `recovery_contract.py`，以纯内存状态机测试 prepared 意图、写入读回、恢复 CAS、冲突和 pending。日志项限定代理的三个设置名、每接口 DNS 或规范化且不宽于 `/24` 的专用路由，并要求接口索引、owner PID、operation ID、原值/目标值和有限状态。`apply` 与 `recover` 当前显式退出 3 并拒绝系统网络操作。

| 验证 | 结果 |
|---|---|
| 新增 unittest RED | 在恢复脚本不存在时，self-test 与未知动作拒绝测试失败；缺 journal 检查通过。 |
| `python -m unittest validation.phase0.tests.test_windows_recovery -v` | 9 项通过：目标值比较、外部冲突保留、原值已恢复、权限/写失败 pending、未设置原值；原子 journal 创建/更新往返；有效/缺失/畸形/重复资源/额外字段/非法状态 journal 检查；拒绝宽路由、非规范网段和错误代理类型；apply/recover fail-closed。 |
| `python -m unittest validation.phase0.tests.test_recovery_contract -v` | 9 项通过：写前 intent、目标值读回、崩溃后 CAS 恢复、外部冲突保留、权限 pending、恢复读回、重复意图拒绝。 |
| `powershell.exe ... network_recovery.ps1 -Action self-test` | 8 项离线自测通过；状态 `self_test_passed`，`network_touched=false`。含锁定日志更新失败后旧记录仍保留。 |
| `python -m unittest discover -s validation/phase0/tests -v` | 恢复候选记录时 65 项通过；加入 origin failure matrix 后当前合集 73 项通过。 |
| Python `py_compile` | lab、origin 及其测试文件通过。 |
| PowerShell parser | `network_recovery.ps1` 解析通过。 |
| `python validation/phase0/lab.py` | 按设计 exit 2；四项仍为 `unverified`。 |
| 系统网络 | 未读取/写入系统代理、路由或 DNS；未启动 watchdog、TUN、服务或监听器。 |

**限制：**这仍只是日志/恢复决策候选，不是可用的恢复组件。纯 Python 状态机没有持久化，PowerShell helper 尚未连接真实写入适配器；没有并发 CAS/跨进程锁和掉电恢复证明。缺少受 allowlist 约束的 apply/recover 系统适配器、独立 watchdog/登录恢复入口、权限与互斥控制、真实网络三项连通观测、崩溃/重启测试、隔离接口身份以及用户模式恢复演练。journal 的 interface index 和 owner PID 也不能证明网卡/进程所有权，运行适配器需额外绑定接口 GUID/PnP ID 与进程创建时间/镜像摘要。不能用它在当前主机接管网络；真实 `apply` / `recover` 保持禁用。当前系统存在活动 Meta 默认路由、WLAN、Tailscale 与 WSL 网络，不能从静态/模拟测试推断恢复成功。P0-4 及全部阶段门槛继续 `unverified`。
