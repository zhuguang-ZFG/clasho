# Convia 公益站签到适配器框架实施计划

> **2026-12-10 暂停：** 公益站签到移出当前交付范围；本计划保留，未勾选项不执行，恢复时重排期。已完成的实施代码同日删除，恢复时按本计划与规格重做。

> **For agentic workers:** 使用 `superpowers:subagent-driven-development` 或 `superpowers:executing-plans` 逐任务执行。每项用 checkbox 跟踪。签到站点未经过独立审查和实测前，不得加入可运行 adapter。

**Goal:** 在 Convia 内实现 Chrome 书签候选导入、逐站授权元数据、本地每日调度和安全 connector 接口；没有经过审查的站点 connector 时，所有候选维持 `unsupported`，不会向站点发请求。

**Architecture:** Rust/Tauri 负责书签文件读取、站点状态存储、平台凭据库、connector 注册表和托盘运行时调度；React 工作台负责本地预览、逐站启用与状态展示。Connector 仅来自随包固定实现，使用精确 HTTPS origin allowlist 和受控网络 transport；首批不内置真实公益站 adapter。

**Tech Stack:** Rust、Tauri 2、serde/serde_json、url、chrono/chrono-tz（serde feature）、zeroize（lockfile 已有）、现有 `config::atomic_write_private`、Windows Credential Manager（其他平台使用平台安全凭据 API）、React、Vitest、Cargo unit tests。

**Spec:** [`2026-12-08-clasho-welfare-checkin.md`](../specs/2026-12-08-clasho-welfare-checkin.md)。

## Global Constraints

- 书签由用户显式选择文件；不读取 Chrome Cookie、密码、登录态或浏览历史。
- 书签导入纯本地，不发网络请求；候选初始为未授权、未启用。
- 仅审核并随包固定的 Rust connector 实现可发签到请求；不执行站点脚本或任意插件代码。
- 默认每天本地 **09:00**；每站可配置；夏令时缺失时刻顺延到第一个有效时刻，重复时刻取第一次。
- 单请求超时 15 秒、最多 2 次尝试；交付结果未知时不重放；只在 connector 明确幂等或能证明请求未发送时重试，并遵守 `Retry-After`。
- 不绕过验证码、MFA、速率限制、付费墙或站点访问控制；需要人工处理时状态为 `needs_user`。
- 凭据只进平台安全凭据库；书签候选、调度与日志不含凭据/Cookie/完整 query/响应正文。
- 站点元数据、调度状态、运行记录与幂等键仅写 Convia 私有本地数据目录；不进入云同步或普通备份。
- 不安装系统服务或 Windows Task Scheduler；调度只在应用运行/托盘驻留时工作，应用启动只补跑当天一次，不补跑多天。
- 当前不增加任何具体站点 connector；没有通过独立审查的 connector 时，调度器不得发网络请求。
- 不改变操作员 `task_verify` 策略，不因合成测试勾选真实站点验收项；本计划不授权发布/提交。

## 文件职责

| 路径 | 职责 |
|---|---|
| `src-tauri/src/welfare_checkin/mod.rs` | welfare_checkin 模块边界及 `WelfareCheckinService` 组合入口（父代理维护，其他任务不改） |
| `src-tauri/src/welfare_checkin/bookmarks.rs` | Chrome Chromium Bookmarks JSON 解析、边界检查、URL 规范化与候选去重 |
| `src-tauri/src/welfare_checkin/model.rs` | Site、connector、credential reference、schedule、run status 类型与状态转换 |
| `src-tauri/src/welfare_checkin/store.rs` | 私有本地元数据、幂等键和脱敏运行记录的原子读写 |
| `src-tauri/src/welfare_checkin/connector.rs` | 仅固定内置 connector 的 trait/registry、origin/DNS/redirect 请求策略 |
| `src-tauri/src/welfare_checkin/vault.rs` | 平台安全凭据库接口与站点隔离 credential reference |
| `src-tauri/src/welfare_checkin/scheduler.rs` | 抽象时钟的每日调度、互斥、幂等、有限重试与状态收敛 |
| `src-tauri/src/commands/welfare_checkin.rs` | main WebView 受限 Tauri 命令 |
| `src/components/workbench/WelfareCheckinPane.tsx` | 书签导入预览、站点启用、时间设置与状态展示 |
| `src/lib/api/welfareCheckin.ts` | 严格 schema 校验的前端 API adapter |
| `tests/components/WelfareCheckinPane.test.tsx` | 前端预览/启用/状态交互测试 |

