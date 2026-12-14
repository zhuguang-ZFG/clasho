//! Channel trial credential references and platform vault custody.
//!
//! The design spec's "凭据引用与保管契约" requires the app to keep only an
//! opaque [`CredentialRef`] in private configuration while the call token lives
//! in the platform credential vault. This module implements that custody:
//!
//! - binding records contain no token bytes, prefix, length, or hash;
//! - the vault target name includes the namespace, schema version, backend
//!   generation, and reference;
//! - registration verifies the token against the managed backend before any
//!   vault write, so a rejected token never leaves a reference behind;
//! - resolution re-checks backend instance, channel, purpose, and verified
//!   state before yielding bytes, and never falls back to another credential;
//! - rebind and revoke follow the spec's ordering, recording `pending_cleanup`
//!   when an old vault entry cannot be deleted.
//!
//! Platform custody: Windows uses Credential Manager generic credentials and
//! macOS uses its Keychain. Linux support is not implemented yet and fails
//! closed with [`VaultError::Unavailable`]; the spec's Secret Service target
//! stays open until a non-blocking async backend exists.
//!
//! Registration, rebind, and revoke are wired to native commands and the
//! channel edit panel; the trial send path stays gated until the
//! forwarding/acceptance work exists.

use std::{fmt, fs, io::Write, path::PathBuf, sync::Mutex};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::sync_utils::MutexExt;

use super::private_dir;

/// Namespace segment of every Windows Credential Manager target name.
pub(crate) const VAULT_NAMESPACE: &str = "convia-managed-newapi";
/// Schema version embedded in the target name and the binding file.
pub(crate) const VAULT_SCHEMA: &str = "v1";
/// Windows Credential Manager accepts at most this many bytes for one blob.
pub(crate) const MAX_SECRET_BYTES: usize = 2560;
/// File that carries bindings and cleanup tombstones. It never holds a secret.
const BINDINGS_FILE: &str = "channel-credentials.json";
const FILE_SCHEMA_VERSION: u32 = 1;

/// Fixed failure categories surfaced by a vault implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VaultError {
    Unavailable,
    Locked,
    NotFound,
    InvalidSecret,
    WriteFailed,
    ReadFailed,
    DeleteFailed,
}

/// Result of the one explicit `GET /v1/models` probe before registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VerifyError {
    Rejected,
    BackendUnavailable,
}

/// Fixed failure categories for custody operations. No variant carries bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CredentialError {
    InvalidIdentity,
    InvalidChannel,
    InvalidReference,
    Storage,
    AlreadyBound,
    NotBound,
    ReferenceMismatch,
    NotVerified,
    VerifyRejected,
    VerifyBackendUnavailable,
    VaultUnavailable,
    VaultLocked,
    VaultMissing,
    VaultInvalidSecret,
    VaultWriteFailed,
    VaultReadFailed,
    VaultDeleteFailed,
}

impl From<VaultError> for CredentialError {
    fn from(error: VaultError) -> Self {
        match error {
            VaultError::Unavailable => Self::VaultUnavailable,
            VaultError::Locked => Self::VaultLocked,
            VaultError::NotFound => Self::VaultMissing,
            VaultError::InvalidSecret => Self::VaultInvalidSecret,
            VaultError::WriteFailed => Self::VaultWriteFailed,
            VaultError::ReadFailed => Self::VaultReadFailed,
            VaultError::DeleteFailed => Self::VaultDeleteFailed,
        }
    }
}

/// Byte buffer for one token with zeroizing drop and redacted formatting.
pub(crate) struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub(crate) fn new(bytes: Vec<u8>) -> Result<Self, VaultError> {
        if bytes.is_empty() || bytes.len() > MAX_SECRET_BYTES {
            let mut bytes = bytes;
            bytes.zeroize();
            return Err(VaultError::InvalidSecret);
        }
        Ok(Self(bytes))
    }

    pub(crate) fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBytes([redacted])")
    }
}

/// Platform vault: secrets live only here, keyed by an opaque target name.
pub(crate) trait CredentialVault: Send + Sync {
    fn put(&self, target: &str, secret: &[u8]) -> Result<(), VaultError>;
    fn get(&self, target: &str) -> Result<SecretBytes, VaultError>;
    fn delete(&self, target: &str) -> Result<(), VaultError>;
}

/// Platform-backed vault. Windows uses Credential Manager generic credentials;
/// other platforms have no implementation and fail closed.
#[derive(Default)]
pub(crate) struct SystemVault;

#[cfg(windows)]
mod imp {
    use std::ptr;

    use windows_sys::Win32::{
        Foundation::{
            GetLastError, ERROR_ACCESS_DENIED, ERROR_NOT_FOUND, ERROR_NO_SUCH_LOGON_SESSION,
        },
        Security::Credentials::{
            CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
            CRED_TYPE_GENERIC,
        },
    };

    use zeroize::Zeroize;

    use super::{CredentialVault, SecretBytes, SystemVault, VaultError, MAX_SECRET_BYTES};

