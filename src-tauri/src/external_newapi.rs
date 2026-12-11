//! Explicit connection to a user-selected NewAPI instance.
//!
//! External credentials are stored in the platform credential store. The
//! configuration file contains only a normalized URL and an opaque credential
//! handle; external processes are never started or stopped here.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;
use uuid::Uuid;

use crate::managed_newapi::private_dir;

const PROFILE_NAME: &str = "connection.json";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExternalStatus {
    configured: bool,
    base_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExternalChannel {
    id: i64,
    name: String,
    status: i64,
    channel_type: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExternalSnapshot {
    channels: Vec<ExternalChannel>,
    total_channels: u64,
    quota: String,
    requests_per_minute: String,
    tokens_per_minute: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConnectionProfile {
    schema_version: u8,
    credential_id: String,
    base_url: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ConnectRequest {
    pub(crate) base_url: String,
    pub(crate) access_token: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ExternalError {
    InvalidUrl,
    NotConfigured,
    StorageUnavailable,
    AuthenticationRejected,
    ApiRejected,
    ResponseInvalid,
    Network,
}

fn profile_path(config_dir: &Path) -> Result<(PathBuf, PathBuf), ExternalError> {
    let dir = config_dir.join("external-newapi");
    private_dir::ensure_private_dir(&dir).map_err(|_| ExternalError::StorageUnavailable)?;
    let profile = dir.join(PROFILE_NAME);
    match fs::symlink_metadata(&profile) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(ExternalError::StorageUnavailable);
        }
        _ => {}
    }
    Ok((dir, profile))
}

fn read_profile(config_dir: &Path) -> Result<Option<ConnectionProfile>, ExternalError> {
    let (_, path) = profile_path(config_dir)?;
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ExternalError::StorageUnavailable),
    };
    let profile: ConnectionProfile =
        serde_json::from_slice(&bytes).map_err(|_| ExternalError::StorageUnavailable)?;
    if profile.schema_version != 1
        || Uuid::parse_str(&profile.credential_id).is_err()
        || normalize_base_url(&profile.base_url).as_deref() != Some(profile.base_url.as_str())
    {
        return Err(ExternalError::StorageUnavailable);
    }
    Ok(Some(profile))
}

fn write_profile(config_dir: &Path, profile: &ConnectionProfile) -> Result<(), ExternalError> {
    let (dir, path) = profile_path(config_dir)?;
    let temp = dir.join(format!(".connection-{}.tmp", Uuid::new_v4()));
    let bytes = serde_json::to_vec(profile).map_err(|_| ExternalError::StorageUnavailable)?;
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        use std::io::Write;
        file.write_all(&bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
        }
        replace_file(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(ExternalError::StorageUnavailable);
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}

#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            windows_sys::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING
                | windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) fn status(config_dir: &Path) -> Result<ExternalStatus, ExternalError> {
    match read_profile(config_dir)? {
        Some(profile) => Ok(ExternalStatus {
            configured: true,
            base_url: Some(profile.base_url),
        }),
        None => Ok(ExternalStatus {
            configured: false,
            base_url: None,
        }),
    }
}

pub(crate) async fn connect(
    config_dir: &Path,
    request: ConnectRequest,
) -> Result<ExternalSnapshot, ExternalError> {
    let base_url = normalize_base_url(&request.base_url).ok_or(ExternalError::InvalidUrl)?;
    let access_token = zeroize::Zeroizing::new(request.access_token);
    let access_token = access_token.trim();
    if access_token.is_empty() || access_token.len() > 16 * 1024 {
        return Err(ExternalError::AuthenticationRejected);
    }
    let snapshot = fetch_snapshot(&base_url, access_token).await?;

    let previous = read_profile(config_dir)?;
    let credential_id = Uuid::new_v4().to_string();
    vault::store(config_dir, &credential_id, access_token.as_bytes()).await?;
    let profile = ConnectionProfile {
        schema_version: 1,
        credential_id: credential_id.clone(),
        base_url,
    };
    if let Err(error) = write_profile(config_dir, &profile) {
        let _ = vault::delete(config_dir, &credential_id).await;
        return Err(error);
    }
    if let Some(previous) = previous {
        if previous.credential_id != credential_id {
            let _ = vault::delete(config_dir, &previous.credential_id).await;
        }
    }
    Ok(snapshot)
}

pub(crate) async fn refresh(config_dir: &Path) -> Result<ExternalSnapshot, ExternalError> {
    let profile = read_profile(config_dir)?.ok_or(ExternalError::NotConfigured)?;
    let token = zeroize::Zeroizing::new(vault::load(config_dir, &profile.credential_id).await?);
    let token = std::str::from_utf8(&token).map_err(|_| ExternalError::StorageUnavailable)?;
    fetch_snapshot(&profile.base_url, token).await
}

pub(crate) async fn set_channel_enabled(
    config_dir: &Path,
    id: i64,
    enabled: bool,
) -> Result<ExternalSnapshot, ExternalError> {
    if id <= 0 {
        return Err(ExternalError::ApiRejected);
    }
    let profile = read_profile(config_dir)?.ok_or(ExternalError::NotConfigured)?;
    let token = zeroize::Zeroizing::new(vault::load(config_dir, &profile.credential_id).await?);
    let token = std::str::from_utf8(&token).map_err(|_| ExternalError::StorageUnavailable)?;
    let client = api_client()?;
    update_channel_status(&client, &profile.base_url, id, enabled, token).await?;
    fetch_snapshot(&profile.base_url, token).await
}

async fn update_channel_status(
    client: &reqwest::Client,
    base_url: &str,
    id: i64,
    enabled: bool,
    token: &str,
) -> Result<(), ExternalError> {
    let url = api_url(base_url, &format!("/api/channel/{id}/status"))?;
    let response = client
        .post(url)
        .bearer_auth(token)
        .json(&serde_json::json!({ "status": if enabled { 1 } else { 2 } }))
        .send()
        .await
        .map_err(|_| ExternalError::Network)?;
    let body = response_json(response).await?;
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(ExternalError::ApiRejected);
    }
    Ok(())
}