## Task 1: Chrome Bookmarks JSON 解析与候选预览类型

**Files:**
- Create: `src-tauri/src/welfare_checkin/model.rs`
- Create: `src-tauri/src/welfare_checkin/bookmarks.rs`
- Modify: `src-tauri/src/lib.rs`（注册模块）
- Test: `src-tauri/src/welfare_checkin/bookmarks.rs` 内部单测

**Interfaces:**

```rust
pub struct SiteCandidate {
    pub title: String,
    pub origin: String,
    pub folder_path: Vec<String>,
}

pub struct SecretBytes(Vec<u8>); // opaque, no Clone/Debug/Serialize
impl Drop for SecretBytes {
    fn drop(&mut self) { self.0.zeroize(); }
}

pub struct RejectedBookmark { pub title: String, pub reason: BookmarkRejectReason }

pub enum BookmarkRejectReason {
    UnsupportedScheme,
    EmbeddedCredentials,
    LocalOrPrivateAddress,
    QueryOrFragment,
    InvalidUrl,
    TooLong,
}

pub struct BookmarkImportPreview {
    pub candidates: Vec<SiteCandidate>,
    pub rejected: Vec<RejectedBookmark>,
    pub duplicate_count: usize,
}
pub struct BookmarkPreviewView {
    pub preview_id: Uuid,
    pub candidates: Vec<SiteCandidate>,
    pub rejected: Vec<RejectedBookmark>,
    pub duplicate_count: usize,
}
pub struct TimedBookmarkPreview { pub expires_at: DateTime<Utc>, pub preview: BookmarkImportPreview }

pub enum BookmarkImportError { InvalidJson, UnsupportedFormat, TooLarge, TooManyNodes, TooDeep, Io, UnsafeFile }
pub enum BookmarkCommandError { AccessDenied, PickerFailed, UnsafeFile, ReadFailed, Parse(BookmarkImportError) }

pub fn parse_chrome_bookmarks_json(bytes: &[u8]) -> Result<BookmarkImportPreview, BookmarkImportError>;
```

- [x] 写测试：解析 Chrome Bookmarks JSON 的 `roots` 下 folder/URL 嵌套，保留标题和文件夹路径，并按小写规范化 origin 去重；Netscape HTML 输入应拒绝为 unsupported format。
- [ ] 运行 `cargo test welfare_checkin::bookmarks::tests --lib`，确认缺少 parser 时按预期失败。历史红阶段无法在当前已实现树上重放；现有 parser 测试全部通过，保留此项为过程证据缺口。
- [x] 实现 JSON 解析上限：输入最多 8 MiB、节点最多 20,000、嵌套深度最多 32；拒绝无效 JSON、超限、超长标题/URL。
- [x] URL 只允许 `http`/`https`，必须有 host，不得含 username/password/query/fragment；拒绝 loopback、私网、link-local、未指定、组播、保留 IP literal。导入阶段不做 DNS/网络访问。
- [x] 验证 `cargo test welfare_checkin::bookmarks::tests --lib` 通过，且拒绝样例只返回固定 reason enum，不把原 URL 或 query 写入错误信息。

## Task 2: 显式选文件命令与预览 UI

**Files:**
- Create: `src-tauri/src/commands/welfare_checkin.rs`
- Modify: `src-tauri/src/commands/mod.rs`、`src-tauri/src/lib.rs`
- Create: `src/components/workbench/WelfareCheckinPane.tsx`
- Create: `src/lib/api/welfareCheckin.ts`
- Test: `tests/components/WelfareCheckinPane.test.tsx`

**Interfaces:**

```rust
#[tauri::command]
pub async fn welfare_checkin_preview_bookmarks(
    webview: Webview,
    app: AppHandle,
) -> Result<BookmarkPreviewView, BookmarkCommandError>;
```