    impl CredentialVault for SystemVault {
        fn put(&self, target: &str, secret: &[u8]) -> Result<(), VaultError> {
            if secret.is_empty() || secret.len() > MAX_SECRET_BYTES {
                return Err(VaultError::InvalidSecret);
            }
            let mut wide_target = wide(target);
            let mut blob = secret.to_vec();
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: wide_target.as_mut_ptr(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            let ok = unsafe { CredWriteW(&credential, 0) };
            blob.zeroize();
            wide_target.fill(0);
            if ok == 0 {
                return Err(map_write_error(unsafe { GetLastError() }));
            }

            // Readback catches a truncated or rewritten entry before the app
            // treats the credential as usable.
            let observed = self.get(target)?;
            if observed.expose() != secret {
                return Err(VaultError::WriteFailed);
            }
            Ok(())
        }

        fn get(&self, target: &str) -> Result<SecretBytes, VaultError> {
            let mut target = wide(target);
            let mut credential: *mut CREDENTIALW = ptr::null_mut();
            let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
            target.fill(0);
            if ok == 0 {
                return Err(map_read_error(unsafe { GetLastError() }));
            }
            if credential.is_null() {
                return Err(VaultError::ReadFailed);
            }
            let result = unsafe {
                let raw = &*credential;
                let size = raw.CredentialBlobSize as usize;
                if raw.CredentialBlob.is_null() || size == 0 {
                    Err(VaultError::ReadFailed)
                } else if size > MAX_SECRET_BYTES {
                    Err(VaultError::InvalidSecret)
                } else {
                    let bytes = std::slice::from_raw_parts(raw.CredentialBlob, size).to_vec();
                    // Do not leave the token in the Credential Manager buffer
                    // copy longer than the call itself.
                    ptr::write_bytes(raw.CredentialBlob, 0, size);
                    SecretBytes::new(bytes)
                }
            };
            unsafe { CredFree(credential.cast()) };
            result
        }

        fn delete(&self, target: &str) -> Result<(), VaultError> {
            let target = wide(target);
            let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                return match code {
                    ERROR_NOT_FOUND => Ok(()),
                    ERROR_NO_SUCH_LOGON_SESSION => Err(VaultError::Locked),
                    ERROR_ACCESS_DENIED => Err(VaultError::Unavailable),
                    _ => Err(VaultError::DeleteFailed),
                };
            }
            Ok(())
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn map_read_error(code: u32) -> VaultError {
        match code {
            ERROR_NOT_FOUND => VaultError::NotFound,
            ERROR_NO_SUCH_LOGON_SESSION => VaultError::Locked,
            ERROR_ACCESS_DENIED => VaultError::Unavailable,
            _ => VaultError::ReadFailed,
        }
    }

    fn map_write_error(code: u32) -> VaultError {
        match code {
            ERROR_ACCESS_DENIED => VaultError::Unavailable,
            ERROR_NO_SUCH_LOGON_SESSION => VaultError::Locked,
            _ => VaultError::WriteFailed,
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{CredentialVault, SecretBytes, SystemVault, VaultError, MAX_SECRET_BYTES};

    const SERVICE: &str = "io.clasho.desktop.managed-newapi";
    /// `errSecItemNotFound`, the only "not there" result Keychain uses.
    const ITEM_NOT_FOUND: i32 = -25300;

    impl CredentialVault for SystemVault {
        fn put(&self, target: &str, secret: &[u8]) -> Result<(), VaultError> {
            if secret.is_empty() || secret.len() > MAX_SECRET_BYTES {
                return Err(VaultError::InvalidSecret);
            }
            security_framework::passwords::set_generic_password(SERVICE, target, secret)
                .map_err(|_| VaultError::WriteFailed)?;
            let observed = self.get(target)?;
            if observed.expose() != secret {
                return Err(VaultError::WriteFailed);
            }
            Ok(())
        }

        fn get(&self, target: &str) -> Result<SecretBytes, VaultError> {
            match security_framework::passwords::get_generic_password(SERVICE, target) {
                Ok(bytes) => SecretBytes::new(bytes),
                Err(error) if is_not_found(&error) => Err(VaultError::NotFound),
                Err(_) => Err(VaultError::ReadFailed),
            }
        }

        fn delete(&self, target: &str) -> Result<(), VaultError> {
            match security_framework::passwords::delete_generic_password(SERVICE, target) {
                Ok(()) => Ok(()),
                Err(error) if is_not_found(&error) => Ok(()),
                Err(_) => Err(VaultError::DeleteFailed),
            }
        }
    }

    fn is_not_found(error: &security_framework::base::Error) -> bool {
        error.code() == ITEM_NOT_FOUND
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl CredentialVault for SystemVault {
    fn put(&self, _target: &str, _secret: &[u8]) -> Result<(), VaultError> {
        Err(VaultError::Unavailable)
    }

    fn get(&self, _target: &str) -> Result<SecretBytes, VaultError> {
        Err(VaultError::Unavailable)
    }

    fn delete(&self, _target: &str) -> Result<(), VaultError> {
        Err(VaultError::Unavailable)
    }
}

/// Opaque, immutable local credential reference: canonical lowercase UUID v4.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct CredentialRef(String);

impl CredentialRef {
    fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub(crate) fn parse(value: &str) -> Result<Self, CredentialError> {
        let parsed = Uuid::parse_str(value).map_err(|_| CredentialError::InvalidReference)?;
        if parsed.to_string() != value {
            return Err(CredentialError::InvalidReference);
        }
        Ok(Self(value.to_owned()))
    }

    fn validate(&self) -> Result<(), CredentialError> {
        Self::parse(&self.0).map(|_| ())
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CredentialRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CredentialRef").field(&self.0).finish()
    }
}

/// The only supported purpose today. Kept as an enum so bindings from a future
/// purpose can never be resolved by the channel trial path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CredentialPurpose {
    ChannelTrial,
}

/// Observable binding state. `missing`, `vault_unavailable`, and `vault_locked`
/// are transient resolution results; persisted bindings are always `verified`.
/// Outstanding deletion of an older vault entry is tracked by cleanup
/// tombstones and surfaced through [`ChannelCredentialStore::pending_cleanup`],
/// so it never widens what [`ChannelCredentialStore::resolve`] accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CredentialState {
    Unverified,
    Verified,
    Rejected,
    Missing,
    VaultUnavailable,
    VaultLocked,
    PendingCleanup,
}

/// One binding record. Contains no token bytes, prefix, length, or hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CredentialBinding {
    pub(crate) credential_ref: CredentialRef,
    pub(crate) backend_instance_id: String,
    pub(crate) channel_id: i64,
    pub(crate) purpose: CredentialPurpose,
    pub(crate) state: CredentialState,
    pub(crate) created_at: String,
    pub(crate) last_verified_at: String,
}

/// A vault entry that could not be deleted. Only cleanup may consume it; it can
/// never be rebound to another instance or channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PendingCleanup {
    credential_ref: CredentialRef,
    backend_instance_id: String,
    channel_id: i64,
    purpose: CredentialPurpose,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BindingsFile {
    schema_version: u32,
    #[serde(default)]
    bindings: Vec<CredentialBinding>,
    #[serde(default)]
    pending_cleanup: Vec<PendingCleanup>,
}

impl Default for BindingsFile {
    fn default() -> Self {
        Self {
            schema_version: FILE_SCHEMA_VERSION,
            bindings: Vec::new(),
            pending_cleanup: Vec::new(),
        }
    }
}

impl BindingsFile {
    fn validate(&self) -> Result<(), CredentialError> {
        if self.schema_version != FILE_SCHEMA_VERSION {
            return Err(CredentialError::Storage);
        }
        for binding in &self.bindings {
            validate_identity(&binding.backend_instance_id)?;
            validate_channel(binding.channel_id)?;
            binding.credential_ref.validate()?;
            validate_timestamp(&binding.created_at)?;
            validate_timestamp(&binding.last_verified_at)?;
        }
        for pending in &self.pending_cleanup {
            validate_identity(&pending.backend_instance_id)?;
            validate_channel(pending.channel_id)?;
            pending.credential_ref.validate()?;
        }
        // One active binding per instance/channel/purpose.
        for (index, binding) in self.bindings.iter().enumerate() {
            if self.bindings[index + 1..]
                .iter()
                .any(|other| same_binding(other, binding))
            {
                return Err(CredentialError::Storage);
            }
        }
        Ok(())
    }
}

/// Outcome of replacing the reference on an existing binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RebindOutcome {
    Replaced(CredentialBinding),
    PendingCleanup(CredentialBinding),
}

/// Outcome of revoking a binding. `Removed` means both the binding and the
/// vault entry are gone; `PendingCleanup` means sends are already blocked but
/// the old vault entry still needs deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RevokeOutcome {
    Removed,
    PendingCleanup,
}

/// Result of retrying outstanding vault deletions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CleanupReport {
    pub(crate) cleaned: usize,
    pub(crate) remaining: usize,
}

