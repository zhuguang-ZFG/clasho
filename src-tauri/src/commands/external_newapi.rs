use tauri::{webview::Webview, AppHandle, Manager};

use crate::external_newapi::{self, ConnectRequest};

fn authorize(webview: &Webview) -> Result<(), &'static str> {
    if webview.label() == "main" {
        Ok(())
    } else {
        Err("workbench_access_denied")
    }
}

fn config_dir(app: &AppHandle) -> Result<std::path::PathBuf, &'static str> {
    app.path()
        .app_config_dir()
        .map_err(|_| "app_config_dir_unavailable")
}

fn public_error(error: external_newapi::ExternalError) -> &'static str {
    match error {
        external_newapi::ExternalError::InvalidUrl => "external_newapi_url_invalid",
        external_newapi::ExternalError::NotConfigured => "external_newapi_not_configured",
        external_newapi::ExternalError::StorageUnavailable => {
            "external_newapi_secure_storage_unavailable"
        }
        external_newapi::ExternalError::AuthenticationRejected => {
            "external_newapi_authentication_failed"
        }
        external_newapi::ExternalError::ApiRejected => "external_newapi_api_rejected",
        external_newapi::ExternalError::ResponseInvalid => "external_newapi_response_invalid",
        external_newapi::ExternalError::Network => "external_newapi_network_failed",
    }
}

#[tauri::command]
pub(crate) fn external_newapi_status(
    webview: Webview,
    app: AppHandle,
) -> Result<external_newapi::ExternalStatus, &'static str> {
    authorize(&webview)?;
    external_newapi::status(&config_dir(&app)?).map_err(public_error)
}

#[tauri::command]
pub(crate) async fn external_newapi_connect(
    webview: Webview,
    app: AppHandle,
    base_url: String,
    access_token: String,
) -> Result<external_newapi::ExternalSnapshot, &'static str> {
    authorize(&webview)?;
    external_newapi::connect(
        &config_dir(&app)?,
        ConnectRequest {
            base_url,
            access_token,
        },
    )
    .await
    .map_err(public_error)
}

#[tauri::command]
pub(crate) async fn external_newapi_refresh(
    webview: Webview,
    app: AppHandle,
) -> Result<external_newapi::ExternalSnapshot, &'static str> {
    authorize(&webview)?;
    external_newapi::refresh(&config_dir(&app)?)
        .await
        .map_err(public_error)
}

#[tauri::command]
pub(crate) async fn external_newapi_set_channel_enabled(
    webview: Webview,
    app: AppHandle,
    channel_id: i64,
    enabled: bool,
) -> Result<external_newapi::ExternalSnapshot, &'static str> {
    authorize(&webview)?;
    external_newapi::set_channel_enabled(&config_dir(&app)?, channel_id, enabled)
        .await
        .map_err(public_error)
}

#[tauri::command]
pub(crate) async fn external_newapi_disconnect(
    webview: Webview,
    app: AppHandle,
) -> Result<external_newapi::ExternalStatus, &'static str> {
    authorize(&webview)?;
    external_newapi::disconnect(&config_dir(&app)?)
        .await
        .map_err(public_error)?;
    external_newapi::status(&config_dir(&app)?).map_err(public_error)
}