命令只接受 `main` WebView；调用本机文件 picker，只允许用户选择名为 `Bookmarks` 或 `.json` 的单个 Chrome 书签 JSON 文件。解析前检查文件为普通文件、canonical path、reparse/symlink 状态及 8 MiB 上限；读取后不保存原始文件路径或完整书签 JSON。

候选由 Rust 服务端保存在内存 TTL cache，`preview_id` 有效 5 分钟且只允许确认一次；确认命令只接收 preview_id 和候选索引，renderer 不能自行提交 origin/URL。

- [x] 写前端测试：点击“导入 Chrome 书签”只触发 picker/preview；候选不被自动保存或启用；query、username 和危险 scheme 不显示。
- [ ] 运行 `node node_modules/vitest/vitest.mjs run tests/components/WelfareCheckinPane.test.tsx`，确认按钮和预览未实现时失败。历史红阶段无法在当前已实现树上重放；现有 6 项组件测试通过，保留此项为过程证据缺口。
- [x] 实现 Rust main-WebView 命令及文件 picker；取消选择返回空取消状态而非错误；文件检查失败返回稳定 reason。
- [x] 在 UI 逐条显示标题/origin/文件夹路径/connector 支持状态；候选 connector 缺失时显示 `unsupported`；用户必须勾选并点击确认才新增站点。
- [x] 验证 Vitest 和 `cargo test welfare_checkin::bookmarks::tests --lib` 通过；静态检查导入路径不调用 fetch/HTTP API。

## Task 3: 私有站点存储与安全删除语义

**Files:**
- Create: `src-tauri/src/welfare_checkin/store.rs`
- Test: `src-tauri/src/welfare_checkin/store.rs` 内部单测

**Interfaces:**

```rust
#[derive(Serialize, Deserialize)] // no Debug; opaque random identifier only
pub struct CredentialRef(String);

#[derive(Serialize, Deserialize)]
pub struct SiteEntry {
    pub id: Uuid,
    pub title: String,
    pub origin: Url,
    pub connector_id: Option<String>,
    pub credential_ref: Option<CredentialRef>,
    pub enabled: bool,
    pub local_time: NaiveTime,
    pub timezone: String, // parsed as chrono_tz::Tz when building SchedulerConfig
    pub state: SiteState,
}

#[derive(Serialize, Deserialize)]
pub enum SiteState {
    Unsupported,
    NeedsUser,
    Scheduled,
    Running,
    Succeeded,
    AlreadyCheckedIn,
    RateLimited,
    Failed,
    PendingCleanup,
}

pub enum StoreError { Io, InvalidData, AlreadyExists, NotFound, PermissionDenied }
pub enum RemovalState { Removed, PendingCleanup }
pub struct JsonSiteStore { /* fields private; app-private path, versioned state, one-writer mutex */ }

pub trait SiteStore {
    fn list(&self) -> Result<Vec<SiteEntry>, StoreError>;
    fn add_candidates(&self, candidates: &[SiteCandidate]) -> Result<Vec<SiteEntry>, StoreError>;
    fn set_schedule(&self, id: Uuid, enabled: bool, local_time: NaiveTime, timezone: &str) -> Result<(), StoreError>;
    fn remove(&self, id: Uuid) -> Result<RemovalState, StoreError>;
}
```

`CredentialRef` serializes as an opaque random vault key in local metadata but implements no `Debug`; command DTOs never expose it. `SiteEntry` persists the IANA timezone name as a string and validates it against `chrono_tz::Tz` before saving.

- [x] 写测试：空 store、重复 origin、候选初始 disabled/unsupported、atomic write 中断保留旧数据、删除启用站点先禁用调度。
- [x] 使用 `get_app_config_dir().join("welfare-checkin/sites.json")` 和 `config::atomic_write_private`；新增目录按应用私有目录策略创建，不把任何凭据或完整 query 写入 JSON。
- [x] 站点删除先将 enabled=false 并持久化，再删 credential reference；凭据删除失败保留 `pending_cleanup` 站点行，不能显示删除完成。
- [x] 验证 `cargo test welfare_checkin::store::tests --lib` 通过；测试 fixture 只在 tempfile 使用。

## Task 4: 固定 Connector Registry 与网络安全策略

**Files:**
- Create: `src-tauri/src/welfare_checkin/connector.rs`
- Test: `src-tauri/src/welfare_checkin/connector.rs` 内部单测