pub(crate) async fn disconnect(config_dir: &Path) -> Result<(), ExternalError> {
    let Some(profile) = read_profile(config_dir)? else {
        return Ok(());
    };
    let (dir, path) = profile_path(config_dir)?;
    let tombstone = dir.join(format!(".disconnect-{}.tmp", Uuid::new_v4()));
    replace_file(&path, &tombstone).map_err(|_| ExternalError::StorageUnavailable)?;
    if let Err(error) = vault::delete(config_dir, &profile.credential_id).await {
        let _ = replace_file(&tombstone, &path);
        return Err(error);
    }
    fs::remove_file(tombstone).map_err(|_| ExternalError::StorageUnavailable)?;
    Ok(())
}

async fn fetch_snapshot(base_url: &str, token: &str) -> Result<ExternalSnapshot, ExternalError> {
    let client = api_client()?;
    let channels_url = api_url(base_url, "/api/channel/")?;
    let channels_response = client
        .get(channels_url)
        .query(&[("p", "1"), ("page_size", "100"), ("id_sort", "true")])
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| ExternalError::Network)?;
    let channels = response_json(channels_response).await?;
    let data = checked_data(&channels)?;
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .ok_or(ExternalError::ResponseInvalid)?;
    let mut sanitized = Vec::with_capacity(items.len());
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_i64).filter(|id| *id > 0) else {
            return Err(ExternalError::ResponseInvalid);
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .ok_or(ExternalError::ResponseInvalid)?;
        let status = item
            .get("status")
            .and_then(Value::as_i64)
            .ok_or(ExternalError::ResponseInvalid)?;
        if !matches!(status, 1..=3) {
            return Err(ExternalError::ResponseInvalid);
        }
        let channel_type = item
            .get("type")
            .and_then(Value::as_i64)
            .ok_or(ExternalError::ResponseInvalid)?;
        sanitized.push(ExternalChannel {
            id,
            name: name.chars().take(160).collect(),
            status,
            channel_type,
        });
    }
    let total = data
        .get("total")
        .and_then(Value::as_u64)
        .filter(|total| *total >= sanitized.len() as u64)
        .ok_or(ExternalError::ResponseInvalid)?;

    let usage_url = api_url(base_url, "/api/log/stat")?;
    let end = chrono::Utc::now().timestamp();
    let start = end - 7 * 24 * 60 * 60;
    let usage_response = client
        .get(usage_url)
        .query(&[
            ("start_timestamp", start.to_string()),
            ("end_timestamp", end.to_string()),
        ])
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| ExternalError::Network)?;
    let usage = response_json(usage_response).await?;
    let usage_data = checked_data(&usage)?;

    Ok(ExternalSnapshot {
        channels: sanitized,
        total_channels: total,
        quota: display_number(usage_data.get("quota"))?,
        requests_per_minute: display_number(usage_data.get("rpm"))?,
        tokens_per_minute: display_number(usage_data.get("tpm"))?,
    })
}

