//! Windows supervisor for the App-managed NewAPI sidecar.
//!
//! The supervisor is the only owner of the managed child. It performs every
//! runtime proof, launches the child suspended inside a kill-on-close job,
//! delivers the one-time administrator secret over the private stdin pipe and
//! reports `ready` only after identity, port ownership, the pinned TLS
//! handshake and an authenticated administrator probe all match the generation
//! this launch created.
//!
//! Runtime contract with the pinned NewAPI binary (see the managed NewAPI
//! integration spec): no arguments; an explicit environment
//! (`CLASHO_MANAGED_MODE=1`, `HOST=127.0.0.1`, `PORT`, `CLASHO_TLS_CERT`,
//! `CLASHO_TLS_KEY`, `CLASHO_PRIVATE_ROOT`, a private `TEMP`/`TMP` pair, and
//! the host `SystemRoot`); one bounded JSON bootstrap
//! document on stdin followed by EOF (`{"version":1,"username":"convia-root",
//! "password":"<hex secret>"}`); and over the loopback TLS listener
//! `GET /api/status` plus `POST /api/convia/probe` with that credential; the
//! probe verifies the root password without issuing a login session.

use std::{
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{
    authorize_start, channel_credential, generation, identity::ProcessIdentity, instance_lock,
    job::Job, launch, port_owner, prepare_start, private_dir, resolve_bundle, secret_store, tls,
    BootstrapCredential, BundleError, Lifecycle, LifecycleEvent, RuntimePreflight, StartPlan,
    StartUnavailable, VerifiedBundle,
};

const READY_DEADLINE: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(100);
const EXIT_POLL_MS: u32 = 200;
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_LIMIT: usize = 8 * 1024;
const CHANNEL_RESPONSE_LIMIT: usize = 1024 * 1024;
const MODELS_PATH: &str = "/v1/models";
const MODELS_RESPONSE_LIMIT: usize = 1024 * 1024;
const STATUS_PATH: &str = "/api/status";
const PROBE_PATH: &str = "/api/convia/probe";
pub(crate) const MANAGED_USERNAME: &str = "convia-root";
const BOOTSTRAP_VERSION: u64 = 1;
const SECRET_FILE: &str = "bootstrap.secret";
const CERT_FILE: &str = "tls.cert.pem";
const KEY_FILE: &str = "tls.key.pem";

/// Lifecycle snapshot exposed to the workbench. Never carries secrets.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub(crate) state: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) instance_id: Option<Uuid>,
    pub(crate) version: Option<String>,
    pub(crate) executable_sha256: Option<String>,
    pub(crate) port: Option<u16>,
    pub(crate) last_verified_unix: Option<u64>,
}

struct Running {
    job: Job,
    stop: Arc<AtomicBool>,
    port: u16,
    pin: [u8; 32],
    password: Zeroizing<String>,
    instance_id: Uuid,
}

/// Minimal managed channel view returned by the pinned backend. It never
/// carries key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManagedChannel {
    pub id: i64,
    pub name: String,
    pub status: i64,
    pub channel_type: i64,
    pub group: String,
    pub models: String,
    pub base_url: String,
    pub key_configured: bool,
    pub usage_available: bool,
    pub usage: super::ManagedChannelUsage,
    pub tested_at: i64,
    pub response_time_ms: i64,
}

/// Fields for one managed channel creation. The key is used only to build
/// the pinned-TLS request body and is never stored by the supervisor.
pub(crate) struct ManagedChannelCreate {
    pub name: String,
    pub channel_type: i64,
    pub group: String,
    pub models: Vec<String>,
    pub base_url: String,
    pub key: String,
    pub status: i64,
}

struct WatchContext {
    identity: ProcessIdentity,
    port: u16,
    pin: [u8; 32],
    password: Zeroizing<String>,
    locks: Arc<Mutex<(instance_lock::InstanceLock, instance_lock::InstanceLock)>>,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    lifecycle: Option<Lifecycle>,
    reason: &'static str,
    instance_id: Option<Uuid>,
    running: Option<Running>,
    watchdog: Option<std::thread::JoinHandle<()>>,
    verified_unix: Option<u64>,
    bundle_checked: bool,
    bundle_version: Option<String>,
    bundle_sha256: Option<String>,
}

impl Inner {
    fn new() -> Self {
        Self {
            lifecycle: Some(Lifecycle::Stopped),
            reason: "not_started",
            instance_id: None,
            running: None,
            watchdog: None,
            verified_unix: None,
            bundle_checked: false,
            bundle_version: None,
            bundle_sha256: None,
        }
    }

    fn lifecycle(&self) -> Option<Lifecycle> {
        self.lifecycle
    }

    fn advance(&mut self, event: LifecycleEvent) -> bool {
        let Some(current) = self.lifecycle() else {
            return false;
        };
        match current.transition(event) {
            Ok(next) => {
                self.lifecycle = Some(next);
                true
            }
            Err(_) => false,
        }
    }
}

/// The managed backend handle. `start` is only reachable through an explicit
/// command; read paths call `snapshot`.
pub(crate) struct ManagedBackend {
    inner: Mutex<Inner>,
    start_gate: Mutex<()>,
}

impl Default for ManagedBackend {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner::new()),
            start_gate: Mutex::new(()),
        }
    }
}

impl ManagedBackend {
    pub(crate) fn snapshot(&self, resource_dir: &Path, config_dir: &Path) -> Snapshot {
        let mut inner = lock(&self.inner);
        self.cache_bundle(&mut inner, resource_dir, config_dir);
        snapshot_of(&inner)
    }

    pub(crate) fn start(self: &Arc<Self>, resource_dir: &Path, config_dir: &Path) -> Snapshot {
        // Two start commands can otherwise both pass the `running` check and
        // create different instance generations before either stores its job.
        let _start_gate = self
            .start_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous_watchdog = {
            let mut inner = lock(&self.inner);
            if inner.running.is_none() {
                inner.watchdog.take()
            } else {
                None
            }
        };
        if let Some(watchdog) = previous_watchdog {
            let _ = watchdog.join();
        }
        {
            let inner = lock(&self.inner);
            if inner.running.is_some()
                || matches!(
                    inner.lifecycle(),
                    Some(
                        Lifecycle::Starting
                            | Lifecycle::Ready
                            | Lifecycle::Stopping
                            | Lifecycle::Conflict
                            | Lifecycle::PendingRestore
                    )
                )
            {
                return snapshot_of(&inner);
            }
        }
        let bundle = match resolve_bundle(resource_dir, config_dir) {
            Ok(bundle) => bundle,
            Err(error) => {
                let mut inner = lock(&self.inner);
                inner.lifecycle = Some(Lifecycle::Unavailable);
                inner.reason = bundle_reason(&error);
                return snapshot_of(&inner);
            }
        };
        {
            let mut inner = lock(&self.inner);
            inner.bundle_checked = true;
            inner.bundle_version = Some(bundle.version().to_owned());
            inner.bundle_sha256 = Some(bundle.executable_sha256().to_owned());
        }
        match self.launch(&bundle) {
            Ok(()) => self.snapshot(resource_dir, config_dir),
            Err(reason) => self.fail(reason),
        }
    }

    pub(crate) fn stop(&self) -> Snapshot {
        let _start_gate = self
            .start_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (running, watchdog) = {
            let mut inner = lock(&self.inner);
            let Some(running) = inner.running.take() else {
                return snapshot_of(&inner);
            };
            inner.advance(LifecycleEvent::StopRequested);
            inner.reason = "stopping";
            (running, inner.watchdog.take())
        };
        running.stop.store(true, Ordering::SeqCst);
        // Dropping the job closes the last handle, which terminates every
        // process in the tree; the watchdog reports the final state.
        drop(running);
        if let Some(watchdog) = watchdog {
            let _ = watchdog.join();
        }
        let inner = lock(&self.inner);
        snapshot_of(&inner)
    }

    /// Terminate the managed child, if any. Used on application exit.
    pub(crate) fn shutdown(&self) {
        let _start_gate = self
            .start_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (running, watchdog) = {
            let mut inner = lock(&self.inner);
            (inner.running.take(), inner.watchdog.take())
        };
        if let Some(running) = running {
            running.stop.store(true, Ordering::SeqCst);
            drop(running);
        }
        if let Some(watchdog) = watchdog {
            let _ = watchdog.join();
        }
    }

    fn cache_bundle(&self, inner: &mut Inner, resource_dir: &Path, config_dir: &Path) {
        if inner.bundle_checked {
            return;
        }
        inner.bundle_checked = true;
        match resolve_bundle(resource_dir, config_dir) {
            Ok(bundle) => {
                inner.bundle_version = Some(bundle.version().to_owned());
                inner.bundle_sha256 = Some(bundle.executable_sha256().to_owned());
            }
            Err(error) => {
                if inner.running.is_none() && inner.lifecycle == Some(Lifecycle::Stopped) {
                    inner.lifecycle = Some(Lifecycle::Unavailable);
                    inner.reason = bundle_reason(&error);
                }
            }
        }
    }

    fn fail(&self, reason: &'static str) -> Snapshot {
        let mut inner = lock(&self.inner);
        inner.lifecycle = Some(Lifecycle::Failed);
        inner.reason = reason;
        inner.instance_id = None;
        snapshot_of(&inner)
    }