/// Binding store: private JSON metadata plus a platform vault.
///
/// The bindings file is read on every operation, so store instances never
/// share stale in-memory state. Every read-modify-write holds [`STORE_GATE`],
/// a process-wide lock: commands build a fresh store per call, and per-instance
/// locks would let two channels load the same file and overwrite each other's
/// binding. Cross-process writers are excluded by the app's single-instance
/// rule and the managed instance lock.
pub(crate) struct ChannelCredentialStore<V: CredentialVault> {
    root: PathBuf,
    vault: V,
}

static STORE_GATE: Mutex<()> = Mutex::new(());

impl<V: CredentialVault> ChannelCredentialStore<V> {
    pub(crate) fn new(root: impl Into<PathBuf>, vault: V) -> Self {
        Self {
            root: root.into(),
            vault,
        }
    }

    pub(crate) fn path(&self) -> PathBuf {
        self.root.join(BINDINGS_FILE)
    }

    pub(crate) fn binding(
        &self,
        backend_instance_id: &str,
        channel_id: i64,
        purpose: CredentialPurpose,
    ) -> Result<Option<CredentialBinding>, CredentialError> {
        validate_identity(backend_instance_id)?;
        validate_channel(channel_id)?;
        let _guard = STORE_GATE.lock_recover();
        let file = self.load()?;
        Ok(file
            .bindings
            .iter()
            .find(|binding| {
                binding.backend_instance_id == backend_instance_id
                    && binding.channel_id == channel_id
                    && binding.purpose == purpose
            })
            .cloned())
    }

    pub(crate) fn pending_cleanup(
        &self,
        backend_instance_id: &str,
        channel_id: i64,
        purpose: CredentialPurpose,
    ) -> Result<bool, CredentialError> {
        validate_identity(backend_instance_id)?;
        validate_channel(channel_id)?;
        let _guard = STORE_GATE.lock_recover();
        let file = self.load()?;
        Ok(file.pending_cleanup.iter().any(|pending| {
            pending.backend_instance_id == backend_instance_id
                && pending.channel_id == channel_id
                && pending.purpose == purpose
        }))
    }

    /// Verify `secret`, then store it and persist a binding. Verification runs
    /// before any vault or file write, so a rejected token leaves no reference.
    pub(crate) fn register<F>(
        &self,
        backend_instance_id: &str,
        channel_id: i64,
        purpose: CredentialPurpose,
        secret: SecretBytes,
        verify: F,
    ) -> Result<CredentialBinding, CredentialError>
    where
        F: FnOnce(&SecretBytes) -> Result<(), VerifyError>,
    {
        validate_identity(backend_instance_id)?;
        validate_channel(channel_id)?;
        let _guard = STORE_GATE.lock_recover();
        let mut file = self.load()?;
        if file.bindings.iter().any(|binding| {
            binding.backend_instance_id == backend_instance_id
                && binding.channel_id == channel_id
                && binding.purpose == purpose
        }) {
            return Err(CredentialError::AlreadyBound);
        }
        verify(&secret).map_err(map_verify_error)?;
        let reference = CredentialRef::new();
        let target = vault_target(backend_instance_id, &reference);
        self.vault
            .put(&target, secret.expose())
            .map_err(CredentialError::from)?;
        let stamp = now();
        let binding = CredentialBinding {
            credential_ref: reference,
            backend_instance_id: backend_instance_id.to_owned(),
            channel_id,
            purpose,
            state: CredentialState::Verified,
            created_at: stamp.clone(),
            last_verified_at: stamp,
        };
        file.bindings.push(binding.clone());
        if let Err(error) = self.save(&file) {
            // The binding is not persisted, so the just-written secret can
            // never be resolved; delete it instead of leaving a live orphan.
            let _ = self.vault.delete(&target);
            return Err(error);
        }
        Ok(binding)
    }

