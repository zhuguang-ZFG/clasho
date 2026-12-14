//! Foundations and supervisor for the App-managed NewAPI sidecar.
//!
//! Resource resolution, the lifecycle model, the start authorization and the
//! platform launcher live here. The Windows supervisor (`supervisor`) performs
//! every runtime proof in [`StartAuthorization`] before it consumes a
//! [`StartPlan`]; nothing in this module starts the sidecar on read paths.

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

#[allow(dead_code)] // channel trial custody
pub(crate) mod channel_credential;
#[allow(dead_code)] // consumed by the trial command and its tests
pub(crate) mod channel_trial;
#[allow(dead_code)] // consumed by the supervisor launcher
mod generation;
#[cfg(windows)]
#[allow(dead_code)] // consumed by the supervisor launcher
mod identity;
#[allow(dead_code)] // consumed by the supervisor launcher
mod instance_lock;
#[cfg(windows)]
#[allow(dead_code)] // consumed by the supervisor launcher
mod job;
#[cfg(windows)]
#[allow(dead_code)] // consumed by the supervisor launcher
mod launch;
#[cfg(windows)]
#[allow(dead_code)] // consumed by the supervisor launcher
mod port_owner;
pub(crate) mod private_dir;
#[cfg(windows)]
#[allow(dead_code)] // consumed by the supervisor launcher
pub(crate) mod secret_store;
#[cfg(windows)]
mod supervisor;
#[cfg(not(windows))]
mod supervisor_stub;
#[allow(dead_code)] // consumed by the supervisor launcher
mod tls;

#[cfg(windows)]
pub(crate) use supervisor::{ManagedBackend, ManagedChannel, ManagedChannelCreate, Snapshot};
#[cfg(not(windows))]
pub(crate) use supervisor_stub::{ManagedBackend, ManagedChannel, ManagedChannelCreate, Snapshot};

/// Seven-day consume-log aggregate reported with one managed channel. NewAPI
/// remains the billing authority; the desktop only mirrors its numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelUsage {
    pub requests: i64,
    pub quota: i64,
    pub tokens: i64,
    pub last_used_at: i64,
}

/// One explicit administrator health probe result. The managed root
/// credential authorizes the probe; the channel key goes to the upstream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelTestResult {
    pub success: bool,
    pub time_ms: i64,
    pub error_code: Option<String>,
    pub status_code: Option<u16>,
}

/// Sanitized consume-log record selected by request id. It carries only
/// attribution and billing fields, never prompt content or credentials.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedRequestRecord {
    pub backend_instance_id: String,
    pub request_id: String,
    pub created_at: i64,
    pub channel_id: i64,
    pub channel_name: String,
    pub model_name: String,
    pub quota: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub use_time: i64,
    pub is_stream: bool,
    pub upstream_request_id: String,
}

/// Private data root for the managed sidecar, shared across generations.
pub(crate) fn data_root(config_root: &Path) -> PathBuf {
    config_root.join("managed").join("newapi")
}

/// Active generation for custody operations, without creating one.
pub(crate) fn load_instance_id(config_root: &Path) -> Result<Option<Uuid>, &'static str> {
    generation::load_existing(&data_root(config_root))
        .map_err(|_| "managed_backend_generation_invalid")
}

/// Read-only credential binding status for one managed channel.
///
/// Missing generation means no binding can exist yet, so the read returns
/// empty without creating anything or touching the vault.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChannelCredentialStatus {
    pub(crate) binding: Option<channel_credential::CredentialBinding>,
    pub(crate) pending_cleanup: bool,
}

pub(crate) fn channel_credential_status(
    config_root: &Path,
    channel_id: i64,
) -> Result<ChannelCredentialStatus, channel_credential::CredentialError> {
    let root = data_root(config_root);
    let instance = match generation::load_existing(&root) {
        Ok(Some(instance)) => instance.to_string(),
        Ok(None) => {
            return Ok(ChannelCredentialStatus {
                binding: None,
                pending_cleanup: false,
            })
        }
        Err(_) => return Err(channel_credential::CredentialError::InvalidIdentity),
    };
    let store =
        channel_credential::ChannelCredentialStore::new(root, channel_credential::SystemVault);
    let binding = store.binding(
        &instance,
        channel_id,
        channel_credential::CredentialPurpose::ChannelTrial,
    )?;
    let pending_cleanup = store.pending_cleanup(
        &instance,
        channel_id,
        channel_credential::CredentialPurpose::ChannelTrial,
    )?;
    Ok(ChannelCredentialStatus {
        binding,
        pending_cleanup,
    })
}

