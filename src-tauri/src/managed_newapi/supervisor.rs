//! Windows supervisor for the App-managed NewAPI sidecar.
//!
//! The supervisor is the only owner of the managed child. It performs every
//! runtime proof, launches the child suspended inside a kill-on-close job,
//! delivers the one-time administrator secret over the private stdin pipe and
//! reports `ready` only after identity, port ownership, the pinned TLS
//! handshake and the authenticated status response all match the generation
//! this launch created.
//!
//! Runtime contract with the patched NewAPI binary (see the managed NewAPI
//! integration spec): no arguments; an explicit environment
//! (`CONVIA_MANAGED`, `CONVIA_INSTANCE_ID`, `CONVIA_DATA_DIR`, `CONVIA_LISTEN`,
//! `CONVIA_TLS_CERT_FILE`, `CONVIA_TLS_KEY_FILE`); the 32-byte bootstrap secret
//! on stdin followed by EOF; and `GET /api/convia/status` over the loopback TLS
//! listener returning `{"instanceId": "<uuid>", "protocolVersion": 1}`.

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

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    authorize_start, identity::ProcessIdentity, instance_lock, job::Job, launch, port_owner,
    prepare_start, private_dir, resolve_bundle, secret_store, tls, BootstrapCredential,
    BundleError, Lifecycle, LifecycleEvent, RuntimePreflight, StartPlan, StartUnavailable,
    VerifiedBundle,
};

const READY_DEADLINE: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(100);
const EXIT_POLL_MS: u32 = 200;
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_LIMIT: usize = 8 * 1024;
const STATUS_PATH: &str = "/api/convia/status";
const PROTOCOL_VERSION: u64 = 1;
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
    /// Retains the single-instance lock for the lifetime of the child.
    _lock: instance_lock::InstanceLock,
    stop: Arc<AtomicBool>,
    port: u16,
    instance_id: Uuid,
}

#[derive(Default)]
struct Inner {
    lifecycle: Option<Lifecycle>,
    reason: &'static str,
    instance_id: Option<Uuid>,
    running: Option<Running>,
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
}

