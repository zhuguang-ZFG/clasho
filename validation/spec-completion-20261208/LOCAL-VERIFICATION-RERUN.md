# 本机验证续跑记录 — 2026-12-08

范围：只执行本机源码/类型/单元测试与只读预检。未启动 NewAPI 或 HTTPS 源站，未创建监听器，未改 DNS、路由、系统代理、防火墙或证书信任。

| 检查 | 结果 |
|---|---|
| `python -m unittest discover -s validation/phase0/tests -v`（Python 3.13.14） | 25 项通过；日志 `local-phase0-tests-rerun.log` |
| `python -m py_compile validation/phase0/lab.py validation/phase0/origin.py validation/phase0/tests/test_lab.py validation/phase0/tests/test_origin.py` | 通过；日志 `local-phase0-pycompile.log` |
| `python validation/phase0/lab.py` | 预期 exit 2；状态 `unverified`，P0-1 至 P0-4 均 `unverified`；输出 `local-phase0-readiness-rerun.json` |
| `pnpm typecheck` | 通过 |
| `pnpm test:unit` | 失败：368 个文件中 361 通过、7 失败；4,959 项中 4,923 通过、36 失败。可见失败包括 Pi/Qoder 表单用例的 5 秒超时，以及 CI workflow 用例在当前 Windows 本机缺少 Bash/`gh`。Vitest 进程完整结束，退出码 1。 |
| Phase 0 本机 harness 合集 | 后续补入 bootstrap（8项）、egress（6项）、no-replay（8项）、recovery（9项）、纯内存 recovery contract（9项）和 origin failure matrix（8项）；`python -m unittest discover -s validation/phase0/tests -v` 共 **73 项通过**，`py_compile` 通过。均为源码/合成检查，不代替真实仪器。 |
| Windows 恢复候选 | 新增 offline journal/决策候选；当前 self-test 8 项。实现、审查限制见 [`LOCAL-RECOVERY-CANDIDATE.md`](LOCAL-RECOVERY-CANDIDATE.md)。`apply`/`recover` 明确禁用，未实施任何系统网络变更。 |

边界：阶段 0 计划要求先实现并验证可用恢复组件，然后才测代理、路由、DNS/TUN 接管。当前仅完成离线 journal/决策候选；尚无隔离适配器、watchdog、登录恢复、权限/互斥控制、VM 快照和实验网络，因此不能接管主机网络。P0-1 至 P0-4 均保持未验证。本机单测不能替代真实崩溃恢复实测。