    /// Resolve bytes for one send attempt. Any mismatch fails closed before the
    /// vault is read, and no fallback credential exists.
    pub(crate) fn resolve(
        &self,
        backend_instance_id: &str,
        channel_id: i64,
        purpose: CredentialPurpose,
        reference: &CredentialRef,
    ) -> Result<SecretBytes, CredentialError> {
        validate_identity(backend_instance_id)?;
        validate_channel(channel_id)?;
        let _guard = STORE_GATE.lock_recover();
        let file = self.load()?;
        let binding = file
            .bindings
            .iter()
            .find(|binding| {
                binding.backend_instance_id == backend_instance_id
                    && binding.channel_id == channel_id
                    && binding.purpose == purpose
            })
            .ok_or(CredentialError::NotBound)?;
        if &binding.credential_ref != reference {
            return Err(CredentialError::ReferenceMismatch);
        }
        if binding.state != CredentialState::Verified {
            return Err(CredentialError::NotVerified);
        }
        self.vault
            .get(&vault_target(backend_instance_id, reference))
            .map_err(CredentialError::from)
    }

    /// Verify a replacement token, swap the reference, then delete the old
    /// vault entry. The cleanup tombstone is persisted in the same atomic save
    /// as the swap, so an interrupted process still leaves a retryable record.
    /// The old reference stops resolving even when deletion fails.
    pub(crate) fn rebind<F>(
        &self,
        backend_instance_id: &str,
        channel_id: i64,
        purpose: CredentialPurpose,
        secret: SecretBytes,
        verify: F,
    ) -> Result<RebindOutcome, CredentialError>
    where
        F: FnOnce(&SecretBytes) -> Result<(), VerifyError>,
    {
        validate_identity(backend_instance_id)?;
        validate_channel(channel_id)?;
        let _guard = STORE_GATE.lock_recover();
        let mut file = self.load()?;
        let index = file
            .bindings
            .iter()
            .position(|binding| {
                binding.backend_instance_id == backend_instance_id
                    && binding.channel_id == channel_id
                    && binding.purpose == purpose
            })
            .ok_or(CredentialError::NotBound)?;
        verify(&secret).map_err(map_verify_error)?;
        let previous = file.bindings[index].credential_ref.clone();
        let reference = CredentialRef::new();
        let target = vault_target(backend_instance_id, &reference);
        self.vault
            .put(&target, secret.expose())
            .map_err(CredentialError::from)?;

        let binding = &mut file.bindings[index];
        binding.credential_ref = reference;
        binding.state = CredentialState::Verified;
        binding.last_verified_at = now();
        let binding = binding.clone();
        let tombstone = PendingCleanup {
            credential_ref: previous,
            backend_instance_id: backend_instance_id.to_owned(),
            channel_id,
            purpose,
        };
        // Swap and tombstone commit together: a crash before the delete still
        // leaves a cleanup record, and the old reference cannot resolve.
        file.pending_cleanup.push(tombstone.clone());
        if let Err(error) = self.save(&file) {
            let _ = self.vault.delete(&target);
            return Err(error);
        }

        let previous_target = vault_target(backend_instance_id, &tombstone.credential_ref);
        match self.vault.delete(&previous_target) {
            Ok(()) | Err(VaultError::NotFound) => {
                file.pending_cleanup.retain(|pending| pending != &tombstone);
                // A failed tombstone removal is harmless: deletion is
                // idempotent and retry will observe `not found`.
                let _ = self.save(&file);
                Ok(RebindOutcome::Replaced(binding))
            }
            Err(_) => Ok(RebindOutcome::PendingCleanup(file.bindings[index].clone())),
        }
    }

    /// Remove the binding and persist its cleanup tombstone in one save (so an
    /// interrupted run cannot orphan the vault entry), then delete the vault
    /// entry. A failed deletion leaves the tombstone in place.
    pub(crate) fn revoke(
        &self,
        backend_instance_id: &str,
        channel_id: i64,
        purpose: CredentialPurpose,
    ) -> Result<RevokeOutcome, CredentialError> {
        validate_identity(backend_instance_id)?;
        validate_channel(channel_id)?;
        let _guard = STORE_GATE.lock_recover();
        let mut file = self.load()?;
        let index = file
            .bindings
            .iter()
            .position(|binding| {
                binding.backend_instance_id == backend_instance_id
                    && binding.channel_id == channel_id
                    && binding.purpose == purpose
            })
            .ok_or(CredentialError::NotBound)?;
        let binding = file.bindings.remove(index);
        let tombstone = PendingCleanup {
            credential_ref: binding.credential_ref,
            backend_instance_id: backend_instance_id.to_owned(),
            channel_id,
            purpose,
        };
        file.pending_cleanup.push(tombstone.clone());
        // Blocking the binding and recording cleanup commit together.
        self.save(&file)?;
        match self.vault.delete(&vault_target(
            backend_instance_id,
            &tombstone.credential_ref,
        )) {
            Ok(()) | Err(VaultError::NotFound) => {
                file.pending_cleanup.retain(|pending| pending != &tombstone);
                // A failed tombstone removal only needs an idempotent retry.
                let _ = self.save(&file);
                Ok(RevokeOutcome::Removed)
            }
            Err(_) => Ok(RevokeOutcome::PendingCleanup),
        }
    }

    /// Retry every recorded deletion. Entries that still cannot be deleted stay
    /// recorded so a later retry can finish; reachable ones are forgotten.
    pub(crate) fn retry_pending_cleanup(&self) -> Result<CleanupReport, CredentialError> {
        let _guard = STORE_GATE.lock_recover();
        let mut file = self.load()?;
        let tombstones = std::mem::take(&mut file.pending_cleanup);
        let mut cleaned = 0;
        let mut remaining = Vec::new();
        for pending in tombstones {
            let target = vault_target(&pending.backend_instance_id, &pending.credential_ref);
            match self.vault.delete(&target) {
                Ok(()) | Err(VaultError::NotFound) => cleaned += 1,
                Err(_) => remaining.push(pending),
            }
        }
        file.pending_cleanup = remaining;
        let report = CleanupReport {
            cleaned,
            remaining: file.pending_cleanup.len(),
        };
        if cleaned > 0 {
            self.save(&file)?;
        }
        Ok(report)
    }

