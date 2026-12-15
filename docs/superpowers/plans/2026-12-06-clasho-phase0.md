# Clasho 阶段 0：隔离可行性 Implementation Plan

> 2026-12-14 状态：本计划整体归档为历史实验记录。NewAPI 实现、补丁与分发已取消；以下旧任务与放行关系均不适用于当前产品，不再执行，也不作为 Pi 或当前发行依赖。网络功能仍暂停；恢复时另立当前候选计划。当前 Pi 使用本机 AgentGateway 与回环受控假上游独立验证。


**Goal:** 在不接管现有系统的前提下，证明托管初始化、同域渠道出站、防重放、Windows 网络恢复四项契约可实现。

**Architecture:** 一个可恢复快照的 Windows x64 虚拟机运行固定版本的托管候选与验证程序；同一专用网络上的受控上游负责记录收到的请求、出口及故障阶段。四项分别出具运行证据，所有门槛通过后才开始 Clasho 的 Pi 产品链。

**Tech Stack:** Windows x64、Git、Python 3.12（标准库 `unittest`）、PowerShell、Go 1.26.10、Bun 1.4.4、固定版本 NewAPI 与 Mihomo。

**Spec:** [Clasho 设计稿](../specs/2026-12-06-clasho-design.md)。本计划只覆盖「固定实现基线」；不授权产品实现、上线、旧工具退役或修改本机网络。现有 HTML 原型不是运行证据。

## Global Constraints

- Clasho 是计划、验证源码和锁定清单的归属；`<legacy-ops-root>` 仅供参考，不建分支、不覆盖已安装程序。
- 产品边界仍是一个安装包、主窗口、托盘和更新入口；本计划不以同时启动多个旧客户端证明单 App。
- 仅使用明确授权的实验 VM、隔离数据目录和实验凭证。Windows 系统代理、路由、DNS、提权、强制结束和重启测试只能在该 VM 执行。禁止使用现有 NewAPI、Mihomo、Pi/OMP、订阅或用户数据。
- 实验 VM 可以运行在操作员当前使用的这台电脑上，不要求第二台实体电脑；宿主机不得充当测试 guest，VM 必须有可回滚快照、独立测试账户和专用私网。
- 拉取依赖发生在 VM 的准备阶段；运行阶段仅允许实验私网及回环，禁止走真实上游。上游、出口与实验 CA 由实验环境控制；不关闭证书校验、不改变宿主信任或网络策略。
- 不修改或替换操作员已有的测试策略、运行器和断言。新增验证文件先提交审查，在新用户轮次形成认可的基线；`task_verify` 无检查时仍记未验证，不替换成成功。
- 实验文件、日志、配置快照和子进程仅按本次运行的所有权标识处理。入库证据只含版本、脱敏标识、状态、计数与耗时；不含凭证、认证头、代理 URL 的认证部分、请求正文或真实配置。

## Review Focus

- **P0-1：** 端口有 HTTP 响应但属于其他进程，以及首次初始化中断后数据库已有管理员；分别验证不发送凭证及复用原凭证。
- **P0-2：** 两个渠道共用同一个 HTTPS 源站、一个策略变为空组或失去代理；同时看两条出口与直连计数，而不是只看渠道状态。
- **P0-3：** 上游已收完整请求但一个事件都没返回；调用次数不能因超时、连接池或替代渠道而增加。
- **P0-4：** 网络写入成功但进程在记录确认前退出，或者外部客户端在恢复前修改设置；解决半写不等于覆盖其他所有者。
- **P0-4：** 恢复组件暂不可用、权限丢失或 Windows 重启；未恢复时必须阻止再次接管，恢复后还要验证真实连通。

## 固定输入与文件职责

下表是此次验证的**起始基线**，不是发版承诺。替换任何候选或补丁均记录新提交/产物哈希，并重跑受影响的门槛。