const BUNDLE_SUBDIR: &str = "newapi";
const EXECUTABLE_NAME: &str = "new-api.exe";
const MANIFEST_NAME: &str = "manifest.json";
const SOURCE_ARCHIVE_NAME: &str = "newapi-source.tar.gz";
const PATCH_NAME: &str = "newapi-managed.patch";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BundleError {
    ResourceRootUnavailable,
    UnsafeResourcePath,
    ManifestMissing,
    ManifestInvalid,
    UnsupportedManifest,
    PackageNotAccepted,
    ExecutableMissing,
    ExecutableNotRegular,
    DigestMismatch,
    AppConfigRootUnavailable,
    Io,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BundleManifest {
    schema_version: u32,
    component: String,
    version: String,
    source_commit: String,
    license: String,
    executable_path: String,
    executable_sha256: String,
    executable_byte_length: u64,
    executable_format: String,
    architecture: String,
    source_archive_path: String,
    source_archive_sha256: String,
    source_archive_byte_length: u64,
    patch_path: String,
    patch_sha256: String,
    patch_byte_length: u64,
    acceptance: AcceptanceManifest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AcceptanceManifest {
    state: String,
    runtime_enabled: bool,
    package_accepted: bool,
    note: String,
}

/// A bundle can only be constructed after the executable and manifest hash
/// have been checked. Fields are private so callers cannot forge verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VerifiedBundle {
    executable: PathBuf,
    data_root: PathBuf,
    version: String,
    executable_sha256: String,
}

impl VerifiedBundle {
    pub(crate) fn executable(&self) -> &Path {
        &self.executable
    }

    pub(crate) fn data_root(&self) -> &Path {
        &self.data_root
    }

    pub(crate) fn version(&self) -> &str {
        &self.version
    }

    pub(crate) fn executable_sha256(&self) -> &str {
        &self.executable_sha256
    }
}

/// Resolve the packaged sidecar and its per-user data root.
///
/// `resource_dir` and `app_config_dir` are supplied by the Tauri integration;
/// neither path is inferred from the process working directory or PATH.
pub(crate) fn resolve_bundle(
    resource_dir: &Path,
    app_config_dir: &Path,
) -> Result<VerifiedBundle, BundleError> {
    let resource_root =
        fs::canonicalize(resource_dir).map_err(|_| BundleError::ResourceRootUnavailable)?;
    let config_root =
        fs::canonicalize(app_config_dir).map_err(|_| BundleError::AppConfigRootUnavailable)?;
    if !resource_root.is_dir() {
        return Err(BundleError::ResourceRootUnavailable);
    }
    if !config_root.is_dir() {
        return Err(BundleError::AppConfigRootUnavailable);
    }

    let manifest_path = resource_root.join(BUNDLE_SUBDIR).join(MANIFEST_NAME);
    reject_linked_path(&resource_root, &manifest_path)?;
    let manifest_metadata = fs::symlink_metadata(&manifest_path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            BundleError::ManifestMissing
        } else {
            BundleError::Io
        }
    })?;
    if !manifest_metadata.file_type().is_file() || manifest_metadata.file_type().is_symlink() {
        return Err(BundleError::ManifestInvalid);
    }
    let manifest_bytes = fs::read(&manifest_path).map_err(|_| BundleError::Io)?;
    let manifest: BundleManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|_| BundleError::ManifestInvalid)?;
    if manifest.schema_version != 1
        || manifest.component != "newapi"
        || manifest.version.trim().is_empty()
        || manifest.license != "AGPL-3.0"
        || !is_git_commit(&manifest.source_commit)
        || manifest.executable_path != EXECUTABLE_NAME
        || manifest.source_archive_path != SOURCE_ARCHIVE_NAME
        || manifest.patch_path != PATCH_NAME
        || manifest.executable_format != "PE32+"
        || manifest.architecture != "x64"
        || !is_sha256(&manifest.executable_sha256)
        || !is_sha256(&manifest.source_archive_sha256)
        || !is_sha256(&manifest.patch_sha256)
        || manifest.acceptance.note.trim().is_empty()
    {
        return Err(BundleError::UnsupportedManifest);
    }
    if manifest.acceptance.state != "accepted"
        || !manifest.acceptance.runtime_enabled
        || !manifest.acceptance.package_accepted
    {
        return Err(BundleError::PackageNotAccepted);
    }

    let executable = resolve_manifest_path(&resource_root, &manifest.executable_path)?;
    reject_linked_path(&resource_root, &executable)?;
    let metadata = fs::symlink_metadata(&executable).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            BundleError::ExecutableMissing
        } else {
            BundleError::Io
        }
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(BundleError::ExecutableNotRegular);
    }
    let actual_digest = sha256_file(&executable).map_err(|_| BundleError::Io)?;
    if actual_digest != manifest.executable_sha256 {
        return Err(BundleError::DigestMismatch);
    }
    if metadata.len() != manifest.executable_byte_length {
        return Err(BundleError::DigestMismatch);
    }

    let source_archive = resolve_manifest_path(&resource_root, &manifest.source_archive_path)?;
    let patch = resolve_manifest_path(&resource_root, &manifest.patch_path)?;
    verify_manifest_artifact(
        &resource_root,
        &source_archive,
        &manifest.source_archive_sha256,
        manifest.source_archive_byte_length,
    )?;
    verify_manifest_artifact(
        &resource_root,
        &patch,
        &manifest.patch_sha256,
        manifest.patch_byte_length,
    )?;

    let data_root = data_root(&config_root);
    reject_linked_path(&config_root, &data_root)?;

    Ok(VerifiedBundle {
        executable,
        data_root,
        version: manifest.version,
        executable_sha256: actual_digest,
    })
}