impl Default for ManagedBackend {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner::new()),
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
        {
            let inner = lock(&self.inner);
            if inner.running.is_some() {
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
        let running = {
            let mut inner = lock(&self.inner);
            let Some(running) = inner.running.take() else {
                return snapshot_of(&inner);
            };
            inner.advance(LifecycleEvent::StopRequested);
            inner.reason = "stopping";
            running
        };
        running.stop.store(true, Ordering::SeqCst);
        // Dropping the job closes the last handle, which terminates every
        // process in the tree; the watchdog reports the final state.
        drop(running);
        let inner = lock(&self.inner);
        snapshot_of(&inner)
    }

    /// Terminate the managed child, if any. Used on application exit.
    pub(crate) fn shutdown(&self) {
        let running = lock(&self.inner).running.take();
        if let Some(running) = running {
            running.stop.store(true, Ordering::SeqCst);
            drop(running);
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
        let instance_id = Uuid::new_v4();
        let instance_dir = bundle.data_root().join(instance_id.to_string());
        let mut preflight = WindowsPreflight {
            instance_dir: instance_dir.clone(),
            pin: None,
        };
        let authorization =
            authorize_start(bundle, instance_id, &mut preflight).map_err(start_reason)?;
        let plan =
            prepare_start(bundle, lifecycle, instance_id, authorization).map_err(start_reason)?;
        self.launch_prepared(bundle, instance_id, &instance_dir, plan)
    }

    fn launch_prepared(
        self: &Arc<Self>,
        _bundle: &VerifiedBundle,
        instance_id: Uuid,
        instance_dir: &Path,
        plan: StartPlan<WindowsPreflight>,
    ) -> Result<(), &'static str> {
        let StartPlan {
            executable,
            credential,
            authorization,
            ..
        } = plan;
        let (instance_guard, job, tls_identity, pin) = authorization.into_parts();

        write_tls_material(instance_dir, &tls_identity)
            .map_err(|_| "managed_backend_tls_material_failed")?;
        let credential = store_or_reuse_credential(instance_dir, instance_id, credential)
            .map_err(|_| "managed_backend_credential_failed")?;

        let port = pick_port().map_err(|_| "managed_backend_port_unavailable")?;
        let spec = launch_spec(&executable, instance_dir, instance_id, port);
        let mut pipe =
            launch::CredentialPipe::new().map_err(|_| "managed_backend_launch_failed")?;
        let suspended = launch::launch_suspended(&spec, &job, Some(pipe.reader()))
            .map_err(|_| "managed_backend_launch_failed")?;
        let identity = ProcessIdentity::capture(suspended.handle())
            .map_err(|_| "managed_backend_launch_failed")?;
        credential
            .write_once_to(&mut pipe)
            .map_err(|_| "managed_backend_credential_failed")?;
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
                _lock: instance_guard,
                stop: Arc::clone(&stop),
                port,
                instance_id,
            });
        }
        self.spawn_watchdog(child, identity, instance_id, port, pin, stop);
        Ok(())
    }

    fn spawn_watchdog(
        self: &Arc<Self>,
        child: launch::RunningChild,
        identity: ProcessIdentity,
        instance_id: Uuid,
        port: u16,
        pin: [u8; 32],
        stop: Arc<AtomicBool>,
    ) {
        let backend = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("managed-newapi-watch".to_owned())
            .spawn(move || backend.watch(child, identity, instance_id, port, pin, stop));
        if spawned.is_err() {
            self.finish(Lifecycle::Failed, "managed_backend_watchdog_unavailable");
        }
    }

    fn watch(
        &self,
        child: launch::RunningChild,
        identity: ProcessIdentity,
        instance_id: Uuid,
        port: u16,
        pin: [u8; 32],
        stop: Arc<AtomicBool>,
    ) {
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
                    return;
                }
            }
            if !ready {
                if Instant::now() >= deadline {
                    self.finish(Lifecycle::Failed, "managed_backend_readiness_failed");
                    return;
                }
                if readiness_holds(&child, &identity, port, pin, instance_id) {
                    ready = true;
                    self.mark_ready();
                }
            }
            std::thread::sleep(POLL);
        }
        // Stop requested: wait for the job teardown to reap the child.
        loop {
            match child.wait(EXIT_POLL_MS) {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if !identity.matches(child.handle()) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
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
    instance_id: Uuid,
) -> bool {
    if !identity.matches(child.handle()) {
        return false;
    }
    if port_owner::owner_pid(port).ok().flatten() != Some(child.pid) {
        return false;
    }
    probe(port, pin, instance_id).is_ok()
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
    if let Ok(blob) = std::fs::read(&path) {
        if let Ok(plain) = secret_store::unprotect(&blob, entropy) {
            if let Ok(bytes) = <[u8; 32]>::try_from(plain.as_slice()) {
                return Ok(BootstrapCredential::from_raw(bytes));
            }
        }
    }
    let blob = secret_store::protect(generated.as_bytes(), entropy)?;
    std::fs::write(&path, blob)?;
    Ok(generated)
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
    instance_id: Uuid,
    port: u16,
) -> launch::LaunchSpec {
    launch::LaunchSpec {
        executable: executable.as_os_str().to_owned(),
        arguments: Vec::new(),
        working_dir: instance_dir.as_os_str().to_owned(),
        environment: runtime_environment(instance_dir, instance_id, port),
    }
}

fn runtime_environment(
    instance_dir: &Path,
    instance_id: Uuid,
    port: u16,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    [
        ("CONVIA_MANAGED", "1".to_owned()),
        ("CONVIA_INSTANCE_ID", instance_id.to_string()),
        ("CONVIA_DATA_DIR", path_string(instance_dir)),
        ("CONVIA_LISTEN", format!("127.0.0.1:{port}")),
        (
            "CONVIA_TLS_CERT_FILE",
            path_string(&instance_dir.join(CERT_FILE)),
        ),
        (
            "CONVIA_TLS_KEY_FILE",
            path_string(&instance_dir.join(KEY_FILE)),
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value.into()))
    .collect()
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StatusBody {
    instance_id: Uuid,
    protocol_version: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeError {
    Connect,
    Handshake,
    Response,
    ForeignInstance,
}

fn probe(port: u16, pin: [u8; 32], instance_id: Uuid) -> Result<(), ProbeError> {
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
    let request =
        format!("GET {STATUS_PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|_| ProbeError::Response)?;
    let mut response = Vec::new();
    let mut block = [0_u8; 1024];
    loop {
        match stream.read(&mut block) {
            Ok(0) => break,
            Ok(count) => {
                response.extend_from_slice(&block[..count]);
                if response.len() > PROBE_LIMIT {
                    return Err(ProbeError::Response);
                }
            }
            Err(_) => break,
        }
    }
    parse_status(&response, instance_id)
}

fn parse_status(response: &[u8], instance_id: Uuid) -> Result<(), ProbeError> {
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
    if !version.starts_with("HTTP/1.") || code != "200" {
        return Err(ProbeError::Response);
    }
    let body: StatusBody =
        serde_json::from_slice(&response[separator + 4..]).map_err(|_| ProbeError::Response)?;
    if body.instance_id != instance_id || body.protocol_version != PROTOCOL_VERSION {
        return Err(ProbeError::ForeignInstance);
    }
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_environment_names_the_contract_exactly() {
        let instance = Path::new("C:/data/instance");
        let environment = runtime_environment(instance, Uuid::nil(), 49152);
        let pairs: Vec<(String, String)> = environment
            .into_iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("CONVIA_MANAGED".to_owned(), "1".to_owned()),
                (
                    "CONVIA_INSTANCE_ID".to_owned(),
                    "00000000-0000-0000-0000-000000000000".to_owned()
                ),
                ("CONVIA_DATA_DIR".to_owned(), "C:/data/instance".to_owned()),
                ("CONVIA_LISTEN".to_owned(), "127.0.0.1:49152".to_owned()),
                (
                    "CONVIA_TLS_CERT_FILE".to_owned(),
                    instance.join("tls.cert.pem").to_string_lossy().into_owned()
                ),
                (
                    "CONVIA_TLS_KEY_FILE".to_owned(),
                    instance.join("tls.key.pem").to_string_lossy().into_owned()
                ),
            ]
        );
    }

    fn status_response(body: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}").into_bytes()
    }

    #[test]
    fn status_requires_the_launched_instance_and_protocol() {
        let id = Uuid::nil();
        let good = format!(r#"{{"instanceId":"{id}","protocolVersion":1}}"#);
        assert_eq!(parse_status(&status_response(&good), id), Ok(()));
        let other = Uuid::from_u128(1);
        assert_eq!(
            parse_status(&status_response(&good), other),
            Err(ProbeError::ForeignInstance)
        );
        let wrong_protocol = format!(r#"{{"instanceId":"{id}","protocolVersion":2}}"#);
        assert_eq!(
            parse_status(&status_response(&wrong_protocol), id),
            Err(ProbeError::ForeignInstance)
        );
    }

    #[test]
    fn status_rejects_non_200_and_truncated_payloads() {
        let id = Uuid::nil();
        assert_eq!(
            parse_status(b"HTTP/1.1 404 Not Found\r\n\r\n", id),
            Err(ProbeError::Response)
        );
        assert_eq!(
            parse_status(b"HTTP/1.1 200 OK\r\n", id),
            Err(ProbeError::Response)
        );
        assert_eq!(parse_status(b"", id), Err(ProbeError::Response));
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
    }
}
