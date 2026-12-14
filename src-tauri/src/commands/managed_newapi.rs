use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{webview::Webview, AppHandle, Manager, State};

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