**Interfaces:**

```rust
pub enum CheckinResult {
    Succeeded { checked_at: DateTime<Utc> },
    AlreadyCheckedIn,
    NeedsUser { reason: NeedsUserReason },
    RateLimited { retry_at: DateTime<Utc> },
    Failed { reason: PublicFailureReason },
}

pub enum NeedsUserReason { AuthenticationExpired, Captcha, Mfa, TermsChanged, AccountActionRequired }
pub enum PublicFailureReason { Network, Tls, InvalidResponse, Rejected, Internal }

pub trait SiteConnector: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> &'static str;
    fn allowed_origin(&self) -> &'static str;
    fn allowed_paths(&self) -> &'static [&'static str];
    fn operation_is_idempotent(&self) -> bool;
    async fn check_in(&self, credential: SecretBytes, transport: &PinnedSiteTransport) -> CheckinResult;
}

impl Drop for SecretBytes {
    fn drop(&mut self) { self.0.zeroize(); }
}

pub struct ConnectorRegistry { /* private; only built-in reviewed adapters can be registered */ }

pub struct PinnedSiteTransport { /* private; built from one connector's fixed HTTPS origin and path allowlist */ }
pub struct PinnedResponse { pub status: u16, pub retry_after_seconds: Option<u64>, pub body: Vec<u8> }
pub enum TransportError { Timeout, DnsRejected, TlsFailed, RedirectRejected, NetworkUnknown, BodyTooLarge }
impl PinnedSiteTransport {
    pub async fn get(&self, path: &str, credential: &SecretBytes) -> Result<PinnedResponse, TransportError>;
    pub async fn post(&self, path: &str, credential: &SecretBytes, body: &[u8], idempotency_key: Option<&str>) -> Result<PinnedResponse, TransportError>;
}
```

`PinnedResponse.body` has a hard 64 KiB maximum and is parsed by the connector without logging the body. `get`/`post` accept only relative paths declared by that connector; no API exposes arbitrary headers, hostnames, proxy selection or redirects.

`PinnedResponse.body` is hard-limited to 64 KiB and is parsed by the connector without logging the body. `get`/`post` accept only relative paths declared by that connector; there is no API for arbitrary headers, hostnames, proxy selection or redirects.

- [x] 写测试：默认 registry 为空，未注册 site 返回 `unsupported` 且没有 transport call；registry 拒绝重复 id、非 HTTPS origin、wildcard origin 和无版本 connector。
- [x] 实现 DNS pinning transport：每次请求解析所有目标地址，拒绝 loopback/private/link-local/unspecified/multicast/reserved；将已校验地址固定用于该次连接，同时按原 hostname 验 TLS；禁止跨 origin redirect、环境代理隐式 fallback 和任意 HTTP headers/body 注入。
- [x] Connector 声明幂等性；默认 15 秒请求期限、最多 2 次总尝试。仅明确未发送或服务端幂等键可重试，未知交付结果不重放，并限制 `Retry-After` 最大等待为 24 小时。
- [x] 使用 fake connector/transport 测试 DNS rebinding、私网解析、重定向、TLS hostname、超时、429 和未知交付；不得在单测连接公网。`tls_hostname_is_kept_while_the_resolved_address_is_pinned` 断言请求 URL 保留原 hostname、实际连接地址为已校验的固定 IP；测试不联网。
- [x] 验证 `cargo test welfare_checkin::connector::tests --lib` 通过；没有真实 connector 时所有站点仍是 unsupported。

## Task 5: 平台 Credential Vault

**Files:**
- Create: `src-tauri/src/welfare_checkin/vault.rs`
- Modify: 平台依赖声明仅在复用现有 Credential Manager 原生 API确有必要时改 `src-tauri/Cargo.toml`
- Test: `src-tauri/src/welfare_checkin/vault.rs` 内部 mock tests；Windows 实际 Credential Manager test 单独标记 integration

**Interfaces:**