    fn load(&self) -> Result<BindingsFile, CredentialError> {
        let path = self.path();
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                    return Err(CredentialError::Storage);
                }
                let bytes = fs::read(&path).map_err(|_| CredentialError::Storage)?;
                let file: BindingsFile =
                    serde_json::from_slice(&bytes).map_err(|_| CredentialError::Storage)?;
                file.validate()?;
                Ok(file)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(BindingsFile::default())
            }
            Err(_) => Err(CredentialError::Storage),
        }
    }

    fn save(&self, file: &BindingsFile) -> Result<(), CredentialError> {
        private_dir::ensure_private_dir(&self.root).map_err(|_| CredentialError::Storage)?;
        let path = self.path();
        if let Ok(metadata) = fs::symlink_metadata(&path) {
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(CredentialError::Storage);
            }
        }
        let bytes = serde_json::to_vec_pretty(file).map_err(|_| CredentialError::Storage)?;
        let temporary = self
            .root
            .join(format!(".{BINDINGS_FILE}.{}.tmp", Uuid::new_v4()));
        let result = (|| {
            let mut handle = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| CredentialError::Storage)?;
            handle
                .write_all(&bytes)
                .and_then(|()| handle.sync_all())
                .map_err(|_| CredentialError::Storage)?;
            drop(handle);
            fs::rename(&temporary, &path).map_err(|_| CredentialError::Storage)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}

/// `convia-managed-newapi-v1-<backend generation>-<reference>`.
pub(crate) fn vault_target(backend_instance_id: &str, reference: &CredentialRef) -> String {
    debug_assert!(validate_identity(backend_instance_id).is_ok());
    format!(
        "{VAULT_NAMESPACE}-{VAULT_SCHEMA}-{backend_instance_id}-{}",
        reference.as_str()
    )
}

fn same_binding(left: &CredentialBinding, right: &CredentialBinding) -> bool {
    left.backend_instance_id == right.backend_instance_id
        && left.channel_id == right.channel_id
        && left.purpose == right.purpose
}

fn validate_identity(backend_instance_id: &str) -> Result<(), CredentialError> {
    let parsed =
        Uuid::parse_str(backend_instance_id).map_err(|_| CredentialError::InvalidIdentity)?;
    if parsed.to_string() != backend_instance_id {
        return Err(CredentialError::InvalidIdentity);
    }
    Ok(())
}

fn validate_channel(channel_id: i64) -> Result<(), CredentialError> {
    if channel_id <= 0 {
        return Err(CredentialError::InvalidChannel);
    }
    Ok(())
}

fn validate_timestamp(value: &str) -> Result<(), CredentialError> {
    DateTime::parse_from_rfc3339(value)
        .map(|_| ())
        .map_err(|_| CredentialError::Storage)
}

