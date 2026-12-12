//! Explicit connection to a user-selected NewAPI instance.
//!
//! External credentials are stored in the platform credential store. The
//! configuration file contains only a normalized URL and an opaque credential
//! handle; external processes are never started or stopped here.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroize;

use crate::managed_newapi::private_dir;

const PROFILE_NAME: &str = "connection.json";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_CREDENTIAL_BYTES: usize = 16 * 1024;
const CHANNEL_PAGE_SIZE: usize = 100;
const MAX_CHANNELS: usize = 1000;
const MAX_AUTHORIZED_MODELS: usize = 100;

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
    models: Option<Vec<String>>,
    group: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExternalSnapshot {
    management: bool,
    model: bool,
    models: Option<Vec<String>>,
    observed_at: String,
    channels: Vec<ExternalChannel>,
    total_channels: u64,
    quota: Option<String>,
    requests_per_minute: Option<String>,
    tokens_per_minute: Option<String>,
}

struct ManagementData {
    channels: Vec<ExternalChannel>,
    total_channels: u64,
    quota: String,
    requests_per_minute: String,
    tokens_per_minute: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CredentialBundle {
    #[serde(default)]
    management: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

impl CredentialBundle {
    fn is_empty(&self) -> bool {
        self.management.is_none() && self.model.is_none()
    }
}

impl Drop for CredentialBundle {
    fn drop(&mut self) {
        if let Some(value) = self.management.as_mut() {
            value.zeroize();
        }
        if let Some(value) = self.model.as_mut() {
            value.zeroize();
        }
    }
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
    pub(crate) access_token: Option<String>,
    pub(crate) model_token: Option<String>,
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
    let management = normalize_token(request.access_token)?;
    let model = normalize_token(request.model_token)?;
    if management.is_none() && model.is_none() {
        return Err(ExternalError::AuthenticationRejected);
    }
    let management_probe = match management.as_ref() {
        Some(token) => Some(fetch_management(&base_url, token).await),
        None => None,
    };
    let model_probe = match model.as_ref() {
        Some(token) => Some(probe_model(&base_url, token).await),
        None => None,
    };
    let snapshot = snapshot_from_probes(management_probe, model_probe)?;
    let bundle = credential_bundle(management.as_ref(), model.as_ref());
    if bundle.is_empty() {
        return Err(ExternalError::AuthenticationRejected);
    }
    let bytes = zeroize::Zeroizing::new(
        serde_json::to_vec(&bundle).map_err(|_| ExternalError::StorageUnavailable)?,
    );

    let previous = read_profile(config_dir)?;
    let credential_id = Uuid::new_v4().to_string();
    vault::store(config_dir, &credential_id, bytes.as_slice()).await?;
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
    let stored = zeroize::Zeroizing::new(vault::load(config_dir, &profile.credential_id).await?);
    let bundle = parse_credential_bundle(stored.as_slice())?;
    if bundle.is_empty() {
        return Err(ExternalError::StorageUnavailable);
    }
    let management_probe = match bundle.management.as_deref() {
        Some(token) => Some(fetch_management(&profile.base_url, token).await),
        None => None,
    };
    let model_probe = match bundle.model.as_deref() {
        Some(token) => Some(probe_model(&profile.base_url, token).await),
        None => None,
    };
    snapshot_from_probes(management_probe, model_probe)
}

fn normalize_token(
    value: Option<String>,
) -> Result<Option<zeroize::Zeroizing<String>>, ExternalError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_CREDENTIAL_BYTES {
        return Err(ExternalError::AuthenticationRejected);
    }
    Ok(Some(zeroize::Zeroizing::new(trimmed.to_owned())))
}

fn credential_bundle(
    management: Option<&zeroize::Zeroizing<String>>,
    model: Option<&zeroize::Zeroizing<String>>,
) -> CredentialBundle {
    CredentialBundle {
        management: management.map(|token| token.as_str().to_owned()),
        model: model.map(|token| token.as_str().to_owned()),
    }
}

fn normalize_stored_credential(value: Option<String>) -> Result<Option<String>, ExternalError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = zeroize::Zeroizing::new(value);
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_CREDENTIAL_BYTES {
        return Err(ExternalError::StorageUnavailable);
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_credential_bundle(bytes: &[u8]) -> Result<CredentialBundle, ExternalError> {
    if let Ok(mut bundle) = serde_json::from_slice::<CredentialBundle>(bytes) {
        let management = normalize_stored_credential(bundle.management.take())?;
        let model = normalize_stored_credential(bundle.model.take())?;
        if management.is_none() && model.is_none() {
            return Err(ExternalError::StorageUnavailable);
        }
        return Ok(CredentialBundle { management, model });
    }
    let first = bytes
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace());
    if matches!(first, Some(b'{') | Some(b'[') | Some(b'"')) {
        return Err(ExternalError::StorageUnavailable);
    }
    // Legacy profiles stored a single management token directly.
    let token = std::str::from_utf8(bytes).map_err(|_| ExternalError::StorageUnavailable)?;
    let token = token.trim();
    if token.is_empty() || token.len() > MAX_CREDENTIAL_BYTES {
        return Err(ExternalError::StorageUnavailable);
    }
    Ok(CredentialBundle {
        management: Some(token.to_owned()),
        model: None,
    })
}

fn snapshot_from_probes(
    management: Option<Result<ManagementData, ExternalError>>,
    model: Option<Result<Vec<String>, ExternalError>>,
) -> Result<ExternalSnapshot, ExternalError> {
    let mut first_error = None;
    let management_data = match management {
        Some(Ok(data)) => Some(data),
        Some(Err(error)) => {
            first_error.get_or_insert(error);
            None
        }
        None => None,
    };
    let mut model_available = false;
    let mut models = None;
    match model {
        Some(Ok(list)) => {
            model_available = true;
            models = Some(list);
        }
        Some(Err(error)) => {
            first_error.get_or_insert(error);
        }
        None => {}
    }
    if management_data.is_none() && !model_available {
        return Err(first_error.unwrap_or(ExternalError::AuthenticationRejected));
    }
    let (channels, total_channels, quota, requests_per_minute, tokens_per_minute) =
        match management_data {
            Some(data) => (
                data.channels,
                data.total_channels,
                Some(data.quota),
                Some(data.requests_per_minute),
                Some(data.tokens_per_minute),
            ),
            None => (Vec::new(), 0, None, None, None),
        };
    Ok(ExternalSnapshot {
        management: quota.is_some(),
        model: model_available,
        models,
        observed_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        channels,
        total_channels,
        quota,
        requests_per_minute,
        tokens_per_minute,
    })
}

fn parse_authorized_models(body: &Value) -> Result<Vec<String>, ExternalError> {
    let items = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or(ExternalError::ResponseInvalid)?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for item in items {
        let raw_id = item
            .get("id")
            .and_then(Value::as_str)
            .ok_or(ExternalError::ResponseInvalid)?
            .trim();
        if raw_id.is_empty() {
            return Err(ExternalError::ResponseInvalid);
        }
        let id: String = raw_id.chars().take(120).collect();
        if seen.insert(id.clone()) && models.len() < MAX_AUTHORIZED_MODELS {
            models.push(id);
        }
    }
    Ok(models)
}

async fn probe_model(base_url: &str, key: &str) -> Result<Vec<String>, ExternalError> {
    let client = api_client()?;
    let url = api_url(base_url, "/v1/models")?;
    let response = client
        .get(url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| ExternalError::Network)?;
    let body = response_json(response).await?;
    parse_authorized_models(&body)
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

fn append_channel_page(
    channels: &mut Vec<ExternalChannel>,
    seen: &mut HashSet<i64>,
    items: &[Value],
    page_total: u64,
) -> Result<(), ExternalError> {
    for item in items {
        if channels.len() >= MAX_CHANNELS {
            break;
        }
        let channel = parse_channel(item)?;
        if !seen.insert(channel.id) {
            return Err(ExternalError::ResponseInvalid);
        }
        channels.push(channel);
    }
    if channels.len() as u64 > page_total {
        return Err(ExternalError::ResponseInvalid);
    }
    Ok(())
}

fn parse_channel(item: &Value) -> Result<ExternalChannel, ExternalError> {
    let id = item
        .get("id")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or(ExternalError::ResponseInvalid)?;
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
    let models = match item.get("models") {
        Some(Value::String(value)) => Some(
            value
                .split(',')
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(|model| model.chars().take(120).collect())
                .take(100)
                .collect(),
        ),
        None => None,
        Some(_) => return Err(ExternalError::ResponseInvalid),
    };
    let group = match item.get("group") {
        Some(Value::String(value)) => Some(value.chars().take(120).collect()),
        None => None,
        Some(_) => return Err(ExternalError::ResponseInvalid),
    };
    Ok(ExternalChannel {
        id,
        name: name.chars().take(160).collect(),
        status,
        channel_type,
        models,
        group,
    })
}

async fn fetch_management(base_url: &str, token: &str) -> Result<ManagementData, ExternalError> {
    let client = api_client()?;
    let channels_url = api_url(base_url, "/api/channel/")?;
    let mut sanitized = Vec::new();
    let mut seen = HashSet::new();
    let mut total = None;
    let max_pages = MAX_CHANNELS / CHANNEL_PAGE_SIZE;
    for page in 1..=max_pages {
        let channels_response = client
            .get(channels_url.clone())
            .query(&[
                ("p", page.to_string()),
                ("page_size", CHANNEL_PAGE_SIZE.to_string()),
                ("id_sort", "true".to_owned()),
            ])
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
        let page_total = data
            .get("total")
            .and_then(Value::as_u64)
            .ok_or(ExternalError::ResponseInvalid)?;
        if total.is_some_and(|total| total != page_total) {
            return Err(ExternalError::ResponseInvalid);
        }
        total = Some(page_total);
        append_channel_page(&mut sanitized, &mut seen, items, page_total)?;
        if items.is_empty() || sanitized.len() as u64 >= page_total {
            break;
        }
    }
    let total = total.ok_or(ExternalError::ResponseInvalid)?;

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

    Ok(ManagementData {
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

    #[tokio::test]
    async fn reads_all_management_channel_pages() {
        use axum::{
            extract::Query,
            http::{HeaderMap, HeaderValue},
            routing::get,
            Json, Router,
        };
        use std::collections::HashMap;

        async fn channels(
            Query(params): Query<HashMap<String, String>>,
            headers: HeaderMap,
        ) -> Json<Value> {
            assert_eq!(
                headers.get("authorization"),
                Some(&HeaderValue::from_static("Bearer test-admin-token"))
            );
            let page = params
                .get("p")
                .and_then(|page| page.parse::<usize>().ok())
                .unwrap();
            let item = if page == 1 {
                serde_json::json!({"id": 1, "name": "First", "status": 1, "type": 2})
            } else {
                serde_json::json!({"id": 2, "name": "Second", "status": 1, "type": 2})
            };
            Json(serde_json::json!({
                "success": true,
                "data": {"total": 2, "items": [item]}
            }))
        }
        async fn usage(headers: HeaderMap) -> Json<Value> {
            assert_eq!(
                headers.get("authorization"),
                Some(&HeaderValue::from_static("Bearer test-admin-token"))
            );
            Json(serde_json::json!({"success": true, "data": {"quota": 1, "rpm": 2, "tpm": 3}}))
        }

        let app = Router::new()
            .route("/api/channel/", get(channels))
            .route("/api/log/stat", get(usage));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: std::net::SocketAddr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let snapshot = fetch_management(&format!("http://{address}"), "test-admin-token")
            .await
            .unwrap();

        server.abort();
        assert_eq!(snapshot.total_channels, 2);
        assert_eq!(snapshot.channels.len(), 2);
        assert_eq!(snapshot.channels[0].id, 1);
        assert_eq!(snapshot.channels[1].id, 2);
    }

    #[test]
    fn parses_allowlisted_channel_metadata_only() {
        let item = serde_json::json!({"id":7,"name":"Primary","status":3,"type":2,"models":"gpt-4, gpt-4o ","group":"default","key":"secret","base_url":"private"});
        let channel = parse_channel(&item).unwrap();
        assert_eq!(channel.id, 7);
        assert_eq!(channel.name, "Primary");
        assert_eq!(channel.status, 3);
        assert_eq!(channel.channel_type, 2);
        assert_eq!(
            channel.models,
            Some(vec!["gpt-4".to_owned(), "gpt-4o".to_owned()])
        );
        assert_eq!(channel.group.as_deref(), Some("default"));
        let serialized = serde_json::to_string(&channel).unwrap();
        assert!(!serialized.contains("secret"));
        assert!(!serialized.contains("base_url"));
    }

    #[test]
    fn rejects_malformed_optional_channel_metadata() {
        let bad_models =
            serde_json::json!({"id":7,"name":"Primary","status":1,"type":2,"models":3});
        assert!(matches!(
            parse_channel(&bad_models),
            Err(ExternalError::ResponseInvalid)
        ));
        let bad_group = serde_json::json!({"id":7,"name":"Primary","status":1,"type":2,"group":3});
        assert!(matches!(
            parse_channel(&bad_group),
            Err(ExternalError::ResponseInvalid)
        ));
        let missing = serde_json::json!({"id":7,"name":"Primary","status":1,"type":2});
        let channel = parse_channel(&missing).unwrap();
        assert_eq!(channel.models, None);
        assert_eq!(channel.group, None);
    }

    #[test]
    fn rejects_repeated_channel_ids_and_totals_below_collected_rows() {
        let item = |id| {
            serde_json::json!({
                "id": id,
                "name": format!("Channel {id}"),
                "status": 1,
                "type": 2,
            })
        };
        let mut channels = Vec::new();
        let mut seen = HashSet::new();
        append_channel_page(&mut channels, &mut seen, &[item(1)], 2).unwrap();
        assert!(matches!(
            append_channel_page(&mut channels, &mut seen, &[item(1)], 2),
            Err(ExternalError::ResponseInvalid)
        ));

        let mut channels = Vec::new();
        let mut seen = HashSet::new();
        assert!(matches!(
            append_channel_page(&mut channels, &mut seen, &[item(1)], 0),
            Err(ExternalError::ResponseInvalid)
        ));
    }

    #[test]
    fn rejects_malformed_authorized_model_lists_and_caps_results() {
        for body in [
            serde_json::json!({"data": {}}),
            serde_json::json!({"data": [{"name": "missing-id"}]}),
            serde_json::json!({"data": [{"id": "  "}]}),
            serde_json::json!({"data": [{"id": 7}]}),
        ] {
            assert!(matches!(
                parse_authorized_models(&body),
                Err(ExternalError::ResponseInvalid)
            ));
        }

        let items: Vec<Value> = (0..101)
            .map(|index| serde_json::json!({"id": format!("model-{index}")}))
            .collect();
        let body = serde_json::json!({"data": items});
        assert_eq!(parse_authorized_models(&body).unwrap().len(), 100);
    }

    #[test]
    fn caps_channel_metadata_lengths_and_counts() {
        let long_model = "m".repeat(200);
        let models = std::iter::once(long_model)
            .chain((0..100).map(|index| format!("model-{index}")))
            .collect::<Vec<_>>()
            .join(",");
        let item = serde_json::json!({
            "id": 7,
            "name": "Primary",
            "status": 1,
            "type": 2,
            "models": models,
            "group": "g".repeat(200),
        });
        let channel = parse_channel(&item).unwrap();
        let models = channel.models.unwrap();
        assert_eq!(models.len(), 100);
        assert_eq!(models[0].chars().count(), 120);
        assert_eq!(channel.group.unwrap().chars().count(), 120);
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

    #[test]
    fn credential_bundle_round_trips_and_accepts_a_legacy_token() {
        let bundle = CredentialBundle {
            management: Some("admin-token".into()),
            model: Some("model-key".into()),
        };
        let bytes = serde_json::to_vec(&bundle).unwrap();
        let parsed = parse_credential_bundle(&bytes).unwrap();
        assert_eq!(parsed.management.as_deref(), Some("admin-token"));
        assert_eq!(parsed.model.as_deref(), Some("model-key"));

        let legacy = parse_credential_bundle(b"legacy-admin-token").unwrap();
        assert_eq!(legacy.management.as_deref(), Some("legacy-admin-token"));
        assert!(legacy.model.is_none());

        for empty in [
            br#"{"management":null,"model":null}"#.as_slice(),
            br#"{"management":"","model":null}"#.as_slice(),
            br#"{"management":"  ","model":"  "}"#.as_slice(),
        ] {
            assert!(matches!(
                parse_credential_bundle(empty),
                Err(ExternalError::StorageUnavailable)
            ));
        }

        assert!(matches!(
            parse_credential_bundle(br#"{"model":"model-secret","unexpected":true}"#),
            Err(ExternalError::StorageUnavailable)
        ));
    }

    #[test]
    fn connect_bundle_retains_both_supplied_tokens() {
        let management = zeroize::Zeroizing::new("admin-token".to_owned());
        let model = zeroize::Zeroizing::new("model-key".to_owned());
        let bundle = credential_bundle(Some(&management), Some(&model));
        assert_eq!(bundle.management.as_deref(), Some("admin-token"));
        assert_eq!(bundle.model.as_deref(), Some("model-key"));
    }

    #[test]
    fn partial_capabilities_keep_only_the_verified_data() {
        let model_only = snapshot_from_probes(
            Some(Err(ExternalError::AuthenticationRejected)),
            Some(Ok(vec!["gpt-4".to_owned()])),
        )
        .unwrap();
        assert!(!model_only.management);
        assert!(model_only.model);
        assert_eq!(model_only.models, Some(vec!["gpt-4".to_owned()]));
        assert!(model_only.observed_at.ends_with('Z'));
        assert!(model_only.channels.is_empty());
        assert_eq!(model_only.total_channels, 0);
        assert!(model_only.quota.is_none());

        let management_only = snapshot_from_probes(
            Some(Ok(ManagementData {
                channels: Vec::new(),
                total_channels: 0,
                quota: "123".into(),
                requests_per_minute: "4".into(),
                tokens_per_minute: "5".into(),
            })),
            Some(Err(ExternalError::ResponseInvalid)),
        )
        .unwrap();
        assert!(management_only.management);
        assert!(!management_only.model);
        assert_eq!(management_only.models, None);
        assert_eq!(management_only.quota.as_deref(), Some("123"));

        let failed = snapshot_from_probes(
            Some(Err(ExternalError::AuthenticationRejected)),
            Some(Err(ExternalError::Network)),
        );
        assert!(matches!(failed, Err(ExternalError::AuthenticationRejected)));
    }

    #[tokio::test]
    async fn model_probe_reads_the_models_list_with_the_model_key() {
        use axum::{
            http::{HeaderMap, HeaderValue, StatusCode},
            routing::get,
            Json, Router,
        };
        use std::net::SocketAddr;

        async fn models(headers: HeaderMap) -> (StatusCode, Json<Value>) {
            if headers.get("authorization") == Some(&HeaderValue::from_static("Bearer model-key")) {
                (
                    StatusCode::OK,
                    Json(
                        serde_json::json!({"object": "list", "data": [{"id": " gpt-4 "}, {"id": "gpt-4"}, {"id": "gpt-4o"}]}),
                    ),
                )
            } else {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({"error": "denied"})),
                )
            }
        }

        let app = Router::new().route("/v1/models", get(models));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        assert_eq!(
            probe_model(&format!("http://{address}"), "model-key")
                .await
                .unwrap(),
            vec!["gpt-4".to_owned(), "gpt-4o".to_owned()]
        );
        assert_eq!(
            probe_model(&format!("http://{address}"), "wrong-key").await,
            Err(ExternalError::AuthenticationRejected)
        );

        server.abort();
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn connect_and_refresh_keep_both_credentials_across_a_transient_failure() {
        use axum::{
            http::{HeaderMap, HeaderValue, StatusCode},
            routing::get,
            Json, Router,
        };
        use std::net::SocketAddr;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        async fn channels(headers: HeaderMap) -> (StatusCode, Json<Value>) {
            if headers.get("authorization") == Some(&HeaderValue::from_static("Bearer admin-token"))
            {
                (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "success": true,
                        "data": {"total": 1, "items": [{"id": 7, "name": "Primary", "status": 1, "type": 2}]}
                    })),
                )
            } else {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({"success": false})),
                )
            }
        }
        async fn usage(headers: HeaderMap) -> (StatusCode, Json<Value>) {
            if headers.get("authorization") == Some(&HeaderValue::from_static("Bearer admin-token"))
            {
                (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "success": true,
                        "data": {"quota": 1, "rpm": 2, "tpm": 3}
                    })),
                )
            } else {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({"success": false})),
                )
            }
        }
        let model_available = Arc::new(AtomicBool::new(false));
        let model_flag = model_available.clone();
        let models = move |headers: HeaderMap| {
            let flag = model_flag.clone();
            async move {
                if flag.load(Ordering::SeqCst)
                    && headers.get("authorization")
                        == Some(&HeaderValue::from_static("Bearer model-key"))
                {
                    (
                        StatusCode::OK,
                        Json(
                            serde_json::json!({"object": "list", "data": [{"id": " gpt-4 "}, {"id": "gpt-4"}, {"id": "gpt-4o"}]}),
                        ),
                    )
                } else {
                    (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({"error": "denied"})),
                    )
                }
            }
        };

        let app = Router::new()
            .route("/api/channel/", get(channels))
            .route("/api/log/stat", get(usage))
            .route("/v1/models", get(models));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: SocketAddr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let config = tempfile::tempdir().unwrap();
        let base_url = format!("http://{address}");

        let connected = connect(
            config.path(),
            ConnectRequest {
                base_url: base_url.clone(),
                access_token: Some("admin-token".into()),
                model_token: Some("model-key".into()),
            },
        )
        .await
        .unwrap();
        assert!(connected.management);
        assert!(!connected.model);

        model_available.store(true, Ordering::SeqCst);
        let recovered = refresh(config.path()).await.unwrap();
        assert!(recovered.management);
        assert!(
            recovered.model,
            "the model key must survive a probe failure during connect"
        );

        model_available.store(false, Ordering::SeqCst);
        let degraded = refresh(config.path()).await.unwrap();
        assert!(degraded.management);
        assert!(!degraded.model);

        model_available.store(true, Ordering::SeqCst);
        let restored = refresh(config.path()).await.unwrap();
        assert!(restored.management);
        assert!(restored.model);

        let rejected = connect(
            config.path(),
            ConnectRequest {
                base_url: base_url.clone(),
                access_token: Some("wrong-admin".into()),
                model_token: Some("wrong-model".into()),
            },
        )
        .await;
        assert!(matches!(
            rejected,
            Err(ExternalError::AuthenticationRejected)
        ));

        let preserved = refresh(config.path()).await.unwrap();
        assert!(preserved.management);
        assert!(preserved.model);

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
                "data": {"total": 1, "items": [{"id": 7, "name": "Primary", "status": 1, "type": 2, "models": "gpt-4, gpt-4o", "group": "default", "key": "must-not-escape"}]}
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

        let snapshot = fetch_management(&format!("http://{address}"), "test-admin-token")
            .await
            .unwrap();

        server.abort();
        assert_eq!(snapshot.total_channels, 1);
        assert_eq!(snapshot.channels[0].name, "Primary");
        assert_eq!(
            snapshot.channels[0].models,
            Some(vec!["gpt-4".to_owned(), "gpt-4o".to_owned()])
        );
        assert_eq!(snapshot.channels[0].group.as_deref(), Some("default"));
        assert_eq!(snapshot.quota, "123");
        let serialized = serde_json::to_string(&snapshot.channels).unwrap();
        assert!(!serialized.contains("must-not-escape"));
    }
}
