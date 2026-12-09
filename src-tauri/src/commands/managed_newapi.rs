use serde::Serialize;
use tauri::{webview::Webview, AppHandle, Manager};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedNewApiStatus {
    state: &'static str,
    reason: &'static str,
    version: Option<String>,
    executable_sha256: Option<String>,
}

/// Report whether this build carries a verified managed NewAPI resource.
/// This is an inventory check only: it never launches or probes the service.
#[tauri::command]
pub(crate) fn managed_newapi_status(
    webview: Webview,
    app: AppHandle,
) -> Result<ManagedNewApiStatus, &'static str> {
    if webview.label() != "main" {
        return Err("workbench_access_denied");
    }
    let Some(resource_dir) = app.path().resource_dir().ok() else {
        return Ok(ManagedNewApiStatus {
            state: "unavailable",
            reason: "resource_dir_unavailable",
            version: None,
            executable_sha256: None,
        });
    };

    match crate::managed_newapi::resolve_bundle(&resource_dir, &crate::config::get_app_config_dir())
    {
        // The binary inventory can be verified here, but this command does
        // not own/query a child-process supervisor yet. Never infer `stopped`
        // from the absence of a start call or from a valid hash.
        Ok(bundle) => Ok(ManagedNewApiStatus {
            state: "unavailable",
            reason: "runtime_supervisor_not_implemented",
            version: Some(bundle.version().to_owned()),
            executable_sha256: Some(bundle.executable_sha256().to_owned()),
        }),
        Err(
            crate::managed_newapi::BundleError::ManifestMissing
            | crate::managed_newapi::BundleError::ExecutableMissing,
        ) => Ok(ManagedNewApiStatus {
            state: "unavailable",
            reason: "managed_backend_not_packaged",
            version: None,
            executable_sha256: None,
        }),
        Err(crate::managed_newapi::BundleError::DigestMismatch) => Ok(ManagedNewApiStatus {
            state: "unavailable",
            reason: "managed_backend_digest_mismatch",
            version: None,
            executable_sha256: None,
        }),
        Err(crate::managed_newapi::BundleError::PackageNotAccepted) => Ok(ManagedNewApiStatus {
            state: "unavailable",
            reason: "managed_backend_candidate_unaccepted",
            version: None,
            executable_sha256: None,
        }),
        Err(_) => Ok(ManagedNewApiStatus {
            state: "unavailable",
            reason: "managed_backend_bundle_invalid",
            version: None,
            executable_sha256: None,
        }),
    }
}
