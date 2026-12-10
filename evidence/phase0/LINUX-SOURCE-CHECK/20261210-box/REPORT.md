# 阶段 0 · Linux box 源码级复核（不是 VM 门槛证据）

> 本报告只记录 2026-12-10 在 Linux box 上实际跑出的结果。计划要求 P0-1～P0-4 在授权的可回滚 Windows x64 VM 上运行；本跑次没有 VM，四项门槛一律 `unverified`，不放行。

## 候选身份

| 字段 | 值 |
|---|---|
| `sourceCommit`（clasho-public） | `e47e53fcfd47d83b3c8542868c866aa59c1ec21a`（= 用户本机未提交改动快照，GitHub 分支 `wip/local-snapshot-20261210`）+ box 分支 `box/dev` 上的测试修复提交 |
| `releaseId` | `null` |
| 平台 / 架构 | Linux 6.12 x86_64（Debian 13.8）——**不是 Windows x64** |
| NewAPI 源码 | `04dfcbb7128982d78b63a2ecb15f6d20c7305f44` + `validation/phase0/patches/newapi-managed.patch`（sha256 `73aede9c21605fc3b487c3447d7d435f643b6d42c776fde0cbc2bc00c44a4c14`） |
| 工具 | go1.26.10 linux/amd64（GOTOOLCHAIN 固定）、Python 3.13.5（计划要求 3.12，未冒充）、bun 1.4.4（未构建 web） |
| 锁文件摘要 | pnpm-lock.yaml `ff6290ed…bc0d4`；src-tauri/Cargo.lock `cc63fd5f…93fda` |

## 用例

| `caseId` | `expected` | `observed` | `result` | `evidenceRef` |
|---|---|---|---|---|
| `lab-preflight` | 模板锁预检返回 exit 2 / unverified | exit 2，`status: unverified`，四项门槛 `unverified` | `pass`（仅仪器自检，非门槛） | `python3 validation/phase0/lab.py` |
| `harness-unittests` | 离线 harness 单测全绿 | Ran 73：64 通过，9 跳过（均为 “Windows PowerShell is required”），0 失败 | `pass`（仅源码） | `python3 -m unittest discover -s validation/phase0/tests -v` |
| `newapi-patch-applies` | 补丁可无冲突套用到固定提交 | `git apply --check` 通过 | `pass`（仅源码） | — |
| `newapi-managed-targeted` | 受管补丁的 9 个聚焦测试通过 | main 4 + controller 4 + model 1 = 9 PASS / 0 FAIL | `pass`（仅源码，Linux） | 计划中 `go test -v . ./controller ./model -run 'Test(ReadManagedBootstrap|…)'` |
| `newapi-full-controller-model` | 完整 controller/model 套件 | `ok controller 46.8s`、`ok model 10.4s`，exit 0 | `pass`（仅源码，Linux） | `go test ./controller ./model -count=1` |
| `P0-1` 受管初始化与实例身份 | VM 内负对照 + 恢复/竞争用例 | 未运行（无 VM） | `unverified` | — |
| `P0-2` 同域渠道与必经代理隔离 | 双出口独立计数 | 未运行（无 VM、无实验私网） | `unverified` | — |
| `P0-3` 防重放 | 四个故障点计数 | 未运行（无 VM） | `unverified` | — |
| `P0-4` Windows 代理/路由/DNS 恢复 | 30 s 内读回原值 | 未运行（Windows 专属） | `unverified` | — |

注：`newapi-full-controller-model` 首次在 Linux 上整套通过。2026-12-08 在 Windows 上那次约 543 秒的失败，原因仍未知；本次结果不能证明 Windows 上也会通过。
web/dist 只放了一个占位 `index.html` 以满足 Go embed，没有执行 bun web 构建。

## 失效与未覆盖

- 本跑次未覆盖：VM 授权/快照、实验 CA、出口 A/B、Mihomo、真实 NewAPI 进程启动、端口占用负对照、Windows ACL、PowerShell 恢复组件。
- 变更后需重验：补丁、NewAPI 提交、Go 版本变化时重跑以上源码测试。

## 汇总

- pass（源码级）：5
- fail：0
- unverified（门槛）：4（P0-1～P0-4）
- 是否主张放行阶段 0：**否**