    fn launch(self: &Arc<Self>, bundle: &VerifiedBundle) -> Result<(), &'static str> {
        let lifecycle = {
            let mut inner = lock(&self.inner);
            match inner.lifecycle() {
                Some(Lifecycle::Stopped) => {}
                Some(Lifecycle::Failed | Lifecycle::Unavailable) => {
                    inner.lifecycle = Some(Lifecycle::Stopped);
                }
                _ => {}
            }
            inner.lifecycle().unwrap_or(Lifecycle::Stopped)
        };
        private_dir::ensure_private_dir(bundle.data_root())
            .map_err(|_| "managed_backend_private_data_unavailable")?;
        let owner_lock =
            instance_lock::acquire(bundle.data_root()).map_err(|error| match error {
                instance_lock::LockError::Busy => "managed_backend_instance_busy",
                instance_lock::LockError::Unavailable => "managed_backend_private_data_unavailable",
            })?;
        let instance_id =
            generation::load_or_create(bundle.data_root()).map_err(|error| match error {
                generation::GenerationError::PrivateDataUnavailable => {
                    "managed_backend_private_data_unavailable"
                }
                generation::GenerationError::Invalid => "managed_backend_generation_invalid",
            })?;
        let instance_dir = bundle.data_root().join(instance_id.to_string());
        let mut preflight = WindowsPreflight {
            instance_dir: instance_dir.clone(),
            pin: None,
        };
        let authorization =
            authorize_start(bundle, instance_id, &mut preflight).map_err(start_reason)?;
        let plan =
            prepare_start(bundle, lifecycle, instance_id, authorization).map_err(start_reason)?;
        self.launch_prepared(bundle, instance_id, &instance_dir, plan, owner_lock)
    }

    fn launch_prepared(
        self: &Arc<Self>,
        _bundle: &VerifiedBundle,
        instance_id: Uuid,
        instance_dir: &Path,
        plan: StartPlan<WindowsPreflight>,
        owner_lock: instance_lock::InstanceLock,
    ) -> Result<(), &'static str> {
        let StartPlan {
            executable,
            credential,
            authorization,
            ..
        } = plan;
        let (instance_guard, job, tls_identity, pin) = authorization.into_parts();

        std::fs::create_dir_all(instance_dir.join("tmp"))
            .map_err(|_| "managed_backend_private_data_unavailable")?;
        write_tls_material(instance_dir, &tls_identity)
            .map_err(|_| "managed_backend_tls_material_failed")?;
        let credential = store_or_reuse_credential(instance_dir, instance_id, credential)
            .map_err(|_| "managed_backend_credential_failed")?;

        let port = pick_port().map_err(|_| "managed_backend_port_unavailable")?;
        let spec = launch_spec(&executable, instance_dir, port)
            .map_err(|_| "managed_backend_preflight_failed")?;
        let mut pipe =
            launch::CredentialPipe::new().map_err(|_| "managed_backend_launch_failed")?;
        let suspended = launch::launch_suspended(&spec, &job, Some(pipe.reader()))
            .map_err(|_| "managed_backend_launch_failed")?;
        let identity = ProcessIdentity::capture(suspended.handle())
            .map_err(|_| "managed_backend_launch_failed")?;
        let password = Zeroizing::new(credential_password(&credential));
        let bootstrap = Zeroizing::new(bootstrap_document(&password));
        pipe.write_all(bootstrap.as_bytes())
            .map_err(|_| "managed_backend_credential_failed")?;
        drop(bootstrap);
        drop(pipe);
        let child = suspended
            .resume()
            .map_err(|_| "managed_backend_launch_failed")?;

        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut inner = lock(&self.inner);
            if !inner.advance(LifecycleEvent::StartRequested) {
                inner.lifecycle = Some(Lifecycle::Starting);
            }
            inner.reason = "starting";
            inner.instance_id = Some(instance_id);
            inner.verified_unix = None;
            inner.running = Some(Running {
                job,
                stop: Arc::clone(&stop),
                port,
                pin,
                password: Zeroizing::new(password.as_str().to_owned()),
                instance_id,
            });
        }
        self.spawn_watchdog(
            child,
            WatchContext {
                identity,
                port,
                pin,
                password,
                locks: Arc::new(Mutex::new((instance_guard, owner_lock))),
                stop,
            },
        );
        Ok(())
    }

    /// Authenticated POST to a managed-only endpoint. The administrator
    /// password never leaves this process: it is cloned from the running
    /// instance's protected credential only to build the pinned-TLS request.
    fn managed_api_post(
        &self,
        path: &str,
        extra: serde_json::Map<String, serde_json::Value>,
    ) -> Result<(u16, Vec<u8>), &'static str> {
        let (port, pin, password) = {
            let inner = lock(&self.inner);
            let running = inner
                .running
                .as_ref()
                .ok_or("managed_backend_not_running")?;
            (
                running.port,
                running.pin,
                Zeroizing::new(running.password.as_str().to_owned()),
            )
        };
        let mut fields = serde_json::Map::new();
        fields.insert(
            "username".to_string(),
            serde_json::Value::String(MANAGED_USERNAME.to_string()),
        );
        fields.insert(
            "password".to_string(),
            serde_json::Value::String(password.as_str().to_owned()),
        );
        fields.extend(extra);
        let body = serde_json::to_string(&serde_json::Value::Object(fields))
            .map_err(|_| "managed_backend_unavailable")?;
        let request = Zeroizing::new(format!(
            "POST {path} HTTP/1.0\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        let response = exchange_with_limit(port, pin, request.as_bytes(), CHANNEL_RESPONSE_LIMIT)
            .map_err(|_| "managed_backend_unavailable")?;
        let status = response_status_code(&response).map_err(|_| "managed_backend_unavailable")?;
        let separator = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or("managed_backend_unavailable")?;
        Ok((status, response[separator + 4..].to_vec()))
    }

    /// Verify one call token with a single `GET /v1/models` against the
    /// running backend. Only the status code and JSON shape decide the
    /// outcome; the token never leaves the pinned-TLS request buffer.
    pub(crate) fn verify_call_token(
        &self,
        token: &channel_credential::SecretBytes,
    ) -> Result<(), channel_credential::VerifyError> {
        let (port, pin) = {
            let inner = lock(&self.inner);
            let running = inner
                .running
                .as_ref()
                .ok_or(channel_credential::VerifyError::BackendUnavailable)?;
            (running.port, running.pin)
        };
        let request = models_request(token.expose())?;
        let response = exchange_with_limit(port, pin, request.as_bytes(), MODELS_RESPONSE_LIMIT)
            .map_err(|_| channel_credential::VerifyError::BackendUnavailable)?;
        let status = response_status_code(&response)
            .map_err(|_| channel_credential::VerifyError::BackendUnavailable)?;
        let separator = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or(channel_credential::VerifyError::BackendUnavailable)?;
        classify_models_response(status, &response[separator + 4..])
    }

    pub(crate) fn managed_channel_list(&self) -> Result<Vec<ManagedChannel>, &'static str> {
        let (status, body) =
            self.managed_api_post("/api/convia/channels", serde_json::Map::new())?;
        match status {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            400 => return Err("managed_backend_rejected"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct RawChannel {
            id: i64,
            name: String,
            status: i64,
            #[serde(rename = "type")]
            channel_type: i64,
            group: Option<String>,
            #[serde(default)]
            models: Option<String>,
            #[serde(default, rename = "baseUrl")]
            base_url: Option<String>,
            #[serde(default, rename = "keyConfigured")]
            key_configured: bool,
            #[serde(default, rename = "usageAvailable")]
            usage_available: bool,
            #[serde(default)]
            usage: RawUsage,
            #[serde(default, rename = "testedAt")]
            tested_at: i64,
            #[serde(default, rename = "responseTimeMs")]
            response_time_ms: i64,
        }
        #[derive(Default, serde::Deserialize)]
        struct RawUsage {
            #[serde(default)]
            requests: i64,
            #[serde(default)]
            quota: i64,
            #[serde(default)]
            tokens: i64,
            #[serde(default, rename = "lastUsedAt")]
            last_used_at: i64,
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            success: bool,
            data: Vec<RawChannel>,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        if !envelope.success {
            return Err("managed_backend_rejected");
        }
        Ok(envelope
            .data
            .into_iter()
            .map(|channel| ManagedChannel {
                id: channel.id,
                name: channel.name,
                status: channel.status,
                channel_type: channel.channel_type,
                group: channel.group.unwrap_or_default(),
                models: channel.models.unwrap_or_default(),
                base_url: channel.base_url.unwrap_or_default(),
                key_configured: channel.key_configured,
                usage_available: channel.usage_available,
                usage: super::ManagedChannelUsage {
                    requests: channel.usage.requests,
                    quota: channel.usage.quota,
                    tokens: channel.usage.tokens,
                    last_used_at: channel.usage.last_used_at,
                },
                tested_at: channel.tested_at,
                response_time_ms: channel.response_time_ms,
            })
            .collect())
    }

    pub(crate) fn trial_target(&self) -> Result<super::channel_trial::TrialTarget, &'static str> {
        let inner = lock(&self.inner);
        let running = inner
            .running
            .as_ref()
            .ok_or("managed_backend_not_running")?;
        Ok(super::channel_trial::TrialTarget {
            port: running.port,
            pin: running.pin,
        })
    }

    /// Runs one explicit administrator health probe against a single channel.
    pub(crate) fn managed_channel_test(
        &self,
        channel_id: i64,
        model: &str,
    ) -> Result<super::ManagedChannelTestResult, &'static str> {
        let mut extra = serde_json::Map::new();
        extra.insert(
            "channelId".to_string(),
            serde_json::Value::Number(channel_id.into()),
        );
        if !model.is_empty() {
            extra.insert(
                "model".to_string(),
                serde_json::Value::String(model.to_string()),
            );
        }
        let (code, body) = self.managed_api_post("/api/convia/channel/test", extra)?;
        match code {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            400 => return Err("managed_backend_rejected"),
            404 => return Err("managed_channel_not_found"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct RawResult {
            success: bool,
            #[serde(default, rename = "timeMs")]
            time_ms: i64,
            #[serde(default, rename = "errorCode")]
            error_code: Option<String>,
            #[serde(default, rename = "statusCode")]
            status_code: Option<u16>,
        }
        let result: RawResult =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        Ok(super::ManagedChannelTestResult {
            success: result.success,
            time_ms: result.time_ms,
            error_code: result.error_code,
            status_code: result.status_code,
        })
    }

    /// Looks up one consumed request by its backend request id. The managed
    /// endpoint returns only attribution and billing fields.
    pub(crate) fn managed_request_log(
        &self,
        request_id: &str,
    ) -> Result<super::ManagedRequestRecord, &'static str> {
        let instance_id = {
            let inner = lock(&self.inner);
            inner
                .running
                .as_ref()
                .map(|running| running.instance_id)
                .ok_or("managed_backend_not_running")?
        };
        let mut extra = serde_json::Map::new();
        extra.insert(
            "requestId".to_string(),
            serde_json::Value::String(request_id.to_string()),
        );
        let (code, body) = self.managed_api_post("/api/convia/log/request", extra)?;
        match code {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            400 => return Err("managed_backend_rejected"),
            404 => return Err("managed_request_not_found"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            success: bool,
            data: RawRecord,
        }
        #[derive(serde::Deserialize)]
        struct RawRecord {
            #[serde(rename = "requestId")]
            request_id: String,
            #[serde(rename = "createdAt")]
            created_at: i64,
            #[serde(rename = "channelId")]
            channel_id: i64,
            #[serde(default, rename = "channelName")]
            channel_name: String,
            #[serde(default, rename = "modelName")]
            model_name: String,
            #[serde(default)]
            quota: i64,
            #[serde(default, rename = "promptTokens")]
            prompt_tokens: i64,
            #[serde(default, rename = "completionTokens")]
            completion_tokens: i64,
            #[serde(default, rename = "useTime")]
            use_time: i64,
            #[serde(default, rename = "isStream")]
            is_stream: bool,
            #[serde(default, rename = "upstreamRequestId")]
            upstream_request_id: String,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        if !envelope.success {
            return Err("managed_backend_rejected");
        }
        let unchanged = {
            let inner = lock(&self.inner);
            inner
                .running
                .as_ref()
                .is_some_and(|running| running.instance_id == instance_id)
        };
        if !unchanged {
            return Err("managed_backend_generation_changed");
        }
        Ok(super::ManagedRequestRecord {
            backend_instance_id: instance_id.to_string(),
            request_id: envelope.data.request_id,
            created_at: envelope.data.created_at,
            channel_id: envelope.data.channel_id,
            channel_name: envelope.data.channel_name,
            model_name: envelope.data.model_name,
            quota: envelope.data.quota,
            prompt_tokens: envelope.data.prompt_tokens,
            completion_tokens: envelope.data.completion_tokens,
            use_time: envelope.data.use_time,
            is_stream: envelope.data.is_stream,
            upstream_request_id: envelope.data.upstream_request_id,
        })
    }

    /// Returns the channel status read back by the backend after the write.
    pub(crate) fn managed_channel_set_status(
        &self,
        channel_id: i64,
        status: i64,
    ) -> Result<i64, &'static str> {
        let mut extra = serde_json::Map::new();
        extra.insert(
            "channelId".to_string(),
            serde_json::Value::Number(channel_id.into()),
        );
        extra.insert(
            "status".to_string(),
            serde_json::Value::Number(status.into()),
        );
        let (code, body) = self.managed_api_post("/api/convia/channel/status", extra)?;
        match code {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            404 => return Err("managed_channel_not_found"),
            400 => return Err("managed_backend_rejected"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            success: bool,
            data: StatusData,
        }
        #[derive(serde::Deserialize)]
        struct StatusData {
            status: i64,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        if !envelope.success {
            return Err("managed_backend_rejected");
        }
        Ok(envelope.data.status)
    }

    pub(crate) fn managed_channel_create(
        &self,
        client_token: &str,
        create: &ManagedChannelCreate,
    ) -> Result<ManagedChannel, &'static str> {
        let mut extra = serde_json::Map::new();
        let mut insert = |key: &str, value: serde_json::Value| {
            extra.insert(key.to_string(), value);
        };
        insert(
            "clientToken",
            serde_json::Value::String(client_token.to_string()),
        );
        insert("name", serde_json::Value::String(create.name.clone()));
        insert(
            "type",
            serde_json::Value::Number(create.channel_type.into()),
        );
        insert("group", serde_json::Value::String(create.group.clone()));
        insert(
            "models",
            serde_json::Value::Array(
                create
                    .models
                    .iter()
                    .map(|model| serde_json::Value::String(model.clone()))
                    .collect(),
            ),
        );
        insert(
            "baseUrl",
            serde_json::Value::String(create.base_url.clone()),
        );
        insert("key", serde_json::Value::String(create.key.clone()));
        insert("status", serde_json::Value::Number(create.status.into()));
        let (code, body) = self.managed_api_post("/api/convia/channel/create", extra)?;
        match code {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            409 => return Err("managed_channel_key_required"),
            400 => return Err("managed_backend_rejected"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct RawChannel {
            id: i64,
            name: String,
            status: i64,
            #[serde(rename = "type")]
            channel_type: i64,
            group: Option<String>,
            #[serde(default)]
            models: Option<String>,
            #[serde(default, rename = "baseUrl")]
            base_url: Option<String>,
            #[serde(default, rename = "keyConfigured")]
            key_configured: bool,
            #[serde(default, rename = "usageAvailable")]
            usage_available: bool,
            #[serde(default)]
            usage: RawUsage,
            #[serde(default, rename = "testedAt")]
            tested_at: i64,
            #[serde(default, rename = "responseTimeMs")]
            response_time_ms: i64,
        }
        #[derive(Default, serde::Deserialize)]
        struct RawUsage {
            #[serde(default)]
            requests: i64,
            #[serde(default)]
            quota: i64,
            #[serde(default)]
            tokens: i64,
            #[serde(default, rename = "lastUsedAt")]
            last_used_at: i64,
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            success: bool,
            data: CreateData,
        }
        #[derive(serde::Deserialize)]
        struct CreateData {
            channel: RawChannel,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        if !envelope.success {
            return Err("managed_backend_rejected");
        }
        Ok(ManagedChannel {
            id: envelope.data.channel.id,
            name: envelope.data.channel.name,
            status: envelope.data.channel.status,
            channel_type: envelope.data.channel.channel_type,
            group: envelope.data.channel.group.unwrap_or_default(),
            models: envelope.data.channel.models.unwrap_or_default(),
            base_url: envelope.data.channel.base_url.unwrap_or_default(),
            key_configured: envelope.data.channel.key_configured,
            usage_available: envelope.data.channel.usage_available,
            usage: super::ManagedChannelUsage {
                requests: envelope.data.channel.usage.requests,
                quota: envelope.data.channel.usage.quota,
                tokens: envelope.data.channel.usage.tokens,
                last_used_at: envelope.data.channel.usage.last_used_at,
            },
            tested_at: envelope.data.channel.tested_at,
            response_time_ms: envelope.data.channel.response_time_ms,
        })
    }

    /// Updates the routing-visible fields of one managed channel and returns
    /// the read-back row. The stored key, status and client token are not
    /// part of this request and stay untouched.
    pub(crate) fn managed_channel_update(
        &self,
        channel_id: i64,
        name: &str,
        channel_type: i64,
        group: &str,
        models: &[String],
        base_url: &str,
    ) -> Result<ManagedChannel, &'static str> {
        let mut extra = serde_json::Map::new();
        let mut insert = |key: &str, value: serde_json::Value| {
            extra.insert(key.to_string(), value);
        };
        insert("channelId", serde_json::Value::Number(channel_id.into()));
        insert("name", serde_json::Value::String(name.to_string()));
        insert("type", serde_json::Value::Number(channel_type.into()));
        insert("group", serde_json::Value::String(group.to_string()));
        insert(
            "models",
            serde_json::Value::Array(
                models
                    .iter()
                    .map(|model| serde_json::Value::String(model.clone()))
                    .collect(),
            ),
        );
        insert("baseUrl", serde_json::Value::String(base_url.to_string()));
        let (code, body) = self.managed_api_post("/api/convia/channel/update", extra)?;
        match code {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            404 => return Err("managed_channel_not_found"),
            400 => return Err("managed_backend_rejected"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct RawChannel {
            id: i64,
            name: String,
            status: i64,
            #[serde(rename = "type")]
            channel_type: i64,
            group: Option<String>,
            #[serde(default)]
            models: Option<String>,
            #[serde(default, rename = "baseUrl")]
            base_url: Option<String>,
            #[serde(default, rename = "keyConfigured")]
            key_configured: bool,
            #[serde(default, rename = "usageAvailable")]
            usage_available: bool,
            #[serde(default)]
            usage: RawUsage,
            #[serde(default, rename = "testedAt")]
            tested_at: i64,
            #[serde(default, rename = "responseTimeMs")]
            response_time_ms: i64,
        }
        #[derive(Default, serde::Deserialize)]
        struct RawUsage {
            #[serde(default)]
            requests: i64,
            #[serde(default)]
            quota: i64,
            #[serde(default)]
            tokens: i64,
            #[serde(default, rename = "lastUsedAt")]
            last_used_at: i64,
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            success: bool,
            data: UpdateData,
        }
        #[derive(serde::Deserialize)]
        struct UpdateData {
            channel: RawChannel,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        if !envelope.success {
            return Err("managed_backend_rejected");
        }
        Ok(ManagedChannel {
            id: envelope.data.channel.id,
            name: envelope.data.channel.name,
            status: envelope.data.channel.status,
            channel_type: envelope.data.channel.channel_type,
            group: envelope.data.channel.group.unwrap_or_default(),
            models: envelope.data.channel.models.unwrap_or_default(),
            base_url: envelope.data.channel.base_url.unwrap_or_default(),
            key_configured: envelope.data.channel.key_configured,
            usage_available: envelope.data.channel.usage_available,
            usage: super::ManagedChannelUsage {
                requests: envelope.data.channel.usage.requests,
                quota: envelope.data.channel.usage.quota,
                tokens: envelope.data.channel.usage.tokens,
                last_used_at: envelope.data.channel.usage.last_used_at,
            },
            tested_at: envelope.data.channel.tested_at,
            response_time_ms: envelope.data.channel.response_time_ms,
        })
    }

    pub(crate) fn managed_channel_delete(&self, channel_id: i64) -> Result<(), &'static str> {
        let mut extra = serde_json::Map::new();
        extra.insert(
            "channelId".to_string(),
            serde_json::Value::Number(channel_id.into()),
        );
        let (code, body) = self.managed_api_post("/api/convia/channel/delete", extra)?;
        match code {
            200 => {}
            401 | 403 => return Err("managed_authentication_failed"),
            404 => return Err("managed_channel_not_found"),
            400 => return Err("managed_backend_rejected"),
            _ => return Err("managed_backend_unavailable"),
        }
        #[derive(serde::Deserialize)]
        struct Envelope {
            success: bool,
            data: DeleteData,
        }
        #[derive(serde::Deserialize)]
        struct DeleteData {
            deleted: bool,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|_| "managed_backend_unavailable")?;
        if !envelope.success || !envelope.data.deleted {
            return Err("managed_backend_rejected");
        }
        Ok(())
    }

    fn spawn_watchdog(self: &Arc<Self>, child: launch::RunningChild, context: WatchContext) {
        let backend = Arc::clone(self);
        let child = Arc::new(Mutex::new(Some(child)));
        let watchdog_child = Arc::clone(&child);
        let spawned = std::thread::Builder::new()
            .name("managed-newapi-watch".to_owned())
            .spawn(move || {
                let Some(child) = watchdog_child
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
                else {
                    return;
                };
                backend.watch(child, context);
            });
        match spawned {
            Ok(watchdog) => lock(&self.inner).watchdog = Some(watchdog),
            Err(_) => {
                self.finish(Lifecycle::Failed, "managed_backend_watchdog_unavailable");
                if let Some(child) = child
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
                {
                    loop {
                        match child.wait(EXIT_POLL_MS) {
                            Ok(Some(_)) => break,
                            Ok(None) => std::thread::sleep(POLL),
                            Err(_) => break,
                        }
                    }
                }
            }
        }
    }

    fn watch(&self, child: launch::RunningChild, context: WatchContext) {
        let WatchContext {
            identity,
            port,
            pin,
            password,
            locks: _locks,
            stop,
        } = context;
        let deadline = Instant::now() + READY_DEADLINE;
        let mut ready = false;
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            match child.wait(0) {
                Ok(Some(_)) if !ready => {
                    self.finish(Lifecycle::Failed, "managed_backend_child_exited");
                    return;
                }
                Ok(Some(_)) => {
                    self.finish(Lifecycle::Failed, "managed_backend_child_lost");
                    return;
                }
                Ok(None) => {}
                Err(_) => {
                    self.finish(Lifecycle::Failed, "managed_backend_child_lost");
                    wait_for_child_exit(&child, &identity);
                    return;
                }
            }
            if !ready {
                if Instant::now() >= deadline {
                    self.finish(Lifecycle::Failed, "managed_backend_readiness_failed");
                    wait_for_child_exit(&child, &identity);
                    return;
                }
                if readiness_holds(&child, &identity, port, pin, &password) {
                    ready = true;
                    self.mark_ready();
                }
            }
            std::thread::sleep(POLL);
        }
        // Stop requested: wait for the job teardown to reap the child before
        // releasing either lock held by this watchdog.
        wait_for_child_exit(&child, &identity);
        self.finish(Lifecycle::Stopped, "stopped");
    }

    fn mark_ready(&self) {
        let mut inner = lock(&self.inner);
        inner.advance(LifecycleEvent::StartupVerified);
        inner.lifecycle = Some(Lifecycle::Ready);
        inner.reason = "ready";
        inner.verified_unix = Some(now_unix());
    }

    fn finish(&self, lifecycle: Lifecycle, reason: &'static str) {
        let running = {
            let mut inner = lock(&self.inner);
            inner.lifecycle = Some(lifecycle);
            inner.reason = reason;
            inner.instance_id = None;
            inner.running.take()
        };
        drop(running);
    }
}

fn readiness_holds(
    child: &launch::RunningChild,
    identity: &ProcessIdentity,
    port: u16,
    pin: [u8; 32],
    password: &str,
) -> bool {
    if !identity.matches(child.handle()) {
        return false;
    }
    if port_owner::owner_pid(port).ok().flatten() != Some(child.pid) {
        return false;
    }
    probe(port, pin, password).is_ok()
}

fn wait_for_child_exit(child: &launch::RunningChild, identity: &ProcessIdentity) {
    loop {
        match child.wait(EXIT_POLL_MS) {
            Ok(Some(_)) => return,
            Ok(None) if identity.matches(child.handle()) => std::thread::sleep(POLL),
            Ok(None) => return,
            Err(_) if identity.matches(child.handle()) => std::thread::sleep(POLL),
            Err(_) => return,
        }
    }
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn snapshot_of(inner: &Inner) -> Snapshot {
    Snapshot {
        state: inner.lifecycle().map_or("unavailable", state_str),
        reason: inner.reason,
        instance_id: inner.instance_id,
        version: inner.bundle_version.clone(),
        executable_sha256: inner.bundle_sha256.clone(),
        port: inner.running.as_ref().map(|running| running.port),
        last_verified_unix: inner.verified_unix,
    }
}

fn state_str(lifecycle: Lifecycle) -> &'static str {
    match lifecycle {
        Lifecycle::Unavailable => "unavailable",
        Lifecycle::Stopped => "stopped",
        Lifecycle::Starting => "starting",
        Lifecycle::Ready => "ready",
        Lifecycle::Stopping => "stopping",
        Lifecycle::Failed => "failed",
        Lifecycle::Conflict => "conflict",
        Lifecycle::PendingRestore => "pending_restore",
    }
}

fn bundle_reason(error: &BundleError) -> &'static str {
    match error {
        BundleError::ManifestMissing | BundleError::ExecutableMissing => {
            "managed_backend_not_packaged"
        }
        BundleError::DigestMismatch => "managed_backend_digest_mismatch",
        BundleError::PackageNotAccepted => "managed_backend_candidate_unaccepted",
        BundleError::ResourceRootUnavailable => "resource_dir_unavailable",
        _ => "managed_backend_bundle_invalid",
    }
}

fn start_reason(error: StartUnavailable) -> &'static str {
    match error {
        StartUnavailable::PrivateDataUnavailable => "managed_backend_private_data_unavailable",
        StartUnavailable::NotStopped => "managed_backend_state_invalid",
        StartUnavailable::BundleUnverified => "managed_backend_bundle_invalid",
        StartUnavailable::RuntimeAuthorizationIncomplete => "managed_backend_preflight_failed",
    }
}

struct WindowsPreflight {
    instance_dir: PathBuf,
    pin: Option<[u8; 32]>,
}

impl RuntimePreflight for WindowsPreflight {
    type InstanceLock = instance_lock::InstanceLock;
    type ChildJob = Job;
    type TlsMaterial = tls::TlsIdentity;
    type CertificatePin = [u8; 32];

    fn verify_private_data_acl(&mut self, instance_dir: &Path) -> Result<(), StartUnavailable> {
        private_dir::ensure_private_dir(instance_dir)
            .map_err(|_| StartUnavailable::PrivateDataUnavailable)
    }

    fn acquire_instance_lock(
        &mut self,
        _instance_id: Uuid,
    ) -> Result<Self::InstanceLock, StartUnavailable> {
        instance_lock::acquire(&self.instance_dir)
            .map_err(|_| StartUnavailable::RuntimeAuthorizationIncomplete)
    }

    fn prepare_child_job(&mut self) -> Result<Self::ChildJob, StartUnavailable> {
        Job::new().map_err(|_| StartUnavailable::RuntimeAuthorizationIncomplete)
    }

    fn prepare_loopback_tls(
        &mut self,
        _instance_id: Uuid,
    ) -> Result<Self::TlsMaterial, StartUnavailable> {
        let identity = tls::generate_loopback_identity()
            .map_err(|_| StartUnavailable::RuntimeAuthorizationIncomplete)?;
        self.pin = Some(identity.cert_sha256);
        Ok(identity)
    }

    fn verify_certificate_pin(
        &mut self,
        _instance_id: Uuid,
    ) -> Result<Self::CertificatePin, StartUnavailable> {
        let pin = self
            .pin
            .take()
            .ok_or(StartUnavailable::RuntimeAuthorizationIncomplete)?;
        tls::client_config(pin).map_err(|_| StartUnavailable::RuntimeAuthorizationIncomplete)?;
        Ok(pin)
    }
}

fn write_tls_material(instance_dir: &Path, identity: &tls::TlsIdentity) -> std::io::Result<()> {
    std::fs::write(instance_dir.join(CERT_FILE), identity.cert_pem.as_bytes())?;
    std::fs::write(instance_dir.join(KEY_FILE), identity.key_pem.as_bytes())
}

/// Persist the one-time credential under DPAPI before the child can read it,
/// and reuse the stored value for the same instance generation.
fn store_or_reuse_credential(
    instance_dir: &Path,
    instance_id: Uuid,
    generated: BootstrapCredential,
) -> std::io::Result<BootstrapCredential> {
    let path = instance_dir.join(SECRET_FILE);
    let entropy = instance_id.as_bytes();
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "managed credential is not a regular file",
                ));
            }
            let blob = std::fs::read(&path)?;
            let plain = secret_store::unprotect(&blob, entropy)?;
            let bytes = <[u8; 32]>::try_from(plain.as_slice()).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "managed credential has an invalid length",
                )
            })?;
            Ok(BootstrapCredential::from_raw(bytes))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let blob = secret_store::protect(generated.as_bytes(), entropy)?;
            let temporary = instance_dir.join(format!(".bootstrap-secret-{}.tmp", Uuid::new_v4()));
            let write_result = (|| {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temporary)?;
                file.write_all(&blob)?;
                file.sync_all()?;
                drop(file);
                std::fs::rename(&temporary, &path)
            })();
            if write_result.is_err() {
                let _ = std::fs::remove_file(&temporary);
            }
            write_result?;
            Ok(generated)
        }
        Err(error) => Err(error),
    }
}