| 组件 | 验证基线 | 用途 |
|---|---|---|
| [CC Switch v4.0.48](https://github.com/farion1231/cc-switch/tree/73ce411e2c987dca21628678e731b947eb91b4b3) | `73ce411e2c987dca21628678e731b947eb91b4b3` · MIT | 确认后续桌面基线；本阶段不要求构建桌面产品。 |
| [Magpie v0.1.5812](https://github.com/yetone/magpie/tree/97651b1b9b77e63ca939e9bfbbbe56a4a4f54ebb) | `97651b1b9b77e63ca939e9bfbbbe56a4a4f54ebb` · MIT | 交互与适配参考；本阶段不运行其客户端。 |
| [NewAPI v1.0.0-rc.52](https://github.com/QuantumNous/new-api/tree/04dfcbb7128982d78b63a2ecb15f6d20c7305f44) | `04dfcbb7128982d78b63a2ecb15f6d20c7305f44` · AGPL-3.0 | 从锁定源码构建受管候选。构建工具取该提交 `go.mod`、`web/package.json` 声明值；记录实际工具版本、补丁和 exe SHA-256。 |
| [Mihomo v1.19.34](https://github.com/MetaCubeX/mihomo/tree/0455d0d28c4526937380505153e65a843d8612e8) | `0455d0d28c4526937380505153e65a843d8612e8` · [GPL-3.0](https://github.com/MetaCubeX/mihomo/blob/0455d0d28c4526937380505153e65a843d8612e8/LICENSE) | Windows amd64 ZIP；[发行页](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.34)公布的 ZIP SHA-256 为 `f6b855de8722781caea62686f0301f89625fc558d48c1103ffdd98dad7f7f488`。验下载包，再记录解压后的 exe 哈希和附带组件。 |

下列路径在执行时创建，不是现有文件。`validation/phase0/` 只存验证源码和脱敏记录；源码检出、产物、实验数据与私密日志放在 VM 上每次运行新建的 `CLASHO_P0_ROOT` 下。

| 路径 | 职责 |
|---|---|
| `validation/phase0/inputs.lock.json`、`patches/newapi-managed.patch`（相对 `validation/phase0/`） | 记录固定提交、VM 构建、工具与文件摘要；补丁只包含证明托管契约必须的改动，并标明原提交。 |
| `validation/phase0/lab.py`、`origin.py` | 前者管理自有进程、临时数据和证据写入；后者在实验网络中提供同证书同域的可计数 HTTPS 上游与两个独立出口。 |
| `validation/phase0/test_bootstrap.py`、`test_egress.py`、`test_no_replay.py`、`test_windows_recovery.py`（后三个同目录） | 各独立验证一项门槛；只读采集结果不可代替观测断言。 |
| `validation/phase0/network_recovery.ps1` | 阶段 0 的原生恢复候选，独立于实验启动器和 Mihomo，供 P0-4 测量；不是产品安装器或常驻服务。 |
| `validation/phase0/local_proxy_only_probe.ps1` | 补充的本机代理专测探针：只验证 WinINet 代理设置、系统代理客户端命中和代理回环连通；live 模式仅限同机独立临时 Windows 用户配置或隔离 VM，不改 DNS、路由或 TUN。默认 `self-test` 不访问注册表或网络。 |

证据契约：每项用例记录 `gate`、`case`、`status`（`pass` / `fail` / `blocked`）、`artifact_sha256`、`observations`、`elapsed_ms`；恢复用例另记读回结果与冲突项。输出位于 `CLASHO_P0_ROOT/evidence/<run-id>/`，可审查报告另行脱敏。不完整、缺环境或负对照无效一律不是 `pass`。

## 任务 0：建立隔离环境和仪器负对照

- [x] 准备一台可回滚快照的 Windows x64 VM，使用独立测试账户和专用私网。为初始无变更状态建快照；确认宿主上的旧服务和配置不挂载进 VM，实验运行不访问公网。
- [x] 按表下载或检出固定输入，核对 ZIP 哈希、源码提交和相应许可证。NewAPI 在固定源码的 `web/` 运行 `bun install --frozen-lockfile`、`bun run build`，再于源码根目录构建 Windows 可执行文件。写入锁：输入与构建哈希、VM 版本、工具版本、实验网段与端口。测试阶段不使用浮动版本或未校验产物。
- [x] 在 `origin.py` 完成一个 HTTPS 实验源站 `relay.clasho.test` 和两个可独立停用的实验出站。公网不可达；VM **可直达这个实验源站**以检验是否偷走直连。两个出口使用可独立观测的源地址；源站按探针请求标识记录直达、出口 A、出口 B 及是否读完请求。只信任实验 CA；记录专网防火墙和源站授权范围，不弱化宿主安全策略。
- [x] 在 `lab.py` 为自有进程记录启动凭证引用、进程创建身份、端口及退出；`capture(case, status, observations)` 写一条脱敏证据。预检必须以三个已知请求分别走直达、A、B，得到计数各 `1`，并确认错误证书无法完成连接。无法区分出口或信任验证未生效时，不运行后续用例。

## P0-1：托管初始化与实例身份

**输入／接口：** `test_bootstrap.py` 验证 `launch_managed(instance_dir, credential_ref)` 的可观察结果：只有本次候选进程拥有监听且认证探测成功才进入 `ready`；失败返回具体原因，不修改已存在实例。提供给 P0-2/P0-3 的是这一门槛通过的托管构建，不是未保护的上游发行件。

- [x] 写负对照：使用无凭证客户端请求候选的管理初始化入口，实验独占且只验证拒绝或路由不可用；不创建实验外账号。另用自有无关 HTTP 监听器占用预期端口，记录它收到的请求和是否收到任何认证字段。锁定源码注册了 `POST /api/setup`，不能仅凭端口回环就视为保护。
- [x] 实现托管候选：对比 `main.go` 的资源初始化、`controller/setup.go` 和 `router/api-router.go`。持久化随机管理员凭证后，通过启动器私有的继承输入管道一次性传给托管进程；不放在命令行、可公开接口或日志。候选在接受 HTTP 管理连接前完成或恢复初始化；托管模式不存在匿名写入管理员入口，不进入默认账号路径。管理连接在发送凭证前验证当前进程、监听归属及服务端身份（以启动时绑定的私有 TLS 信任为实验方案）。启动中断时验证同一实例和原凭证，不新建或重置已有管理员。
- [x] 写恢复与竞争用例：首次启动同时探测未授权路径；分别在持久化凭证后、管理员落库后中断进程，再用同一实例目录重启；加入错误凭证和端口占用。预期：正常及恢复后各只有一个原管理员且原凭证有效；未授权者不会创建管理员；占用者不收到凭证、不被停止；错误实例不获 `ready`，不改 Agent 或网络。
- [x] 在 VM 运行 `python -m unittest discover -s validation/phase0 -p test_bootstrap.py -v`。记录保护失败负对照与修正候选的可观察差异。失败时不以缩短匿名开放窗口代替保护，不把回环 200 当通过。

## P0-2：同域渠道与必经代理隔离

**输入／接口：** 使用 P0-1 候选。渠道 A、B 的上游地址均为 `relay.clasho.test`，模型 ID 均为 `clasho-probe`；以测试分组与令牌分别限定只能命中指定渠道。证据按 `backendInstanceId + channelId`、`policyId` 和策略版本归档。

- [x] `test_egress.py` 先建错配负对照：两个渠道都指向策略 A，B 请求实际从 A 出口到达，断言能捕获错误。构建正式配置时用两个独立回环 HTTP 入站分别固定到两个 Mihomo 策略组，启用独立认证，把各自监听器写入对应 NewAPI 渠道，读回绑定；不使用共享域名规则或系统代理兜底。
- [x] 正向用例：用 A、B 令牌各发一个编号请求。源站仅见 A 出口一次、B 出口一次、直达零次；监听器认证与已配置组的读回不能代替出口证据。无效认证和端口失效时对应请求失败，不抵达源站。
- [x] 失败与变更用例：分别使 A 入站不可达、A 组变为空、A 绑定更新结果不明，在每种情况下重新验证。前两种要求 A 源站计数零、B 仍经 B 成功、直达零；结果不明时暂停 A 的新请求，保留新旧监听，按读回恢复旧绑定或完成新绑定。用一条受控流跨越切换边界，观察旧流在原策略内完成或到期中断，新请求只走新版本，不重放、不把复用连接猜成某次请求的实际节点。
- [x] 在 VM 运行 `python -m unittest discover -s validation/phase0 -p test_egress.py -v`。任一 `DIRECT` 或空组默认出口命中即失败；没有同域双出口与断路后的独立计数，不核准策略绑定。

## P0-3：请求交付边界与防重放

**输入／接口：** P0-1 候选与任务 0 的源站。源站按请求标识记录 `received`（完整请求已收到）、连接终止与首个 SSE 事件。测试分组中设置同模型的主渠道与替代渠道，独立计数。阶段 0 只证明一个受控请求路径，不替代后续真实 Pi/OMP 的 SDK 重试和 Agent 入口验收。

- [x] `test_no_replay.py` 注册四个故障点：拨号前失败；源站读完请求但不返回响应头；发出首个 SSE 事件后断流；返回明确 `429` 与 `Retry-After`。另测客户端主动取消未完成的 SSE。先记录固定上游构建的实际行为；只有断言捕获重放才视为有效失败，不预设上游一定会重放。
- [x] 托管构建冻结未证明安全的重试；检查 `controller/relay.go`、`relay/channel/api_request.go` 及传输层重新发送路径。拨号前失败的原渠道必须收到 `0` 次；只在能证明未发送时才可在期限内让合格备选收到至多 `1` 次。禁止因未收到首包、丢失响应头、明确定态错误或客户端取消重新提交。验证程序对每个用例只发一次入站请求；不替产品承诺外部客户端也只发一次。
- [x] 断言：已受理的两种断流形态各在主渠道收到 `1` 次、备用 `0` 次；首包前结果未知与已开始输出的中断分别可辨；`429` 保留限流语义，仍无重发；取消后 App 一侧的连接回收，备用 `0` 次，不断言上游取消计费。补一次预热连接场景，不能只测新连接。
- [x] 在 VM 运行 `python -m unittest discover -s validation/phase0 -p test_no_replay.py -v`。源站计数超过上限、错误语义被抹掉或无法判定交付阶段时，禁止启用对应重试路径；按设计把未知结果当未知。

## P0-4：Windows 代理、路由与 DNS 崩溃恢复

**输入／接口：** 授权的 Windows VM 和快照。`network_recovery.ps1` 提供可检查的 `apply` / `recover` / `inspect` 三个实验动作：接管前记原值与目标值，修改后读回，恢复时逐项比较当前值；报告 `restored`、`conflict`、`pending`。独立恢复进程持锁；登录恢复入口仅在 VM 内配置。

> **本机补充探针（2026-12-14）：** `local_proxy_only_probe.ps1 -Action self-test` 的 10 项离线检查通过，未访问注册表和网络；这只证明探针的本地拒绝与恢复决策逻辑，不证明系统代理写回、客户端命中或代理连通。另运行同一脚本的 `-Action loopback-test`，使用进程内显式代理。非 AI HTTP 客户端经回环代理到达回环源站，代理和源站各命中 1 次，nonce 匹配。该用例不写系统设置，system_proxy_verified=false。系统默认代理的 live 测量必须在这台电脑上的独立临时 Windows 用户配置或获批隔离 VM 运行，并在开始时读回、结束时恢复和读回。当前执行身份是日常登录用户，没有可用的临时测试用户配置，因此本轮没有运行 live 模式、没有修改代理设置；当日三个子项保持 `unverified`。**后续（2026-12-15）**：经用户授权后以一次性本地用户完成 live 实测并通过，见下方 P0-4 条目。

- [x] `test_windows_recovery.py` 在 P0-4 中观测测试目的路由、实验 DNS 应答，以及代理/路由/DNS 的恢复读回；`p0-4-tun.json` 记录 `route_via_tun=true`、`dns_before`/`dns_answer`，`p0-4-reboot.json` 记录 `ProxyServer`/`ProxyEnable`、route、DNS 的 `restored` 条目。
- [x] P0-4 三项计划级子项已于 2026-12-15 在本机独立临时 Windows 用户配置中实测通过：写入读回、`proxy_hits=1`、`origin_hits=1`、`nonce_match=true`，且 watchdog 退出后五项读回均为 `<absent>`。做法、原始输出与实测暴露的两个探针缺陷修复见本文件任务 4 的 P0-4 条目。**2026-12-15 环境可行性实测**：探针 live 模式只写 `HKCU\...\Internet Settings` 并调 `wininet.dll!InternetSetOption`，本身不需要管理员；单机可行，所需的一次性用户配置已由用户授权的提升操作创建。本机 `Get-WindowsOptionalFeature -Online` 返回 `COMException: 请求的操作需要提升`，故 Windows Sandbox 功能状态无法在标准令牌下判定；`C:\Windows\System32\WindowsSandbox.exe` 不存在；`HvHost` 运行、`vmcompute` 停止、`vmms` 未安装；`D:\`、`D:\Users\clasho` 与探针脚本对 `BUILTIN\Users` 均为 `RX`，临时普通用户可读取执行。当前令牌的 `BUILTIN\Administrators` 为「只用于拒绝」，因此创建临时本地用户必须由所有者提升授权；`CodexSandboxOffline` 等既有沙箱账户无凭据且 profile ACL 拒绝访问，不借用。
- [x] 给实验恢复组件增加改动意图的持久化与读回：在每一个系统写操作之前先记录原值（含未设置）、目标、接口与所有者；进程失效后按值和所有权恢复。内核代写的 TUN 变更必须能在启用前给出可记录、可读回、可恢复的范围；不能准确确认就拒绝接管，记为此候选未通过 TUN 门槛。
- [x] 分开执行：写前停止、写后确认前结束实验启动器、活动时仅结束启动器、仅结束实验 Mihomo、结束恢复组件后重启 VM、另一测试进程改 DNS 或代理、恢复所需权限不可用。每次用全新数据和原始快照起步；重启用例将用例标识和期望写入实验目录，登录后继续核对，不先还原快照替代产品恢复。
- [x] 断言：恢复进程检测到失效后，未冲突且有权限的项在 `30 s` 内逐项读回原值并通过 `direct_tcp`、`route_removed`、`dns_resolution` 三项现有检查；重启恢复在允许新接管前完成；外部值保留并标冲突；权限不足保留 `pending`，不显示关闭成功；无关进程始终不停止。无法证明所有权的修改不得盲盖。若 VM 拒绝授权、权限不可得或无法实测 TUN，记录 `blocked`，不转到宿主上重试。

- [x] 在 VM 运行 `python -m unittest discover -s validation/phase0 -p test_windows_recovery.py -v`；报告重启前后证据。VM 快照只负责实验清场；人工复位和快照回滚都不是恢复组件通过的证据。

## 阶段 0 放行

### 2026-12-08 准备源码进度（历史）

已建立 [`validation/phase0/`](../../../validation/phase0/) 的固定输入模板、只读预检和脱敏用例记录器。实际产物摘要、VM 授权／快照及专网信息仍为 `null`；模板预检返回 `exit 2 / unverified`，四项门槛全部保留未验证。八项合成单测和独立源码复审覆盖输入拒绝、锁／产物绑定、字段允许列表及防覆盖，不能作为四项实验的运行证据。不在宿主执行网络接管。

同日新增同域 HTTPS 计数源和固定 NewAPI 受管初始化补丁；完整状态、调用说明、源码测试与复审见 [`validation/spec-completion-20261208/`](../../../validation/spec-completion-20261208/)。计数器仅按配置的 TCP peer 地址区分直达/A/B，未在本机监听；源站 25 项单测、Go/Bun 锁版本源码定向回归均不是 VM 运行门槛。补丁拒绝匿名 setup、从受控继承 stdin 读取限长凭据，并在 TLS/回环 listener 开始服务前创建或核验管理员，同时把运行时重试覆盖到 0（原持久选项不改写）；当时 P0-1 至 P0-4 全为 `unverified`。HTTP 传输透明重试、Windows 客户端对服务证书固定、private-directory ACL、端口归属负对照及双启动互斥仍需 VM 验收。受管候选源码完整 controller suite 曾有一次 543 秒失败且未能定位具体用例，定向受管测试通过；不得把两者等同于全量套件通过。

### 2026-12-09 VM 最终结果（4/4 PASS）

脱敏报告：[2026-12-09 最终报告](../../../evidence/phase0/2026-12-09-final-report.md)；机器可读状态见[final-status](../../../evidence/phase0/2026-12-09-final-status.json)。

- 同一输入锁 `28f24474a606b679c34639171f983576521abfefee7824258f4069c2726585d1` 与同一 ISO `3aedf0bd3bc9a4bd43ba546428aa2291889a040a25b54455b0fb943e3be9ef5b`。
- P0-1 30/30 + 8 单测；P0-2 15/15 + 14 cases + 6 单测；P0-3 7/7 + 8 cases + 8 单测；P0-4 46/46 + 9 单测；交叉绑定 16/16。
- VM Windows `10.0.26300`，可回滚快照 `installed`，禁止公网出口；快照 `SHA256SUMS` 54/54 通过，未掩码 URL userinfo 为 0。
- 失败快照 `067a`/`88a6` 的 P0-2 结论已撤回，不再计入。

- [x] 子验证全绿：四项报告指向同一输入锁及对应候选产物；P0-1 候选 exe 哈希与锁一致，P0-2/P0-3 verifier 校验锁哈希。更换后端补丁、网络内核、VM 基线或验证口径时才需重跑受影响门槛。
- [x] 对每项分开报告通过、失败与未验证，附脱敏证据；产品级未覆盖项已单列，不用 Phase 0 结果冒充。
- [x] 四个 verifier 均 PASS（P0-4 46/46），可启动下一阶段：[首条 Pi 桌面预览计划](2026-12-07-clasho-pi-desktop-preview.md)——在独立 Pi 配置档实现「建渠道 → 选模型 → Agent 反代 → 请求归因 → 恢复」。启动实施不等于产品放行，也不等于 Phase 0 全项完成。
- [x] P0-4 的三项计划级子项已在本机独立临时 Windows 用户配置中实测通过（2026-12-15）。做法：管理员提升后创建一次性本地用户，用 `Start-Process -Credential` 以该用户身份运行 `local_proxy_only_probe.ps1 -Action run -EnableLive -ConfirmDisposableProfile`，随后删除账户与 profile。实测记录：`whoami=朱光\p04v492311`、`USERPROFILE=C:\Users\p04v492311`（HKCU 独立）；`before` 五项均为 `<absent>`；探针输出 `{"proxy_hits":1,"origin_hits":1,"nonce_match":true}`；等待 watchdog 退出 6 秒后 `after` 五项仍全部 `<absent>`。即：系统代理接管有写入读回、非 AI 客户端（全新 Windows PowerShell 默认代理）命中计数为 1、经代理回环 nonce 匹配、原值恢复并读回。实测还暴露两个探针缺陷并已修复：①`(Get-Item 键).SetValue` 在 Windows PowerShell 5.1 必然失败，改为 `OpenSubKey(...,$true)`；②`Notify-WinInet` 会令 WinINet 把缓存的目标代理值写回 HKCU，撤销恢复——改为通知后重新校验并对被写回的值再恢复一次，且仅在确有恢复时通知，使 watchdog 的二次调用保持幂等。
- [ ] 许可证/构建风险处置仍开放：NewAPI AGPL-3.0、Mihomo GPL-3.0、Wintun provenance 的产品分发、源码提供义务与可复现构建审查须在发行前完成；该开放项不阻塞 Pi 预览实施，但阻塞产品发行。**范围更正（2026-12-15）**：NewAPI 托管/外部集成已于 2026-12-14 移出产品范围并由 `38f38ab` 整体删除，其 AGPL-3.0 分发风险随之不再适用于当前候选；Mihomo GPL-3.0 与 Wintun provenance 两项仍开放，发行前须完成审查。**2026-12-15 技术摘要（非法务意见）**：当前产品源码与构建脚本未检出 Mihomo/Wintun 引用；Mihomo v1.19.34（GPL-3.0，发布 ZIP SHA-256 `f6b855de8722781caea62686f0301f89625fc558d48c1103ffdd98dad7f7f488`）仅用于阶段 0 实验，Wintun DLL 仅来自实验机 Tailscale 安装。如未来发行包捆绑或下载二者，GPL-3.0 源码提供义务、Wintun provenance 与可复现构建仍需法务签署。**2026-12-16 技术清点复核**：产品路径（`src`、`src-tauri/src`、`Cargo.toml`、`tauri.conf.json`、`scripts`、`package.json`）对 Mihomo/Wintun 的引用为零命中，bundle 的 `resources` 与 `externalBin` 均为空；阶段 0 实验脚本中的引用不进入产品包。法律结论与发行放行仍需外部法务/构建审查，本项保持未勾选。