fn map_verify_error(error: VerifyError) -> CredentialError {
    match error {
        VerifyError::Rejected => CredentialError::VerifyRejected,
        VerifyError::BackendUnavailable => CredentialError::VerifyBackendUnavailable,
    }
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
    };

    use super::*;

    const TOKEN: &[u8] = b"sk-synthetic-token-value";

    #[derive(Default)]
    struct MemoryVault {
        entries: Mutex<HashMap<String, Vec<u8>>>,
        reads: std::sync::atomic::AtomicUsize,
        fail_put: AtomicBool,
        fail_get: AtomicBool,
        fail_delete: AtomicBool,
        locked: AtomicBool,
    }

    impl MemoryVault {
        fn fail_put(&self) {
            self.fail_put.store(true, Ordering::SeqCst);
        }

        fn fail_get(&self) {
            self.fail_get.store(true, Ordering::SeqCst);
        }

        fn fail_delete(&self) {
            self.fail_delete.store(true, Ordering::SeqCst);
        }

        fn allow_delete(&self) {
            self.fail_delete.store(false, Ordering::SeqCst);
        }

        fn lock(&self) {
            self.locked.store(true, Ordering::SeqCst);
        }

        fn entry_count(&self) -> usize {
            self.entries.lock_recover().len()
        }

        fn read_count(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }

        fn contains(&self, target: &str) -> bool {
            self.entries.lock_recover().contains_key(target)
        }

        fn insert(&self, target: &str, secret: &[u8]) {
            self.entries
                .lock_recover()
                .insert(target.to_owned(), secret.to_vec());
        }
    }

    impl CredentialVault for MemoryVault {
        fn put(&self, target: &str, secret: &[u8]) -> Result<(), VaultError> {
            if self.locked.load(Ordering::SeqCst) {
                return Err(VaultError::Locked);
            }
            if self.fail_put.load(Ordering::SeqCst) {
                return Err(VaultError::WriteFailed);
            }
            if secret.is_empty() {
                return Err(VaultError::InvalidSecret);
            }
            self.entries
                .lock_recover()
                .insert(target.to_owned(), secret.to_vec());
            Ok(())
        }

        fn get(&self, target: &str) -> Result<SecretBytes, VaultError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.locked.load(Ordering::SeqCst) {
                return Err(VaultError::Locked);
            }
            if self.fail_get.load(Ordering::SeqCst) {
                return Err(VaultError::ReadFailed);
            }
            match self.entries.lock_recover().get(target) {
                Some(bytes) => SecretBytes::new(bytes.clone()),
                None => Err(VaultError::NotFound),
            }
        }

        fn delete(&self, target: &str) -> Result<(), VaultError> {
            if self.locked.load(Ordering::SeqCst) {
                return Err(VaultError::Locked);
            }
            if self.fail_delete.load(Ordering::SeqCst) {
                return Err(VaultError::DeleteFailed);
            }
            match self.entries.lock_recover().remove(target) {
                Some(_) => Ok(()),
                None => Err(VaultError::NotFound),
            }
        }
    }

    impl CredentialVault for Arc<MemoryVault> {
        fn put(&self, target: &str, secret: &[u8]) -> Result<(), VaultError> {
            (**self).put(target, secret)
        }

        fn get(&self, target: &str) -> Result<SecretBytes, VaultError> {
            (**self).get(target)
        }

        fn delete(&self, target: &str) -> Result<(), VaultError> {
            (**self).delete(target)
        }
    }

    fn token() -> SecretBytes {
        SecretBytes::new(TOKEN.to_vec()).expect("test token")
    }

    fn instance() -> String {
        Uuid::new_v4().to_string()
    }

    fn store(
        dir: &std::path::Path,
        vault: &Arc<MemoryVault>,
    ) -> ChannelCredentialStore<Arc<MemoryVault>> {
        ChannelCredentialStore::new(dir, Arc::clone(vault))
    }

    fn acceptable(_: &SecretBytes) -> Result<(), VerifyError> {
        Ok(())
    }

    fn rejected(_: &SecretBytes) -> Result<(), VerifyError> {
        Err(VerifyError::Rejected)
    }

    #[test]
    fn register_verifies_before_any_vault_or_file_write() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let error = store
            .register(
                &instance(),
                7,
                CredentialPurpose::ChannelTrial,
                token(),
                rejected,
            )
            .unwrap_err();
        assert_eq!(error, CredentialError::VerifyRejected);
        assert_eq!(vault.entry_count(), 0);
        assert!(!store.path().exists());
    }

    #[test]
    fn register_vault_write_failure_leaves_no_binding() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        vault.fail_put();
        let store = store(dir.path(), &vault);
        let id = instance();
        let error = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap_err();
        assert_eq!(error, CredentialError::VaultWriteFailed);
        assert_eq!(
            store
                .binding(&id, 7, CredentialPurpose::ChannelTrial)
                .unwrap(),
            None
        );
    }

    #[test]
    fn register_persists_only_a_secretless_binding() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let binding = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        assert_eq!(binding.backend_instance_id, id);
        assert_eq!(binding.channel_id, 7);
        assert_eq!(binding.purpose, CredentialPurpose::ChannelTrial);
        assert_eq!(binding.state, CredentialState::Verified);
        assert_eq!(vault.entry_count(), 1);
        let target = vault_target(&id, &binding.credential_ref);
        assert!(vault.contains(&target));

        let file = fs::read_to_string(store.path()).expect("binding file");
        assert!(!file.contains(std::str::from_utf8(TOKEN).unwrap()));
        assert!(file.contains(&binding.credential_ref.as_str().to_string()));
        let serialized = serde_json::to_string(&binding).unwrap();
        assert!(!serialized.contains(std::str::from_utf8(TOKEN).unwrap()));
    }

    #[test]
    fn register_rejects_a_second_binding_without_upstream_work() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        let error = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), |_| {
                panic!("duplicate registration must not verify")
            })
            .unwrap_err();
        assert_eq!(error, CredentialError::AlreadyBound);
    }

    #[test]
    fn resolve_requires_matching_binding_channel_and_reference() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let binding = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        assert_eq!(
            store
                .resolve(
                    &id,
                    8,
                    CredentialPurpose::ChannelTrial,
                    &binding.credential_ref
                )
                .unwrap_err(),
            CredentialError::NotBound
        );
        let other = CredentialRef::new();
        assert_eq!(
            store
                .resolve(&id, 7, CredentialPurpose::ChannelTrial, &other)
                .unwrap_err(),
            CredentialError::ReferenceMismatch
        );
        let resolved = store
            .resolve(
                &id,
                7,
                CredentialPurpose::ChannelTrial,
                &binding.credential_ref,
            )
            .unwrap();
        assert_eq!(resolved.expose(), TOKEN);
    }

    #[test]
    fn resolve_maps_missing_locked_and_failed_vault_reads() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let binding = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        let reference = binding.credential_ref.clone();

        vault
            .entries
            .lock_recover()
            .remove(&vault_target(&id, &reference));
        assert_eq!(
            store
                .resolve(&id, 7, CredentialPurpose::ChannelTrial, &reference)
                .unwrap_err(),
            CredentialError::VaultMissing
        );

        vault.lock();
        assert_eq!(
            store
                .resolve(&id, 7, CredentialPurpose::ChannelTrial, &reference)
                .unwrap_err(),
            CredentialError::VaultLocked
        );
    }

    #[test]
    fn rebind_replaces_the_binding_and_removes_the_old_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let first = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        let old_target = vault_target(&id, &first.credential_ref);

        let second = SecretBytes::new(b"sk-replacement-token".to_vec()).unwrap();
        let outcome = store
            .rebind(&id, 7, CredentialPurpose::ChannelTrial, second, acceptable)
            .unwrap();
        let RebindOutcome::Replaced(binding) = outcome else {
            panic!("expected an atomic replacement");
        };
        assert_ne!(binding.credential_ref, first.credential_ref);
        assert_eq!(binding.created_at, first.created_at);
        assert!(!vault.contains(&old_target));
        assert_eq!(vault.entry_count(), 1);
        assert_eq!(
            store
                .resolve(
                    &id,
                    7,
                    CredentialPurpose::ChannelTrial,
                    &first.credential_ref
                )
                .unwrap_err(),
            CredentialError::ReferenceMismatch
        );
        let resolved = store
            .resolve(
                &id,
                7,
                CredentialPurpose::ChannelTrial,
                &binding.credential_ref,
            )
            .unwrap();
        assert_eq!(resolved.expose(), b"sk-replacement-token");
    }

    #[test]
    fn rebind_verification_failure_keeps_the_old_binding() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let first = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        let error = store
            .rebind(&id, 7, CredentialPurpose::ChannelTrial, token(), rejected)
            .unwrap_err();
        assert_eq!(error, CredentialError::VerifyRejected);
        assert_eq!(vault.entry_count(), 1);
        let resolved = store
            .resolve(
                &id,
                7,
                CredentialPurpose::ChannelTrial,
                &first.credential_ref,
            )
            .unwrap();
        assert_eq!(resolved.expose(), TOKEN);
    }

    #[test]
    fn rebind_cleanup_failure_marks_pending_and_retry_clears_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let first = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        let old_target = vault_target(&id, &first.credential_ref);
        vault.fail_delete();

        let second = SecretBytes::new(b"sk-replacement-token".to_vec()).unwrap();
        let outcome = store
            .rebind(&id, 7, CredentialPurpose::ChannelTrial, second, acceptable)
            .unwrap();
        let RebindOutcome::PendingCleanup(binding) = outcome else {
            panic!("expected pending cleanup");
        };
        // The replacement token was verified, so the binding stays verified;
        // only the residual old vault entry is recorded for cleanup.
        assert_eq!(binding.state, CredentialState::Verified);
        assert!(vault.contains(&old_target));
        assert!(store
            .pending_cleanup(&id, 7, CredentialPurpose::ChannelTrial)
            .unwrap());
        // The replacement stays usable; only the old reference is blocked.
        let resolved = store
            .resolve(
                &id,
                7,
                CredentialPurpose::ChannelTrial,
                &binding.credential_ref,
            )
            .unwrap();
        assert_eq!(resolved.expose(), b"sk-replacement-token");
        assert_eq!(
            store
                .resolve(
                    &id,
                    7,
                    CredentialPurpose::ChannelTrial,
                    &first.credential_ref
                )
                .unwrap_err(),
            CredentialError::ReferenceMismatch
        );

        vault.allow_delete();
        let report = store.retry_pending_cleanup().unwrap();
        assert_eq!(
            report,
            CleanupReport {
                cleaned: 1,
                remaining: 0
            }
        );
        assert!(!vault.contains(&old_target));
        assert!(!store
            .pending_cleanup(&id, 7, CredentialPurpose::ChannelTrial)
            .unwrap());
    }

    #[test]
    fn foreign_generation_and_reference_mismatch_never_read_the_vault() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let binding = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        let foreign = instance();
        assert_eq!(
            store
                .resolve(
                    &foreign,
                    7,
                    CredentialPurpose::ChannelTrial,
                    &binding.credential_ref
                )
                .unwrap_err(),
            CredentialError::NotBound
        );
        let other = CredentialRef::new();
        assert_eq!(
            store
                .resolve(&id, 7, CredentialPurpose::ChannelTrial, &other)
                .unwrap_err(),
            CredentialError::ReferenceMismatch
        );
        assert_eq!(vault.read_count(), 0);
    }

    #[test]
    fn revoke_removes_the_binding_then_the_vault_entry() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let binding = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        assert_eq!(
            store
                .revoke(&id, 7, CredentialPurpose::ChannelTrial)
                .unwrap(),
            RevokeOutcome::Removed
        );
        assert_eq!(
            store
                .binding(&id, 7, CredentialPurpose::ChannelTrial)
                .unwrap(),
            None
        );
        assert!(!vault.contains(&vault_target(&id, &binding.credential_ref)));
        assert_eq!(
            store
                .resolve(
                    &id,
                    7,
                    CredentialPurpose::ChannelTrial,
                    &binding.credential_ref
                )
                .unwrap_err(),
            CredentialError::NotBound
        );
    }

    #[test]
    fn revoke_delete_failure_blocks_sends_and_records_pending_cleanup() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let binding = store
            .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
            .unwrap();
        vault.fail_delete();
        assert_eq!(
            store
                .revoke(&id, 7, CredentialPurpose::ChannelTrial)
                .unwrap(),
            RevokeOutcome::PendingCleanup
        );
        assert_eq!(
            store
                .resolve(
                    &id,
                    7,
                    CredentialPurpose::ChannelTrial,
                    &binding.credential_ref
                )
                .unwrap_err(),
            CredentialError::NotBound
        );
        assert!(store
            .pending_cleanup(&id, 7, CredentialPurpose::ChannelTrial)
            .unwrap());

        vault.allow_delete();
        let report = store.retry_pending_cleanup().unwrap();
        assert_eq!(
            report,
            CleanupReport {
                cleaned: 1,
                remaining: 0
            }
        );
        assert!(vault.entries.lock_recover().is_empty());
    }

    #[test]
    fn concurrent_stores_keep_every_binding() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let root = dir.path().to_path_buf();
        let first_instance = instance();
        let second_instance = instance();

        let slow = {
            let root = root.clone();
            let vault = Arc::clone(&vault);
            let id = first_instance.clone();
            std::thread::spawn(move || {
                let store = ChannelCredentialStore::new(root, vault);
                store
                    .register(&id, 7, CredentialPurpose::ChannelTrial, token(), |_| {
                        // Widen the load→save window a second writer could use.
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        Ok(())
                    })
                    .unwrap();
            })
        };

        std::thread::sleep(std::time::Duration::from_millis(30));
        let store = ChannelCredentialStore::new(root, Arc::clone(&vault));
        store
            .register(
                &second_instance,
                8,
                CredentialPurpose::ChannelTrial,
                token(),
                acceptable,
            )
            .unwrap();
        slow.join().unwrap();

        let reopened = ChannelCredentialStore::new(dir.path(), Arc::clone(&vault));
        assert!(reopened
            .binding(&first_instance, 7, CredentialPurpose::ChannelTrial)
            .unwrap()
            .is_some());
        assert!(reopened
            .binding(&second_instance, 8, CredentialPurpose::ChannelTrial)
            .unwrap()
            .is_some());
        assert_eq!(vault.entry_count(), 2);
    }

    #[test]
    fn retry_cleans_a_tombstone_left_by_an_interrupted_revoke() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let id = instance();
        let reference = CredentialRef::new();
        let target = vault_target(&id, &reference);
        vault.insert(&target, TOKEN);
        // The revoke committed its tombstone and then the process died.
        let file = BindingsFile {
            schema_version: FILE_SCHEMA_VERSION,
            bindings: Vec::new(),
            pending_cleanup: vec![PendingCleanup {
                credential_ref: reference,
                backend_instance_id: id.clone(),
                channel_id: 7,
                purpose: CredentialPurpose::ChannelTrial,
            }],
        };
        store.save(&file).unwrap();
        assert!(store
            .pending_cleanup(&id, 7, CredentialPurpose::ChannelTrial)
            .unwrap());

        let report = store.retry_pending_cleanup().unwrap();
        assert_eq!(
            report,
            CleanupReport {
                cleaned: 1,
                remaining: 0
            }
        );
        assert!(!vault.contains(&target));
        assert!(!store
            .pending_cleanup(&id, 7, CredentialPurpose::ChannelTrial)
            .unwrap());
    }

    #[test]
    fn reopened_store_reads_the_persisted_binding() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let id = instance();
        let reference = {
            let store = store(dir.path(), &vault);
            store
                .register(&id, 7, CredentialPurpose::ChannelTrial, token(), acceptable)
                .unwrap()
                .credential_ref
        };
        let reopened = store(dir.path(), &vault);
        let resolved = reopened
            .resolve(&id, 7, CredentialPurpose::ChannelTrial, &reference)
            .unwrap();
        assert_eq!(resolved.expose(), TOKEN);
    }

    #[test]
    fn rejects_noncanonical_references_instances_and_channels() {
        assert_eq!(
            CredentialRef::parse("not-a-uuid").unwrap_err(),
            CredentialError::InvalidReference
        );
        let upper = Uuid::new_v4().to_string().to_uppercase();
        assert_eq!(
            CredentialRef::parse(&upper).unwrap_err(),
            CredentialError::InvalidReference
        );
        assert_eq!(
            validate_identity("nope").unwrap_err(),
            CredentialError::InvalidIdentity
        );
        assert_eq!(
            validate_identity(&Uuid::new_v4().to_string().to_uppercase()).unwrap_err(),
            CredentialError::InvalidIdentity
        );
        assert_eq!(
            validate_channel(0).unwrap_err(),
            CredentialError::InvalidChannel
        );
        assert_eq!(
            validate_channel(-3).unwrap_err(),
            CredentialError::InvalidChannel
        );
    }

    #[test]
    fn load_rejects_unknown_schema_and_malformed_records() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        private_dir::ensure_private_dir(dir.path()).unwrap();
        fs::write(
            store.path(),
            r#"{"schemaVersion":2,"bindings":[],"pendingCleanup":[]}"#,
        )
        .unwrap();
        assert_eq!(
            store.binding(&instance(), 7, CredentialPurpose::ChannelTrial),
            Err(CredentialError::Storage)
        );

        fs::write(
            store.path(),
            format!(
                r#"{{"schemaVersion":1,"bindings":[{{"credentialRef":"{}","backendInstanceId":"{}","channelId":7,"purpose":"channel_trial","state":"verified","createdAt":"2026-12-14T00:00:00Z","lastVerifiedAt":"2026-12-14T00:00:00Z"}}],"pendingCleanup":[]}}"#,
                Uuid::new_v4(),
                Uuid::new_v4().to_string().to_uppercase(),
            ),
        )
        .unwrap();
        assert_eq!(
            store.binding(&instance(), 7, CredentialPurpose::ChannelTrial),
            Err(CredentialError::InvalidIdentity)
        );
    }

    #[cfg(unix)]
    #[test]
    fn linked_bindings_file_is_rejected() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Arc::new(MemoryVault::default());
        let store = store(dir.path(), &vault);
        let target = dir.path().join("elsewhere.json");
        fs::write(&target, "{}").unwrap();
        symlink(&target, store.path()).unwrap();
        assert_eq!(
            store.binding(&instance(), 7, CredentialPurpose::ChannelTrial),
            Err(CredentialError::Storage)
        );
    }

    #[test]
    fn secret_bytes_debug_never_exposes_contents() {
        let secret = token();
        let debug = format!("{secret:?}");
        assert!(debug.contains("redacted"));
        assert!(!debug.contains(std::str::from_utf8(TOKEN).unwrap()));
        assert_eq!(secret.expose(), TOKEN);
    }

    /// Linux has no platform backend yet; every operation fails closed instead
    /// of falling back to a file.
    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn system_vault_fails_closed_without_a_platform_backend() {
        let vault = SystemVault;
        assert_eq!(
            vault.put("target", TOKEN).unwrap_err(),
            VaultError::Unavailable
        );
        assert_eq!(vault.get("target").unwrap_err(), VaultError::Unavailable);
        assert_eq!(vault.delete("target").unwrap_err(), VaultError::Unavailable);
    }

    /// Real Credential Manager smoke: writes one synthetic token under a
    /// per-run target, reads it back, deletes it, and confirms it is gone.
    /// Ignored by default like the other live keychain probe:
    /// `cargo test ... -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_credential_vault_round_trip_on_a_synthetic_token() {
        let vault = SystemVault;
        let target = format!(
            "{VAULT_NAMESPACE}-{VAULT_SCHEMA}-selftest-{}",
            Uuid::new_v4()
        );
        vault.put(&target, TOKEN).unwrap();
        let read = vault.get(&target).unwrap();
        assert_eq!(read.expose(), TOKEN);
        vault.delete(&target).unwrap();
        assert_eq!(vault.get(&target).unwrap_err(), VaultError::NotFound);
        // Deleting again is a no-op.
        assert_eq!(vault.delete(&target), Ok(()));
    }
}