fn display_number(value: Option<&Value>) -> Result<String, ExternalError> {
    let number = value
        .and_then(Value::as_number)
        .filter(|number| {
            number
                .as_f64()
                .is_some_and(|value| value.is_finite() && value >= 0.0)
        })
        .ok_or(ExternalError::ResponseInvalid)?;
    Ok(number.to_string())
}

fn checked_data(body: &Value) -> Result<&Value, ExternalError> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(ExternalError::AuthenticationRejected);
    }
    body.get("data").ok_or(ExternalError::ResponseInvalid)
}

async fn response_json(response: reqwest::Response) -> Result<Value, ExternalError> {
    if response.status().as_u16() == 401 || response.status().as_u16() == 403 {
        return Err(ExternalError::AuthenticationRejected);
    }
    if !response.status().is_success() {
        return Err(ExternalError::ApiRejected);
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(ExternalError::ResponseInvalid);
    }
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ExternalError::Network)?;
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(ExternalError::ResponseInvalid);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| ExternalError::ResponseInvalid)
}

fn api_client() -> Result<reqwest::Client, ExternalError> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| ExternalError::Network)
}

fn api_url(base_url: &str, path: &str) -> Result<Url, ExternalError> {
    let mut url = Url::parse(base_url).map_err(|_| ExternalError::InvalidUrl)?;
    let prefix = url.path().trim_end_matches('/');
    url.set_path(&format!("{prefix}{path}"));
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

fn normalize_base_url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 2048 || value.chars().any(char::is_control) {
        return None;
    }
    let mut url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    if url.scheme() == "http" {
        let loopback = match url.host()? {
            url::Host::Ipv4(ip) => ip.is_loopback(),
            url::Host::Ipv6(ip) => ip.is_loopback(),
            url::Host::Domain(_) => false,
        };
        if !loopback {
            return None;
        }
    }
    if url.path() == "/" {
        url.set_path("");
    }
    Some(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(windows)]
mod vault {
    use super::{ExternalError, Path};
    use std::fs;
    use uuid::Uuid;

    fn credential_path(config_dir: &Path, id: &str) -> Result<std::path::PathBuf, ExternalError> {
        let uuid = Uuid::parse_str(id).map_err(|_| ExternalError::StorageUnavailable)?;
        let dir = config_dir.join("external-newapi").join("credentials");
        crate::managed_newapi::private_dir::ensure_private_dir(&dir)
            .map_err(|_| ExternalError::StorageUnavailable)?;
        Ok(dir.join(format!("{uuid}.dpapi")))
    }
    pub(super) async fn store(
        config_dir: &Path,
        id: &str,
        bytes: &[u8],
    ) -> Result<(), ExternalError> {
        let path = credential_path(config_dir, id)?;
        let protected = crate::managed_newapi::secret_store::protect(bytes, id.as_bytes())
            .map_err(|_| ExternalError::StorageUnavailable)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| ExternalError::StorageUnavailable)?;
        use std::io::Write;
        if file
            .write_all(&protected)
            .and_then(|()| file.sync_all())
            .is_err()
        {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(ExternalError::StorageUnavailable);
        }
        Ok(())
    }
    pub(super) async fn load(config_dir: &Path, id: &str) -> Result<Vec<u8>, ExternalError> {
        let path = credential_path(config_dir, id)?;
        let metadata =
            fs::symlink_metadata(&path).map_err(|_| ExternalError::StorageUnavailable)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(ExternalError::StorageUnavailable);
        }
        let bytes = fs::read(path).map_err(|_| ExternalError::StorageUnavailable)?;
        crate::managed_newapi::secret_store::unprotect(&bytes, id.as_bytes())
            .map_err(|_| ExternalError::StorageUnavailable)
    }
    pub(super) async fn delete(config_dir: &Path, id: &str) -> Result<(), ExternalError> {
        match fs::remove_file(credential_path(config_dir, id)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(ExternalError::StorageUnavailable),
        }
    }
}

