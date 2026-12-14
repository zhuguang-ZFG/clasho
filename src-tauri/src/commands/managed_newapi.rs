use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{webview::Webview, AppHandle, Manager, State};

use zeroize::Zeroizing;

use crate::managed_newapi::channel_credential::{
    ChannelCredentialStore, CredentialPurpose, SecretBytes, SystemVault,
};
use crate::managed_newapi::{ChannelCredentialStatus, ManagedBackend, Snapshot};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedNewApiStatus {
    state: &'static str,
    reason: &'static str,
    version: Option<String>,
    executable_sha256: Option<String>,
    instance_id: Option<String>,
    port: Option<u16>,
    last_verified_unix: Option<u64>,
}

impl From<Snapshot> for ManagedNewApiStatus {
    fn from(snapshot: Snapshot) -> Self {
        Self {
            state: snapshot.state,
            reason: snapshot.reason,
            version: snapshot.version,
            executable_sha256: snapshot.executable_sha256,
            instance_id: snapshot.instance_id.map(|id| id.to_string()),
            port: snapshot.port,
            last_verified_unix: snapshot.last_verified_unix,
        }
    }
}

fn roots(app: &AppHandle) -> Result<(PathBuf, PathBuf), &'static str> {
    let resource_dir = app
        .path()
        .resource_dir()
        .map_err(|_| "resource_dir_unavailable")?;
    Ok((resource_dir, crate::config::get_app_config_dir()))
}

fn main_webview(webview: &Webview) -> Result<(), &'static str> {
    if webview.label() != "main" {
        return Err("workbench_access_denied");
    }
    Ok(())
}

/// Report the managed backend lifecycle. Read-only: it never starts a process.
#[tauri::command]
pub(crate) fn managed_newapi_status(
    webview: Webview,
    app: AppHandle,
    backend: State<'_, Arc<ManagedBackend>>,
) -> Result<ManagedNewApiStatus, &'static str> {
    main_webview(&webview)?;
    let (resource_dir, config_dir) = roots(&app)?;
    Ok(backend.snapshot(&resource_dir, &config_dir).into())
}

/// Start the managed backend after an explicit user action. Every runtime
/// proof runs before the child is resumed, and `ready` needs the full check.
#[tauri::command]
pub(crate) fn managed_newapi_start(
    webview: Webview,
    app: AppHandle,
    backend: State<'_, Arc<ManagedBackend>>,
) -> Result<ManagedNewApiStatus, &'static str> {
    main_webview(&webview)?;
    let (resource_dir, config_dir) = roots(&app)?;
    Ok(backend.start(&resource_dir, &config_dir).into())
}

/// Stop the managed backend. Only the child this process launched is touched.
#[tauri::command]
pub(crate) fn managed_newapi_stop(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
) -> Result<ManagedNewApiStatus, &'static str> {
    main_webview(&webview)?;
    Ok(backend.stop().into())
}

/// Read-only view of the local credential binding for one managed channel.
/// Never touches the vault and never creates a generation.
#[tauri::command]
pub(crate) fn managed_newapi_channel_credential(
    webview: Webview,
    channel_id: i64,
) -> Result<ChannelCredentialStatus, &'static str> {
    main_webview(&webview)?;
    if channel_id <= 0 {
        return Err("managed_credential_invalid_channel");
    }
    let config_dir = crate::config::get_app_config_dir();
    crate::managed_newapi::channel_credential_status(&config_dir, channel_id)
        .map_err(|_| "managed_credential_unavailable")
}

pub(crate) fn credential_error(
    error: crate::managed_newapi::channel_credential::CredentialError,
) -> &'static str {
    use crate::managed_newapi::channel_credential::CredentialError;
    match error {
        CredentialError::VerifyRejected => "managed_credential_rejected",
        CredentialError::VerifyBackendUnavailable => "managed_backend_unavailable",
        CredentialError::VaultLocked => "managed_credential_vault_locked",
        CredentialError::VaultUnavailable => "managed_credential_vault_unavailable",
        CredentialError::AlreadyBound => "managed_credential_already_bound",
        CredentialError::NotBound => "managed_credential_not_bound",
        CredentialError::InvalidChannel => "managed_credential_invalid_channel",
        CredentialError::InvalidReference
        | CredentialError::InvalidIdentity
        | CredentialError::VaultInvalidSecret => "managed_credential_invalid_token",
        _ => "managed_credential_unavailable",
    }
}

fn credential_store() -> (PathBuf, ChannelCredentialStore<SystemVault>) {
    let config_dir = crate::config::get_app_config_dir();
    let store =
        ChannelCredentialStore::new(crate::managed_newapi::data_root(&config_dir), SystemVault);
    (config_dir, store)
}

fn secret_from_token(token: Zeroizing<String>) -> Result<SecretBytes, &'static str> {
    SecretBytes::new(token.as_bytes().to_vec()).map_err(|_| "managed_credential_invalid_token")
}

/// Verify and store a first token for one channel. Verification runs before
/// any vault or file write; the caller never receives token bytes back.
#[tauri::command]
pub(crate) fn managed_newapi_register_credential(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    channel_id: i64,
    token: String,
) -> Result<ChannelCredentialStatus, &'static str> {
    main_webview(&webview)?;
    if channel_id <= 0 {
        return Err("managed_credential_invalid_channel");
    }
    let (config_dir, store) = credential_store();
    let instance = crate::managed_newapi::load_instance_id(&config_dir)?
        .ok_or("managed_backend_not_running")?
        .to_string();
    let secret = secret_from_token(Zeroizing::new(token))?;
    store
        .register(
            &instance,
            channel_id,
            CredentialPurpose::ChannelTrial,
            secret,
            |secret| backend.verify_call_token(secret),
        )
        .map_err(credential_error)?;
    crate::managed_newapi::channel_credential_status(&config_dir, channel_id)
        .map_err(|_| "managed_credential_unavailable")
}

/// Verify a replacement token, then swap the binding and delete the old one.
#[tauri::command]
pub(crate) fn managed_newapi_rebind_credential(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    channel_id: i64,
    token: String,
) -> Result<ChannelCredentialStatus, &'static str> {
    main_webview(&webview)?;
    if channel_id <= 0 {
        return Err("managed_credential_invalid_channel");
    }
    let (config_dir, store) = credential_store();
    let instance = crate::managed_newapi::load_instance_id(&config_dir)?
        .ok_or("managed_backend_not_running")?
        .to_string();
    let secret = secret_from_token(Zeroizing::new(token))?;
    store
        .rebind(
            &instance,
            channel_id,
            CredentialPurpose::ChannelTrial,
            secret,
            |secret| backend.verify_call_token(secret),
        )
        .map_err(credential_error)?;
    crate::managed_newapi::channel_credential_status(&config_dir, channel_id)
        .map_err(|_| "managed_credential_unavailable")
}

/// Remove the binding first (blocking sends), then the vault entry.
#[tauri::command]
pub(crate) fn managed_newapi_revoke_credential(
    webview: Webview,
    channel_id: i64,
) -> Result<ChannelCredentialStatus, &'static str> {
    main_webview(&webview)?;
    if channel_id <= 0 {
        return Err("managed_credential_invalid_channel");
    }
    let (config_dir, store) = credential_store();
    let instance = crate::managed_newapi::load_instance_id(&config_dir)?
        .ok_or("managed_backend_not_running")?
        .to_string();
    store
        .revoke(&instance, channel_id, CredentialPurpose::ChannelTrial)
        .map_err(credential_error)?;
    crate::managed_newapi::channel_credential_status(&config_dir, channel_id)
        .map_err(|_| "managed_credential_unavailable")
}
