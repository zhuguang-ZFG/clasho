# Clasho 内置 NewAPI 集成契约

## 目标与边界

Clasho 是 NewAPI 托管实例的唯一生命周期所有者：负责固定版本分发、私有数据目录、受保护的一次性管理员初始化、启动身份和就绪核验、显式启停与退出恢复。NewAPI 的管理 API 用于渠道和用量操作；Clasho 不直接编辑其数据库。NewAPI 仅接收来自受管 Agent 网关的推理请求，并按已验证的渠道策略访问上游。

进入工作台、读取 Agent 配置或打开设置**不得自动启动** NewAPI。托管与外部连接是不同模式：外部实例只能由用户明确选择并授权连接；Clasho 不为外部实例初始化管理员、提权、修改数据、接管端口或停止进程。不能证明安全能力的外部实例须标记为不受 Clasho 管理，不得冒充受管实例。

本契约细化[产品总规格的运行结构与首次启动身份](2026-12-06-clasho-design.md#运行结构)。阶段 0 的候选和四项验收是启用产品链的前置证据，不等同于本规格的产品实现或发行放行。

## 分发与数据

- 托管实例使用明确锁定并审核的 Windows x64 NewAPI 版本。安装清单绑定可执行文件、对应源码归档、Clasho 补丁、来源提交、构建工具、SHA-256、字节长度及许可证。对 NewAPI AGPL-3.0 改动提供适用条款要求的对应源码和构建说明；未完成许可与分发审查，不发布包含该组件的安装包。
- 资源解析只允许从 Tauri 资源目录中的固定相对路径读取，并在使用前校验 manifest、普通文件类型、路径无链接/穿越、架构和哈希。不得从 PATH、当前目录或用户任意路径静默回退。
- 运行数据位于 Clasho 用户私有配置目录下的独立 managed/NewAPI/instance-id 代际，和 Pi/OMP 用户配置、外部 NewAPI、共享工作目录隔离。目录 ACL 必须在首次创建凭据或启动进程前读回验证。
- 外部实例地址、证书身份与授权凭证单独保存和展示，不得复用托管实例标识、凭据或就绪状态。用户可分别提供管理访问令牌和模型 API 密钥，至少提供一项；两项能力独立探测：管理读取 `GET /api/channel/` 与 `GET /api/log/stat`，模型调用授权探测 `GET /v1/models`。任一项失败只把对应能力标为不可用，两项都失败才拒绝连接；不得用管理令牌替代模型密钥，也不得把模型密钥用于管理读取。能力探测和管理读取都不写远端数据。非回环地址必须通过系统 HTTPS 身份校验，回环可本地 HTTP；用户显式输入并确认地址后才连接。

## 初始化、启动与状态

1. 用户明确选择启用托管后端后，Clasho 检查固定资源及 manifest、私有目录 ACL、单实例锁、独立子进程作业/退出管理、回环 TLS 材料与服务证书 pin。任一检查无法证明即拒绝启动。
2. Clasho 生成不可预测的一次性管理员凭据并先写入受保护凭据存储，再通过仅供本次子进程继承的私有 stdin 管道传递。凭据不得出现在命令行、普通环境变量、可公开 HTTP 初始化路由或日志。托管进程在接受管理流量前完成或核验数据库初始化；中断后使用同一实例凭据核验，不重置现有管理员。
3. 就绪要求进程身份（启动标识和进程创建身份，不能只比 PID）、端口归属、受认证且证书固定的探测、数据目录和协议能力全部匹配。端口可连接、HTTP 200 或旧实例响应都不能代表就绪。
4. 进程退出、启动失败、权限不足、身份/哈希漂移、未知端口占用及初始化冲突都返回可区分状态；只回收本次确认由 Clasho 创建并持有的子进程。任何失败不得借用端口、停止外部进程、写 Agent 配置或启用系统网络接管。
5. 工作台页面进入只读取状态，不启动服务。退出、重启或升级前按退出契约停用自有实例或保留经验证的恢复入口；不得以杀进程/清空目录替代受管恢复。

状态至少区分 `unavailable`、`stopped`、`starting`、`ready`、`stopping`、`failed`、`conflict` 和 `pending_restore`，并提供不含秘密的原因、候选版本、实例代际和最近核验时间。`ready` 只能由当前启动代际的完整运行核验产生，不能由资源哈希验证单独产生。

## 请求与策略边界

Agent 只连接 Clasho 唯一的本地反代入口。Caller key 由 Clasho 绑定到实例/模型授权，在受管 Agent 子进程环境中按需注入；不写 Pi/OMP 配置文件、命令行或全局环境。NewAPI 渠道和用量经已认证的本地管理 API 操作，授权与读取均绑定 backend instance ID。

任何跨渠道重试必须满足[请求交付与防重放契约](2026-12-06-clasho-design.md)：只有能证明请求未发送时才允许有限重试；交付结果未知、首包前断流、已开始 SSE、明确错误或客户端取消都不得盲目重放。默认关闭未完成验证的自动重试。

## 受管进程启动契约

受管二进制必须由 Clasho 通过以下接口启动；它是 Clasho 补丁的一部分，随同版本 manifest 与源码归档审核。

- **命令与工作目录。** 不传参数；工作目录为实例私有数据目录。
- **环境（仅显式提供，不继承父进程）：** `CLASHO_MANAGED_MODE=1`、`HOST=127.0.0.1`、`PORT=<端口>`、`CLASHO_TLS_CERT=<实例目录>/tls.cert.pem`、`CLASHO_TLS_KEY=<实例目录>/tls.key.pem`、`CLASHO_PRIVATE_ROOT=<实例目录>`、`TEMP/TMP=<实例目录>/tmp`、`SystemRoot=<宿主系统目录>`。`SystemRoot` 与私有临时目录是 Windows 套接字和 SQLite 打开临时文件的硬性依赖；缺失 `SystemRoot` 时启动须以 `managed_backend_preflight_failed` 拒绝，除此之外不继承父进程环境。
- **实例代际记录。** 活动 UUID 保存在 `<应用配置目录>/managed/newapi/active-instance-id`，数据根 ACL 经读回验证。文件内容为无换行的小写标准 UUID；首次创建写同目录独占临时文件、flush 后原子 rename。缺文件时生成一次；链接、非普通文件或格式错误时拒绝启动并保留原文件，不静默换代。进程持有数据根的 `instance.lock` 到受管进程退出，以跨应用进程互斥；实例目录内仍持有独立锁。停止或应用重启不删除 UUID、数据库或 DPAPI 凭据。
- **NewAPI 持久认证密钥。** 在首次数据库迁移前，子进程在实例私有目录生成一个 32 字节随机密钥并以 64 位小写十六进制形式保存到 `session.secret`；实例目录 ACL 保护该文件。每次启动先读取并校验该文件，再设置进程内 `SESSION_SECRET`/`CRYPTO_SECRET` 等效值，供 JWT、刷新令牌、认证流程和 HMAC 验证跨重启稳定。不得从父进程继承或接受这两个环境变量，不得输出密钥。密钥缺失但数据库文件已存在、文件链接/非普通文件、格式损坏、读写或持久化失败时必须拒绝启动，不得静默生成替代密钥或改写损坏文件。停止或应用重启不得删除该密钥。
- **一次性管理员凭据。** 先写入受 DPAPI 保护的 `bootstrap.secret`，再由私有 stdin 管道传递一个有界 JSON 引导文档并关闭写端：`{"version":1,"username":"convia-root","password":"<64 位十六进制密钥>"}`。该值不出现在命令行、环境、普通 HTTP 路由或日志。同一实例代际重启复用同一凭据，不重置已有管理员。
- **就绪探测。** 子进程在 `127.0.0.1:<端口>` 上监听 TLS；`GET /api/status` 返回 200，且 `POST /api/convia/probe` 用上述凭据返回 200 且响应体 `{"success":true}`。该探测是受管模式专用路由，只校验根用户凭据，不创建登录会话、不写 `user_sessions`、不返回令牌，因此重复启动不会耗尽账户的活跃会话上限；非受管模式返回 404。监督器请求不携带 `Authorization`，探测本身不产生访问令牌审计记录；只有其他调用方自行携带有效个人访问令牌时，`/api` 组既有的访问令牌审计中间件才会记录该请求。`ready` 同时要求进程身份（PID、创建时间、镜像路径）、端口归属等于本次子进程、证书 pin 通过的握手和这两个响应全部成立，缺一即不成立。固定候选（`v1.0.0-rc.52`，sourceCommit `04dfcbb7…`）没有 `GET /api/convia/status` 的实例回显；凭据探测成功已证明本次实例接受同一份持久密钥与凭据，因此不再要求 `instanceId` 回显。
- **生命周期归属。** 子进程创建为挂起态并先加入 kill-on-close 作业对象，再恢复执行；停止/应用退出时只关闭该作业对象，不按端口结束无关进程。跨应用数据根锁和实例锁由 watchdog 持有，直至它观察到子进程退出后释放；关闭作业对象开始清理但尚未观察到子进程退出时，不能提前准入另一启动者。

## Windows 托管后端可执行代码契约

### 1. 范围与触发

本节约束 Windows 受管 NewAPI 的 Rust supervisor、Tauri 命令、前端状态解析和设置页。新增或修改生命周期状态、进程环境、引导凭据、就绪探测、快照字段或用户启停行为时，必须同时更新本节及其 Rust/前端测试。它描述实现接口，不代表发行包已获准启动。

### 2. 命令和数据签名

前端不传命令参数；Tauri 只接受 `main` WebView。三个命令分别只读状态、显式启动和显式停止本进程创建的子进程。Rust 命令的结果为 `Result<ManagedNewApiStatus, &'static str>`；拒绝调用或无法取得资源目录时，invoke 以错误拒绝，不返回伪造快照。

前端收到的快照固定包含以下七个 camelCase 字段，不得添加秘密或把缺字段默认为成功：

```ts
interface ManagedNewApiStatus {
  state: "unavailable" | "stopped" | "starting" | "ready" | "stopping"
    | "failed" | "conflict" | "pending_restore";
  reason: string;
  version: string | null;
  executableSha256: string | null;
  instanceId: string | null;
  port: number | null;
  lastVerifiedUnix: number | null;
}
```

`reason` 是 3–64 个小写 ASCII 字母、数字或下划线；摘要是 64 位小写十六进制；`instanceId` 是 UUID；端口范围为 `1..65535`；时间是非负整数 Unix 秒。所有字段必须存在，即使值为 `null`。`ready` 必须带有 `instanceId`、`port` 和 `lastVerifiedUnix`；`starting` 必须带有 `instanceId`。任何不符合该形状的响应都以 `managed_newapi_status_invalid` 拒绝。

### 3. 启动与状态契约

- 多个并发 `managed_newapi_start` 调用必须由启动门串行化；首个调用存入本次运行对象后，后续调用返回同一快照，不能因不同 UUID 创建多个进程。`stopped` 可以启动；`failed` 只有在本次子进程已被回收后才允许显式重试；`conflict` 与 `pending_restore` 必须先完成冲突清理/恢复核验，不能直接提供启动操作或覆盖原状态。`starting` 与 `ready` 可停止，其他状态不可停止。
- 启动前必须通过固定资源清单、候选接受标记、哈希/字节长度、私有目录 ACL、单实例锁、作业对象和 TLS pin 检查。工作目录是该实例私有目录；仅传入上一节列出的环境键，不继承父环境。创建 `<实例目录>/tmp`。缺少父进程 `SystemRoot` 时必须在创建子进程前失败关闭。
- 引导文档的唯一 schema 为 `{"version":1,"username":"convia-root","password":"<64 位小写十六进制>"}`。密码是 32 字节随机凭据的十六进制编码；先将原始凭据按实例 UUID entropy 使用 DPAPI 保护并原子写入该代际 `bootstrap.secret`，再经仅传给该子进程的 stdin 管道发送 JSON，关闭写端表示 EOF。凭据不得进入 argv、环境、日志或普通初始化 HTTP 路由。同一 UUID 代际已存在有效 DPAPI 凭据时必须复用，不得重置管理员；文件链接、DPAPI 解密失败或明文长度错误时拒绝启动且不覆盖原文件。
- 选择的端口必须由本次子进程拥有。启动就绪窗口为 30 秒；监督器在探测间隔 100 毫秒时检查窗口，已开始的 TLS/HTTP 探测对可跨过窗口边界完成。每个 HTTP 请求的连接、读写超时为 3 秒，每个响应读取上限为 8 KiB。就绪探测核对 PID、进程创建时间和镜像路径、端口所有者、证书 pin；随后分别通过该 TLS 连接请求 `GET /api/status` 和携带管理员用户名/密码 JSON 的 `POST /api/convia/probe`，两个响应的 HTTP 状态码都必须为 200，且探测响应体必须为 `{"success":true}`。NewAPI 候选不回显实例 UUID；没有上述全部证据不得发布 `ready`。到达 `ready` 后 watchdog 监测子进程退出和显式停止，不持续重做 HTTP/TLS 健康检查；`lastVerifiedUnix` 表示启动核验时间，不是健康租约。
- `stop` 和应用退出只能关闭本进程持有的作业对象；不能按端口、镜像名或 PID 搜索并结束其他进程。两层锁由 watchdog 保留，直至其观察到子进程退出。快照永不包含管理员密码、bootstrap 内容、TLS 私钥或凭据探测响应正文。

### 4. 校验与错误矩阵

| 条件 | 后端结果 | 前端行为 |
|---|---|---|
| manifest/可执行文件缺失 | `unavailable / managed_backend_not_packaged` | 禁用启动，说明组件未打包 |
| 接受标记不是 `accepted`，或 runtime/package 未接受 | `unavailable / managed_backend_candidate_unaccepted` | 禁用启动，显示不可用原因 |
| 已有应用进程持有数据根启动锁 | `failed / managed_backend_instance_busy` | 展示“另一进程正在管理”并允许稍后显式重试 |
| 活动代际标记链接、类型错误或格式错误 | `failed / managed_backend_generation_invalid`，不启动子进程、不改写标记 | 展示需要恢复的原因；重试前由用户/恢复流程修复标记 |
| 同一代际的 DPAPI 凭据无法解密或格式错误 | `failed / managed_backend_credential_failed`，不覆盖凭据、不重置管理员 | 展示安全启动失败；不得自动创建新代际绕过错误 |
| 可执行文件、源码归档或补丁哈希/长度不匹配 | `unavailable / managed_backend_digest_mismatch` | 禁用启动，显示完整性错误 |
| manifest、资源根或路径无效 | `unavailable`，使用对应资源原因或 `managed_backend_bundle_invalid` | 禁用启动；不显示原始未知原因 |
| 私有 ACL、凭据、TLS、端口、作业或进程启动失败 | `failed`，使用 `managed_backend_private_data_unavailable`、`managed_backend_credential_failed`、`managed_backend_tls_material_failed`、`managed_backend_port_unavailable`、`managed_backend_preflight_failed` 或 `managed_backend_launch_failed`；监控线程无法创建时为 `managed_backend_watchdog_unavailable` | 保留状态并展示已知原因的本地化文案；不得提示已启动 |
| PID/创建时间/镜像、端口所有者、TLS pin 或任一探测不符；30 秒内未就绪 | `failed / managed_backend_readiness_failed`，子进程退出则为 `managed_backend_child_exited` 或 `managed_backend_child_lost` | 不显示就绪；只回收归属于本次作业的进程 |
| 快照字段缺失、额外、类型错误或状态约束不满足 | 前端拒绝为 `managed_newapi_status_invalid` | 显示读取失败，不沿用旧快照冒充当前状态 |
| Tauri 调用来自非 `main` WebView | invoke 拒绝 `workbench_access_denied` | 不执行状态/启停命令 |

状态集合预留 `conflict` 和 `pending_restore`，供冲突/恢复实现使用；在监督器没有实际证据产出前，不能把它们作为当前运行结果或成功状态。

### 5. Good / Base / Bad 用例

- **Good：** 发行清单已接受且全部制品校验通过；私有 ACL 与凭据写入成功；本次子进程通过身份、端口、TLS pin、状态和管理员根凭据探测核验。快照只有在此后才是带 UUID、端口和核验时间的 `ready`。
- **Base：** 当前候选清单是 `staged_only`、`runtimeEnabled=false`、`packageAccepted=false`。状态必须是 `unavailable`，原因是 `managed_backend_candidate_unaccepted`，用户不能通过设置页启动它。
- **Bad：** 另一个进程占用端口、TLS 证书不匹配、凭据探测不是 200 或未返回 `success`、子进程提前退出或响应无效。不得因端口可连接、单个 200、资源哈希有效或启动按钮点击而显示 `ready`，也不得结束无关占用者。

### 6. 必需测试与断言点

- Rust：`cargo test managed_newapi --lib`。断言环境键/私有临时目录准确、缺失 `SystemRoot` 时启动规格构建失败、引导 JSON 固定且密钥为 64 位十六进制、HTTP 非 200/超限响应被拒、资源错误映射稳定、`staged_only` 不会创建活动代际或启动进程、代际标记原子落盘并在新 supervisor 对象中复用、无效标记/DPAPI 凭据不被覆盖、同代际凭据被复用、跨进程锁阻止并行实例、冲突/恢复状态不能被启动覆盖、启动后立即退出不会进入 `ready`、就绪只接受 `{"success":true}` 的凭据探测响应。
- 受管候选：`POST /api/convia/probe` 仅在受管模式注册生效，只校验根用户凭据并返回 `{"success":true}`，不创建登录会话、不写 `user_sessions`、不返回令牌；非受管模式返回 404。Go 测试覆盖错误密码、缺失字段、非根用户和受管/非受管模式；真实候选冒烟在插入 50 个活跃会话后仍必须通过就绪探测，证明重复启动不会耗尽会话上限。候选构建脚本在打包前必须运行上述 Go 回归（含 `./router` 的路由范围测试）与 `go vet`，任一失败即终止构建。
- 外部 NewAPI：`cargo test external_newapi --lib`。断言连接分别保存管理令牌和模型密钥、任一项失败只禁用对应能力、两项都失败拒绝连接、令牌/密钥不出现在快照、能力探测只发 GET，并覆盖 `GET /v1/models` 成功与 401/超时。
- 前端：`pnpm test:unit tests/components/ManagedBackendSettings.test.tsx tests/lib/managedNewApi.test.ts`。断言挂载只调用 status、只有点击才调用 start、`failed` 可显式重试、`conflict`/`pending_restore` 禁用启动、仅 `ready`/`starting` 可停止、过渡态重读、`unavailable` 禁用启动、外部实例凭据表单与托管启停分离、外部实例分别显示管理/模型能力、管理不可用时隐藏渠道与用量、外部渠道列表只读且不出现启停按钮、普通状态不暴露原始 reason；状态 API 验证器拒绝额外键、错误摘要/UUID/端口/时间以及不完整的 `ready`。
- 前端类型：`pnpm typecheck`。断言快照字段和状态联合与 Rust camelCase 序列化一致。
- 以上本机单元/组件测试不替代真实候选启动、真实 Windows 端口归属负对照、数据库目录读回或许可/分发审核；没有独立证据时相应门槛保持 `unverified`。

### 7. 错误与正确模式

#### 错误

```tsx
// 错误：组件挂载就启动；命令返回也不等于 ready。
useEffect(() => {
  void startManagedNewApi();
}, []);
```

#### 正确

```tsx
// 正确：挂载时只读；startManagedNewApi 只绑定到显式用户操作。
useEffect(() => {
  void readManagedNewApiStatus();
}, []);

<button onClick={() => void startManagedNewApi()}>启动</button>
```

界面只能根据经过验证的快照状态显示就绪，不能根据按钮状态、manifest 哈希或普通 HTTP 200 推导。

## 当前实现与验收

Rust 侧已有：受管资源 manifest/哈希校验、数据根及实例目录 ACL、活动 UUID 原子持久化、数据根/代际双层互斥、DPAPI 凭据复用与损坏时 fail closed、作业对象、回环 TLS 与 pin、生命周期状态机，以及 Windows supervisor（`managed_newapi/supervisor.rs`）。Tauri 暴露 `managed_newapi_status`（只读）、`managed_newapi_start` 与 `managed_newapi_stop`，以及托管渠道的 `managed_channel_*` 命令（列表、注册/应用意图、新增、普通字段编辑、启停、删除）；设置页提供显式启停、已知错误原因的本地化文案和过渡态重读；同一应用内启动串行化，跨应用进程由数据根锁串行化。应用退出关闭子进程但保留活动 UUID、数据库和凭据，下一次明确启动复用同一代际。源码按上一节执行身份/端口/TLS pin/状态与根凭据探测；本机验证包含代际及凭据恢复测试，但不等同于受管 NewAPI 的真实运行或发行许可验收。

`ready` 目前是启动时的点时核验；转为就绪后 watchdog 监测子进程退出和显式停止，不持续重做 HTTP/TLS 健康探测。设置页在 `starting`/`stopping` 时每秒重读，Agent 状态卡提供手动重读；若运行进程意外退出，已打开的界面可能保持上次快照，直到再次读取。跨应用进程互斥、代际标记和凭据复用有本机 Windows supervisor 单测覆盖；仍须在隔离 Windows VM 对实际 NewAPI 候选、强制终止/重启、数据库身份和端口负对照执行产品级验证。

外部实例已包含显式连接、管理读取（渠道快照与近 7 天用量）、模型 API 授权探测（`GET /v1/models`）和只读展示，不提供渠道启停或任何远端写入。托管实例已包含渠道列表、新增、普通字段编辑（名称、类型、分组、模型映射、Base URL）、启停与删除，以及近 7 天 consume 日志用量聚合（请求数、配额、tokens；日志库不可用时为未知）；托管渠道提供独立的管理员健康探测，诊断页可按请求标识查询 consume 记录（只含归因与计费字段，并绑定当前运行代际），经固定补丁的 `/api/convia/channel/*` 路由执行，写入带操作身份与意图恢复；密钥只以「已配置/未配置」状态暴露，界面不读取、不回显密钥内容。托管渠道试请求已接通：预览零上游请求，发送使用已解析的凭据引用和 `token-channelId` 单渠道钉选，单次尝试、不重试、不自动停用，按请求标识查询 consume 归因并绑定当前运行代际；仍不包含面向 Agent 的实际模型生成调用，真实托管 NewAPI 运行验收仍未完成。真实发行包仍须通过许可与分发审核：暂存器生成的候选清单强制 `acceptance.state=staged_only`、`runtimeEnabled=false`、`packageAccepted=false`，Rust 资源解析器拒绝将其视作可启动发行包，因此当前构建的托管后端保持 `unavailable`。本机单测覆盖契约、状态机和失败路径，不等于真实 NewAPI 运行、身份、网络或许可验收；完整门槛仍按阶段 0 计划和交付契约执行。