#[cfg(target_os = "macos")]
mod vault {
    use super::{ExternalError, Path};
    const SERVICE: &str = "io.clasho.desktop.external-newapi";
    pub(super) async fn store(
        _config_dir: &Path,
        id: &str,
        bytes: &[u8],
    ) -> Result<(), ExternalError> {
        security_framework::passwords::set_generic_password(SERVICE, id, bytes)
            .map_err(|_| ExternalError::StorageUnavailable)
    }
    pub(super) async fn load(_config_dir: &Path, id: &str) -> Result<Vec<u8>, ExternalError> {
        security_framework::passwords::get_generic_password(SERVICE, id)
            .map_err(|_| ExternalError::StorageUnavailable)
    }
    pub(super) async fn delete(_config_dir: &Path, id: &str) -> Result<(), ExternalError> {
        match security_framework::passwords::delete_generic_password(SERVICE, id) {
            Ok(()) => Ok(()),
            Err(error)
                if error.code() == security_framework::base::Error::from_code(-25300).code() =>
            {
                Ok(())
            }
            Err(_) => Err(ExternalError::StorageUnavailable),
        }
    }
}

#[cfg(target_os = "linux")]
mod vault {
    use super::ExternalError;
    use secret_service::{EncryptionType, SecretService};
    use std::{collections::HashMap, path::Path};