fn pick_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

fn launch_spec(
    executable: &Path,
    instance_dir: &Path,
    port: u16,
) -> std::io::Result<launch::LaunchSpec> {
    Ok(launch::LaunchSpec {
        executable: executable.as_os_str().to_owned(),
        arguments: Vec::new(),
        working_dir: instance_dir.as_os_str().to_owned(),
        environment: runtime_environment(instance_dir, port)?,
    })
}

fn runtime_environment(
    instance_dir: &Path,
    port: u16,
) -> std::io::Result<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
    runtime_environment_with_system_root(instance_dir, port, std::env::var_os("SystemRoot"))
}

fn runtime_environment_with_system_root(
    instance_dir: &Path,
    port: u16,
    system_root: Option<std::ffi::OsString>,
) -> std::io::Result<Vec<(std::ffi::OsString, std::ffi::OsString)>> {
    let temp_dir = path_string(&instance_dir.join("tmp"));
    let system_root = system_root
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "SystemRoot is required for the managed Windows process",
            )
        })?;
    let mut environment: Vec<(std::ffi::OsString, std::ffi::OsString)> = [
        ("CLASHO_MANAGED_MODE", "1".to_owned()),
        ("HOST", "127.0.0.1".to_owned()),
        ("PORT", port.to_string()),
        (
            "CLASHO_TLS_CERT",
            path_string(&instance_dir.join(CERT_FILE)),
        ),
        ("CLASHO_TLS_KEY", path_string(&instance_dir.join(KEY_FILE))),
        ("CLASHO_PRIVATE_ROOT", path_string(instance_dir)),
        ("TEMP", temp_dir.clone()),
        ("TMP", temp_dir),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value.into()))
    .collect();
    // Windows process creation needs the host SystemRoot for loopback socket
    // setup; fail closed instead of silently launching without it.
    environment.push(("SystemRoot".into(), system_root));
    Ok(environment)
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn credential_password(credential: &BootstrapCredential) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut password = String::with_capacity(64);
    for byte in credential.as_bytes() {
        password.push(HEX[(byte >> 4) as usize] as char);
        password.push(HEX[(byte & 0x0f) as usize] as char);
    }
    password
}