```rust
pub trait CredentialVault: Send + Sync {
    fn put(&self, site_id: Uuid, secret: SecretBytes) -> Result<CredentialRef, VaultError>;
    fn get(&self, reference: &CredentialRef) -> Result<SecretBytes, VaultError>;
    fn delete(&self, reference: &CredentialRef) -> Result<(), VaultError>;
}
pub enum VaultError { Locked, Unavailable, NotFound, ReadFailed, WriteFailed, DeleteFailed, InvalidReference }
```

`VaultError` is a fixed internal enum; public command errors map it to stable non-secret reason keys. `CredentialRef` is only an opaque vault lookup key and is never returned in `SiteView`.

- [x] 写 mock tests：locked/unavailable/readback mismatch/delete failure 均 fail closed，不写 plaintext fallback；不同 site_id 不能交叉读取。
- [x] Windows 实现使用 Credential Manager generic credential，target 名带产品 namespace、site UUID 与 schema version；读取后立即复制到受控 secret buffer，完成后清零。
- [x] macOS/Linux 使用项目已有平台安全存储 abstraction；平台实现不可用时返回 `vault_unavailable`，不得退回文件明文。
- [x] 从运行记录、错误和 Tauri command 返回结构里排除 credential 内容；只传 opaque `CredentialRef`。
- [x] 验证 mock 单测通过；真实 Credential Manager 测试只使用一次性随机 synthetic secret，测试后删除并读回缺失。已显式运行 `system_vault_round_trip_windows`（`--ignored`），1/1 通过，凭据已删除且读回 `NotFound`。

## Task 6: 本地时区 Scheduler 与幂等状态机

**Files:**
- Create: `src-tauri/src/welfare_checkin/scheduler.rs`
- Create/modify: `src-tauri/src/welfare_checkin/store.rs`（daily idempotency records）
- Test: `src-tauri/src/welfare_checkin/scheduler.rs` 内部单测

**Interfaces:**

```rust
pub struct SchedulerConfig { pub time: NaiveTime, pub timezone: chrono_tz::Tz }
pub struct CheckinRunKey { pub site_id: Uuid, pub local_date: NaiveDate }
pub struct SiteRunUpdate { pub site_id: Uuid, pub local_date: NaiveDate, pub state: SiteState }
pub trait Clock: Send + Sync { fn now_utc(&self) -> DateTime<Utc>; }
pub struct SchedulerDeps {
    pub store: Arc<dyn SiteStore>,
    pub vault: Arc<dyn CredentialVault>,
    pub registry: Arc<ConnectorRegistry>,
    pub clock: Arc<dyn Clock>,
    // a per-site async mutex is held only while recording/selecting one daily run
}
pub struct SchedulerHandle { /* cancellation token, join handle and observable lifecycle */ }
pub struct WelfareCheckinService {
    pub store: Arc<JsonSiteStore>,
    pub vault: Arc<dyn CredentialVault>,
    pub registry: Arc<ConnectorRegistry>, // 首版构造为空 registry
    pub scheduler: SchedulerHandle,
    pub pending_previews: Mutex<HashMap<Uuid, TimedBookmarkPreview>>,
}
pub fn next_run(now: DateTime<Utc>, config: &SchedulerConfig) -> DateTime<Utc>;
pub async fn tick_once(now: DateTime<Utc>, deps: &SchedulerDeps) -> Vec<SiteRunUpdate>;
```

- [x] 写 fake-clock tests：09:00 local、DST nonexistent time rolls forward to first valid instant、ambiguous time picks first instant、timezone change、clock rollback、app restart same-day no duplicate。
- [x] 在 `src-tauri/Cargo.toml` 添加 `chrono-tz` 并更新锁文件；仅使用其 IANA timezone database 做站点级本地时间解析，不修改系统时区。
- [x] 持久化 `(site_id, local_date)` 唯一幂等键并在发请求前原子写入 `running`；检测进程崩溃留下的 running 时当作 unknown，不重放当日签到。
- [x] 每站单并发；应用运行在 tray/foreground 时 loop 检查下一 deadline，不启动 OS task/service；启动补跑仅执行今天未开始的站点。
- [x] 启动 connector 之前检查 enabled、registered adapter、credential available、not needs_user/unsupported；任一不满足只更新本地状态，不网络访问。
- [x] 验证 scheduler tests 覆盖有限重试、429 retry-after、unknown outcome、same-day duplicate 和 station isolation。

