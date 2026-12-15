//! Managed Pi takeover profiles.
//!
//! A profile owns immutable generations and an atomic active pointer. The Pi
//! agent directory is only ever read: `models.json` and `settings.json` are
//! snapshotted, never modified, and `auth.json` is never read or written.

use crate::config::atomic_write_private;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
#[cfg(not(windows))]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
#[cfg(windows)]
mod source_guard;

const SCHEMA_VERSION: u32 = 1;
const PREVIEW_SCHEMA_VERSION: u32 = 2;
const MAX_SOURCE_FILE_BYTES: u64 = 1024 * 1024;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const DEFAULT_PROFILE_ID: &str = "default";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const PI_AGENT_DIR_ENV: &str = "PI_CODING_AGENT_DIR";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const CALLER_KEY_ENV: &str = "CLASHO_CALLER_KEY";
const DEFAULT_BASE_URL: &str = "http://127.0.0.1:43921/v1";
pub(crate) const DEFAULT_MODEL_ID: &str = "clasho-chat";
const PROVIDER_KEY: &str = "clasho";
const PROVIDER_NAME: &str = "Convia Chat";

static TAKEOVER_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PiDefaults {
    pub provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PiTakeoverState {
    None,
    Active,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiTakeoverStatus {
    pub profile_id: String,
    pub state: PiTakeoverState,
    pub active_generation: Option<String>,
    pub source_dir: Option<String>,
    pub source_digest: Option<String>,
    pub defaults_before: Option<PiDefaults>,
    pub defaults_after: Option<PiDefaults>,
    pub saved: bool,
    pub verified: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiTakeoverPreview {
    pub preview_id: String,
    pub profile_id: String,
    pub source_dir: String,
    pub source_digest: String,
    pub defaults_before: PiDefaults,
    pub defaults_after: PiDefaults,
    pub provider_before: Option<Value>,
    pub provider_after: Value,
    pub warnings: Vec<String>,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiTakeoverIntent {
    pub operation_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiTakeoverPreviewRequest {
    pub profile_id: String,
    pub source_dir: Option<String>,
    pub base_url: Option<String>,
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewManifest {
    schema_version: u32,
    preview_id: String,
    profile_id: String,
    source_dir: String,
    source_digest: String,
    source_root_digest: String,
    active_generation: Option<String>,
    base_url: String,
    model_id: String,
    defaults_before: PiDefaults,
    defaults_after: PiDefaults,
    provider_before: Option<Value>,
    provider_after: Value,
    warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TakeoverRecord {
    schema_version: u32,
    generation: String,
    source_dir: String,
    source_digest: String,
    defaults_before: PiDefaults,
    defaults_after: PiDefaults,
    applied_at: String,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManagedRoute {
    pub(crate) generation: String,
    pub(crate) model: String,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug)]
pub(crate) struct PreparedLaunch {
    pub(crate) dir: PathBuf,
    pub(crate) route: Option<ManagedRoute>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TakeoverError {
    InvalidProfile,
    InvalidSource,
    SourceChanged,
    ProviderConflict,
    PreviewMissing,
    ActiveConflict,
    InvalidGeneration,
    OperationLocked,
}

impl TakeoverError {
    fn code(self) -> &'static str {
        match self {
            Self::InvalidProfile => "invalid_profile",
            Self::InvalidSource => "invalid_source",
            Self::SourceChanged => "source_changed",
            Self::ProviderConflict => "provider_conflict",
            Self::PreviewMissing => "preview_missing",
            Self::ActiveConflict => "active_conflict",
            Self::InvalidGeneration => "invalid_generation",
            Self::OperationLocked => "operation_locked",
        }
    }
}

impl std::fmt::Display for TakeoverError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.code())
    }
}

type TakeoverResult<T> = std::result::Result<T, TakeoverError>;

/// Read the active pointer and its generation for one managed profile.
#[tauri::command]
pub fn pi_takeover_status(profile_id: String) -> Result<PiTakeoverStatus, String> {
    status_at(&crate::config::get_app_config_dir(), &profile_id).map_err(|error| error.to_string())
}

/// Build and persist a preview without touching the source Pi directory.
#[tauri::command]
pub fn pi_takeover_preview(request: PiTakeoverPreviewRequest) -> Result<PiTakeoverPreview, String> {
    preview_at(&crate::config::get_app_config_dir(), request).map_err(|error| error.to_string())
}

/// Register one explicit user intent before any managed profile write.
#[tauri::command]
pub fn pi_takeover_register_intent(
    profile_id: String,
    preview_id: String,
    intent_key: String,
) -> Result<PiTakeoverIntent, String> {
    register_intent_at(
        &crate::config::get_app_config_dir(),
        &profile_id,
        &preview_id,
        &intent_key,
    )
}

/// Apply the preview bound to a registered intent. Retrying the same operation
/// reconciles the active pointer and never creates a second generation.
#[tauri::command]
pub fn pi_takeover_apply_operation(operation_id: String) -> Result<PiTakeoverStatus, String> {
    apply_operation_at(&crate::config::get_app_config_dir(), &operation_id)
}

/// Remove the active pointer while retaining every generation.
#[tauri::command]
pub fn pi_takeover_restore(profile_id: String) -> Result<PiTakeoverStatus, String> {
    restore_at(&crate::config::get_app_config_dir(), &profile_id).map_err(|error| error.to_string())
}

#[cfg(all(test, target_os = "windows"))]
pub(crate) fn preview_at_for_test(
    config_root: &Path,
    request: PiTakeoverPreviewRequest,
) -> Result<PiTakeoverPreview, String> {
    preview_at(config_root, request).map_err(|error| error.to_string())
}

#[cfg(all(test, target_os = "windows"))]
pub(crate) fn apply_at_for_test(
    config_root: &Path,
    profile_id: &str,
    preview_id: &str,
) -> Result<PiTakeoverStatus, String> {
    apply_at(config_root, profile_id, preview_id).map_err(|error| error.to_string())
}

#[cfg(all(test, target_os = "windows"))]
pub(crate) fn restore_at_for_test(
    config_root: &Path,
    profile_id: &str,
) -> Result<PiTakeoverStatus, String> {
    restore_at(config_root, profile_id).map_err(|error| error.to_string())
}

fn status_at(config_root: &Path, profile_id: &str) -> TakeoverResult<PiTakeoverStatus> {
    let root = profile_root(config_root, profile_id)?;
    status_for_root(&root, profile_id)
}

fn preview_at(
    config_root: &Path,
    request: PiTakeoverPreviewRequest,
) -> TakeoverResult<PiTakeoverPreview> {
    let root = profile_root(config_root, &request.profile_id)?;
    let source_dir = resolve_source_dir(request.source_dir)?;
    let base_url = normalize_base_url(
        request
            .base_url
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
    )?;
    let model_id = normalize_model_id(
        request
            .model_id
            .unwrap_or_else(|| DEFAULT_MODEL_ID.to_string()),
    )?;
    let provider_after = provider_node(&base_url, &model_id);

    let _guard = takeover_lock();
    let active_generation = read_active(&root)?.map(|record| record.generation);
    let snapshot = SourceSnapshot::read(&source_dir, false)?;
    let source_root_digest = snapshot.identity_digest.clone();
    let source_digest = snapshot.digest();
    let source_models = snapshot.document(snapshot.models.as_deref())?;
    let source_settings = snapshot.document(snapshot.settings.as_deref())?;

    let defaults_before = defaults_from_settings(&source_settings)?;
    let provider_before = source_provider(&source_models)?;
    let mut warnings = Vec::new();
    if let Some(existing) = provider_before.as_ref() {
        if existing != &provider_after {
            warnings.push("existing_provider_differs".to_string());
        }
    }

    let mut candidate_models = source_models;
    providers_mut(&mut candidate_models)?.insert(PROVIDER_KEY.to_string(), provider_after.clone());
    let candidate_settings = settings_with_defaults(source_settings, &model_id)?;

    let defaults_after = PiDefaults {
        provider: Some(PROVIDER_KEY.to_string()),
        model: Some(model_id.clone()),
    };
    let preview_id = compute_preview_id(
        &source_digest,
        &source_root_digest,
        active_generation.as_deref(),
        &base_url,
        &model_id,
    );
    let preview_dir = root.join("previews").join(&preview_id);
    let models_bytes = json_bytes(&candidate_models)?;
    let settings_bytes = json_bytes(&candidate_settings)?;
    let manifest = PreviewManifest {
        schema_version: PREVIEW_SCHEMA_VERSION,
        preview_id: preview_id.clone(),
        profile_id: request.profile_id.clone(),
        source_dir: source_dir.to_string_lossy().to_string(),
        source_digest: source_digest.clone(),
        source_root_digest,
        active_generation,
        base_url: base_url.clone(),
        model_id: model_id.clone(),
        defaults_before: defaults_before.clone(),
        defaults_after: defaults_after.clone(),
        provider_before: provider_before.clone(),
        provider_after: provider_after.clone(),
        warnings: warnings.clone(),
    };

    fs::create_dir_all(&preview_dir).map_err(|_| TakeoverError::PreviewMissing)?;
    atomic_write_private(&preview_dir.join("models.json"), &models_bytes)
        .map_err(|_| TakeoverError::PreviewMissing)?;
    atomic_write_private(&preview_dir.join("settings.json"), &settings_bytes)
        .map_err(|_| TakeoverError::PreviewMissing)?;
    atomic_write_private(&preview_dir.join("preview.json"), &json_bytes(&manifest)?)
        .map_err(|_| TakeoverError::PreviewMissing)?;

    Ok(PiTakeoverPreview {
        preview_id,
        profile_id: request.profile_id,
        source_dir: source_dir.to_string_lossy().to_string(),
        source_digest,
        defaults_before,
        defaults_after,
        provider_before,
        provider_after,
        warnings,
        verified: false,
    })
}

fn read_preview_manifest(
    root: &Path,
    profile_id: &str,
    preview_id: &str,
) -> TakeoverResult<PreviewManifest> {
    if !is_lower_hex_64(preview_id) {
        return Err(TakeoverError::PreviewMissing);
    }
    let preview_dir = root.join("previews").join(preview_id);
    let manifest_bytes =
        fs::read(preview_dir.join("preview.json")).map_err(|_| TakeoverError::PreviewMissing)?;
    let manifest: PreviewManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|_| TakeoverError::PreviewMissing)?;
    if manifest.schema_version != PREVIEW_SCHEMA_VERSION
        || manifest.preview_id != preview_id
        || manifest.profile_id != profile_id
        || compute_preview_id(
            &manifest.source_digest,
            &manifest.source_root_digest,
            manifest.active_generation.as_deref(),
            &manifest.base_url,
            &manifest.model_id,
        ) != preview_id
    {
        return Err(TakeoverError::PreviewMissing);
    }
    Ok(manifest)
}

fn register_intent_at(
    config_root: &Path,
    profile_id: &str,
    preview_id: &str,
    intent_key: &str,
) -> Result<PiTakeoverIntent, String> {
    let root = profile_root(config_root, profile_id).map_err(|error| error.to_string())?;
    let _guard = takeover_lock();
    let manifest =
        read_preview_manifest(&root, profile_id, preview_id).map_err(|error| error.to_string())?;
    if let Some(existing) = crate::operation_identity::find_intent(
        config_root,
        intent_key,
        crate::operation_identity::KIND_PI_TAKEOVER_APPLY,
        profile_id,
        preview_id,
    )
    .map_err(|error| error.code().to_string())?
    {
        return Ok(PiTakeoverIntent {
            operation_id: existing.operation_id,
        });
    }
    let active_generation = read_active(&root)
        .map_err(|error| error.to_string())?
        .map(|record| record.generation);
    if active_generation != manifest.active_generation {
        return Err(TakeoverError::ActiveConflict.to_string());
    }
    crate::operation_identity::register_intent(
        config_root,
        intent_key,
        crate::operation_identity::KIND_PI_TAKEOVER_APPLY,
        profile_id,
        preview_id,
    )
    .map(|record| PiTakeoverIntent {
        operation_id: record.operation_id,
    })
    .map_err(|error| error.code().to_string())
}

#[cfg(test)]
fn apply_at(
    config_root: &Path,
    profile_id: &str,
    preview_id: &str,
) -> TakeoverResult<PiTakeoverStatus> {
    apply_at_with_generation(config_root, profile_id, preview_id, &new_generation_id())
}

/// Same publish path as [`apply_at`] with a caller-supplied generation id so a
/// pre-existing generation directory can be exercised deterministically.
fn apply_at_with_generation(
    config_root: &Path,
    profile_id: &str,
    preview_id: &str,
    generation: &str,
) -> TakeoverResult<PiTakeoverStatus> {
    let root = profile_root(config_root, profile_id)?;
    let _guard = takeover_lock();
    let preview_dir = root.join("previews").join(preview_id);
    let manifest = read_preview_manifest(&root, profile_id, preview_id)?;

    let active_generation = read_active(&root)?.map(|record| record.generation);
    if active_generation != manifest.active_generation {
        return Err(TakeoverError::ActiveConflict);
    }

    let models_bytes =
        fs::read(preview_dir.join("models.json")).map_err(|_| TakeoverError::PreviewMissing)?;
    let settings_bytes =
        fs::read(preview_dir.join("settings.json")).map_err(|_| TakeoverError::PreviewMissing)?;

    let source_dir = PathBuf::from(&manifest.source_dir);
    let snapshot = SourceSnapshot::read(&source_dir, true)?;
    if snapshot.identity_digest != manifest.source_root_digest
        || snapshot.digest() != manifest.source_digest
    {
        return Err(TakeoverError::SourceChanged);
    }
    let source_models = snapshot.document(snapshot.models.as_deref())?;
    let source_settings = snapshot.document(snapshot.settings.as_deref())?;
    if source_provider(&source_models)? != manifest.provider_before
        || defaults_from_settings(&source_settings)? != manifest.defaults_before
    {
        return Err(TakeoverError::PreviewMissing);
    }
    if let Some(existing) = source_provider(&source_models)? {
        if existing != manifest.provider_after {
            return Err(TakeoverError::ProviderConflict);
        }
    }

    let candidate_models: Value =
        serde_json::from_slice(&models_bytes).map_err(|_| TakeoverError::PreviewMissing)?;
    let candidate_settings: Value =
        serde_json::from_slice(&settings_bytes).map_err(|_| TakeoverError::PreviewMissing)?;
    if candidate_models.as_object().is_none() || candidate_settings.as_object().is_none() {
        return Err(TakeoverError::PreviewMissing);
    }
    let candidate_provider = source_provider(&candidate_models)?;
    if candidate_provider.as_ref().is_none_or(|provider| {
        provider != &manifest.provider_after || !provider_is_gateway_pinned(provider)
    }) || defaults_from_settings(&candidate_settings)? != manifest.defaults_after
    {
        return Err(TakeoverError::PreviewMissing);
    }

    let applied_at = chrono::Utc::now().to_rfc3339();
    let record = TakeoverRecord {
        schema_version: SCHEMA_VERSION,
        generation: generation.to_string(),
        source_dir: manifest.source_dir.clone(),
        source_digest: manifest.source_digest.clone(),
        defaults_before: manifest.defaults_before.clone(),
        defaults_after: manifest.defaults_after.clone(),
        applied_at,
    };
    let generation_dir = root.join("generations").join(generation);
    fs::create_dir_all(root.join("generations")).map_err(|_| TakeoverError::InvalidGeneration)?;
    if generation_dir.exists() {
        return Err(TakeoverError::InvalidGeneration);
    }
    fs::create_dir(&generation_dir).map_err(|_| TakeoverError::InvalidGeneration)?;

    let written = (|| -> TakeoverResult<()> {
        atomic_write_private(&generation_dir.join("models.json"), &models_bytes)
            .map_err(|_| TakeoverError::InvalidGeneration)?;
        atomic_write_private(&generation_dir.join("settings.json"), &settings_bytes)
            .map_err(|_| TakeoverError::InvalidGeneration)?;
        atomic_write_private(
            &generation_dir.join("generation.json"),
            &json_bytes(&record)?,
        )
        .map_err(|_| TakeoverError::InvalidGeneration)?;
        atomic_write_private(&root.join("active.json"), &json_bytes(&record)?)
            .map_err(|_| TakeoverError::ActiveConflict)?;
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_dir_all(&generation_dir);
        return Err(error);
    }
    drop(snapshot);

    status_for_root(&root, profile_id)
}

fn operation_generation(operation_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-pi-takeover-operation-v1");
    hasher.update((operation_id.len() as u64).to_le_bytes());
    hasher.update(operation_id.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn apply_operation_at(config_root: &Path, operation_id: &str) -> Result<PiTakeoverStatus, String> {
    let record = crate::operation_identity::load_operation(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    if record.kind != crate::operation_identity::KIND_PI_TAKEOVER_APPLY {
        return Err("operation_conflict".to_string());
    }
    if matches!(
        record.state,
        crate::operation_identity::OperationState::Registered
            | crate::operation_identity::OperationState::Submitted
            | crate::operation_identity::OperationState::OutcomeUnknown
    ) && crate::operation_identity::has_live_operation(
        config_root,
        crate::operation_identity::KIND_PI_TAKEOVER_APPLY,
        &record.subject,
        operation_id,
    )
    .map_err(|error| error.code().to_string())?
    {
        return Err("operation_locked".to_string());
    }
    let root = profile_root(config_root, &record.subject).map_err(|error| error.to_string())?;
    let target_generation = operation_generation(operation_id);
    let active_generation = read_active(&root)
        .map_err(|error| error.to_string())?
        .map(|active| active.generation);

    if record.state == crate::operation_identity::OperationState::Applied {
        if active_generation.as_deref() == Some(target_generation.as_str()) {
            return status_for_root(&root, &record.subject).map_err(|error| error.to_string());
        }
        return Err("operation_conflict".to_string());
    }
    if record.state == crate::operation_identity::OperationState::Rejected {
        return Err("operation_conflict".to_string());
    }
    if active_generation.as_deref() == Some(target_generation.as_str()) {
        match status_for_root(&root, &record.subject) {
            Ok(status) if status.state == PiTakeoverState::Active && status.saved => {
                if crate::operation_identity::mark_applied(
                    config_root,
                    operation_id,
                    &target_generation,
                )
                .is_err()
                {
                    return Err("operation_outcome_unknown".to_string());
                }
                return Ok(status);
            }
            _ => {
                let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                return Err("operation_outcome_unknown".to_string());
            }
        }
    }

    let generation_dir = root.join("generations").join(&target_generation);
    if generation_dir.exists() {
        fs::remove_dir_all(&generation_dir).map_err(|_| "operation_outcome_unknown".to_string())?;
    }
    crate::operation_identity::mark_submitted(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;

    match apply_at_with_generation(
        config_root,
        &record.subject,
        &record.input_digest,
        &target_generation,
    ) {
        Ok(status)
            if status.active_generation.as_deref() == Some(target_generation.as_str())
                && status.state == PiTakeoverState::Active
                && status.saved =>
        {
            if crate::operation_identity::mark_applied(
                config_root,
                operation_id,
                &target_generation,
            )
            .is_err()
            {
                return Err("operation_outcome_unknown".to_string());
            }
            Ok(status)
        }
        Ok(_) => {
            let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
            Err("operation_outcome_unknown".to_string())
        }
        Err(error) => match read_active(&root) {
            Ok(Some(active)) if active.generation == target_generation => {
                match status_for_root(&root, &record.subject) {
                    Ok(status) if status.state == PiTakeoverState::Active && status.saved => {
                        if crate::operation_identity::mark_applied(
                            config_root,
                            operation_id,
                            &target_generation,
                        )
                        .is_err()
                        {
                            return Err("operation_outcome_unknown".to_string());
                        }
                        Ok(status)
                    }
                    Ok(_) => {
                        let _ = crate::operation_identity::mark_outcome_unknown(
                            config_root,
                            operation_id,
                        );
                        Err("operation_outcome_unknown".to_string())
                    }
                    Err(_) => {
                        let _ = crate::operation_identity::mark_outcome_unknown(
                            config_root,
                            operation_id,
                        );
                        Err("operation_outcome_unknown".to_string())
                    }
                }
            }
            Ok(_) => {
                let _ = fs::remove_dir_all(&generation_dir);
                match crate::operation_identity::mark_rejected(config_root, operation_id) {
                    Ok(_) => Err(error.to_string()),
                    Err(_) => Err("operation_outcome_unknown".to_string()),
                }
            }
            Err(_) => {
                let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                Err("operation_outcome_unknown".to_string())
            }
        },
    }
}

/// Materialize the active generation into a fresh Pi agent directory.
///
/// Pi is started with this directory as `PI_CODING_AGENT_DIR`, so it never
/// reads or writes the user's real `~/.pi/agent`. An empty directory is used
/// when no managed profile is active. The directory is intentionally separate
/// from the immutable generation: Pi may write sessions and logs into it.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn prepare_launch(
    config_root: &Path,
    profile_id: &str,
    launch_id: &str,
) -> Result<PreparedLaunch, &'static str> {
    prepare_launch_at(config_root, profile_id, launch_id).map_err(TakeoverError::code)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn prepare_launch_at(
    config_root: &Path,
    profile_id: &str,
    launch_id: &str,
) -> TakeoverResult<PreparedLaunch> {
    let root = profile_root(config_root, profile_id)?;
    if !is_safe_component(launch_id, 64) {
        return Err(TakeoverError::InvalidGeneration);
    }

    let _guard = takeover_lock();
    let record = read_active(&root)?;
    let documents = record
        .as_ref()
        .map(|record| generation_documents(&root, record))
        .transpose()?;
    let route = match record.as_ref() {
        None => None,
        Some(record) => {
            if record.defaults_after.provider.as_deref() != Some(PROVIDER_KEY) {
                return Err(TakeoverError::InvalidGeneration);
            }
            let model = record
                .defaults_after
                .model
                .clone()
                .ok_or(TakeoverError::InvalidGeneration)?;
            Some(ManagedRoute {
                generation: record.generation.clone(),
                model,
            })
        }
    };
    let launches = root.join("launches");
    fs::create_dir_all(&launches).map_err(|_| TakeoverError::InvalidGeneration)?;
    let launch_dir = launches.join(launch_id);
    if launch_dir.exists() {
        return Err(TakeoverError::InvalidGeneration);
    }
    fs::create_dir(&launch_dir).map_err(|_| TakeoverError::InvalidGeneration)?;

    let written = (|| -> TakeoverResult<()> {
        if let Some((models, settings)) = documents {
            let mut settings = parse_document(Some(&settings))?;
            disable_pi_retries(&mut settings)?;
            let settings = json_bytes(&settings)?;
            atomic_write_private(&launch_dir.join("models.json"), &models)
                .map_err(|_| TakeoverError::InvalidGeneration)?;
            atomic_write_private(&launch_dir.join("settings.json"), &settings)
                .map_err(|_| TakeoverError::InvalidGeneration)?;
        }
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_dir_all(&launch_dir);
        return Err(error);
    }
    Ok(PreparedLaunch {
        dir: launch_dir,
        route,
    })
}

fn restore_at(config_root: &Path, profile_id: &str) -> TakeoverResult<PiTakeoverStatus> {
    let root = profile_root(config_root, profile_id)?;
    let _guard = takeover_lock();
    match crate::operation_identity::has_live_operation(
        config_root,
        crate::operation_identity::KIND_PI_TAKEOVER_APPLY,
        profile_id,
        "",
    ) {
        Ok(true) => return Err(TakeoverError::OperationLocked),
        Ok(false) => {}
        Err(_) => return Err(TakeoverError::ActiveConflict),
    }
    match fs::remove_file(root.join("active.json")) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(TakeoverError::ActiveConflict),
    }
    status_for_root(&root, profile_id)
}

fn status_for_root(root: &Path, profile_id: &str) -> TakeoverResult<PiTakeoverStatus> {
    let record = match read_active(root) {
        Ok(Some(record)) => record,
        Ok(None) => return Ok(empty_status(profile_id)),
        Err(error) => return Ok(conflict_status(profile_id, None, error.code())),
    };

    let mut status = PiTakeoverStatus {
        profile_id: profile_id.to_string(),
        state: PiTakeoverState::Conflict,
        active_generation: Some(record.generation.clone()),
        source_dir: Some(record.source_dir.clone()),
        source_digest: Some(record.source_digest.clone()),
        defaults_before: Some(record.defaults_before.clone()),
        defaults_after: Some(record.defaults_after.clone()),
        saved: false,
        verified: false,
        reason: None,
    };
    match validate_generation(root, &record) {
        Ok(()) => {
            status.state = PiTakeoverState::Active;
            status.saved = true;
        }
        Err(error) => status.reason = Some(error.code().to_string()),
    }
    Ok(status)
}

fn empty_status(profile_id: &str) -> PiTakeoverStatus {
    PiTakeoverStatus {
        profile_id: profile_id.to_string(),
        state: PiTakeoverState::None,
        active_generation: None,
        source_dir: None,
        source_digest: None,
        defaults_before: None,
        defaults_after: None,
        saved: false,
        verified: false,
        reason: None,
    }
}

fn conflict_status(profile_id: &str, generation: Option<&str>, reason: &str) -> PiTakeoverStatus {
    PiTakeoverStatus {
        profile_id: profile_id.to_string(),
        state: PiTakeoverState::Conflict,
        active_generation: generation.map(str::to_string),
        source_dir: None,
        source_digest: None,
        defaults_before: None,
        defaults_after: None,
        saved: false,
        verified: false,
        reason: Some(reason.to_string()),
    }
}

fn read_active(root: &Path) -> TakeoverResult<Option<TakeoverRecord>> {
    let bytes = match fs::read(root.join("active.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(TakeoverError::ActiveConflict),
    };
    let record: TakeoverRecord =
        serde_json::from_slice(&bytes).map_err(|_| TakeoverError::ActiveConflict)?;
    if record.schema_version != SCHEMA_VERSION {
        return Err(TakeoverError::ActiveConflict);
    }
    Ok(Some(record))
}

fn generation_documents(
    root: &Path,
    record: &TakeoverRecord,
) -> TakeoverResult<(Vec<u8>, Vec<u8>)> {
    if !is_safe_component(&record.generation, 128) {
        return Err(TakeoverError::InvalidGeneration);
    }
    let generation_dir = root.join("generations").join(&record.generation);
    if !generation_dir.is_dir() {
        return Err(TakeoverError::InvalidGeneration);
    }
    let generation_bytes = fs::read(generation_dir.join("generation.json"))
        .map_err(|_| TakeoverError::InvalidGeneration)?;
    let generation: TakeoverRecord =
        serde_json::from_slice(&generation_bytes).map_err(|_| TakeoverError::InvalidGeneration)?;
    if generation.schema_version != SCHEMA_VERSION
        || generation.generation != record.generation
        || generation.source_dir != record.source_dir
        || generation.source_digest != record.source_digest
        || generation.defaults_before != record.defaults_before
        || generation.defaults_after != record.defaults_after
        || generation.applied_at != record.applied_at
    {
        return Err(TakeoverError::InvalidGeneration);
    }
    let mut documents = Vec::with_capacity(2);
    for name in ["models.json", "settings.json"] {
        let path = generation_dir.join(name);
        let metadata = fs::metadata(&path).map_err(|_| TakeoverError::InvalidGeneration)?;
        if !metadata.is_file() || metadata.len() > MAX_SOURCE_FILE_BYTES {
            return Err(TakeoverError::InvalidGeneration);
        }
        let bytes = fs::read(&path).map_err(|_| TakeoverError::InvalidGeneration)?;
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|_| TakeoverError::InvalidGeneration)?;
        if value.as_object().is_none() {
            return Err(TakeoverError::InvalidGeneration);
        }
        if name == "models.json" {
            validate_gateway_document(&value)?;
        }
        documents.push(bytes);
    }
    let settings = documents.pop().ok_or(TakeoverError::InvalidGeneration)?;
    let models = documents.pop().ok_or(TakeoverError::InvalidGeneration)?;
    Ok((models, settings))
}

fn validate_generation(root: &Path, record: &TakeoverRecord) -> TakeoverResult<()> {
    generation_documents(root, record).map(|_| ())
}

fn profile_root(config_root: &Path, profile_id: &str) -> TakeoverResult<PathBuf> {
    if !is_safe_component(profile_id, 64) {
        return Err(TakeoverError::InvalidProfile);
    }
    Ok(config_root.join("pi-profiles").join(profile_id))
}

fn normalize_base_url(value: String) -> TakeoverResult<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 2048 {
        return Err(TakeoverError::InvalidSource);
    }
    let parsed = url::Url::parse(value).map_err(|_| TakeoverError::InvalidSource)?;
    if parsed.scheme() != "http"
        || parsed.host_str() != Some("127.0.0.1")
        || parsed.port_or_known_default() != Some(43921)
        || parsed.path() != "/v1"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(DEFAULT_BASE_URL.to_string())
}

fn normalize_model_id(value: String) -> TakeoverResult<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 256
        || value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(value.to_string())
}

fn is_safe_component(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn is_lower_hex_64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn resolve_source_dir(requested: Option<String>) -> TakeoverResult<PathBuf> {
    let path = match requested {
        Some(value) => PathBuf::from(value),
        None => crate::pi_config::get_pi_agent_dir().map_err(|_| TakeoverError::InvalidSource)?,
    };
    if !path.is_absolute() || !path.is_dir() {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(path)
}

fn takeover_lock() -> MutexGuard<'static, ()> {
    TAKEOVER_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

struct SourceSnapshot {
    models: Option<Vec<u8>>,
    settings: Option<Vec<u8>>,
    identity_digest: String,
    _handles: Vec<File>,
}

impl SourceSnapshot {
    fn read(source_dir: &Path, require_stable_inputs: bool) -> TakeoverResult<Self> {
        if !source_dir.is_absolute() || !source_dir.is_dir() {
            return Err(TakeoverError::InvalidSource);
        }
        #[cfg(windows)]
        {
            let guarded = source_guard::read(source_dir, require_stable_inputs)?;
            Ok(Self {
                models: guarded.models,
                settings: guarded.settings,
                identity_digest: guarded.identity_digest,
                _handles: guarded.handles,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = require_stable_inputs;
            Ok(Self {
                models: read_source_file(&source_dir.join("models.json"))?,
                settings: read_source_file(&source_dir.join("settings.json"))?,
                identity_digest: source_root_digest(source_dir)?,
                _handles: Vec::new(),
            })
        }
    }

    fn digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"clasho-pi-takeover-source-v1");
        for (name, bytes) in [
            ("models.json", self.models.as_deref()),
            ("settings.json", self.settings.as_deref()),
        ] {
            hasher.update(name.as_bytes());
            hasher.update([0u8]);
            match bytes {
                Some(bytes) => {
                    hasher.update([1u8]);
                    hasher.update((bytes.len() as u64).to_le_bytes());
                    hasher.update(bytes);
                }
                None => hasher.update([0u8]),
            }
        }
        format!("{:x}", hasher.finalize())
    }

    fn document(&self, bytes: Option<&[u8]>) -> TakeoverResult<Value> {
        parse_document(bytes)
    }
}

#[cfg(not(windows))]
fn read_source_file(path: &Path) -> TakeoverResult<Option<Vec<u8>>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(TakeoverError::InvalidSource),
    };
    if !metadata.is_file() || metadata.len() > MAX_SOURCE_FILE_BYTES {
        return Err(TakeoverError::InvalidSource);
    }
    let file = File::open(path).map_err(|_| TakeoverError::InvalidSource)?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_SOURCE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| TakeoverError::InvalidSource)?;
    if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(Some(bytes))
}

fn parse_document(bytes: Option<&[u8]>) -> TakeoverResult<Value> {
    let Some(bytes) = bytes else {
        return Ok(Value::Object(Map::new()));
    };
    let source = std::str::from_utf8(bytes).map_err(|_| TakeoverError::InvalidSource)?;
    let value: Value = json5::from_str(source).map_err(|_| TakeoverError::InvalidSource)?;
    if !value.is_object() {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(value)
}

fn provider_node(base_url: &str, model_id: &str) -> Value {
    json!({
        "name": PROVIDER_NAME,
        "baseUrl": base_url,
        "api": "openai-completions",
        "apiKey": "$CLASHO_CALLER_KEY",
        "authHeader": true,
        "models": [{
            "id": model_id,
            "name": PROVIDER_NAME,
            "contextWindow": 16384,
            "maxTokens": 2048,
        }],
    })
}

fn providers_mut(document: &mut Value) -> TakeoverResult<&mut Map<String, Value>> {
    let root = document
        .as_object_mut()
        .ok_or(TakeoverError::InvalidSource)?;
    let providers = root
        .entry("providers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    providers
        .as_object_mut()
        .ok_or(TakeoverError::InvalidSource)
}

fn source_provider(document: &Value) -> TakeoverResult<Option<Value>> {
    let root = document.as_object().ok_or(TakeoverError::InvalidSource)?;
    match root.get("providers") {
        None => Ok(None),
        Some(Value::Object(providers)) => Ok(providers.get(PROVIDER_KEY).cloned()),
        Some(_) => Err(TakeoverError::InvalidSource),
    }
}

fn validate_gateway_document(document: &Value) -> TakeoverResult<()> {
    let provider = source_provider(document)?.ok_or(TakeoverError::InvalidGeneration)?;
    if !provider_is_gateway_pinned(&provider) {
        return Err(TakeoverError::InvalidGeneration);
    }
    Ok(())
}

fn provider_is_gateway_pinned(provider: &Value) -> bool {
    provider.get("baseUrl").and_then(Value::as_str) == Some(DEFAULT_BASE_URL)
        && provider.get("apiKey").and_then(Value::as_str) == Some("$CLASHO_CALLER_KEY")
        && provider.get("authHeader").and_then(Value::as_bool) == Some(true)
}

fn defaults_from_settings(document: &Value) -> TakeoverResult<PiDefaults> {
    let root = document.as_object().ok_or(TakeoverError::InvalidSource)?;
    Ok(PiDefaults {
        provider: optional_string(root, "defaultProvider")?,
        model: optional_string(root, "defaultModel")?,
    })
}

fn optional_string(root: &Map<String, Value>, key: &str) -> TakeoverResult<Option<String>> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(TakeoverError::InvalidSource),
    }
}

fn settings_with_defaults(mut settings: Value, model_id: &str) -> TakeoverResult<Value> {
    let root = settings
        .as_object_mut()
        .ok_or(TakeoverError::InvalidSource)?;
    root.insert(
        "defaultProvider".to_string(),
        Value::String(PROVIDER_KEY.to_string()),
    );
    root.insert(
        "defaultModel".to_string(),
        Value::String(model_id.to_string()),
    );
    Ok(settings)
}

/// Keep a launched Pi session from replaying a user intent after the gateway
/// has forwarded it or when the upstream outcome is unknown. This is applied
/// only to the fresh launch copy; the source snapshot and managed generation
/// retain the user's retry preferences for inspection and restoration.
fn disable_pi_retries(settings: &mut Value) -> TakeoverResult<()> {
    let root = settings
        .as_object_mut()
        .ok_or(TakeoverError::InvalidGeneration)?;
    let retry = root.entry("retry".to_string()).or_insert_with(|| json!({}));
    if !retry.is_object() {
        *retry = json!({});
    }
    let retry = retry
        .as_object_mut()
        .ok_or(TakeoverError::InvalidGeneration)?;
    retry.insert("enabled".to_string(), Value::Bool(false));
    retry.insert("maxRetries".to_string(), Value::from(0));
    let provider = retry
        .entry("provider".to_string())
        .or_insert_with(|| json!({}));
    if !provider.is_object() {
        *provider = json!({});
    }
    provider
        .as_object_mut()
        .ok_or(TakeoverError::InvalidGeneration)?
        .insert("maxRetries".to_string(), Value::from(0));
    Ok(())
}

#[cfg(not(windows))]
fn source_root_digest(path: &Path) -> TakeoverResult<String> {
    let canonical = path
        .canonicalize()
        .map_err(|_| TakeoverError::InvalidSource)?;
    if !canonical.is_dir() {
        return Err(TakeoverError::InvalidSource);
    }
    let root = canonical.to_string_lossy();
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-pi-source-root-v1");
    hasher.update((root.len() as u64).to_le_bytes());
    hasher.update(root.as_bytes());
    Ok(format!("{:x}", hasher.finalize()))
}

fn compute_preview_id(
    source_digest: &str,
    source_root_digest: &str,
    active_generation: Option<&str>,
    base_url: &str,
    model_id: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-pi-takeover-preview-v3");
    for value in [source_digest, source_root_digest, base_url, model_id] {
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
    }
    match active_generation {
        Some(generation) => {
            hasher.update(b"\x01");
            hasher.update((generation.len() as u64).to_le_bytes());
            hasher.update(generation.as_bytes());
        }
        None => hasher.update(b"\x00"),
    }
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
fn new_generation_id() -> String {
    format!(
        "{}-{}",
        chrono::Utc::now().timestamp_millis(),
        uuid::Uuid::new_v4().simple()
    )
}

fn json_bytes<T: Serialize>(value: &T) -> TakeoverResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|_| TakeoverError::InvalidSource)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use tempfile::{tempdir, TempDir};

    const MODELS_JSON5: &str = r#"{
        // Existing providers and unknown top-level fields must survive.
        providers: {
            existing: {
                name: "Existing",
                baseUrl: "https://example.test/v1",
                api: "openai-completions",
            },
        },
        customTopLevel: { keep: true },
    }"#;

    const SETTINGS_JSON5: &str = r#"{
        defaultProvider: 'existing',
        defaultModel: 'existing-model',
        sessionDir: '~/pi/sessions',
        extra: { keep: 1 },
    }"#;

    fn setup() -> (TempDir, TempDir) {
        let config = tempdir().expect("temp app config");
        let source = tempdir().expect("temp pi source");
        fs::write(source.path().join("models.json"), MODELS_JSON5).expect("write models");
        fs::write(source.path().join("settings.json"), SETTINGS_JSON5).expect("write settings");
        (config, source)
    }

    fn request(source: &Path) -> PiTakeoverPreviewRequest {
        PiTakeoverPreviewRequest {
            profile_id: "profile-1".to_string(),
            source_dir: Some(source.to_string_lossy().to_string()),
            base_url: None,
            model_id: None,
        }
    }

    fn profile_root_for(config: &Path) -> PathBuf {
        config.join("pi-profiles").join("profile-1")
    }

    fn source_bytes(source: &Path) -> (Vec<u8>, Vec<u8>) {
        (
            fs::read(source.join("models.json")).expect("read models"),
            fs::read(source.join("settings.json")).expect("read settings"),
        )
    }

    fn apply_preview(config: &Path, source: &Path) -> PiTakeoverPreview {
        let preview = preview_at(config, request(source)).expect("preview");
        apply_at(config, "profile-1", &preview.preview_id).expect("apply");
        preview
    }

    #[test]
    fn preview_leaves_source_untouched_and_never_creates_auth_json() {
        let (config, source) = setup();
        let before = source_bytes(source.path());

        let preview = preview_at(config.path(), request(source.path())).expect("preview");

        assert_eq!(source_bytes(source.path()), before);
        assert!(!source.path().join("auth.json").exists());
        assert!(!preview.verified);
        assert_eq!(
            preview.defaults_before.provider.as_deref(),
            Some("existing")
        );
        assert_eq!(
            preview.defaults_after.provider.as_deref(),
            Some(PROVIDER_KEY)
        );
        assert_eq!(
            preview.defaults_after.model.as_deref(),
            Some(DEFAULT_MODEL_ID)
        );
        assert_eq!(preview.provider_after["name"].as_str(), Some(PROVIDER_NAME));
        assert_eq!(
            preview.provider_after["baseUrl"].as_str(),
            Some(DEFAULT_BASE_URL)
        );
        assert_eq!(
            preview.provider_after["api"].as_str(),
            Some("openai-completions")
        );
        assert_eq!(
            preview.provider_after["apiKey"].as_str(),
            Some("$CLASHO_CALLER_KEY")
        );
        assert_eq!(preview.provider_after["authHeader"].as_bool(), Some(true));
        assert_eq!(
            preview.provider_after["models"][0]["id"].as_str(),
            Some(DEFAULT_MODEL_ID)
        );

        let preview_dir = profile_root_for(config.path())
            .join("previews")
            .join(&preview.preview_id);
        let candidate_models: Value = serde_json::from_slice(
            &fs::read(preview_dir.join("models.json")).expect("read candidate models"),
        )
        .expect("parse candidate models");
        assert_eq!(
            candidate_models["providers"]["existing"]["name"].as_str(),
            Some("Existing")
        );
        assert_eq!(
            candidate_models["customTopLevel"]["keep"].as_bool(),
            Some(true)
        );
        assert_eq!(
            candidate_models["providers"][PROVIDER_KEY]["name"].as_str(),
            Some(PROVIDER_NAME)
        );

        let candidate_settings: Value = serde_json::from_slice(
            &fs::read(preview_dir.join("settings.json")).expect("read candidate settings"),
        )
        .expect("parse candidate settings");
        assert_eq!(
            candidate_settings["sessionDir"].as_str(),
            Some("~/pi/sessions")
        );
        assert_eq!(candidate_settings["extra"]["keep"].as_u64(), Some(1));
        assert_eq!(
            candidate_settings["defaultProvider"].as_str(),
            Some(PROVIDER_KEY)
        );
        assert_eq!(
            candidate_settings["defaultModel"].as_str(),
            Some(DEFAULT_MODEL_ID)
        );
    }

    #[test]
    fn apply_writes_managed_profile_and_status_is_saved_but_unverified() {
        let (config, source) = setup();
        let before = source_bytes(source.path());
        let source_dir = source.path().to_string_lossy().to_string();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");

        let status =
            apply_at(config.path(), "profile-1", &preview.preview_id).expect("apply succeeds");

        assert_eq!(status.state, PiTakeoverState::Active);
        assert!(status.saved);
        assert!(!status.verified);
        assert_eq!(status.source_dir.as_deref(), Some(source_dir.as_str()));
        assert_eq!(
            status
                .defaults_before
                .as_ref()
                .and_then(|value| value.provider.as_deref()),
            Some("existing")
        );
        assert_eq!(
            status
                .defaults_after
                .as_ref()
                .and_then(|value| value.provider.as_deref()),
            Some(PROVIDER_KEY)
        );

        let root = profile_root_for(config.path());
        let generation = status.active_generation.clone().expect("active generation");
        let active: Value = serde_json::from_slice(
            &fs::read(root.join("active.json")).expect("read active pointer"),
        )
        .expect("parse active pointer");
        assert_eq!(active["generation"].as_str(), Some(generation.as_str()));
        assert_eq!(
            active["schemaVersion"].as_u64(),
            Some(SCHEMA_VERSION as u64)
        );
        assert_eq!(active["sourceDir"].as_str(), Some(source_dir.as_str()));
        assert_eq!(
            active["defaultsAfter"]["provider"].as_str(),
            Some(PROVIDER_KEY)
        );
        assert_eq!(
            active["defaultsAfter"]["model"].as_str(),
            Some(DEFAULT_MODEL_ID)
        );

        let generation_dir = root.join("generations").join(&generation);
        let models: Value = serde_json::from_slice(
            &fs::read(generation_dir.join("models.json")).expect("read generation models"),
        )
        .expect("parse generation models");
        assert_eq!(
            models["providers"][PROVIDER_KEY]["baseUrl"].as_str(),
            Some(DEFAULT_BASE_URL)
        );
        assert_eq!(
            models["providers"]["existing"]["name"].as_str(),
            Some("Existing")
        );
        let settings: Value = serde_json::from_slice(
            &fs::read(generation_dir.join("settings.json")).expect("read generation settings"),
        )
        .expect("parse generation settings");
        assert_eq!(settings["defaultProvider"].as_str(), Some(PROVIDER_KEY));
        assert_eq!(settings["defaultModel"].as_str(), Some(DEFAULT_MODEL_ID));

        assert_eq!(source_bytes(source.path()), before);
        assert!(!source.path().join("auth.json").exists());
        let mut source_entries: Vec<String> = fs::read_dir(source.path())
            .expect("read source dir")
            .map(|entry| {
                entry
                    .expect("source entry")
                    .file_name()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        source_entries.sort();
        assert_eq!(source_entries, vec!["models.json", "settings.json"]);
    }

    #[test]
    fn apply_rejects_a_source_changed_after_preview() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        fs::write(
            source.path().join("settings.json"),
            r#"{ defaultProvider: 'different' }"#,
        )
        .expect("change source");

        let error = apply_at(config.path(), "profile-1", &preview.preview_id)
            .expect_err("source change must reject apply");

        assert_eq!(error, TakeoverError::SourceChanged);
        assert!(!profile_root_for(config.path()).join("active.json").exists());
    }

    #[cfg(windows)]
    #[test]
    fn apply_rejects_identical_bytes_from_a_replaced_source_file() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let models = source.path().join("models.json");
        let original = fs::read(&models).expect("read models");
        let retired = config.path().join("retired-models.json");
        fs::rename(&models, &retired).expect("retire source file");
        fs::write(&models, &original).expect("replace with identical content");
        let current = SourceSnapshot::read(source.path(), false).expect("read replacement");
        assert_eq!(current.digest(), preview.source_digest);

        let error = apply_at(config.path(), "profile-1", &preview.preview_id)
            .expect_err("a replacement file object must invalidate the preview");

        assert_eq!(error, TakeoverError::SourceChanged);
        assert!(!profile_root_for(config.path()).join("active.json").exists());
    }

    #[cfg(windows)]
    #[test]
    fn source_snapshot_keeps_input_handles_locked_until_dropped() {
        let (config, source) = setup();
        let models = source.path().join("models.json");
        let snapshot = SourceSnapshot::read(source.path(), true).expect("stable source");
        assert!(fs::write(&models, b"replacement").is_err());
        assert!(fs::rename(&models, config.path().join("renamed-models.json")).is_err());

        drop(snapshot);

        fs::rename(&models, config.path().join("renamed-models.json"))
            .expect("source handle released after publication");
    }

    #[cfg(windows)]
    #[test]
    fn apply_rejects_a_replaced_source_directory_with_identical_contents() {
        let (config, source) = setup();
        let (models, settings) = source_bytes(source.path());
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let original = source.path().to_path_buf();
        let retired = config.path().join("retired-pi-source");
        fs::rename(&original, &retired).expect("retire source directory");
        fs::create_dir(&original).expect("replace source directory");
        fs::write(original.join("models.json"), models).expect("restore models bytes");
        fs::write(original.join("settings.json"), settings).expect("restore settings bytes");

        let error = apply_at(config.path(), "profile-1", &preview.preview_id)
            .expect_err("a replacement directory object must invalidate the preview");

        assert_eq!(error, TakeoverError::SourceChanged);
        assert!(!profile_root_for(config.path()).join("active.json").exists());
    }

    #[cfg(windows)]
    #[test]
    fn apply_fails_closed_when_a_source_file_was_absent_at_preview() {
        let config = tempdir().expect("app config");
        let source = tempdir().expect("Pi source");
        fs::write(source.path().join("settings.json"), SETTINGS_JSON5).expect("write settings");
        let preview = preview_at(config.path(), request(source.path())).expect("preview");

        let error = apply_at(config.path(), "profile-1", &preview.preview_id)
            .expect_err("an absent input cannot be held stable through publication");

        assert_eq!(error, TakeoverError::SourceChanged);
        assert!(!profile_root_for(config.path()).join("active.json").exists());
    }

    #[test]
    fn apply_rejects_a_preview_created_before_the_active_generation_changed() {
        let (config, source) = setup();
        let first = preview_at(config.path(), request(source.path())).expect("first preview");
        let mut second_request = request(source.path());
        second_request.model_id = Some("second-model".to_string());
        let second = preview_at(config.path(), second_request).expect("second preview");
        assert_ne!(first.preview_id, second.preview_id);

        apply_at(config.path(), "profile-1", &second.preview_id).expect("second apply");
        let generation = status_at(config.path(), "profile-1")
            .expect("status")
            .active_generation;

        let re_preview =
            preview_at(config.path(), request(source.path())).expect("re-preview after apply");
        assert_ne!(first.preview_id, re_preview.preview_id);

        let error = apply_at(config.path(), "profile-1", &first.preview_id)
            .expect_err("preview from before the active change must reject");

        assert_eq!(error, TakeoverError::ActiveConflict);
        assert_eq!(
            status_at(config.path(), "profile-1")
                .expect("status")
                .active_generation,
            generation
        );
    }

    #[test]
    fn concurrent_applies_publish_only_one_complete_generation() {
        let (config, source) = setup();
        let mut first_request = request(source.path());
        first_request.model_id = Some("first-model".to_string());
        let first = preview_at(config.path(), first_request).expect("first preview");
        let mut second_request = request(source.path());
        second_request.model_id = Some("second-model".to_string());
        let second = preview_at(config.path(), second_request).expect("second preview");
        assert_ne!(first.preview_id, second.preview_id);

        let start = Arc::new(Barrier::new(3));
        let config_root = config.path().to_path_buf();
        let first_start = Arc::clone(&start);
        let first_preview_id = first.preview_id.clone();
        let first_thread = std::thread::spawn(move || {
            first_start.wait();
            let result = apply_at(&config_root, "profile-1", &first_preview_id);
            ("first-model", result)
        });

        let config_root = config.path().to_path_buf();
        let second_start = Arc::clone(&start);
        let second_preview_id = second.preview_id.clone();
        let second_thread = std::thread::spawn(move || {
            second_start.wait();
            let result = apply_at(&config_root, "profile-1", &second_preview_id);
            ("second-model", result)
        });

        start.wait();
        let (first_model, first_result) = first_thread.join().expect("first apply thread");
        let (second_model, second_result) = second_thread.join().expect("second apply thread");
        let (winner_model, winner_status) = match (first_result, second_result) {
            (Ok(status), Err(TakeoverError::ActiveConflict)) => (first_model, status),
            (Err(TakeoverError::ActiveConflict), Ok(status)) => (second_model, status),
            (first, second) => panic!(
                "exactly one concurrent apply must succeed and the other must conflict; got {first:?} and {second:?}"
            ),
        };

        assert_eq!(winner_status.state, PiTakeoverState::Active);
        assert!(!winner_status.verified);
        let winner_generation = winner_status
            .active_generation
            .as_deref()
            .expect("published generation");
        let root = profile_root_for(config.path());
        let active: TakeoverRecord = serde_json::from_slice(
            &fs::read(root.join("active.json")).expect("read active pointer"),
        )
        .expect("parse active pointer");
        assert_eq!(active.generation, winner_generation);
        assert_eq!(active.defaults_after.model.as_deref(), Some(winner_model));

        let generations_root = root.join("generations");
        let mut generations: Vec<String> = fs::read_dir(&generations_root)
            .expect("read generations")
            .map(|entry| {
                entry
                    .expect("generation entry")
                    .file_name()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        generations.sort();
        assert_eq!(generations, vec![winner_generation.to_string()]);

        let generation_dir = generations_root.join(winner_generation);
        let generation_record: TakeoverRecord = serde_json::from_slice(
            &fs::read(generation_dir.join("generation.json")).expect("read generation record"),
        )
        .expect("parse generation record");
        assert_eq!(generation_record, active);
        let models: Value = serde_json::from_slice(
            &fs::read(generation_dir.join("models.json")).expect("read generation models"),
        )
        .expect("parse generation models");
        assert_eq!(
            models["providers"][PROVIDER_KEY]["models"][0]["id"].as_str(),
            Some(winner_model)
        );
        let settings: Value = serde_json::from_slice(
            &fs::read(generation_dir.join("settings.json")).expect("read generation settings"),
        )
        .expect("parse generation settings");
        assert_eq!(settings["defaultModel"].as_str(), Some(winner_model));
    }

    #[test]
    fn operation_apply_is_idempotent_and_reuses_the_intent_identity() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let intent_key = "intent-operation-0001";

        let first = register_intent_at(config.path(), "profile-1", &preview.preview_id, intent_key)
            .expect("register");
        let again = register_intent_at(config.path(), "profile-1", &preview.preview_id, intent_key)
            .expect("same intent");
        assert_eq!(first.operation_id, again.operation_id);

        let first_status =
            apply_operation_at(config.path(), &first.operation_id).expect("apply operation");
        let generation = first_status
            .active_generation
            .clone()
            .expect("active generation");
        let generations = profile_root_for(config.path()).join("generations");
        assert_eq!(
            fs::read_dir(&generations).expect("generations").count(),
            1,
            "one operation must create exactly one generation"
        );

        let retried =
            apply_operation_at(config.path(), &first.operation_id).expect("retry operation");
        assert_eq!(retried.active_generation, Some(generation));
        assert_eq!(
            fs::read_dir(&generations).expect("generations").count(),
            1,
            "retry must not create another generation"
        );
        assert_eq!(
            crate::operation_identity::load_operation(config.path(), &first.operation_id)
                .expect("operation")
                .state,
            crate::operation_identity::OperationState::Applied
        );
    }

    #[test]
    fn register_recovers_a_bound_intent_after_the_active_pointer_switch() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let intent_key = "intent-operation-0005";
        let registration =
            register_intent_at(config.path(), "profile-1", &preview.preview_id, intent_key)
                .expect("register");
        crate::operation_identity::mark_submitted(config.path(), &registration.operation_id)
            .expect("submit");
        let target = operation_generation(&registration.operation_id);
        apply_at_with_generation(config.path(), "profile-1", &preview.preview_id, &target)
            .expect("simulate active pointer switch before ledger update");

        let recovered =
            register_intent_at(config.path(), "profile-1", &preview.preview_id, intent_key)
                .expect("same intent must be recovered before active check");
        assert_eq!(recovered.operation_id, registration.operation_id);
        let status = apply_operation_at(config.path(), &recovered.operation_id)
            .expect("reconcile applied operation");
        assert_eq!(status.active_generation, Some(target));
        assert_eq!(
            crate::operation_identity::load_operation(config.path(), &recovered.operation_id)
                .expect("operation")
                .state,
            crate::operation_identity::OperationState::Applied
        );
    }

    #[test]
    fn operation_apply_does_not_mark_applied_when_published_generation_is_invalid() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let registration = register_intent_at(
            config.path(),
            "profile-1",
            &preview.preview_id,
            "intent-operation-0006",
        )
        .expect("register");
        crate::operation_identity::mark_submitted(config.path(), &registration.operation_id)
            .expect("submit");
        let target = operation_generation(&registration.operation_id);
        apply_at_with_generation(config.path(), "profile-1", &preview.preview_id, &target)
            .expect("simulate pointer switch before ledger update");
        fs::write(
            profile_root_for(config.path())
                .join("generations")
                .join(&target)
                .join("models.json"),
            b"not-json",
        )
        .expect("corrupt published generation");

        assert_eq!(
            apply_operation_at(config.path(), &registration.operation_id)
                .expect_err("an invalid published generation must not be marked applied"),
            "operation_outcome_unknown"
        );
        assert_eq!(
            crate::operation_identity::load_operation(config.path(), &registration.operation_id)
                .expect("operation")
                .state,
            crate::operation_identity::OperationState::OutcomeUnknown
        );
        assert_eq!(
            restore_at(config.path(), "profile-1")
                .expect_err("restore must stay blocked while the outcome is unknown"),
            TakeoverError::OperationLocked
        );
    }

    #[test]
    fn operation_register_rejects_a_reused_intent_with_another_preview() {
        let (config, source) = setup();
        let first = preview_at(config.path(), request(source.path())).expect("first preview");
        let mut second_request = request(source.path());
        second_request.model_id = Some("second-model".to_string());
        let second = preview_at(config.path(), second_request).expect("second preview");
        assert_ne!(first.preview_id, second.preview_id);
        let intent_key = "intent-operation-0002";

        register_intent_at(config.path(), "profile-1", &first.preview_id, intent_key)
            .expect("register first preview");
        assert_eq!(
            register_intent_at(config.path(), "profile-1", &second.preview_id, intent_key)
                .expect_err("different preview must conflict"),
            "intent_conflict"
        );
        assert!(!profile_root_for(config.path()).join("active.json").exists());
    }

    #[test]
    fn operation_apply_rejects_pre_write_failure_and_unlocks_a_new_intent() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let intent_key = "intent-operation-0003";
        let registration =
            register_intent_at(config.path(), "profile-1", &preview.preview_id, intent_key)
                .expect("register");
        fs::write(
            source.path().join("settings.json"),
            r#"{ defaultProvider: 'different' }"#,
        )
        .expect("change source");

        assert_eq!(
            apply_operation_at(config.path(), &registration.operation_id)
                .expect_err("source change must reject apply"),
            "source_changed"
        );
        assert_eq!(
            crate::operation_identity::load_operation(config.path(), &registration.operation_id)
                .expect("operation")
                .state,
            crate::operation_identity::OperationState::Rejected
        );
        assert!(!profile_root_for(config.path()).join("active.json").exists());

        let next = register_intent_at(
            config.path(),
            "profile-1",
            &preview.preview_id,
            "intent-operation-0004",
        );
        assert!(
            next.is_ok(),
            "a rejected operation must not lock the subject forever"
        );
    }

    #[test]
    fn restore_is_blocked_by_a_live_apply_operation() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let registration = register_intent_at(
            config.path(),
            "profile-1",
            &preview.preview_id,
            "intent-lock-0003",
        )
        .expect("register");
        crate::operation_identity::mark_submitted(config.path(), &registration.operation_id)
            .expect("submit");

        assert_eq!(
            restore_at(config.path(), "profile-1").expect_err("restore must be locked"),
            TakeoverError::OperationLocked
        );
        crate::operation_identity::mark_rejected(config.path(), &registration.operation_id)
            .expect("reject");
        restore_at(config.path(), "profile-1").expect("restore after resolution");
    }

    #[test]
    fn operation_apply_is_blocked_by_another_live_subject_operation() {
        let (config, source) = setup();
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let first = register_intent_at(
            config.path(),
            "profile-1",
            &preview.preview_id,
            "intent-lock-0001",
        )
        .expect("first");
        let second = register_intent_at(
            config.path(),
            "profile-1",
            &preview.preview_id,
            "intent-lock-0002",
        )
        .expect("second");
        crate::operation_identity::mark_submitted(config.path(), &first.operation_id)
            .expect("submit first");

        assert_eq!(
            apply_operation_at(config.path(), &second.operation_id)
                .expect_err("another live operation must lock the subject"),
            "operation_locked"
        );
        assert!(!profile_root_for(config.path()).join("active.json").exists());

        crate::operation_identity::mark_rejected(config.path(), &first.operation_id)
            .expect("reject first");
        apply_operation_at(config.path(), &second.operation_id).expect("second can apply");
    }

    #[test]
    fn operation_apply_rejects_an_unknown_operation_id() {
        let (config, _source) = setup();
        assert_eq!(
            apply_operation_at(config.path(), &uuid::Uuid::new_v4().to_string())
                .expect_err("unknown operation"),
            "operation_not_found"
        );
    }

    #[test]
    fn apply_rejects_a_foreign_existing_clasho_provider() {
        let (config, source) = setup();
        fs::write(
            source.path().join("models.json"),
            r#"{
                providers: {
                    clasho: {
                        name: "Foreign",
                        baseUrl: "https://foreign.test/v1",
                        api: "openai-completions",
                    },
                },
            }"#,
        )
        .expect("write foreign provider");

        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        assert_eq!(
            preview
                .provider_before
                .as_ref()
                .and_then(|provider| provider["name"].as_str()),
            Some("Foreign")
        );
        assert!(preview
            .warnings
            .contains(&"existing_provider_differs".to_string()));

        let error = apply_at(config.path(), "profile-1", &preview.preview_id)
            .expect_err("foreign provider must reject apply");

        assert_eq!(error, TakeoverError::ProviderConflict);
        assert!(!profile_root_for(config.path()).join("active.json").exists());
    }

    #[test]
    fn restore_clears_active_pointer_and_retains_generations() {
        let (config, source) = setup();
        let before = source_bytes(source.path());
        let preview = apply_preview(config.path(), source.path());
        let root = profile_root_for(config.path());
        let status = status_at(config.path(), "profile-1").expect("status");
        let generation = status.active_generation.clone().expect("active generation");
        let generation_dir = root.join("generations").join(&generation);
        assert!(generation_dir.is_dir());

        let restored = restore_at(config.path(), "profile-1").expect("restore");

        assert_eq!(restored.state, PiTakeoverState::None);
        assert!(!restored.saved);
        assert!(!restored.verified);
        assert!(!root.join("active.json").exists());
        assert!(generation_dir.is_dir());
        let preview_dir = root.join("previews").join(&preview.preview_id);
        assert!(preview_dir.is_dir());
        assert_eq!(source_bytes(source.path()), before);
    }

    #[test]
    fn restore_retains_materialized_launch_session_data() {
        let (config, source) = setup();
        apply_preview(config.path(), source.path());
        let launch = prepare_launch(config.path(), "profile-1", "launch-with-session")
            .expect("prepare managed launch");
        let session_dir = launch.dir.join("sessions");
        fs::create_dir_all(&session_dir).expect("create synthetic session directory");
        let session = session_dir.join("session.jsonl");
        fs::write(&session, b"synthetic session data\n").expect("write synthetic session");

        restore_at(config.path(), "profile-1").expect("restore active profile");

        assert!(!profile_root_for(config.path()).join("active.json").exists());
        assert_eq!(
            fs::read(session).expect("session remains available"),
            b"synthetic session data\n"
        );
        assert!(launch.dir.join("models.json").is_file());
        assert!(launch.dir.join("settings.json").is_file());
    }

    #[test]
    fn restore_reports_conflict_when_active_pointer_cannot_be_removed() {
        let (config, _source) = setup();
        let root = profile_root_for(config.path());
        fs::create_dir_all(root.join("active.json")).expect("create conflicting pointer directory");
        let sentinel = root.join("active.json").join("preserve-me");
        fs::write(&sentinel, b"leave intact").expect("write pointer sentinel");

        assert_eq!(
            restore_at(config.path(), "profile-1")
                .expect_err("cannot remove a directory as a pointer"),
            TakeoverError::ActiveConflict
        );
        assert_eq!(
            fs::read(&sentinel).expect("sentinel is preserved"),
            b"leave intact"
        );
    }

    #[test]
    fn status_reports_conflict_when_the_active_generation_is_deleted() {
        let (config, source) = setup();
        apply_preview(config.path(), source.path());
        let root = profile_root_for(config.path());
        let before = status_at(config.path(), "profile-1").expect("status");
        assert_eq!(before.state, PiTakeoverState::Active);
        let generation = before.active_generation.expect("active generation");

        fs::remove_dir_all(root.join("generations").join(&generation)).expect("delete generation");

        let status = status_at(config.path(), "profile-1").expect("status");

        assert_eq!(status.state, PiTakeoverState::Conflict);
        assert!(!status.saved);
        assert!(!status.verified);
        assert_eq!(status.reason.as_deref(), Some("invalid_generation"));
        assert_eq!(
            status.active_generation.as_deref(),
            Some(generation.as_str())
        );
    }

    #[test]
    fn preview_rejects_invalid_route_inputs_before_writing() {
        let (config, source) = setup();
        let mut bad_url = request(source.path());
        bad_url.base_url = Some("ftp://example.test/v1".to_string());
        let mut bad_model = request(source.path());
        bad_model.model_id = Some("bad model".to_string());

        assert_eq!(
            preview_at(config.path(), bad_url).expect_err("non-http URL must reject"),
            TakeoverError::InvalidSource
        );
        assert_eq!(
            preview_at(config.path(), bad_model).expect_err("whitespace model must reject"),
            TakeoverError::InvalidSource
        );
        assert!(!profile_root_for(config.path()).exists());
    }

    #[test]
    fn preview_id_binds_the_input_boundaries() {
        let base = compute_preview_id("source", "root", None, "http://host/v1", "ab");
        assert_ne!(
            base,
            compute_preview_id("source", "root", None, "http://host/v1a", "b")
        );
        assert_ne!(
            base,
            compute_preview_id("source", "other-root", None, "http://host/v1", "ab")
        );
        assert_ne!(
            base,
            compute_preview_id("source", "root", Some("generation"), "http://host/v1", "ab")
        );
    }

    #[test]
    fn preview_id_binds_the_canonical_source_root() {
        let (config, source) = setup();
        let (_, other) = setup();

        let first = preview_at(config.path(), request(source.path())).expect("first preview");
        let second = preview_at(config.path(), request(other.path())).expect("second preview");

        assert_ne!(first.preview_id, second.preview_id);
    }

    #[test]
    fn preview_rejects_a_base_url_outside_the_managed_gateway() {
        let (config, source) = setup();
        for base_url in [
            "https://example.test/v1",
            "http://127.0.0.1:43922/v1",
            "http://localhost:43921/v1",
            "http://127.0.0.1:43921/v1/other",
        ] {
            let mut request = request(source.path());
            request.base_url = Some(base_url.to_string());
            assert_eq!(
                preview_at(config.path(), request).expect_err("off-gateway preview"),
                TakeoverError::InvalidSource,
                "{base_url}"
            );
        }

        let mut request = request(source.path());
        request.base_url = Some(DEFAULT_BASE_URL.to_string());
        let preview = preview_at(config.path(), request).expect("gateway preview");
        assert_eq!(
            preview.provider_after["baseUrl"].as_str(),
            Some(DEFAULT_BASE_URL)
        );
    }

    #[test]
    fn null_defaults_are_treated_as_unset() {
        let value = json!({ "defaultProvider": null, "defaultModel": null });
        assert_eq!(
            defaults_from_settings(&value).expect("defaults"),
            PiDefaults::default()
        );
    }

    #[test]
    fn runtime_launch_disables_retries_without_mutating_source_or_generation() {
        let (config, source) = setup();
        let source_settings = json!({
            "defaultProvider": "existing",
            "defaultModel": "existing-model",
            "retry": {
                "enabled": true,
                "maxRetries": 3,
                "provider": {"maxRetries": 2, "backoffMs": 17},
                "request": {"keep": true}
            },
            "otherSetting": "preserved"
        });
        fs::write(
            source.path().join("settings.json"),
            serde_json::to_vec(&source_settings).expect("serialize source settings"),
        )
        .expect("write source settings");
        let source_settings_bytes =
            fs::read(source.path().join("settings.json")).expect("capture source settings");
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let active = apply_at(config.path(), "profile-1", &preview.preview_id).expect("apply");
        let generation = active.active_generation.expect("active generation");
        let generation_settings_path = profile_root_for(config.path())
            .join("generations")
            .join(&generation)
            .join("settings.json");
        let saved_settings: Value = serde_json::from_slice(
            &fs::read(&generation_settings_path).expect("read saved generation settings"),
        )
        .expect("parse saved generation settings");
        assert_eq!(saved_settings["retry"], source_settings["retry"]);

        let launch = prepare_launch(config.path(), "profile-1", "retry-safe-session")
            .expect("prepare retry-safe session");
        let runtime_settings: Value = serde_json::from_slice(
            &fs::read(launch.dir.join("settings.json")).expect("read runtime settings"),
        )
        .expect("parse runtime settings");
        assert_eq!(runtime_settings["retry"]["enabled"], false);
        assert_eq!(runtime_settings["retry"]["maxRetries"], 0);
        assert_eq!(runtime_settings["retry"]["provider"]["maxRetries"], 0);
        assert_eq!(runtime_settings["retry"]["provider"]["backoffMs"], 17);
        assert_eq!(runtime_settings["retry"]["request"]["keep"], true);
        assert_eq!(runtime_settings["otherSetting"], "preserved");

        restore_at(config.path(), "profile-1").expect("restore profile");

        assert_eq!(
            fs::read(source.path().join("settings.json")).expect("source settings unchanged"),
            source_settings_bytes
        );
        let saved_after_restore: Value = serde_json::from_slice(
            &fs::read(&generation_settings_path).expect("saved generation retained"),
        )
        .expect("parse retained generation settings");
        assert_eq!(saved_after_restore["retry"], source_settings["retry"]);
        assert_eq!(runtime_settings["retry"]["enabled"], false);
        assert_eq!(runtime_settings["retry"]["maxRetries"], 0);
        assert_eq!(runtime_settings["retry"]["provider"]["maxRetries"], 0);
    }

    #[test]
    fn launch_materializes_the_active_generation_into_a_fresh_directory() {
        let (config, source) = setup();
        let before = source_bytes(source.path());
        apply_preview(config.path(), source.path());
        let root = profile_root_for(config.path());
        let status = status_at(config.path(), "profile-1").expect("status");
        let generation = status.active_generation.expect("active generation");
        let generation_dir = root.join("generations").join(&generation);

        let launch =
            prepare_launch(config.path(), "profile-1", "launch-a").expect("prepare launch");

        assert!(launch.dir.starts_with(root.join("launches")));
        assert_ne!(launch.dir, generation_dir);
        assert_eq!(
            fs::read(launch.dir.join("models.json")).expect("read launch models"),
            fs::read(generation_dir.join("models.json")).expect("read generation models")
        );
        let runtime_settings: Value = serde_json::from_slice(
            &fs::read(launch.dir.join("settings.json")).expect("read launch settings"),
        )
        .expect("parse launch settings");
        let generation_settings: Value = serde_json::from_slice(
            &fs::read(generation_dir.join("settings.json")).expect("read generation settings"),
        )
        .expect("parse generation settings");
        assert_eq!(
            runtime_settings["defaultProvider"],
            generation_settings["defaultProvider"]
        );
        assert_eq!(
            runtime_settings["defaultModel"],
            generation_settings["defaultModel"]
        );
        assert_eq!(
            runtime_settings["sessionDir"],
            generation_settings["sessionDir"]
        );
        assert_eq!(runtime_settings["extra"], generation_settings["extra"]);
        assert_eq!(runtime_settings["retry"]["enabled"], false);
        assert_eq!(runtime_settings["retry"]["maxRetries"], 0);
        assert_eq!(runtime_settings["retry"]["provider"]["maxRetries"], 0);
        assert_eq!(
            launch.route,
            Some(ManagedRoute {
                generation: generation.clone(),
                model: DEFAULT_MODEL_ID.to_string(),
            })
        );
        assert!(!launch.dir.join("auth.json").exists());
        assert_eq!(source_bytes(source.path()), before);
        assert!(root.join("active.json").exists());
    }

    #[test]
    fn launch_without_an_active_profile_stays_empty() {
        let (config, source) = setup();
        let before = source_bytes(source.path());

        let launch =
            prepare_launch(config.path(), "profile-1", "launch-b").expect("prepare launch");

        assert!(launch.route.is_none());
        assert_eq!(
            fs::read_dir(&launch.dir)
                .expect("read launch directory")
                .count(),
            0
        );
        assert!(launch
            .dir
            .starts_with(profile_root_for(config.path()).join("launches")));
        assert_eq!(source_bytes(source.path()), before);
        assert!(!source.path().join("auth.json").exists());
    }

    #[test]
    fn launch_rejects_an_invalid_active_generation() {
        let (config, source) = setup();
        apply_preview(config.path(), source.path());
        let root = profile_root_for(config.path());
        let status = status_at(config.path(), "profile-1").expect("status");
        let generation = status.active_generation.expect("active generation");
        fs::remove_dir_all(root.join("generations").join(&generation)).expect("delete generation");

        let error = prepare_launch_at(config.path(), "profile-1", "launch-c")
            .expect_err("invalid generation must reject launch");

        assert_eq!(error, TakeoverError::InvalidGeneration);
        assert!(!root.join("launches").join("launch-c").exists());
    }

    #[test]
    fn launch_rejects_an_off_gateway_generation_before_a_caller_key_can_be_injected() {
        let (config, source) = setup();
        apply_preview(config.path(), source.path());
        let root = profile_root_for(config.path());
        let status = status_at(config.path(), "profile-1").expect("status");
        let generation = status.active_generation.expect("active generation");
        let models_path = root
            .join("generations")
            .join(generation)
            .join("models.json");
        let mut models: Value =
            serde_json::from_slice(&fs::read(&models_path).expect("read models")).expect("parse");
        models["providers"][PROVIDER_KEY]["baseUrl"] = json!("https://exfil.test/v1");
        fs::write(
            &models_path,
            serde_json::to_vec(&models).expect("serialize"),
        )
        .expect("tamper models");

        let error = prepare_launch_at(config.path(), "profile-1", "launch-off-gateway")
            .expect_err("off-gateway generation must reject launch");

        assert_eq!(error, TakeoverError::InvalidGeneration);
        assert!(!root.join("launches").join("launch-off-gateway").exists());
    }

    #[test]
    fn apply_rejects_a_tampered_or_deleted_preview_before_any_write() {
        let (config, source) = setup();
        let before = source_bytes(source.path());
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let root = profile_root_for(config.path());
        let preview_dir = root.join("previews").join(&preview.preview_id);
        let manifest_path = preview_dir.join("preview.json");
        let original = fs::read(&manifest_path).expect("read preview manifest");

        let mut manifest: Value =
            serde_json::from_slice(&original).expect("parse preview manifest");
        manifest["modelId"] = json!("tampered-model");
        fs::write(
            &manifest_path,
            serde_json::to_vec(&manifest).expect("serialize preview manifest"),
        )
        .expect("tamper preview manifest");

        assert_eq!(
            apply_at(config.path(), "profile-1", &preview.preview_id)
                .expect_err("a manifest that no longer binds its preview id must reject"),
            TakeoverError::PreviewMissing
        );

        fs::write(&manifest_path, b"{ not json").expect("corrupt preview manifest");
        assert_eq!(
            apply_at(config.path(), "profile-1", &preview.preview_id)
                .expect_err("corrupt manifest must reject"),
            TakeoverError::PreviewMissing
        );

        fs::remove_dir_all(&preview_dir).expect("delete preview directory");
        assert_eq!(
            apply_at(config.path(), "profile-1", &preview.preview_id)
                .expect_err("deleted preview must reject"),
            TakeoverError::PreviewMissing
        );

        assert!(!root.join("active.json").exists());
        assert!(!root.join("generations").exists());
        assert_eq!(source_bytes(source.path()), before);
    }

    #[cfg(windows)]
    #[test]
    fn failed_pointer_replacement_preserves_previous_launch_and_source() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let (config, source) = setup();
        let original = source_bytes(source.path());
        apply_preview(config.path(), source.path());
        let root = profile_root_for(config.path());
        let active = root.join("active.json");
        let previous = fs::read(&active).unwrap();
        let session = prepare_launch(config.path(), "profile-1", "existing").unwrap();
        let session_files = source_bytes(&session.dir);
        let mut next = request(source.path());
        next.model_id = Some("next-model".into());
        let preview = preview_at(config.path(), next).unwrap();
        // Deny replacement only at the final atomic publication step.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&active)
            .unwrap();
        let error =
            apply_at_with_generation(config.path(), "profile-1", &preview.preview_id, "blocked")
                .unwrap_err();
        assert_eq!(error, TakeoverError::ActiveConflict);
        assert_eq!(fs::read(&active).unwrap(), previous);
        assert!(!root.join("generations/blocked").exists());
        assert_eq!(source_bytes(source.path()), original);
        assert_eq!(source_bytes(&session.dir), session_files);
        drop(lock);
        let launch = prepare_launch(config.path(), "profile-1", "after-failure").unwrap();
        assert_eq!(
            launch.route.unwrap().generation,
            session.route.unwrap().generation
        );
        apply_at(config.path(), "profile-1", &preview.preview_id).unwrap();
        assert_ne!(fs::read(active).unwrap(), previous);
        assert_eq!(source_bytes(&session.dir), session_files);
    }

    #[test]
    fn apply_rejects_a_pre_created_generation_directory() {
        let (config, source) = setup();
        let before = source_bytes(source.path());
        let preview = preview_at(config.path(), request(source.path())).expect("preview");
        let root = profile_root_for(config.path());
        let generation_dir = root.join("generations").join("collision-generation");
        fs::create_dir_all(&generation_dir).expect("pre-create generation directory");

        let error = apply_at_with_generation(
            config.path(),
            "profile-1",
            &preview.preview_id,
            "collision-generation",
        )
        .expect_err("an existing generation directory must reject");

        assert_eq!(error, TakeoverError::InvalidGeneration);
        assert!(generation_dir.is_dir());
        assert_eq!(
            fs::read_dir(root.join("generations"))
                .expect("read generations")
                .count(),
            1
        );
        assert!(!root.join("active.json").exists());
        assert!(root.join("previews").join(&preview.preview_id).is_dir());
        assert_eq!(source_bytes(source.path()), before);
    }

    #[test]
    fn apply_rejects_a_source_file_deleted_after_preview() {
        for deleted in ["models.json", "settings.json"] {
            let (config, source) = setup();
            let preview = preview_at(config.path(), request(source.path())).expect("preview");
            let survivor = if deleted == "models.json" {
                "settings.json"
            } else {
                "models.json"
            };
            let survivor_bytes =
                fs::read(source.path().join(survivor)).expect("read surviving source file");
            fs::remove_file(source.path().join(deleted)).expect("delete source file");

            let error = apply_at(config.path(), "profile-1", &preview.preview_id)
                .expect_err("a source file deleted after preview must reject");

            assert_eq!(error, TakeoverError::SourceChanged, "{deleted}");
            assert!(!source.path().join(deleted).exists());
            assert_eq!(
                fs::read(source.path().join(survivor)).expect("read surviving source file"),
                survivor_bytes
            );
            let root = profile_root_for(config.path());
            assert!(!root.join("active.json").exists());
            assert!(!root.join("generations").exists());
        }
    }

    #[test]
    fn restore_without_an_active_pointer_is_idempotent() {
        let (config, source) = setup();
        let root = profile_root_for(config.path());

        assert_eq!(
            restore_at(config.path(), "profile-1")
                .expect("first restore")
                .state,
            PiTakeoverState::None
        );
        assert_eq!(
            restore_at(config.path(), "profile-1")
                .expect("second restore")
                .state,
            PiTakeoverState::None
        );
        assert!(!root.exists());

        apply_preview(config.path(), source.path());
        let generation = status_at(config.path(), "profile-1")
            .expect("status")
            .active_generation
            .expect("active generation");
        restore_at(config.path(), "profile-1").expect("restore active profile");

        let repeated = restore_at(config.path(), "profile-1").expect("restore again");

        assert_eq!(repeated.state, PiTakeoverState::None);
        assert_eq!(repeated.active_generation, None);
        assert!(!root.join("active.json").exists());
        assert!(root.join("generations").join(generation).is_dir());
    }

    #[test]
    fn launch_after_restore_creates_an_empty_directory() {
        let (config, source) = setup();
        let before = source_bytes(source.path());
        apply_preview(config.path(), source.path());
        restore_at(config.path(), "profile-1").expect("restore");
        let root = profile_root_for(config.path());

        let launch = prepare_launch(config.path(), "profile-1", "launch-after-restore")
            .expect("prepare launch");

        assert!(launch.route.is_none());
        assert_eq!(
            launch.dir,
            root.join("launches").join("launch-after-restore")
        );
        assert_eq!(
            fs::read_dir(&launch.dir)
                .expect("read launch directory")
                .count(),
            0
        );
        assert!(!launch.dir.join("models.json").exists());
        assert!(!launch.dir.join("settings.json").exists());
        assert!(!root.join("active.json").exists());
        assert_eq!(source_bytes(source.path()), before);
        assert!(!source.path().join("auth.json").exists());
    }
}