fn bootstrap_document(password: &str) -> String {
    format!(
        r#"{{"version":{BOOTSTRAP_VERSION},"username":"{MANAGED_USERNAME}","password":"{password}"}}"#
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeError {
    Connect,
    Handshake,
    Response,
    Authentication,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeResponse {
    success: bool,
}

fn probe(port: u16, pin: [u8; 32], password: &str) -> Result<(), ProbeError> {
    require_ok(&exchange(
        port,
        pin,
        b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?)?;
    verify_credential(port, pin, password)
}

// Readiness verifies the administrator credential without issuing a login
// session, so repeated starts cannot exhaust the account's session budget.
fn verify_credential(port: u16, pin: [u8; 32], password: &str) -> Result<(), ProbeError> {
    let body = Zeroizing::new(format!(
        r#"{{"username":"{MANAGED_USERNAME}","password":"{password}"}}"#
    ));
    let request = Zeroizing::new(format!(
        "POST {PROBE_PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body.as_str()
    ));
    let response = exchange(port, pin, request.as_bytes())?;
    match response_status_code(&response)? {
        200 => require_probe_success(&response),
        401 | 403 => Err(ProbeError::Authentication),
        _ => Err(ProbeError::Response),
    }
}

fn exchange(port: u16, pin: [u8; 32], request: &[u8]) -> Result<Zeroizing<Vec<u8>>, ProbeError> {
    exchange_with_limit(port, pin, request, PROBE_LIMIT)
}

/// Build the one verification request. Printable ASCII only: a token with
/// whitespace, control bytes, or non-ASCII can never be a NewAPI call token and
/// would corrupt the request line or headers instead of being rejected.
fn models_request(token: &[u8]) -> Result<Zeroizing<String>, channel_credential::VerifyError> {
    if token.is_empty()
        || token.len() > 512
        || !token.iter().all(|byte| (0x21..=0x7e).contains(byte))
    {
        return Err(channel_credential::VerifyError::Rejected);
    }
    let token =
        std::str::from_utf8(token).map_err(|_| channel_credential::VerifyError::Rejected)?;
    Ok(Zeroizing::new(format!(
        "GET {MODELS_PATH} HTTP/1.0\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    )))
}

fn classify_models_response(
    status: u16,
    body: &[u8],
) -> Result<(), channel_credential::VerifyError> {
    match status {
        200 => {
            if serde_json::from_slice::<serde_json::Value>(body).is_ok() {
                Ok(())
            } else {
                Err(channel_credential::VerifyError::Rejected)
            }
        }
        401 | 403 => Err(channel_credential::VerifyError::Rejected),
        _ => Err(channel_credential::VerifyError::BackendUnavailable),
    }
}

fn exchange_with_limit(
    port: u16,
    pin: [u8; 32],
    request: &[u8],
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>, ProbeError> {
    let config = tls::client_config(pin).map_err(|_| ProbeError::Handshake)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let socket =
        TcpStream::connect_timeout(&address, PROBE_TIMEOUT).map_err(|_| ProbeError::Connect)?;
    socket
        .set_read_timeout(Some(PROBE_TIMEOUT))
        .map_err(|_| ProbeError::Connect)?;
    socket
        .set_write_timeout(Some(PROBE_TIMEOUT))
        .map_err(|_| ProbeError::Connect)?;
    let name = rustls::pki_types::ServerName::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST).into());
    let connection =
        rustls::ClientConnection::new(Arc::new(config), name).map_err(|_| ProbeError::Handshake)?;
    let mut stream = rustls::StreamOwned::new(connection, socket);
    stream
        .write_all(request)
        .map_err(|_| ProbeError::Response)?;
    let mut response = Zeroizing::new(Vec::new());
    let mut block = Zeroizing::new([0_u8; 1024]);
    loop {
        match stream.read(&mut block[..]) {
            Ok(0) => break,
            Ok(count) => {
                append_response_with_limit(&mut response, &block[..count], limit)?;
            }
            Err(_) => break,
        }
    }
    Ok(response)
}

fn append_probe_response(response: &mut Vec<u8>, chunk: &[u8]) -> Result<(), ProbeError> {
    append_response_with_limit(response, chunk, PROBE_LIMIT)
}

fn append_response_with_limit(
    response: &mut Vec<u8>,
    chunk: &[u8],
    limit: usize,
) -> Result<(), ProbeError> {
    if response.len().saturating_add(chunk.len()) > limit {
        return Err(ProbeError::Response);
    }
    response.extend_from_slice(chunk);
    Ok(())
}

fn response_status_code(response: &[u8]) -> Result<u16, ProbeError> {
    let separator = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or(ProbeError::Response)?;
    let head = &response[..separator];
    let first_line = head
        .split(|byte| *byte == b'\n')
        .next()
        .ok_or(ProbeError::Response)?;
    let first_line = std::str::from_utf8(first_line).map_err(|_| ProbeError::Response)?;
    let mut parts = first_line.split(' ');
    let version = parts.next().unwrap_or_default();
    let code = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(ProbeError::Response);
    }
    code.parse::<u16>().map_err(|_| ProbeError::Response)
}

fn require_ok(response: &[u8]) -> Result<(), ProbeError> {
    if response_status_code(response)? == 200 {
        Ok(())
    } else {
        Err(ProbeError::Response)
    }
}

fn require_probe_success(response: &[u8]) -> Result<(), ProbeError> {
    let separator = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or(ProbeError::Authentication)?;
    let envelope: ProbeResponse = serde_json::from_slice(&response[separator + 4..])
        .map_err(|_| ProbeError::Authentication)?;
    if envelope.success {
        Ok(())
    } else {
        Err(ProbeError::Authentication)
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managed_newapi::{
        resolve_manifest_path, sha256_file, verify_manifest_artifact, BundleManifest,
    };

    #[test]
    fn models_request_is_ascii_only_and_unambiguous() {
        let request = models_request(b"sk-synthetic-token").expect("request");
        assert!(request.starts_with("GET /v1/models HTTP/1.0\r\n"));
        assert!(request.contains("\r\nAuthorization: Bearer sk-synthetic-token\r\n"));
        assert!(request.ends_with("\r\n\r\n"));

        for invalid in [
            b"".as_slice(),
            b"sk-token with space",
            b"sk-token\r\nInjected: 1",
            b"sk-token\n",
            "sk-令牌".as_bytes(),
            &[b'a'; 513],
        ] {
            assert_eq!(
                models_request(invalid).unwrap_err(),
                channel_credential::VerifyError::Rejected
            );
        }
    }

    #[test]
    fn models_response_classification_matches_the_contract() {
        assert_eq!(classify_models_response(200, br#"{"data":[]}"#), Ok(()));
        assert_eq!(
            classify_models_response(200, b"not json"),
            Err(channel_credential::VerifyError::Rejected)
        );
        for status in [401, 403] {
            assert_eq!(
                classify_models_response(status, b""),
                Err(channel_credential::VerifyError::Rejected)
            );
        }
        for status in [400, 404, 429, 500, 503] {
            assert_eq!(
                classify_models_response(status, b""),
                Err(channel_credential::VerifyError::BackendUnavailable)
            );
        }
    }

    #[test]
    fn runtime_environment_names_the_contract_exactly() {
        let instance = Path::new("C:/data/instance");
        let environment = runtime_environment_with_system_root(
            instance,
            49152,
            Some(std::ffi::OsString::from("C:/Windows")),
        )
        .unwrap();
        let pairs: Vec<(String, String)> = environment
            .into_iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect();
        let temp = instance.join("tmp").to_string_lossy().into_owned();
        assert_eq!(
            pairs,
            vec![
                ("CLASHO_MANAGED_MODE".to_owned(), "1".to_owned()),
                ("HOST".to_owned(), "127.0.0.1".to_owned()),
                ("PORT".to_owned(), "49152".to_owned()),
                (
                    "CLASHO_TLS_CERT".to_owned(),
                    instance.join("tls.cert.pem").to_string_lossy().into_owned()
                ),
                (
                    "CLASHO_TLS_KEY".to_owned(),
                    instance.join("tls.key.pem").to_string_lossy().into_owned()
                ),
                (
                    "CLASHO_PRIVATE_ROOT".to_owned(),
                    "C:/data/instance".to_owned()
                ),
                ("TEMP".to_owned(), temp.clone()),
                ("TMP".to_owned(), temp),
                ("SystemRoot".to_owned(), "C:/Windows".to_owned()),
            ]
        );
    }

    #[test]
    fn runtime_environment_rejects_a_missing_system_root() {
        let error =
            runtime_environment_with_system_root(Path::new("C:/data/instance"), 49152, None)
                .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn bootstrap_document_carries_the_managed_username_and_hex_secret() {
        let credential = BootstrapCredential::from_raw([0xab; 32]);
        let password = credential_password(&credential);
        assert_eq!(password.len(), 64);
        assert!(password.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(
            bootstrap_document(&password),
            format!(
                r#"{{"version":1,"username":"convia-root","password":"{}"}}"#,
                "ab".repeat(32)
            )
        );
    }

    #[test]
    fn probe_response_requires_a_complete_200() {
        let good = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}".to_vec();
        assert_eq!(require_ok(&good), Ok(()));
        assert_eq!(
            require_ok(b"HTTP/1.1 404 Not Found\r\n\r\n"),
            Err(ProbeError::Response)
        );
        assert_eq!(
            require_ok(b"HTTP/1.1 200 OK\r\n"),
            Err(ProbeError::Response)
        );
        assert_eq!(require_ok(b""), Err(ProbeError::Response));
    }

    #[test]
    fn probe_response_requires_success_without_a_session_token() {
        let response = |body: &str| {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .into_bytes()
        };

        assert_eq!(
            require_probe_success(&response(r#"{"success":true}"#)),
            Ok(())
        );
        for body in [
            r#"{"success":false}"#,
            r#"{"success":true,"data":{"access_token":"test-token"}}"#,
            "{}",
            r#"{"success":"yes"}"#,
            "not-json",
        ] {
            assert_eq!(
                require_probe_success(&response(body)),
                Err(ProbeError::Authentication),
                "accepted invalid probe envelope: {body}"
            );
        }
    }

    #[test]
    fn probe_response_limit_is_enforced_before_appending() {
        let mut response = vec![b'x'; PROBE_LIMIT];
        assert_eq!(
            append_probe_response(&mut response, b"x"),
            Err(ProbeError::Response)
        );
        assert_eq!(response.len(), PROBE_LIMIT);
        assert_eq!(append_probe_response(&mut response, b""), Ok(()));
    }

    #[test]
    fn bundle_errors_map_to_distinct_reasons() {
        assert_eq!(
            bundle_reason(&BundleError::ManifestMissing),
            "managed_backend_not_packaged"
        );
        assert_eq!(
            bundle_reason(&BundleError::PackageNotAccepted),
            "managed_backend_candidate_unaccepted"
        );
        assert_eq!(
            bundle_reason(&BundleError::DigestMismatch),
            "managed_backend_digest_mismatch"
        );
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(bytes))
    }

    /// Writes a complete bundle whose executable is `source`, plus the source
    /// archive and patch the manifest binds.
    fn write_bundle(resource: &Path, config: &Path, source: &Path, accepted: bool) {
        let dir = resource.join("newapi");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(config).unwrap();
        let executable = dir.join("new-api.exe");
        std::fs::copy(source, &executable).unwrap();
        let executable_bytes = std::fs::read(&executable).unwrap();
        let archive = dir.join("newapi-source.tar.gz");
        std::fs::write(&archive, b"source").unwrap();
        let patch = dir.join("newapi-managed.patch");
        std::fs::write(&patch, b"patch").unwrap();
        let acceptance = if accepted {
            r#""state":"accepted","runtimeEnabled":true,"packageAccepted":true,"note":"test fixture""#
        } else {
            r#""state":"staged_only","runtimeEnabled":false,"packageAccepted":false,"note":"test fixture""#
        };
        let manifest = format!(
            r#"{{
  "schemaVersion": 1,
  "component": "newapi",
  "version": "v1.0.0",
  "sourceCommit": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "license": "AGPL-3.0",
  "executablePath": "new-api.exe",
  "executableSha256": "{}",
  "executableByteLength": {},
  "executableFormat": "PE32+",
  "architecture": "x64",
  "sourceArchivePath": "newapi-source.tar.gz",
  "sourceArchiveSha256": "{}",
  "sourceArchiveByteLength": 6,
  "patchPath": "newapi-managed.patch",
  "patchSha256": "{}",
  "patchByteLength": 5,
  "acceptance": {{ {} }}
}}"#,
            sha256_hex(&executable_bytes),
            executable_bytes.len(),
            sha256_hex(b"source"),
            sha256_hex(b"patch"),
            acceptance
        );
        std::fs::write(dir.join("manifest.json"), manifest).unwrap();
    }

    fn whoami_executable() -> PathBuf {
        Path::new(&std::env::var("SystemRoot").expect("SystemRoot"))
            .join("System32")
            .join("whoami.exe")
    }

    #[test]
    fn staged_bundle_never_starts_a_process() {
        let temp = tempfile::tempdir().unwrap();
        let resource = temp.path().join("resource");
        let config = temp.path().join("config");
        write_bundle(&resource, &config, &whoami_executable(), false);

        let backend = Arc::new(ManagedBackend::default());
        let snapshot = backend.start(&resource, &config);
        assert_eq!(snapshot.state, "unavailable");
        assert_eq!(snapshot.reason, "managed_backend_candidate_unaccepted");
        assert!(snapshot.instance_id.is_none());
        assert!(!config.join("managed/newapi/active-instance-id").exists());
    }

    #[test]
    #[ignore = "local Windows smoke test for the staged NewAPI candidate"]
    fn local_staged_candidate_probe_keeps_product_gate_closed() {
        let temp = tempfile::tempdir().unwrap();
        let resource_root = std::env::var_os("CLASHO_LOCAL_NEWAPI_RESOURCE_ROOT")
            .map(PathBuf::from)
            .expect("set CLASHO_LOCAL_NEWAPI_RESOURCE_ROOT to a staged resource root");
        let config_root = temp.path().join("application-config");
        std::fs::create_dir_all(&config_root).unwrap();

        let manifest_path = resource_root.join("newapi/manifest.json");
        let manifest: BundleManifest =
            serde_json::from_slice(&std::fs::read(manifest_path).unwrap()).unwrap();
        assert_eq!(manifest.acceptance.state, "staged_only");
        assert!(!manifest.acceptance.runtime_enabled);
        assert!(!manifest.acceptance.package_accepted);

        let resource_root = std::fs::canonicalize(resource_root).unwrap();
        let executable = resolve_manifest_path(&resource_root, &manifest.executable_path).unwrap();
        let source_archive =
            resolve_manifest_path(&resource_root, &manifest.source_archive_path).unwrap();
        let patch = resolve_manifest_path(&resource_root, &manifest.patch_path).unwrap();
        let executable_metadata = std::fs::symlink_metadata(&executable).unwrap();
        assert!(executable_metadata.file_type().is_file());
        assert_eq!(
            sha256_file(&executable).unwrap(),
            manifest.executable_sha256
        );
        assert_eq!(executable_metadata.len(), manifest.executable_byte_length);
        verify_manifest_artifact(
            &resource_root,
            &source_archive,
            &manifest.source_archive_sha256,
            manifest.source_archive_byte_length,
        )
        .unwrap();
        verify_manifest_artifact(
            &resource_root,
            &patch,
            &manifest.patch_sha256,
            manifest.patch_byte_length,
        )
        .unwrap();

        // Exercise the same application backend entry point against the real
        // local resource. The unaccepted manifest must remain unavailable.
        let backend = Arc::new(ManagedBackend::default());
        let gated = backend.start(&resource_root, &config_root);
        assert_eq!(gated.state, "unavailable");
        assert_eq!(gated.reason, "managed_backend_candidate_unaccepted");
        assert!(gated.instance_id.is_none());
        assert!(!config_root
            .join("managed/newapi/active-instance-id")
            .exists());

        // Separately smoke-test the pinned executable itself with a fresh,
        // private, disposable data root. This deliberately does not change the
        // package acceptance marker or use the user's application data.
        let data_root = temp.path().join("isolated-runtime/managed/newapi");
        private_dir::ensure_private_dir(&data_root).unwrap();
        let owner_lock = instance_lock::acquire(&data_root).unwrap();
        let instance_id = generation::load_or_create(&data_root).unwrap();
        let instance_dir = data_root.join(instance_id.to_string());
        private_dir::ensure_private_dir(&instance_dir).unwrap();
        let temp_dir = instance_dir.join("tmp");
        private_dir::ensure_private_dir(&temp_dir).unwrap();
        let instance_guard = instance_lock::acquire(&instance_dir).unwrap();
        let tls_identity = tls::generate_loopback_identity().unwrap();
        write_tls_material(&instance_dir, &tls_identity).unwrap();

        let credential = store_or_reuse_credential(
            &instance_dir,
            instance_id,
            BootstrapCredential::generate().unwrap(),
        )
        .unwrap();
        let password = Zeroizing::new(credential_password(&credential));
        drop(credential);
        let bootstrap = Zeroizing::new(bootstrap_document(&password));
        let port = pick_port().unwrap();
        let spec = launch_spec(&executable, &instance_dir, port).unwrap();
        let mut pipe = launch::CredentialPipe::new().unwrap();
        let job = Job::new().unwrap();
        let suspended = launch::launch_suspended(&spec, &job, Some(pipe.reader())).unwrap();
        let identity = ProcessIdentity::capture(suspended.handle()).unwrap();
        pipe.write_all(bootstrap.as_bytes()).unwrap();
        drop(pipe);
        let child = suspended.resume().unwrap();

        let deadline = Instant::now() + READY_DEADLINE;
        let mut ready = false;
        let mut failure = "candidate did not become ready before the deadline".to_owned();
        loop {
            match child.wait(0) {
                Ok(Some(code)) => {
                    failure = format!("candidate exited before readiness with code {code}");
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    failure = format!("candidate process wait failed: {error}");
                    break;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            if readiness_holds(&child, &identity, port, tls_identity.cert_sha256, &password) {
                ready = true;
                break;
            }
            std::thread::sleep(POLL);
        }

        if ready {
            let invalid_password = Zeroizing::new(format!("{}-invalid", password.as_str()));
            assert_eq!(
                verify_credential(port, tls_identity.cert_sha256, &invalid_password),
                Err(ProbeError::Authentication),
                "the real candidate must reject a wrong administrator password"
            );
            assert_eq!(
                verify_credential(port, tls_identity.cert_sha256, &password),
                Ok(()),
                "a failed probe must not invalidate the persisted administrator credential"
            );
        }
        assert!(ready, "{failure}");
        let database = instance_dir.join("one-api.db");
        assert!(
            database.is_file(),
            "managed candidate did not create its SQLite database"
        );
        let database_probe = Uuid::new_v4().to_string();
        {
            let connection = rusqlite::Connection::open(&database).unwrap();
            connection.busy_timeout(Duration::from_secs(5)).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS clasho_acceptance_probe (
                        id TEXT PRIMARY KEY NOT NULL,
                        value TEXT NOT NULL
                    );",
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO clasho_acceptance_probe (id, value) VALUES (?1, ?2)",
                    rusqlite::params![instance_id.to_string(), database_probe],
                )
                .unwrap();
            // Fill the administrator's active-session budget directly. A
            // healthy instance must still pass readiness because the probe is
            // not allowed to issue a login session.
            let root_id: i64 = connection
                .query_row("SELECT id FROM users WHERE role = 100 LIMIT 1", [], |row| {
                    row.get(0)
                })
                .unwrap();
            let now = now_unix();
            for index in 0..50 {
                connection
                    .execute(
                        "INSERT INTO user_sessions (sid, user_id, version, user_auth_version, status, refresh_hash, previous_valid_until, login_method, created_at, last_active_at, expires_at, revoked_at) VALUES (?1, ?2, 1, 1, 'active', ?3, 0, 'password', ?4, ?4, ?5, 0)",
                        rusqlite::params![
                            format!("cap-session-{index}"),
                            root_id,
                            "a".repeat(64),
                            now,
                            now + 3600
                        ],
                    )
                    .unwrap();
            }
        }
        assert_eq!(
            probe(port, tls_identity.cert_sha256, &password),
            Ok(()),
            "readiness must hold with the 50-session active budget full"
        );
        let connection = rusqlite::Connection::open(&database).unwrap();
        let sessions: i64 = connection
            .query_row("SELECT COUNT(*) FROM user_sessions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            sessions, 50,
            "readiness must not issue an additional login session"
        );
        drop(connection);

        drop(job);
        wait_for_child_exit(&child, &identity);
        assert_eq!(port_owner::owner_pid(port).unwrap(), None);

        // Restart the real candidate against the same private instance. The
        // generation marker, SQLite database, and protected bootstrap secret
        // must survive the process boundary; a fresh password must not replace
        // the administrator identity created above.
        let restart_port = pick_port().unwrap();
        let restart_spec = launch_spec(&executable, &instance_dir, restart_port).unwrap();
        let mut restart_pipe = launch::CredentialPipe::new().unwrap();
        let restart_job = Job::new().unwrap();
        let restart_suspended =
            launch::launch_suspended(&restart_spec, &restart_job, Some(restart_pipe.reader()))
                .unwrap();
        let restart_identity = ProcessIdentity::capture(restart_suspended.handle()).unwrap();
        restart_pipe.write_all(bootstrap.as_bytes()).unwrap();
        drop(restart_pipe);
        let restart_child = restart_suspended.resume().unwrap();
        let restart_deadline = Instant::now() + READY_DEADLINE;
        let mut restart_ready = false;
        while Instant::now() < restart_deadline {
            if let Ok(Some(code)) = restart_child.wait(0) {
                panic!("candidate exited during restart before readiness: {code}");
            }
            if readiness_holds(
                &restart_child,
                &restart_identity,
                restart_port,
                tls_identity.cert_sha256,
                &password,
            ) {
                restart_ready = true;
                break;
            }
            std::thread::sleep(POLL);
        }
        assert!(
            restart_ready,
            "candidate did not recover its database on restart"
        );
        let invalid_restart_password = Zeroizing::new(format!("{}-invalid", password.as_str()));
        assert_eq!(
            verify_credential(
                restart_port,
                tls_identity.cert_sha256,
                &invalid_restart_password
            ),
            Err(ProbeError::Authentication)
        );
        assert_eq!(
            verify_credential(restart_port, tls_identity.cert_sha256, &password),
            Ok(()),
            "the original administrator credential must remain valid after restart"
        );
        {
            let connection = rusqlite::Connection::open(&database).unwrap();
            connection.busy_timeout(Duration::from_secs(5)).unwrap();
            let recovered_probe: String = connection
                .query_row(
                    "SELECT value FROM clasho_acceptance_probe WHERE id = ?1",
                    [instance_id.to_string()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(recovered_probe, database_probe);
        }
        drop(restart_job);
        wait_for_child_exit(&restart_child, &restart_identity);
        assert_eq!(port_owner::owner_pid(restart_port).unwrap(), None);

        // A port occupied by an unrelated process is a negative control: the
        // candidate must exit before serving or mutating the managed database.
        let occupied = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let occupied_port = occupied.local_addr().unwrap().port();
        assert_eq!(
            port_owner::owner_pid(occupied_port).unwrap(),
            Some(std::process::id()),
            "negative-control listener must own the occupied port"
        );
        let occupied_spec = launch_spec(&executable, &instance_dir, occupied_port).unwrap();
        let mut occupied_pipe = launch::CredentialPipe::new().unwrap();
        let occupied_job = Job::new().unwrap();
        let occupied_suspended =
            launch::launch_suspended(&occupied_spec, &occupied_job, Some(occupied_pipe.reader()))
                .unwrap();
        let occupied_identity = ProcessIdentity::capture(occupied_suspended.handle()).unwrap();
        occupied_pipe.write_all(bootstrap.as_bytes()).unwrap();
        drop(occupied_pipe);
        let occupied_child = occupied_suspended.resume().unwrap();
        let occupied_deadline = Instant::now() + Duration::from_secs(20);
        let mut occupied_exit = None;
        while Instant::now() < occupied_deadline {
            if let Some(code) = occupied_child.wait(0).unwrap() {
                occupied_exit = Some(code);
                break;
            }
            std::thread::sleep(POLL);
        }
        drop(occupied_job);
        wait_for_child_exit(&occupied_child, &occupied_identity);
        assert!(
            occupied_exit.is_some_and(|code| code != 0),
            "candidate must exit unsuccessfully while an unrelated process owns its port"
        );
        assert_eq!(
            port_owner::owner_pid(occupied_port).unwrap(),
            Some(std::process::id())
        );
        {
            let connection = rusqlite::Connection::open(&database).unwrap();
            let preserved_probe: String = connection
                .query_row(
                    "SELECT value FROM clasho_acceptance_probe WHERE id = ?1",
                    [instance_id.to_string()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                preserved_probe, database_probe,
                "a failed bind must not mutate the existing managed database"
            );
        }
        drop(occupied);
        assert_eq!(port_owner::owner_pid(occupied_port).unwrap(), None);

        drop(instance_guard);
        drop(owner_lock);
        assert!(ready, "{failure}");
        println!(
            "locally verified {} ({}) on 127.0.0.1:{} with an isolated test directory; invalid credential rejected",
            manifest.version, manifest.executable_sha256, port
        );
    }

    #[test]
    fn corrupt_generation_marker_is_not_replaced_or_started() {
        let temp = tempfile::tempdir().unwrap();
        let resource = temp.path().join("resource");
        let config = temp.path().join("config");
        write_bundle(&resource, &config, &whoami_executable(), true);
        let data_root = config.join("managed/newapi");
        private_dir::ensure_private_dir(&data_root).unwrap();
        let marker = data_root.join(generation::GENERATION_FILE);
        std::fs::write(&marker, "invalid-generation").unwrap();

        let backend = Arc::new(ManagedBackend::default());
        let snapshot = backend.start(&resource, &config);

        assert_eq!(snapshot.state, "failed");
        assert_eq!(snapshot.reason, "managed_backend_generation_invalid");
        assert!(snapshot.instance_id.is_none());
        assert_eq!(
            std::fs::read_to_string(marker).unwrap(),
            "invalid-generation"
        );
    }

    #[test]
    fn generation_and_credential_recover_across_process_restart() {
        const ROOT_ENV: &str = "CLASHO_TEST_GENERATION_RECOVERY_ROOT";
        const INSTANCE_ENV: &str = "CLASHO_TEST_GENERATION_RECOVERY_INSTANCE";

        if let Some(root) = std::env::var_os(ROOT_ENV) {
            let data_root = PathBuf::from(root);
            private_dir::ensure_private_dir(&data_root).unwrap();
            let instance_id = generation::load_or_create(&data_root).unwrap();
            assert_eq!(
                std::env::var(INSTANCE_ENV).unwrap(),
                instance_id.to_string()
            );
            let instance_dir = data_root.join(instance_id.to_string());
            private_dir::ensure_private_dir(&instance_dir).unwrap();

            let recovered = store_or_reuse_credential(
                &instance_dir,
                instance_id,
                BootstrapCredential::from_raw([0x22; 32]),
            )
            .unwrap();
            assert_eq!(recovered.as_bytes(), &[0x11; 32]);
            return;
        }

        let temp = tempfile::tempdir().unwrap();
        let data_root = temp.path().join("managed/newapi");
        private_dir::ensure_private_dir(&data_root).unwrap();
        let instance_id = generation::load_or_create(&data_root).unwrap();
        let instance_dir = data_root.join(instance_id.to_string());
        private_dir::ensure_private_dir(&instance_dir).unwrap();
        drop(
            store_or_reuse_credential(
                &instance_dir,
                instance_id,
                BootstrapCredential::from_raw([0x11; 32]),
            )
            .unwrap(),
        );

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "managed_newapi::supervisor::tests::generation_and_credential_recover_across_process_restart",
            ])
            .env(ROOT_ENV, &data_root)
            .env(INSTANCE_ENV, instance_id.to_string())
            .status()
            .expect("spawn recovery test process");
        assert!(status.success(), "recovery test process failed: {status}");

        let recovered = store_or_reuse_credential(
            &instance_dir,
            instance_id,
            BootstrapCredential::from_raw([0x33; 32]),
        )
        .unwrap();
        assert_eq!(recovered.as_bytes(), &[0x11; 32]);
        assert_eq!(
            std::fs::read_to_string(data_root.join(generation::GENERATION_FILE)).unwrap(),
            instance_id.to_string()
        );
    }

    #[test]
    fn start_marks_a_child_that_exits_before_readiness_as_failed() {
        let temp = tempfile::tempdir().unwrap();
        let resource = temp.path().join("resource");
        let config = temp.path().join("config");
        write_bundle(&resource, &config, &whoami_executable(), true);

        let backend = Arc::new(ManagedBackend::default());
        let started = backend.start(&resource, &config);
        assert_eq!(started.state, "starting");
        assert!(started.instance_id.is_some());
        assert!(started.port.is_some());
        let generation_marker = config.join("managed/newapi/active-instance-id");
        assert_eq!(
            std::fs::read_to_string(&generation_marker).unwrap(),
            started.instance_id.unwrap().to_string()
        );

        let deadline = Instant::now() + Duration::from_secs(20);
        let terminal = loop {
            let snapshot = backend.snapshot(&resource, &config);
            if snapshot.state == "failed" || snapshot.state == "ready" {
                break snapshot;
            }
            assert!(
                Instant::now() < deadline,
                "supervisor never reached a terminal state"
            );
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(terminal.state, "failed");
        assert!(
            terminal.reason == "managed_backend_child_exited"
                || terminal.reason == "managed_backend_readiness_failed",
            "unexpected reason {}",
            terminal.reason
        );
        assert_eq!(backend.stop().state, terminal.state);

        // A new supervisor instance must recover the same database generation
        // and therefore the same DPAPI-protected bootstrap credential.
        let restarted_backend = Arc::new(ManagedBackend::default());
        let restarted = restarted_backend.start(&resource, &config);
        assert_eq!(restarted.state, "starting");
        assert_eq!(restarted.instance_id, started.instance_id);

        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let snapshot = restarted_backend.snapshot(&resource, &config);
            if snapshot.state == "failed" {
                break;
            }
            assert!(Instant::now() < deadline, "restarted child did not exit");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    #[test]
    fn credential_is_reused_for_a_generation_and_corruption_fails_closed() {
        let temp = tempfile::tempdir().unwrap();
        let instance_id = Uuid::new_v4();
        private_dir::ensure_private_dir(temp.path()).unwrap();

        let first = store_or_reuse_credential(
            temp.path(),
            instance_id,
            BootstrapCredential::from_raw([0x11; 32]),
        )
        .unwrap();
        assert_eq!(first.as_bytes(), &[0x11; 32]);
        drop(first);

        let reused = store_or_reuse_credential(
            temp.path(),
            instance_id,
            BootstrapCredential::from_raw([0x22; 32]),
        )
        .unwrap();
        assert_eq!(reused.as_bytes(), &[0x11; 32]);
        drop(reused);

        let secret_path = temp.path().join(SECRET_FILE);
        let mut corrupt = std::fs::read(&secret_path).unwrap();
        corrupt[0] ^= 0x01;
        std::fs::write(&secret_path, &corrupt).unwrap();
        assert!(store_or_reuse_credential(
            temp.path(),
            instance_id,
            BootstrapCredential::from_raw([0x33; 32]),
        )
        .is_err());
        assert_eq!(std::fs::read(secret_path).unwrap(), corrupt);
    }

    #[test]
    fn conflict_and_pending_restore_cannot_be_overwritten_by_start() {
        for lifecycle in [Lifecycle::Conflict, Lifecycle::PendingRestore] {
            let temp = tempfile::tempdir().unwrap();
            let backend = Arc::new(ManagedBackend::default());
            {
                let mut inner = lock(&backend.inner);
                inner.lifecycle = Some(lifecycle);
                inner.reason = "recovery_required";
            }

            let snapshot = backend.start(temp.path(), temp.path());

            assert_eq!(snapshot.state, state_str(lifecycle));
            assert_eq!(snapshot.reason, "recovery_required");
            assert!(snapshot.instance_id.is_none());
        }
    }

    #[test]
    fn duplicate_start_during_startup_returns_the_existing_generation() {
        let temp = tempfile::tempdir().unwrap();
        let backend = Arc::new(ManagedBackend::default());
        let instance_id = Uuid::new_v4();
        {
            let mut inner = lock(&backend.inner);
            inner.lifecycle = Some(Lifecycle::Starting);
            inner.reason = "starting";
            inner.instance_id = Some(instance_id);
        }

        let snapshot = backend.start(temp.path(), temp.path());

        assert_eq!(snapshot.state, "starting");
        assert_eq!(snapshot.instance_id, Some(instance_id));
        assert_eq!(snapshot.reason, "starting");
    }
}