    const SERVICE: &str = "io.clasho.desktop.external-newapi";
    fn attributes(id: &str) -> HashMap<&'static str, &str> {
        HashMap::from([("service", SERVICE), ("account", id)])
    }
    pub(super) async fn store(
        _config_dir: &Path,
        id: &str,
        bytes: &[u8],
    ) -> Result<(), ExternalError> {
        let service = SecretService::connect(EncryptionType::Dh)
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        let collection = service
            .get_default_collection()
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        if collection
            .is_locked()
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?
        {
            collection
                .unlock()
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
        }
        let attrs = attributes(id);
        let search = service
            .search_items(attrs.clone())
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        if let Some(item) = search.unlocked.first() {
            item.set_secret(bytes, "text/plain")
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
        } else if let Some(item) = search.locked.first() {
            item.unlock()
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
            item.set_secret(bytes, "text/plain")
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
        } else {
            collection
                .create_item(
                    "Clasho external NewAPI credential",
                    attributes(id),
                    bytes,
                    true,
                    "text/plain",
                )
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
        }
        Ok(())
    }
    pub(super) async fn load(_config_dir: &Path, id: &str) -> Result<Vec<u8>, ExternalError> {
        let service = SecretService::connect(EncryptionType::Dh)
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        let search = service
            .search_items(attributes(id))
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        let item = search
            .unlocked
            .into_iter()
            .next()
            .or_else(|| search.locked.into_iter().next())
            .ok_or(ExternalError::StorageUnavailable)?;
        if item
            .is_locked()
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?
        {
            item.unlock()
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
        }
        item.get_secret()
            .await
            .map_err(|_| ExternalError::StorageUnavailable)
    }
    pub(super) async fn delete(_config_dir: &Path, id: &str) -> Result<(), ExternalError> {
        let service = SecretService::connect(EncryptionType::Dh)
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        let search = service
            .search_items(attributes(id))
            .await
            .map_err(|_| ExternalError::StorageUnavailable)?;
        for item in search.unlocked.into_iter().chain(search.locked) {
            if item
                .is_locked()
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?
            {
                item.unlock()
                    .await
                    .map_err(|_| ExternalError::StorageUnavailable)?;
            }
            item.delete()
                .await
                .map_err(|_| ExternalError::StorageUnavailable)?;
        }
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod vault {
    use super::{ExternalError, Path};
    pub(super) async fn store(_: &Path, _: &str, _: &[u8]) -> Result<(), ExternalError> {
        Err(ExternalError::StorageUnavailable)
    }
    pub(super) async fn load(_: &Path, _: &str) -> Result<Vec<u8>, ExternalError> {
        Err(ExternalError::StorageUnavailable)
    }
    pub(super) async fn delete(_: &Path, _: &str) -> Result<(), ExternalError> {
        Err(ExternalError::StorageUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_tls_except_for_loopback_http_and_rejects_url_credentials() {
        assert_eq!(
            normalize_base_url("https://newapi.example.test/"),
            Some("https://newapi.example.test".into())
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:3000/"),
            Some("http://127.0.0.1:3000".into())
        );
        assert_eq!(normalize_base_url("http://192.168.1.4:3000"), None);
        assert_eq!(normalize_base_url("https://user:pass@example.test"), None);
        assert_eq!(
            normalize_base_url("https://example.test/path?token=x"),
            None
        );
    }

    #[test]
    fn appends_api_paths_under_a_configured_prefix() {
        let url = api_url("https://example.test/gateway", "/api/channel/").unwrap();
        assert_eq!(url.as_str(), "https://example.test/gateway/api/channel/");
    }

    #[test]
    fn returns_only_allowlisted_channel_fields() {
        let response = serde_json::json!({"success":true,"data":{"total":1,"items":[{"id":7,"name":"Primary","status":1,"type":2,"key":"secret","base_url":"private"}]}});
        let data = checked_data(&response).unwrap();
        let item = &data["items"][0];
        let channel = ExternalChannel {
            id: item["id"].as_i64().unwrap(),
            name: item["name"].as_str().unwrap().to_owned(),
            status: item["status"].as_i64().unwrap(),
            channel_type: item["type"].as_i64().unwrap(),
        };
        let serialized = serde_json::to_string(&channel).unwrap();
        assert!(!serialized.contains("secret"));
        assert!(!serialized.contains("base_url"));
    }

    #[test]
    fn rejects_unsuccessful_envelopes_and_missing_or_negative_usage() {
        let rejected = serde_json::json!({"success": false, "message": "denied"});
        assert_eq!(
            checked_data(&rejected),
            Err(ExternalError::AuthenticationRejected)
        );
        assert_eq!(display_number(None), Err(ExternalError::ResponseInvalid));
        assert_eq!(
            display_number(Some(&serde_json::json!(-1))),
            Err(ExternalError::ResponseInvalid)
        );
        assert_eq!(
            display_number(Some(&serde_json::json!(12.5))).unwrap(),
            "12.5"
        );
    }

    #[tokio::test]
    async fn channel_status_write_uses_admin_bearer_and_exact_status_payload() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, HeaderValue},
            routing::post,
            Json, Router,
        };
        use std::net::SocketAddr;

        async fn update(
            AxumPath(id): AxumPath<i64>,
            headers: HeaderMap,
            Json(body): Json<Value>,
        ) -> Json<Value> {
            assert_eq!(id, 7);
            assert_eq!(
                headers.get("authorization"),
                Some(&HeaderValue::from_static("Bearer test-admin-token"))
            );
            assert_eq!(body, serde_json::json!({ "status": 2 }));
            Json(serde_json::json!({ "success": true, "data": true }))
        }

        let app = Router::new().route("/api/channel/:id/status", post(update));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = api_client().unwrap();
        update_channel_status(
            &client,
            &format!("http://{address}"),
            7,
            false,
            "test-admin-token",
        )
        .await
        .unwrap();

        server.abort();
    }

    #[tokio::test]
    async fn management_reads_use_the_admin_bearer_and_sanitize_channel_payloads() {
        use axum::{
            http::{HeaderMap, HeaderValue},
            routing::get,
            Json, Router,
        };
        use std::net::SocketAddr;

        async fn channels(headers: HeaderMap) -> Json<Value> {
            assert_eq!(
                headers.get("authorization"),
                Some(&HeaderValue::from_static("Bearer test-admin-token"))
            );
            Json(serde_json::json!({
                "success": true,
                "data": {"total": 1, "items": [{"id": 7, "name": "Primary", "status": 1, "type": 2, "key": "must-not-escape"}]}
            }))
        }
        async fn usage(headers: HeaderMap) -> Json<Value> {
            assert_eq!(
                headers.get("authorization"),
                Some(&HeaderValue::from_static("Bearer test-admin-token"))
            );
            Json(serde_json::json!({"success": true, "data": {"quota": 123, "rpm": 4, "tpm": 5}}))
        }

        let app = Router::new()
            .route("/api/channel/", get(channels))
            .route("/api/log/stat", get(usage));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let snapshot = fetch_snapshot(&format!("http://{address}"), "test-admin-token")
            .await
            .unwrap();

        server.abort();
        assert_eq!(snapshot.total_channels, 1);
        assert_eq!(snapshot.channels[0].name, "Primary");
        assert_eq!(snapshot.quota, "123");
        let serialized = serde_json::to_string(&snapshot).unwrap();
        assert!(!serialized.contains("must-not-escape"));
    }
}