## Task 7: Tauri commands 与工作台界面

**Files:**
- Modify: `src-tauri/src/commands/welfare_checkin.rs`、`src-tauri/src/commands/mod.rs`、`src-tauri/src/lib.rs`
- Modify: `src-tauri/src/workbench.rs` 仅注册新的能力状态，不把“已有框架”标成“已有可用站点`
- Create: `src/components/workbench/WelfareCheckinPane.tsx`
- Modify: `src/components/workbench/Workbench.tsx`、navigation/locale files
- Create: `src/lib/api/welfareCheckin.ts`
- Test: `tests/components/WelfareCheckinPane.test.tsx`、Rust command permission tests

**Interfaces:**

```rust
pub struct SiteView {
    pub id: Uuid,
    pub title: String,
    pub origin: String,
    pub connector_available: bool,
    pub state: SiteState,
    pub enabled: bool,
    pub local_time: NaiveTime,
    pub timezone: String,
    pub next_run: Option<DateTime<Utc>>,
    pub last_run: Option<DateTime<Utc>>,
    pub reason: Option<PublicFailureReason>,
} // never contains CredentialRef or secret bytes

pub enum CommandError { AccessDenied, InvalidInput, Store(StoreError), Vault(VaultError), SchedulerUnavailable }

#[tauri::command]
pub async fn welfare_checkin_list_sites(webview: Webview, service: State<'_, WelfareCheckinService>) -> Result<Vec<SiteView>, CommandError>;
#[tauri::command]
pub async fn welfare_checkin_confirm_candidates(webview: Webview, preview_id: Uuid, selected_indices: Vec<usize>, service: State<'_, WelfareCheckinService>) -> Result<Vec<SiteView>, CommandError>;
#[tauri::command]
pub async fn welfare_checkin_set_schedule(webview: Webview, id: Uuid, enabled: bool, local_time: NaiveTime, timezone: String, service: State<'_, WelfareCheckinService>) -> Result<SiteView, CommandError>;
#[tauri::command]
pub async fn welfare_checkin_remove_site(webview: Webview, id: Uuid, service: State<'_, WelfareCheckinService>) -> Result<RemovalState, CommandError>;
```

- [x] 新命令统一要求 main WebView，返回 strict serializable DTO 和固定状态 enum；无 IPC 命令接受 arbitrary URL/credentials/JavaScript。
- [x] 前端提供“导入书签候选 → 勾选添加 → 查看 connector unsupported → 设置每日时刻 → 逐站启用”流程；没有 connector 时启用按钮 disabled 并说明原因。
- [x] 运行记录显示站点名、状态、当地时间和脱敏 reason；页面和 tray 进入不触发签到请求。
- [x] 加入退出/重启取消 token：关闭 app 后不继续执行新的检查，不在后台留下 connector 子进程或监听器。
- [x] Vitest 验证导入不自动启用、不调用签到、不显示 secret、未知 DTO 被拒绝；`node node_modules/typescript/bin/tsc --noEmit` 和 locale parity 通过。

## Task 8: 汇总验证与站点 adapter 准入

**Files:**
- Update: `validation/spec-completion-20261208/welfare-checkin-implementation.md`
- Future per-site adapters require separate review/test files; this plan adds none.

- [x] 运行全部 `welfare_checkin::*` Rust tests、对应 Vitest、`cargo fmt --check`、TypeScript typecheck 和 i18n parity。结果为 Rust 58 passed / 1 ignored、Vitest 21 passed / 3 files、`cargo fmt --check` exit 0、`tsc --noEmit` exit 0、8 locale welfare key parity 无差异。
- [x] 用完全合成的 connector/credential/clock fixture 验证调度和 store；确认测试不向公网发送请求、不读取用户 Chrome profile。
- [x] 验证无 connector 时 registry empty、bookmark import只产生 unsupported candidates、scheduler 发出的请求数为 0。
- [x] 仅报告框架已实现，不宣称公益站签到可用；具体站点需逐站固定源码/协议、确认许可/条款、测试 credential storage、授权、幂等、DNS pin、TLS、MFA/验证码暂停、限速和真实成功/失败证据后单独放行。
- [x] **不提交或发布**；提交需遵循项目当前独立授权流程。