fn reject_linked_path(root: &Path, path: &Path) -> Result<(), BundleError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| BundleError::UnsafeResourcePath)?;
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(BundleError::UnsafeResourcePath);
    }
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(BundleError::UnsafeResourcePath);
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(BundleError::Io),
        }
    }
    Ok(())
}

fn resolve_manifest_path(root: &Path, relative: &str) -> Result<PathBuf, BundleError> {
    let relative_path = Path::new(relative);
    if relative_path.as_os_str().is_empty()
        || relative_path.is_absolute()
        || relative_path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(BundleError::UnsafeResourcePath);
    }
    Ok(root.join(BUNDLE_SUBDIR).join(relative_path))
}

fn verify_manifest_artifact(
    root: &Path,
    path: &Path,
    expected_digest: &str,
    expected_length: u64,
) -> Result<(), BundleError> {
    reject_linked_path(root, path)?;
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            BundleError::ManifestMissing
        } else {
            BundleError::Io
        }
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(BundleError::ManifestInvalid);
    }
    if metadata.len() != expected_length
        || sha256_file(path).map_err(|_| BundleError::Io)? != expected_digest
    {
        return Err(BundleError::DigestMismatch);
    }
    Ok(())
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut block = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut block)?;
        if count == 0 {
            break;
        }
        digest.update(&block[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn is_git_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    Unavailable,
    Stopped,
    Starting,
    Ready,
    Stopping,
    Failed,
    Conflict,
    PendingRestore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LifecycleEvent {
    StartRequested,
    StartupVerified,
    StartupRejected,
    StopRequested,
    ChildReaped,
    ChildLost,
    RetryAfterFailure,
    ConflictDetected,
    ConflictCleared,
    CleanupUnconfirmed,
    RecoveryVerified,
}

impl Lifecycle {
    pub(crate) fn transition(self, event: LifecycleEvent) -> Result<Self, LifecycleError> {
        use Lifecycle::*;
        use LifecycleEvent::*;
        match (self, event) {
            (Unavailable, _) => Err(LifecycleError::BundleUnavailable),
            (Stopped, StartRequested) => Ok(Starting),
            (Starting, StartupVerified) => Ok(Ready),
            (Starting, StartupRejected) => Ok(Failed),
            (Starting, StopRequested) => Ok(Stopping),
            (Starting, ChildLost) => Ok(Failed),
            (Ready, StopRequested) => Ok(Stopping),
            (Ready, ChildLost) => Ok(Failed),
            (Stopping, ChildReaped) => Ok(Stopped),
            (Stopping, ChildLost) => Ok(Failed),
            (Failed, RetryAfterFailure) => Ok(Stopped),
            (Stopped | Starting | Ready | Stopping | Failed, ConflictDetected) => Ok(Conflict),
            (Conflict, ConflictCleared) => Ok(Stopped),
            (Stopped | Starting | Ready | Stopping | Failed, CleanupUnconfirmed) => {
                Ok(PendingRestore)
            }
            (PendingRestore, CleanupUnconfirmed) => Ok(PendingRestore),
            (PendingRestore, RecoveryVerified) => Ok(Stopped),
            _ => Err(LifecycleError::InvalidTransition),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LifecycleError {
    BundleUnavailable,
    InvalidTransition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartUnavailable {
    BundleUnverified,
    RuntimeAuthorizationIncomplete,
    PrivateDataUnavailable,
    NotStopped,
}

/// A platform integration must perform these checks and retain the returned
/// single-instance lock for the lifetime of the managed child. The supervisor
/// does not accept caller-supplied booleans as proof.
pub(crate) trait RuntimePreflight {
    type InstanceLock: Send + 'static;
    type ChildJob: Send + 'static;
    type TlsMaterial: Send + 'static;
    type CertificatePin: Send + 'static;

    fn verify_private_data_acl(&mut self, instance_dir: &Path) -> Result<(), StartUnavailable>;
    fn acquire_instance_lock(
        &mut self,
        instance_id: Uuid,
    ) -> Result<Self::InstanceLock, StartUnavailable>;
    fn prepare_child_job(&mut self) -> Result<Self::ChildJob, StartUnavailable>;
    fn prepare_loopback_tls(
        &mut self,
        instance_id: Uuid,
    ) -> Result<Self::TlsMaterial, StartUnavailable>;
    fn verify_certificate_pin(
        &mut self,
        instance_id: Uuid,
    ) -> Result<Self::CertificatePin, StartUnavailable>;
}

/// Opaque proof produced only after the platform preflight has completed.
/// Holding this value also retains the instance lock, child job and TLS proof.
pub(crate) struct StartAuthorization<P: RuntimePreflight> {
    pub(crate) instance_lock: P::InstanceLock,
    pub(crate) child_job: P::ChildJob,
    pub(crate) tls_material: P::TlsMaterial,
    pub(crate) certificate_pin: P::CertificatePin,
}

impl<P: RuntimePreflight> StartAuthorization<P> {
    pub(crate) fn into_parts(
        self,
    ) -> (
        P::InstanceLock,
        P::ChildJob,
        P::TlsMaterial,
        P::CertificatePin,
    ) {
        (
            self.instance_lock,
            self.child_job,
            self.tls_material,
            self.certificate_pin,
        )
    }
}

pub(crate) fn authorize_start<P: RuntimePreflight>(
    bundle: &VerifiedBundle,
    instance_id: Uuid,
    preflight: &mut P,
) -> Result<StartAuthorization<P>, StartUnavailable> {
    let instance_dir = bundle.data_root.join(instance_id.to_string());
    preflight.verify_private_data_acl(&instance_dir)?;
    let instance_lock = preflight.acquire_instance_lock(instance_id)?;
    let child_job = preflight.prepare_child_job()?;
    let tls_material = preflight.prepare_loopback_tls(instance_id)?;
    let certificate_pin = preflight.verify_certificate_pin(instance_id)?;
    Ok(StartAuthorization {
        instance_lock,
        child_job,
        tls_material,
        certificate_pin,
    })
}

/// Ephemeral one-time bootstrap material. Intentionally has no Debug/Serialize
/// implementation; callers must pass it over a private inherited stdin pipe.
pub(crate) struct BootstrapCredential([u8; 32]);

impl BootstrapCredential {
    /// Rebuild the credential for an existing instance generation so an
    /// interrupted start reuses it instead of resetting the administrator.
    pub(crate) fn from_raw(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Bytes for the protected (DPAPI) at-rest copy. Never log or serialize.
    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn generate() -> Result<Self, StartUnavailable> {
        let mut bytes = [0_u8; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| StartUnavailable::RuntimeAuthorizationIncomplete)?;
        Ok(Self(bytes))
    }

    /// Write the secret once to a caller-provided private inherited stdin pipe.
    /// The caller must not pass a log, command line, or public channel here.
    pub(crate) fn write_once_to(self, private_stdin: &mut impl Write) -> io::Result<()> {
        private_stdin.write_all(&self.0)
    }
}

impl Drop for BootstrapCredential {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

pub(crate) struct StartPlan<P: RuntimePreflight> {
    pub(crate) executable: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) instance_id: Uuid,
    pub(crate) credential: BootstrapCredential,
    pub(crate) authorization: StartAuthorization<P>,
}

pub(crate) fn prepare_start<P: RuntimePreflight>(
    bundle: &VerifiedBundle,
    lifecycle: Lifecycle,
    instance_id: Uuid,
    authorization: StartAuthorization<P>,
) -> Result<StartPlan<P>, StartUnavailable> {
    if lifecycle != Lifecycle::Stopped {
        return Err(StartUnavailable::NotStopped);
    }
    if bundle.executable.as_os_str().is_empty() || bundle.executable_sha256.len() != 64 {
        return Err(StartUnavailable::BundleUnverified);
    }
    let data_dir = bundle.data_root.join(instance_id.to_string());
    private_dir::ensure_private_dir(&data_dir)
        .map_err(|_| StartUnavailable::PrivateDataUnavailable)?;
    let credential = BootstrapCredential::generate()?;
    Ok(StartPlan {
        executable: bundle.executable.clone(),
        data_dir,
        instance_id,
        credential,
        authorization,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_bundle(root: &Path, config: &Path, bytes: &[u8], accepted: bool) -> String {
        let bundle = root.join(BUNDLE_SUBDIR);
        fs::create_dir_all(&bundle).unwrap();
        let executable = bundle.join(EXECUTABLE_NAME);
        fs::write(&executable, bytes).unwrap();
        let digest = format!("{:x}", Sha256::digest(bytes));
        let source = b"synthetic source archive";
        let patch = b"synthetic source patch";
        fs::write(bundle.join(SOURCE_ARCHIVE_NAME), source).unwrap();
        fs::write(bundle.join(PATCH_NAME), patch).unwrap();
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "component": "newapi",
            "version": "1.0.0-test",
            "sourceCommit": "04dfcbb7128982d78b63a2ecb15f6d20c7305f44",
            "license": "AGPL-3.0",
            "executablePath": EXECUTABLE_NAME,
            "executableSha256": digest,
            "executableByteLength": bytes.len(),
            "executableFormat": "PE32+",
            "architecture": "x64",
            "sourceArchivePath": SOURCE_ARCHIVE_NAME,
            "sourceArchiveSha256": format!("{:x}", Sha256::digest(source)),
            "sourceArchiveByteLength": source.len(),
            "patchPath": PATCH_NAME,
            "patchSha256": format!("{:x}", Sha256::digest(patch)),
            "patchByteLength": patch.len(),
            "acceptance": {
                "state": if accepted { "accepted" } else { "staged_only" },
                "runtimeEnabled": accepted,
                "packageAccepted": accepted,
                "note": "synthetic unit test fixture"
            }
        });
        fs::write(
            bundle.join(MANIFEST_NAME),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        fs::create_dir_all(config).unwrap();
        digest
    }

    #[test]
    fn verified_bundle_uses_only_resource_and_per_user_config_roots() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("user-config");
        write_bundle(&resources, &config, b"synthetic executable bytes", true);

        let verified = resolve_bundle(&resources, &config).unwrap();

        assert_eq!(
            verified.executable(),
            fs::canonicalize(resources.join("newapi/new-api.exe")).unwrap()
        );
        assert_eq!(
            verified.data_root(),
            &config.canonicalize().unwrap().join("managed/newapi")
        );
        assert_eq!(verified.version(), "1.0.0-test");
    }

    #[test]
    fn bundle_rejects_nested_source_resources() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("user-config");
        write_bundle(&resources, &config, b"synthetic executable bytes", true);

        let manifest_path = resources.join(BUNDLE_SUBDIR).join(MANIFEST_NAME);
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
        manifest["sourceArchivePath"] = "source/newapi-source.tar.gz".into();
        fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();

        assert_eq!(
            resolve_bundle(&resources, &config),
            Err(BundleError::UnsupportedManifest)
        );
    }

    #[test]
    fn missing_manifest_or_executable_is_unavailable() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("config");
        fs::create_dir_all(&resources).unwrap();
        fs::create_dir_all(&config).unwrap();
        assert_eq!(
            resolve_bundle(&resources, &config),
            Err(BundleError::ManifestMissing)
        );

        write_bundle(&resources, &config, b"candidate", true);
        fs::remove_file(resources.join("newapi/new-api.exe")).unwrap();
        assert_eq!(
            resolve_bundle(&resources, &config),
            Err(BundleError::ExecutableMissing)
        );
    }

    #[test]
    fn digest_mismatch_is_rejected() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("config");
        write_bundle(&resources, &config, b"verified bytes", true);
        fs::write(resources.join("newapi/new-api.exe"), b"different bytes").unwrap();
        assert_eq!(
            resolve_bundle(&resources, &config),
            Err(BundleError::DigestMismatch)
        );
    }

    #[cfg(unix)]
    #[test]
    fn executable_symlink_is_rejected() {
        use std::os::unix::fs::symlink;
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("config");
        write_bundle(&resources, &config, b"candidate", true);
        let outside = temp.path().join("outside.exe");
        fs::write(&outside, b"candidate").unwrap();
        fs::remove_file(resources.join("newapi/new-api.exe")).unwrap();
        symlink(outside, resources.join("newapi/new-api.exe")).unwrap();
        assert_eq!(
            resolve_bundle(&resources, &config),
            Err(BundleError::UnsafeResourcePath)
        );
    }

    #[derive(Default)]
    struct TestPreflight {
        acl_ok: bool,
    }

    impl RuntimePreflight for TestPreflight {
        type InstanceLock = Vec<u8>;
        type ChildJob = Vec<u8>;
        type TlsMaterial = Vec<u8>;
        type CertificatePin = Vec<u8>;

        fn verify_private_data_acl(
            &mut self,
            _instance_dir: &Path,
        ) -> Result<(), StartUnavailable> {
            self.acl_ok
                .then_some(())
                .ok_or(StartUnavailable::RuntimeAuthorizationIncomplete)
        }

        fn acquire_instance_lock(
            &mut self,
            _instance_id: Uuid,
        ) -> Result<Self::InstanceLock, StartUnavailable> {
            Ok(vec![1])
        }

        fn prepare_child_job(&mut self) -> Result<Self::ChildJob, StartUnavailable> {
            Ok(vec![2])
        }

        fn prepare_loopback_tls(
            &mut self,
            _instance_id: Uuid,
        ) -> Result<Self::TlsMaterial, StartUnavailable> {
            Ok(vec![3])
        }

        fn verify_certificate_pin(
            &mut self,
            _instance_id: Uuid,
        ) -> Result<Self::CertificatePin, StartUnavailable> {
            Ok(vec![4])
        }
    }

    #[test]
    fn start_plan_requires_verified_bundle_lifecycle_and_all_runtime_proofs() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("config");
        write_bundle(&resources, &config, b"candidate", true);
        let bundle = resolve_bundle(&resources, &config).unwrap();
        let mut preflight = TestPreflight { acl_ok: true };
        let first_id = Uuid::new_v4();
        let authorization = authorize_start(&bundle, first_id, &mut preflight).unwrap();

        assert_eq!(
            prepare_start(&bundle, Lifecycle::Unavailable, first_id, authorization).err(),
            Some(StartUnavailable::NotStopped)
        );
        let instance_id = Uuid::new_v4();
        let authorization = authorize_start(&bundle, instance_id, &mut preflight).unwrap();
        let plan = prepare_start(&bundle, Lifecycle::Stopped, instance_id, authorization).unwrap();
        assert_eq!(plan.executable, bundle.executable().to_path_buf());
        assert!(plan.data_dir.starts_with(bundle.data_root()));
        assert_eq!(plan.instance_id, instance_id);
        let (instance_lock, child_job, tls_material, certificate_pin) =
            plan.authorization.into_parts();
        assert_eq!(instance_lock, vec![1]);
        assert_eq!(child_job, vec![2]);
        assert_eq!(tls_material, vec![3]);
        assert_eq!(certificate_pin, vec![4]);
        let mut private_stdin = Vec::new();
        plan.credential.write_once_to(&mut private_stdin).unwrap();
        assert_eq!(private_stdin.len(), 32);
        assert_ne!(private_stdin, [0_u8; 32]);
    }

    #[test]
    fn start_plan_prepares_a_private_instance_directory() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("config");
        write_bundle(&resources, &config, b"candidate", true);
        let bundle = resolve_bundle(&resources, &config).unwrap();
        let mut preflight = TestPreflight { acl_ok: true };
        let instance_id = Uuid::new_v4();
        let authorization = authorize_start(&bundle, instance_id, &mut preflight).unwrap();
        let plan = prepare_start(&bundle, Lifecycle::Stopped, instance_id, authorization).unwrap();

        private_dir::verify_private_dir(&plan.data_dir).unwrap();
        assert!(plan.data_dir.ends_with(instance_id.to_string()));
    }

    #[test]
    fn staged_candidate_manifest_cannot_enable_runtime() {
        let temp = tempdir().unwrap();
        let resources = temp.path().join("resources");
        let config = temp.path().join("config");
        write_bundle(&resources, &config, b"candidate", false);
        assert_eq!(
            resolve_bundle(&resources, &config),
            Err(BundleError::PackageNotAccepted)
        );
    }

    #[test]
    fn lifecycle_rejects_out_of_order_ready_and_stop_events() {
        assert_eq!(
            Lifecycle::Stopped.transition(LifecycleEvent::StartupVerified),
            Err(LifecycleError::InvalidTransition)
        );
        assert_eq!(
            Lifecycle::Stopped.transition(LifecycleEvent::StartRequested),
            Ok(Lifecycle::Starting)
        );
        assert_eq!(
            Lifecycle::Starting.transition(LifecycleEvent::StartupVerified),
            Ok(Lifecycle::Ready)
        );
        assert_eq!(
            Lifecycle::Ready.transition(LifecycleEvent::StopRequested),
            Ok(Lifecycle::Stopping)
        );
        assert_eq!(
            Lifecycle::Stopping.transition(LifecycleEvent::ChildReaped),
            Ok(Lifecycle::Stopped)
        );
        assert_eq!(
            Lifecycle::Starting.transition(LifecycleEvent::StartupRejected),
            Ok(Lifecycle::Failed)
        );
        assert_eq!(
            Lifecycle::Ready.transition(LifecycleEvent::ChildLost),
            Ok(Lifecycle::Failed)
        );
        assert_eq!(
            Lifecycle::Failed.transition(LifecycleEvent::RetryAfterFailure),
            Ok(Lifecycle::Stopped)
        );
    }

    #[test]
    fn conflict_requires_explicit_clearance_before_another_start() {
        for state in [Lifecycle::Stopped, Lifecycle::Starting] {
            assert_eq!(
                state.transition(LifecycleEvent::ConflictDetected),
                Ok(Lifecycle::Conflict)
            );
        }
        for event in [
            LifecycleEvent::StartRequested,
            LifecycleEvent::StartupVerified,
            LifecycleEvent::RetryAfterFailure,
            LifecycleEvent::RecoveryVerified,
        ] {
            assert_eq!(
                Lifecycle::Conflict.transition(event),
                Err(LifecycleError::InvalidTransition)
            );
        }
        assert_eq!(
            Lifecycle::Conflict.transition(LifecycleEvent::ConflictCleared),
            Ok(Lifecycle::Stopped)
        );
    }

    #[test]
    fn unconfirmed_cleanup_stays_pending_until_recovery_is_verified() {
        for state in [
            Lifecycle::Starting,
            Lifecycle::Ready,
            Lifecycle::Stopping,
            Lifecycle::Failed,
        ] {
            assert_eq!(
                state.transition(LifecycleEvent::CleanupUnconfirmed),
                Ok(Lifecycle::PendingRestore)
            );
        }
        for event in [
            LifecycleEvent::StartRequested,
            LifecycleEvent::StartupVerified,
            LifecycleEvent::ChildReaped,
            LifecycleEvent::RetryAfterFailure,
            LifecycleEvent::ConflictCleared,
        ] {
            assert_eq!(
                Lifecycle::PendingRestore.transition(event),
                Err(LifecycleError::InvalidTransition)
            );
        }
        assert_eq!(
            Lifecycle::PendingRestore.transition(LifecycleEvent::RecoveryVerified),
            Ok(Lifecycle::Stopped)
        );
    }

    fn write_credential_file(root: &Path, instance: &str, pending: bool) {
        fs::create_dir_all(root).unwrap();
        fs::write(root.join(generation::GENERATION_FILE), instance).unwrap();
        let reference = Uuid::new_v4();
        let binding = format!(
            r#"{{"credentialRef":"{reference}","backendInstanceId":"{instance}","channelId":7,"purpose":"channel_trial","state":"verified","createdAt":"2026-12-14T00:00:00Z","lastVerifiedAt":"2026-12-14T00:00:00Z"}}"#
        );
        let cleanup = if pending {
            format!(
                r#"[{{"credentialRef":"{}","backendInstanceId":"{instance}","channelId":7,"purpose":"channel_trial"}}]"#,
                Uuid::new_v4()
            )
        } else {
            "[]".to_string()
        };
        fs::write(
            root.join("channel-credentials.json"),
            format!(r#"{{"schemaVersion":1,"bindings":[{binding}],"pendingCleanup":{cleanup}}}"#),
        )
        .unwrap();
    }

    #[test]
    fn channel_credential_status_is_read_only_without_a_generation() {
        let temp = tempdir().unwrap();
        let status = channel_credential_status(temp.path(), 7).unwrap();
        assert_eq!(status.binding, None);
        assert!(!status.pending_cleanup);
        assert!(!data_root(temp.path())
            .join(generation::GENERATION_FILE)
            .exists());
    }

    #[test]
    fn channel_credential_status_reports_binding_and_pending_cleanup() {
        let temp = tempdir().unwrap();
        let instance = Uuid::new_v4().to_string();
        let root = data_root(temp.path());
        write_credential_file(&root, &instance, false);

        let status = channel_credential_status(temp.path(), 7).unwrap();
        let binding = status.binding.expect("binding");
        assert_eq!(binding.backend_instance_id, instance);
        assert_eq!(binding.channel_id, 7);
        assert_eq!(binding.state, channel_credential::CredentialState::Verified);
        assert!(!status.pending_cleanup);
        assert_eq!(
            channel_credential_status(temp.path(), 8).unwrap().binding,
            None
        );

        write_credential_file(&root, &instance, true);
        let status = channel_credential_status(temp.path(), 7).unwrap();
        assert!(status.pending_cleanup);
        assert!(status.binding.is_some());
    }

    #[test]
    fn channel_credential_status_rejects_a_malformed_generation() {
        let temp = tempdir().unwrap();
        let root = data_root(temp.path());
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(generation::GENERATION_FILE), "not-a-uuid").unwrap();
        assert_eq!(
            channel_credential_status(temp.path(), 7).unwrap_err(),
            channel_credential::CredentialError::InvalidIdentity
        );
    }

    #[test]
    fn interrupted_start_can_be_stopped_or_report_child_loss() {
        assert_eq!(
            Lifecycle::Starting.transition(LifecycleEvent::StopRequested),
            Ok(Lifecycle::Stopping)
        );
        assert_eq!(
            Lifecycle::Starting.transition(LifecycleEvent::ChildLost),
            Ok(Lifecycle::Failed)
        );
        for state in [
            Lifecycle::Unavailable,
            Lifecycle::Stopped,
            Lifecycle::Ready,
            Lifecycle::Failed,
        ] {
            assert!(state.transition(LifecycleEvent::RecoveryVerified).is_err());
        }
    }
}
