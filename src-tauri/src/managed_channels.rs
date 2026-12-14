//! Managed channel enable/disable with persistent operation identity.
//!
//! Mirrors the Pi takeover lifecycle: the frontend mints one intent key per
//! user action, native registers the binding before any backend write, and
//! apply runs only by the returned operation id. The write itself goes
//! through the supervisor's pinned-TLS client; `Applied` is recorded only
//! after the backend reads back the target status.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{webview::Webview, State};
use uuid::Uuid;

use crate::commands::managed_newapi::credential_error;
use crate::managed_newapi::channel_credential::{
    ChannelCredentialStore, CredentialError, CredentialPurpose, CredentialRef, CredentialState,
    SystemVault,
};
use crate::managed_newapi::channel_trial::{ChannelTrialEvent, ChannelTrialRequest};
use crate::managed_newapi::{
    ManagedBackend, ManagedChannel, ManagedChannelCreate, ManagedChannelTestResult,
    ManagedRequestRecord,
};

static TRIALS: LazyLock<StdMutex<HashMap<String, Arc<AtomicBool>>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

pub(crate) const CHANNEL_STATUS_ENABLED: i64 = 1;
pub(crate) const CHANNEL_STATUS_MANUALLY_DISABLED: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChannelTrialPreview {
    pub channel_id: i64,
    pub backend_instance_id: String,
    pub model_options: Vec<String>,
    pub config_revision: String,
    pub credential_ref: Option<String>,
    pub credential_verified: bool,
    pub can_send: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChannelTrialStarted {
    pub trial_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelView {
    pub id: i64,
    pub name: String,
    pub status: i64,
    #[serde(rename = "type")]
    pub channel_type: i64,
    pub group: String,
    pub models: String,
    pub base_url: String,
    pub key_configured: bool,
    pub usage_available: bool,
    pub usage: crate::managed_newapi::ManagedChannelUsage,
    pub tested_at: i64,
    pub response_time_ms: i64,
}

/// Creation fields bound into the operation digest. The channel key is
/// deliberately absent: it is never persisted in the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelCreateFields {
    pub name: String,
    #[serde(rename = "type")]
    pub channel_type: i64,
    pub group: String,
    pub models: Vec<String>,
    pub base_url: String,
    pub status: i64,
}

/// Update fields bound into the operation digest. The channel key, stored
/// status and client token are deliberately absent: an update cannot change
/// them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelUpdateFields {
    pub channel_id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub channel_type: i64,
    pub group: String,
    pub models: Vec<String>,
    pub base_url: String,
}

impl From<ManagedChannel> for ManagedChannelView {
    fn from(channel: ManagedChannel) -> Self {
        Self {
            id: channel.id,
            name: channel.name,
            status: channel.status,
            channel_type: channel.channel_type,
            group: channel.group,
            models: channel.models,
            base_url: channel.base_url,
            key_configured: channel.key_configured,
            usage_available: channel.usage_available,
            usage: channel.usage,
            tested_at: channel.tested_at,
            response_time_ms: channel.response_time_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelIntent {
    pub operation_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelStatusResult {
    pub channel_id: i64,
    pub status: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelDeleteResult {
    pub channel_id: i64,
    pub deleted: bool,
}

pub(crate) trait ChannelStatusClient {
    fn list_channels(&self) -> Result<Vec<ManagedChannel>, &'static str>;
    fn set_channel_status(&self, channel_id: i64, status: i64) -> Result<i64, &'static str>;
    fn delete_channel(&self, channel_id: i64) -> Result<(), &'static str>;
    fn create_channel(
        &self,
        client_token: &str,
        fields: &ManagedChannelCreateFields,
        key: &str,
    ) -> Result<ManagedChannel, &'static str>;
    fn update_channel(
        &self,
        fields: &ManagedChannelUpdateFields,
    ) -> Result<ManagedChannel, &'static str>;
}

impl ChannelStatusClient for ManagedBackend {
    fn list_channels(&self) -> Result<Vec<ManagedChannel>, &'static str> {
        self.managed_channel_list()
    }

    fn set_channel_status(&self, channel_id: i64, status: i64) -> Result<i64, &'static str> {
        self.managed_channel_set_status(channel_id, status)
    }

    fn delete_channel(&self, channel_id: i64) -> Result<(), &'static str> {
        self.managed_channel_delete(channel_id)
    }

    fn create_channel(
        &self,
        client_token: &str,
        fields: &ManagedChannelCreateFields,
        key: &str,
    ) -> Result<ManagedChannel, &'static str> {
        self.managed_channel_create(
            client_token,
            &ManagedChannelCreate {
                name: fields.name.clone(),
                channel_type: fields.channel_type,
                group: fields.group.clone(),
                models: fields.models.clone(),
                base_url: fields.base_url.clone(),
                key: key.to_string(),
                status: fields.status,
            },
        )
    }

    fn update_channel(
        &self,
        fields: &ManagedChannelUpdateFields,
    ) -> Result<ManagedChannel, &'static str> {
        self.managed_channel_update(
            fields.channel_id,
            &fields.name,
            fields.channel_type,
            &fields.group,
            &fields.models,
            &fields.base_url,
        )
    }
}

fn require_main_webview(webview: &Webview) -> Result<(), &'static str> {
    if webview.label() != "main" {
        return Err("workbench_access_denied");
    }
    Ok(())
}

fn channel_subject(channel_id: i64) -> String {
    format!("channel-{channel_id}")
}

fn channel_digest(channel_id: i64, target_status: i64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-managed-channel-status-v1");
    hasher.update(format!(":{channel_id}:{target_status}").as_bytes());
    format!("{:x}", hasher.finalize())
}

fn readback_ref(channel_id: i64, target_status: i64) -> String {
    format!("managed-channel:{channel_id}:{target_status}")
}

fn parse_readback_target(readback: Option<&str>) -> Option<i64> {
    readback?.rsplit(':').next()?.parse().ok()
}

fn valid_target_status(target_status: i64) -> bool {
    target_status == CHANNEL_STATUS_ENABLED || target_status == CHANNEL_STATUS_MANUALLY_DISABLED
}

fn register_channel_intent_at(
    config_root: &Path,
    channel_id: i64,
    target_status: i64,
    intent_key: &str,
) -> Result<String, String> {
    if channel_id <= 0 || !valid_target_status(target_status) {
        return Err("invalid_channel_status".to_string());
    }
    crate::operation_identity::register_intent(
        config_root,
        intent_key,
        crate::operation_identity::KIND_MANAGED_CHANNEL_SET_STATUS,
        &channel_subject(channel_id),
        &channel_digest(channel_id, target_status),
    )
    .map(|record| record.operation_id)
    .map_err(|error| error.code().to_string())
}

fn apply_channel_status_at<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    channel_id: i64,
    target_status: i64,
) -> Result<ManagedChannelStatusResult, String> {
    let record = crate::operation_identity::load_operation(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    if record.kind != crate::operation_identity::KIND_MANAGED_CHANNEL_SET_STATUS
        || record.subject != channel_subject(channel_id)
        || record.input_digest != channel_digest(channel_id, target_status)
    {
        return Err("operation_conflict".to_string());
    }
    if matches!(
        record.state,
        crate::operation_identity::OperationState::Registered
            | crate::operation_identity::OperationState::Submitted
            | crate::operation_identity::OperationState::OutcomeUnknown
    ) && crate::operation_identity::has_live_operation(
        config_root,
        crate::operation_identity::KIND_MANAGED_CHANNEL_SET_STATUS,
        &record.subject,
        operation_id,
    )
    .map_err(|error| error.code().to_string())?
    {
        return Err("operation_locked".to_string());
    }

    match record.state {
        crate::operation_identity::OperationState::Applied => {
            let applied_status = parse_readback_target(record.readback.as_deref())
                .ok_or_else(|| "operation_conflict".to_string())?;
            let channels = client
                .list_channels()
                .map_err(|_| "operation_outcome_unknown".to_string())?;
            match channels.iter().find(|channel| channel.id == channel_id) {
                Some(channel) if channel.status == applied_status => {
                    Ok(ManagedChannelStatusResult {
                        channel_id,
                        status: applied_status,
                    })
                }
                _ => Err("operation_conflict".to_string()),
            }
        }
        crate::operation_identity::OperationState::Rejected => {
            Err("operation_conflict".to_string())
        }
        crate::operation_identity::OperationState::Registered
        | crate::operation_identity::OperationState::Submitted
        | crate::operation_identity::OperationState::OutcomeUnknown => {
            crate::operation_identity::mark_submitted(config_root, operation_id)
                .map_err(|error| error.code().to_string())?;
            match client.set_channel_status(channel_id, target_status) {
                Ok(actual) if actual == target_status => {
                    if crate::operation_identity::mark_applied(
                        config_root,
                        operation_id,
                        &readback_ref(channel_id, target_status),
                    )
                    .is_err()
                    {
                        return Err("operation_outcome_unknown".to_string());
                    }
                    Ok(ManagedChannelStatusResult {
                        channel_id,
                        status: target_status,
                    })
                }
                Ok(_) => {
                    let _ =
                        crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                    Err("operation_outcome_unknown".to_string())
                }
                Err(
                    code @ ("managed_channel_not_found"
                    | "invalid_channel_status"
                    | "managed_backend_rejected"),
                ) => match crate::operation_identity::mark_rejected(config_root, operation_id) {
                    Ok(_) => Err(code.to_string()),
                    Err(_) => {
                        let _ = crate::operation_identity::mark_outcome_unknown(
                            config_root,
                            operation_id,
                        );
                        Err("operation_outcome_unknown".to_string())
                    }
                },
                Err(_) => {
                    let _ =
                        crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                    Err("operation_outcome_unknown".to_string())
                }
            }
        }
    }
}

fn delete_digest(channel_id: i64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-managed-channel-delete-v1");
    hasher.update(format!(":{channel_id}").as_bytes());
    format!("{:x}", hasher.finalize())
}

fn register_channel_delete_intent_at(
    config_root: &Path,
    channel_id: i64,
    intent_key: &str,
) -> Result<String, String> {
    if channel_id <= 0 {
        return Err("invalid_channel_id".to_string());
    }
    crate::operation_identity::register_intent(
        config_root,
        intent_key,
        crate::operation_identity::KIND_MANAGED_CHANNEL_DELETE,
        &channel_subject(channel_id),
        &delete_digest(channel_id),
    )
    .map(|record| record.operation_id)
    .map_err(|error| error.code().to_string())
}

fn reconcile_channel_deleted<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    channel_id: i64,
) -> Result<ManagedChannelDeleteResult, String> {
    match client.list_channels() {
        Ok(channels) if !channels.iter().any(|channel| channel.id == channel_id) => {
            if crate::operation_identity::mark_applied(
                config_root,
                operation_id,
                &format!("managed-channel:{channel_id}:deleted"),
            )
            .is_err()
            {
                return Err("operation_outcome_unknown".to_string());
            }
            Ok(ManagedChannelDeleteResult {
                channel_id,
                deleted: true,
            })
        }
        _ => {
            let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
            Err("operation_outcome_unknown".to_string())
        }
    }
}

fn dispatch_channel_delete<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    channel_id: i64,
) -> Result<ManagedChannelDeleteResult, String> {
    crate::operation_identity::mark_submitted(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    match client.delete_channel(channel_id) {
        Ok(()) => {
            if crate::operation_identity::mark_applied(
                config_root,
                operation_id,
                &format!("managed-channel:{channel_id}:deleted"),
            )
            .is_err()
            {
                return Err("operation_outcome_unknown".to_string());
            }
            Ok(ManagedChannelDeleteResult {
                channel_id,
                deleted: true,
            })
        }
        Err("managed_backend_rejected") => {
            match crate::operation_identity::mark_rejected(config_root, operation_id) {
                Ok(_) => Err("managed_backend_rejected".to_string()),
                Err(_) => {
                    let _ =
                        crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                    Err("operation_outcome_unknown".to_string())
                }
            }
        }
        Err(_) => reconcile_channel_deleted(config_root, client, operation_id, channel_id),
    }
}

/// Local credential revocation triggered by a confirmed channel delete.
/// Production uses the platform vault; tests inject a recorder.
trait ChannelCredentialCleanup {
    fn revoke(&self, config_root: &Path, channel_id: i64);
}

struct SystemCredentialCleanup;

impl ChannelCredentialCleanup for SystemCredentialCleanup {
    fn revoke(&self, config_root: &Path, channel_id: i64) {
        let instance = match crate::managed_newapi::load_instance_id(config_root) {
            Ok(Some(instance)) => instance.to_string(),
            // No generation means no binding can exist.
            Ok(None) | Err(_) => return,
        };
        let store =
            ChannelCredentialStore::new(crate::managed_newapi::data_root(config_root), SystemVault);
        match store.revoke(&instance, channel_id, CredentialPurpose::ChannelTrial) {
            Ok(_) | Err(CredentialError::NotBound) => {}
            Err(error) => log::warn!(
                "[managed-channels] channel {channel_id} was deleted but its local credential revoke did not complete: {error:?}"
            ),
        }
    }
}

fn apply_channel_delete_at<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    channel_id: i64,
) -> Result<ManagedChannelDeleteResult, String> {
    apply_channel_delete_at_with(
        config_root,
        client,
        operation_id,
        channel_id,
        &SystemCredentialCleanup,
    )
}

fn apply_channel_delete_at_with<C: ChannelStatusClient, K: ChannelCredentialCleanup>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    channel_id: i64,
    cleanup: &K,
) -> Result<ManagedChannelDeleteResult, String> {
    let record = crate::operation_identity::load_operation(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    if record.kind != crate::operation_identity::KIND_MANAGED_CHANNEL_DELETE
        || record.subject != channel_subject(channel_id)
        || record.input_digest != delete_digest(channel_id)
    {
        return Err("operation_conflict".to_string());
    }
    if matches!(
        record.state,
        crate::operation_identity::OperationState::Registered
            | crate::operation_identity::OperationState::Submitted
            | crate::operation_identity::OperationState::OutcomeUnknown
    ) && crate::operation_identity::has_live_operation(
        config_root,
        crate::operation_identity::KIND_MANAGED_CHANNEL_DELETE,
        &record.subject,
        operation_id,
    )
    .map_err(|error| error.code().to_string())?
    {
        return Err("operation_locked".to_string());
    }

    let result = match record.state {
        crate::operation_identity::OperationState::Applied => match client.list_channels() {
            Ok(channels) if !channels.iter().any(|channel| channel.id == channel_id) => {
                Ok(ManagedChannelDeleteResult {
                    channel_id,
                    deleted: true,
                })
            }
            Ok(_) => Err("operation_conflict".to_string()),
            Err(_) => Err("operation_outcome_unknown".to_string()),
        },
        crate::operation_identity::OperationState::Rejected => {
            Err("operation_conflict".to_string())
        }
        crate::operation_identity::OperationState::Registered => {
            dispatch_channel_delete(config_root, client, operation_id, channel_id)
        }
        crate::operation_identity::OperationState::Submitted
        | crate::operation_identity::OperationState::OutcomeUnknown => {
            // A previous dispatch may already have deleted the channel:
            // read back before writing again. Absent proves completion;
            // still present proves the earlier attempt did not land, so
            // dispatching now completes the original operation instead of
            // resending blind. A failed read-back never dispatches.
            match client.list_channels() {
                Ok(channels) if !channels.iter().any(|channel| channel.id == channel_id) => {
                    if crate::operation_identity::mark_applied(
                        config_root,
                        operation_id,
                        &format!("managed-channel:{channel_id}:deleted"),
                    )
                    .is_err()
                    {
                        return Err("operation_outcome_unknown".to_string());
                    }
                    Ok(ManagedChannelDeleteResult {
                        channel_id,
                        deleted: true,
                    })
                }
                Ok(_) => dispatch_channel_delete(config_root, client, operation_id, channel_id),
                Err(_) => {
                    let _ =
                        crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                    Err("operation_outcome_unknown".to_string())
                }
            }
        }
    }?;
    // The channel is gone (or already was), so the local binding can no
    // longer authorize anything: remove it and then the vault entry.
    if result.deleted {
        cleanup.revoke(config_root, channel_id);
    }
    Ok(result)
}

const CREATE_SUBJECT: &str = "channel-create";

fn create_digest(fields: &ManagedChannelCreateFields) -> String {
    // Versioned JSON encoding: separator-free, so field boundaries cannot
    // collide across name/models/base_url the way a joined string could.
    let payload = serde_json::json!({
        "v": 1,
        "name": fields.name,
        "type": fields.channel_type,
        "group": fields.group,
        "models": fields.models,
        "baseUrl": fields.base_url,
        "status": fields.status,
    });
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-managed-channel-create-v1");
    hasher.update(serde_json::to_vec(&payload).expect("create digest payload must serialize"));
    format!("{:x}", hasher.finalize())
}

fn validate_create_fields(fields: &ManagedChannelCreateFields) -> bool {
    !fields.name.trim().is_empty()
        && fields.channel_type > 0
        && valid_target_status(fields.status)
        && !fields.models.is_empty()
        && fields.models.iter().all(|model| !model.trim().is_empty())
}

fn create_fields_match(view: &ManagedChannel, fields: &ManagedChannelCreateFields) -> bool {
    view.name == fields.name
        && view.channel_type == fields.channel_type
        && view.group == fields.group
        && view.models == fields.models.join(",")
        && view.base_url == fields.base_url
        && view.status == fields.status
}

fn register_channel_create_intent_at(
    config_root: &Path,
    fields: &ManagedChannelCreateFields,
    intent_key: &str,
) -> Result<String, String> {
    if !validate_create_fields(fields) {
        return Err("invalid_channel_create".to_string());
    }
    crate::operation_identity::register_intent(
        config_root,
        intent_key,
        crate::operation_identity::KIND_MANAGED_CHANNEL_CREATE,
        CREATE_SUBJECT,
        &create_digest(fields),
    )
    .map(|record| record.operation_id)
    .map_err(|error| error.code().to_string())
}

fn mark_create_applied(
    config_root: &Path,
    operation_id: &str,
    channel_id: i64,
) -> Result<(), String> {
    crate::operation_identity::mark_applied(
        config_root,
        operation_id,
        &format!("managed-channel:{channel_id}"),
    )
    .map(|_| ())
    .map_err(|_| "operation_outcome_unknown".to_string())
}

fn finish_create_rejected(
    config_root: &Path,
    operation_id: &str,
) -> Result<ManagedChannelView, String> {
    match crate::operation_identity::mark_rejected(config_root, operation_id) {
        Ok(_) => Err("managed_backend_rejected".to_string()),
        Err(_) => {
            let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
            Err("operation_outcome_unknown".to_string())
        }
    }
}

fn finish_create_unknown(
    config_root: &Path,
    operation_id: &str,
) -> Result<ManagedChannelView, String> {
    let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
    Err("operation_outcome_unknown".to_string())
}

fn dispatch_channel_create<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    client_token: &str,
    fields: &ManagedChannelCreateFields,
    key: &str,
) -> Result<ManagedChannelView, String> {
    crate::operation_identity::mark_submitted(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    match client.create_channel(client_token, fields, key) {
        Ok(view) if create_fields_match(&view, fields) => {
            mark_create_applied(config_root, operation_id, view.id)?;
            Ok(view.into())
        }
        Ok(_) => {
            let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
            Err("operation_outcome_unknown".to_string())
        }
        Err("managed_backend_rejected") => finish_create_rejected(config_root, operation_id),
        Err(_) => match client.create_channel(client_token, fields, "") {
            Ok(view) if create_fields_match(&view, fields) => {
                mark_create_applied(config_root, operation_id, view.id)?;
                Ok(view.into())
            }
            Ok(_) => finish_create_unknown(config_root, operation_id),
            // The token is definitively absent, so the first attempt never
            // landed: dispatching with the key completes the operation.
            Err("managed_channel_key_required") => {
                match client.create_channel(client_token, fields, key) {
                    Ok(view) if create_fields_match(&view, fields) => {
                        mark_create_applied(config_root, operation_id, view.id)?;
                        Ok(view.into())
                    }
                    Ok(_) => finish_create_unknown(config_root, operation_id),
                    Err("managed_backend_rejected") => {
                        finish_create_rejected(config_root, operation_id)
                    }
                    Err(_) => finish_create_unknown(config_root, operation_id),
                }
            }
            Err(_) => finish_create_unknown(config_root, operation_id),
        },
    }
}

fn apply_channel_create_at<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    fields: &ManagedChannelCreateFields,
    key: &str,
) -> Result<ManagedChannelView, String> {
    let record = crate::operation_identity::load_operation(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    if record.kind != crate::operation_identity::KIND_MANAGED_CHANNEL_CREATE
        || record.subject != CREATE_SUBJECT
        || record.input_digest != create_digest(fields)
    {
        return Err("operation_conflict".to_string());
    }
    if matches!(
        record.state,
        crate::operation_identity::OperationState::Registered
            | crate::operation_identity::OperationState::Submitted
            | crate::operation_identity::OperationState::OutcomeUnknown
    ) && crate::operation_identity::has_live_operation(
        config_root,
        crate::operation_identity::KIND_MANAGED_CHANNEL_CREATE,
        CREATE_SUBJECT,
        operation_id,
    )
    .map_err(|error| error.code().to_string())?
    {
        return Err("operation_locked".to_string());
    }
    let client_token = record.intent_key.clone();

    match record.state {
        crate::operation_identity::OperationState::Applied => {
            match client.create_channel(&client_token, fields, "") {
                Ok(view) if create_fields_match(&view, fields) => Ok(view.into()),
                Ok(_) => Err("operation_conflict".to_string()),
                Err(_) => Err("operation_outcome_unknown".to_string()),
            }
        }
        crate::operation_identity::OperationState::Rejected => {
            Err("operation_conflict".to_string())
        }
        crate::operation_identity::OperationState::Registered => dispatch_channel_create(
            config_root,
            client,
            operation_id,
            &client_token,
            fields,
            key,
        ),
        crate::operation_identity::OperationState::Submitted
        | crate::operation_identity::OperationState::OutcomeUnknown => {
            // Reconcile by token replay before any new dispatch: the
            // backend returns the existing channel without needing the
            // key. Only a definitive key-required answer proves the
            // earlier attempt never created it, so dispatching with the
            // (possibly re-entered) key completes the original operation.
            match client.create_channel(&client_token, fields, "") {
                Ok(view) if create_fields_match(&view, fields) => {
                    mark_create_applied(config_root, operation_id, view.id)?;
                    Ok(view.into())
                }
                Ok(_) => {
                    let _ =
                        crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                    Err("operation_outcome_unknown".to_string())
                }
                Err("managed_channel_key_required") => dispatch_channel_create(
                    config_root,
                    client,
                    operation_id,
                    &client_token,
                    fields,
                    key,
                ),
                Err(_) => {
                    let _ =
                        crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
                    Err("operation_outcome_unknown".to_string())
                }
            }
        }
    }
}

fn update_digest(fields: &ManagedChannelUpdateFields) -> String {
    // Versioned JSON encoding: separator-free and bound to the channel id,
    // so a different channel or field set cannot collide with this intent.
    let payload = serde_json::json!({
        "v": 1,
        "channelId": fields.channel_id,
        "name": fields.name,
        "type": fields.channel_type,
        "group": fields.group,
        "models": fields.models,
        "baseUrl": fields.base_url,
    });
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-managed-channel-update-v1");
    hasher.update(serde_json::to_vec(&payload).expect("update digest payload must serialize"));
    format!("{:x}", hasher.finalize())
}

fn validate_update_fields(fields: &ManagedChannelUpdateFields) -> bool {
    fields.channel_id > 0
        && !fields.name.trim().is_empty()
        && fields.channel_type > 0
        && !fields.group.trim().is_empty()
        && !fields.models.is_empty()
        && fields.models.iter().all(|model| !model.trim().is_empty())
}

fn update_fields_match(view: &ManagedChannel, fields: &ManagedChannelUpdateFields) -> bool {
    view.id == fields.channel_id
        && view.name == fields.name
        && view.channel_type == fields.channel_type
        && view.group == fields.group
        && view.models == fields.models.join(",")
        && view.base_url == fields.base_url
}

fn register_channel_update_intent_at(
    config_root: &Path,
    fields: &ManagedChannelUpdateFields,
    intent_key: &str,
) -> Result<String, String> {
    if !validate_update_fields(fields) {
        return Err("invalid_channel_update".to_string());
    }
    crate::operation_identity::register_intent(
        config_root,
        intent_key,
        crate::operation_identity::KIND_MANAGED_CHANNEL_UPDATE,
        &channel_subject(fields.channel_id),
        &update_digest(fields),
    )
    .map(|record| record.operation_id)
    .map_err(|error| error.code().to_string())
}

fn mark_update_applied(
    config_root: &Path,
    operation_id: &str,
    channel_id: i64,
) -> Result<(), String> {
    crate::operation_identity::mark_applied(
        config_root,
        operation_id,
        &format!("managed-channel:{channel_id}:updated"),
    )
    .map(|_| ())
    .map_err(|_| "operation_outcome_unknown".to_string())
}

fn finish_update_rejected(
    config_root: &Path,
    operation_id: &str,
) -> Result<ManagedChannelView, String> {
    match crate::operation_identity::mark_rejected(config_root, operation_id) {
        Ok(_) => Err("managed_backend_rejected".to_string()),
        Err(_) => {
            let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
            Err("operation_outcome_unknown".to_string())
        }
    }
}

fn finish_update_unknown(
    config_root: &Path,
    operation_id: &str,
) -> Result<ManagedChannelView, String> {
    let _ = crate::operation_identity::mark_outcome_unknown(config_root, operation_id);
    Err("operation_outcome_unknown".to_string())
}

fn reconcile_channel_update<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    fields: &ManagedChannelUpdateFields,
) -> Result<ManagedChannelView, String> {
    match client.list_channels() {
        Ok(channels) => match channels
            .iter()
            .find(|channel| channel.id == fields.channel_id)
        {
            Some(view) if update_fields_match(view, fields) => {
                mark_update_applied(config_root, operation_id, fields.channel_id)?;
                Ok(view.clone().into())
            }
            _ => finish_update_unknown(config_root, operation_id),
        },
        Err(_) => finish_update_unknown(config_root, operation_id),
    }
}

fn dispatch_channel_update<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    fields: &ManagedChannelUpdateFields,
) -> Result<ManagedChannelView, String> {
    crate::operation_identity::mark_submitted(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    match client.update_channel(fields) {
        Ok(view) if update_fields_match(&view, fields) => {
            mark_update_applied(config_root, operation_id, fields.channel_id)?;
            Ok(view.into())
        }
        Ok(_) => finish_update_unknown(config_root, operation_id),
        Err("managed_backend_rejected" | "managed_channel_not_found") => {
            finish_update_rejected(config_root, operation_id)
        }
        Err(_) => reconcile_channel_update(config_root, client, operation_id, fields),
    }
}

fn apply_channel_update_at<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    fields: &ManagedChannelUpdateFields,
) -> Result<ManagedChannelView, String> {
    let record = crate::operation_identity::load_operation(config_root, operation_id)
        .map_err(|error| error.code().to_string())?;
    if record.kind != crate::operation_identity::KIND_MANAGED_CHANNEL_UPDATE
        || record.subject != channel_subject(fields.channel_id)
        || record.input_digest != update_digest(fields)
    {
        return Err("operation_conflict".to_string());
    }
    if matches!(
        record.state,
        crate::operation_identity::OperationState::Registered
            | crate::operation_identity::OperationState::Submitted
            | crate::operation_identity::OperationState::OutcomeUnknown
    ) && crate::operation_identity::has_live_operation(
        config_root,
        crate::operation_identity::KIND_MANAGED_CHANNEL_UPDATE,
        &record.subject,
        operation_id,
    )
    .map_err(|error| error.code().to_string())?
    {
        return Err("operation_locked".to_string());
    }

    match record.state {
        crate::operation_identity::OperationState::Applied => match client.list_channels() {
            Ok(channels) => match channels
                .iter()
                .find(|channel| channel.id == fields.channel_id)
            {
                Some(view) if update_fields_match(view, fields) => Ok(view.clone().into()),
                _ => Err("operation_conflict".to_string()),
            },
            Err(_) => Err("operation_outcome_unknown".to_string()),
        },
        crate::operation_identity::OperationState::Rejected => {
            Err("operation_conflict".to_string())
        }
        crate::operation_identity::OperationState::Registered => {
            dispatch_channel_update(config_root, client, operation_id, fields)
        }
        crate::operation_identity::OperationState::Submitted
        | crate::operation_identity::OperationState::OutcomeUnknown => {
            // Read back before dispatching again: matching fields prove the
            // earlier attempt landed. Still-old values mean it did not, so an
            // idempotent update completes the original operation. A failed
            // read-back never dispatches.
            match client.list_channels() {
                Ok(channels) => match channels
                    .iter()
                    .find(|channel| channel.id == fields.channel_id)
                {
                    Some(view) if update_fields_match(view, fields) => {
                        mark_update_applied(config_root, operation_id, fields.channel_id)?;
                        Ok(view.clone().into())
                    }
                    Some(_) => dispatch_channel_update(config_root, client, operation_id, fields),
                    None => finish_update_unknown(config_root, operation_id),
                },
                Err(_) => finish_update_unknown(config_root, operation_id),
            }
        }
    }
}

/// List managed channels without key material. Read-only.
#[tauri::command]
pub(crate) fn managed_channel_list(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
) -> Result<Vec<ManagedChannelView>, &'static str> {
    require_main_webview(&webview)?;
    backend
        .managed_channel_list()
        .map(|channels| channels.into_iter().map(ManagedChannelView::from).collect())
}

fn trial_models(channel: &ManagedChannel) -> Vec<String> {
    channel
        .models
        .split(',')
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_owned)
        .collect()
}

fn trial_revision(instance: &str, channel: &ManagedChannel) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"clasho-managed-channel-trial-v1");
    for part in [
        instance.as_bytes(),
        channel.id.to_string().as_bytes(),
        channel.name.as_bytes(),
        channel.status.to_string().as_bytes(),
        channel.channel_type.to_string().as_bytes(),
        channel.group.as_bytes(),
        channel.models.as_bytes(),
        channel.base_url.as_bytes(),
    ] {
        hasher.update(b"\0");
        hasher.update(part);
    }
    format!("{:x}", hasher.finalize())
}

/// Preview one trial without sending anything. Opening or changing the panel
/// keeps the upstream count at zero.
#[tauri::command]
pub(crate) fn managed_channel_trial_preview(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    channel_id: i64,
) -> Result<ChannelTrialPreview, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    if channel_id <= 0 {
        return Err("invalid_channel_id".to_string());
    }
    let config_dir = crate::config::get_app_config_dir();
    let instance = crate::managed_newapi::load_instance_id(&config_dir)
        .map_err(|code| code.to_string())?
        .ok_or_else(|| "managed_backend_not_running".to_string())?;
    backend.trial_target().map_err(|code| code.to_string())?;
    let channel = backend
        .managed_channel_list()
        .map_err(|code| code.to_string())?
        .into_iter()
        .find(|channel| channel.id == channel_id)
        .ok_or_else(|| "managed_channel_not_found".to_string())?;
    let models = trial_models(&channel);
    let status = crate::managed_newapi::channel_credential_status(&config_dir, channel_id)
        .map_err(|error| credential_error(error).to_string())?;
    let verified = status
        .binding
        .as_ref()
        .is_some_and(|binding| binding.state == CredentialState::Verified);
    let reason = if channel.status != CHANNEL_STATUS_ENABLED {
        Some("channel_disabled")
    } else if models.is_empty() {
        Some("no_models")
    } else if !verified {
        Some("credential_not_verified")
    } else {
        None
    };
    Ok(ChannelTrialPreview {
        channel_id,
        backend_instance_id: instance.to_string(),
        model_options: models,
        config_revision: trial_revision(&instance.to_string(), &channel),
        credential_ref: status
            .binding
            .map(|binding| binding.credential_ref.as_str().to_owned()),
        credential_verified: verified,
        can_send: reason.is_none(),
        reason: reason.map(str::to_owned),
    })
}

/// Start one explicit trial. The credential is resolved before the thread
/// starts; the managed backend enforces the channel pin and one attempt.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub(crate) async fn managed_channel_start_trial(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    channel_id: i64,
    model: String,
    credential_ref: String,
    prompt: String,
    stream: bool,
    config_revision: String,
    on_event: tauri::ipc::Channel<ChannelTrialEvent>,
) -> Result<ChannelTrialStarted, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    if channel_id <= 0 {
        return Err("invalid_channel_id".to_string());
    }
    let config_dir = crate::config::get_app_config_dir();
    let instance = crate::managed_newapi::load_instance_id(&config_dir)
        .map_err(|code| code.to_string())?
        .ok_or_else(|| "managed_backend_not_running".to_string())?;
    let instance = instance.to_string();
    let channel = backend
        .managed_channel_list()
        .map_err(|code| code.to_string())?
        .into_iter()
        .find(|channel| channel.id == channel_id)
        .ok_or_else(|| "managed_channel_not_found".to_string())?;
    if channel.status != CHANNEL_STATUS_ENABLED {
        return Err("channel_disabled".to_string());
    }
    if !trial_models(&channel).iter().any(|option| option == &model) {
        return Err("model_not_in_channel".to_string());
    }
    let request = ChannelTrialRequest {
        channel_id,
        model,
        prompt,
        stream,
    };
    crate::managed_newapi::channel_trial::validate_request(&request).map_err(str::to_owned)?;
    if trial_revision(&instance, &channel) != config_revision {
        return Err("config_changed".to_string());
    }
    let store =
        ChannelCredentialStore::new(crate::managed_newapi::data_root(&config_dir), SystemVault);
    let reference = CredentialRef::parse(&credential_ref)
        .map_err(|error| credential_error(error).to_string())?;
    let secret = store
        .resolve(
            &instance,
            channel_id,
            CredentialPurpose::ChannelTrial,
            &reference,
        )
        .map_err(|error| credential_error(error).to_string())?;
    let backend = Arc::clone(backend.inner());
    let trial_id = Uuid::new_v4().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    TRIALS
        .lock()
        .map_err(|_| "trial_registry_unavailable")?
        .insert(trial_id.clone(), Arc::clone(&cancel));
    let thread_trial_id = trial_id.clone();
    std::thread::spawn(move || {
        let result = backend.trial_target().and_then(|target| {
            crate::managed_newapi::channel_trial::send(
                target,
                &secret,
                &request,
                &cancel,
                |event| on_event.send(event).is_ok(),
            )
        });
        if let Err(code) = result {
            let _ = on_event.send(ChannelTrialEvent::Failed {
                code: code.to_string(),
            });
        }
        if let Ok(mut trials) = TRIALS.lock() {
            trials.remove(&thread_trial_id);
        }
    });
    Ok(ChannelTrialStarted { trial_id })
}

#[tauri::command]
pub(crate) fn managed_channel_cancel_trial(webview: Webview, trial_id: String) -> bool {
    if require_main_webview(&webview).is_err() || Uuid::parse_str(&trial_id).is_err() {
        return false;
    }
    let Ok(trials) = TRIALS.lock() else {
        return false;
    };
    let Some(cancel) = trials.get(&trial_id) else {
        return false;
    };
    cancel.store(true, Ordering::Relaxed);
    true
}

/// Run one explicit administrator health probe. It is not a trial request and
/// never marks an Agent as verified.
#[tauri::command]
pub(crate) async fn managed_channel_test(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    channel_id: i64,
    model: Option<String>,
) -> Result<ManagedChannelTestResult, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    if channel_id <= 0 {
        return Err("invalid_channel_id".to_string());
    }
    let model = model.unwrap_or_default();
    let model = model.trim().to_string();
    if model.len() > 128 || model.chars().any(char::is_control) {
        return Err("invalid_channel_test_model".to_string());
    }
    let backend = Arc::clone(backend.inner());
    tauri::async_runtime::spawn_blocking(move || backend.managed_channel_test(channel_id, &model))
        .await
        .map_err(|_| "managed_channel_test_unavailable".to_string())?
        .map_err(|code| code.to_string())
}

fn valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

/// Look up one consumed request by its backend request id.
#[tauri::command]
pub(crate) async fn managed_request_lookup(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    request_id: String,
) -> Result<ManagedRequestRecord, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    let request_id = request_id.trim().to_string();
    if !valid_request_id(&request_id) {
        return Err("invalid_request_id".to_string());
    }
    let backend = Arc::clone(backend.inner());
    tauri::async_runtime::spawn_blocking(move || backend.managed_request_log(&request_id))
        .await
        .map_err(|_| "managed_backend_unavailable".to_string())?
        .map_err(|code| code.to_string())
}

/// Register one explicit enable/disable intent before any backend write.
#[tauri::command]
pub(crate) fn managed_channel_register_intent(
    webview: Webview,
    channel_id: i64,
    target_status: i64,
    intent_key: String,
) -> Result<ManagedChannelIntent, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    register_channel_intent_at(
        &crate::config::get_app_config_dir(),
        channel_id,
        target_status,
        &intent_key,
    )
    .map(|operation_id| ManagedChannelIntent { operation_id })
}

/// Apply the status change bound to a registered intent. Retrying the same
/// operation reconciles by readback and never re-dispatches blindly.
#[tauri::command]
pub(crate) fn managed_channel_apply_operation(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    operation_id: String,
    channel_id: i64,
    target_status: i64,
) -> Result<ManagedChannelStatusResult, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    apply_channel_status_at(
        &crate::config::get_app_config_dir(),
        backend.as_ref(),
        &operation_id,
        channel_id,
        target_status,
    )
}

/// Register one explicit channel-delete intent before any backend write.
#[tauri::command]
pub(crate) fn managed_channel_register_delete_intent(
    webview: Webview,
    channel_id: i64,
    intent_key: String,
) -> Result<ManagedChannelIntent, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    register_channel_delete_intent_at(
        &crate::config::get_app_config_dir(),
        channel_id,
        &intent_key,
    )
    .map(|operation_id| ManagedChannelIntent { operation_id })
}

/// Delete the channel bound to a registered intent. Retrying reconciles by
/// list read-back: an already-deleted channel is success, not a new write.
#[tauri::command]
pub(crate) fn managed_channel_apply_delete_operation(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    operation_id: String,
    channel_id: i64,
) -> Result<ManagedChannelDeleteResult, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    apply_channel_delete_at(
        &crate::config::get_app_config_dir(),
        backend.as_ref(),
        &operation_id,
        channel_id,
    )
}

/// Register one explicit channel-create intent before any backend write.
#[tauri::command]
pub(crate) fn managed_channel_register_create_intent(
    webview: Webview,
    input: ManagedChannelCreateFields,
    intent_key: String,
) -> Result<ManagedChannelIntent, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    register_channel_create_intent_at(&crate::config::get_app_config_dir(), &input, &intent_key)
        .map(|operation_id| ManagedChannelIntent { operation_id })
}

/// Create the channel bound to a registered intent. The key is used only
/// for this dispatch; retries reconcile by client token without it.
#[tauri::command]
pub(crate) fn managed_channel_apply_create_operation(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    operation_id: String,
    input: ManagedChannelCreateFields,
    key: String,
) -> Result<ManagedChannelView, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    apply_channel_create_at(
        &crate::config::get_app_config_dir(),
        backend.as_ref(),
        &operation_id,
        &input,
        &key,
    )
}

/// Register one explicit channel-update intent before any backend write.
#[tauri::command]
pub(crate) fn managed_channel_register_update_intent(
    webview: Webview,
    input: ManagedChannelUpdateFields,
    intent_key: String,
) -> Result<ManagedChannelIntent, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    register_channel_update_intent_at(&crate::config::get_app_config_dir(), &input, &intent_key)
        .map(|operation_id| ManagedChannelIntent { operation_id })
}

/// Update the channel bound to a registered intent. Retries reconcile by
/// list read-back and never resend a completed update blindly.
#[tauri::command]
pub(crate) fn managed_channel_apply_update_operation(
    webview: Webview,
    backend: State<'_, Arc<ManagedBackend>>,
    operation_id: String,
    input: ManagedChannelUpdateFields,
) -> Result<ManagedChannelView, String> {
    require_main_webview(&webview).map_err(|code| code.to_string())?;
    apply_channel_update_at(
        &crate::config::get_app_config_dir(),
        backend.as_ref(),
        &operation_id,
        &input,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation_identity::OperationState;
    use std::sync::Mutex as StdMutex;
    use tempfile::tempdir;

    #[test]
    fn request_id_validation_accepts_printable_ascii_and_rejects_controls() {
        assert!(valid_request_id("20261214-request-1"));
        assert!(valid_request_id("req_ABC.123"));
        assert!(!valid_request_id(""));
        assert!(!valid_request_id("has space"));
        assert!(!valid_request_id("line\nbreak"));
        assert!(!valid_request_id(&"x".repeat(129)));
    }

    #[test]
    fn trial_revision_binds_instance_and_channel_configuration() {
        let channel = FakeClient::channel(1);
        let revision = trial_revision("instance-a", &channel);
        assert_eq!(revision, trial_revision("instance-a", &channel));
        assert_ne!(revision, trial_revision("instance-b", &channel));
        let mut changed = channel.clone();
        changed.status = 2;
        assert_ne!(revision, trial_revision("instance-a", &changed));
        let mut changed = channel.clone();
        changed.models = "gpt-4,gpt-4o".to_string();
        assert_ne!(revision, trial_revision("instance-a", &changed));
        assert_eq!(
            trial_models(&changed),
            vec!["gpt-4".to_string(), "gpt-4o".to_string()]
        );
    }

    struct FakeClient {
        list_result: Result<Vec<ManagedChannel>, &'static str>,
        set_result: Result<i64, &'static str>,
        set_calls: StdMutex<Vec<(i64, i64)>>,
        delete_result: Result<(), &'static str>,
        delete_calls: StdMutex<Vec<i64>>,
        create_results: StdMutex<std::collections::VecDeque<Result<ManagedChannel, &'static str>>>,
        create_calls: StdMutex<Vec<bool>>,
        update_results: StdMutex<std::collections::VecDeque<Result<ManagedChannel, &'static str>>>,
        update_calls: StdMutex<Vec<ManagedChannelUpdateFields>>,
    }

    impl FakeClient {
        fn new(
            list_result: Result<Vec<ManagedChannel>, &'static str>,
            set_result: Result<i64, &'static str>,
        ) -> Self {
            Self {
                list_result,
                set_result,
                set_calls: StdMutex::new(Vec::new()),
                delete_result: Err("managed_backend_unavailable"),
                delete_calls: StdMutex::new(Vec::new()),
                create_results: StdMutex::new(std::collections::VecDeque::new()),
                create_calls: StdMutex::new(Vec::new()),
                update_results: StdMutex::new(std::collections::VecDeque::new()),
                update_calls: StdMutex::new(Vec::new()),
            }
        }
        fn channel(status: i64) -> ManagedChannel {
            ManagedChannel {
                id: 7,
                name: "alpha".to_string(),
                status,
                channel_type: 1,
                group: "default".to_string(),
                models: "gpt-4".to_string(),
                base_url: "https://upstream.test".to_string(),
                key_configured: true,
                usage_available: true,
                usage: Default::default(),
                tested_at: 0,
                response_time_ms: 0,
            }
        }
        fn created_channel() -> ManagedChannel {
            ManagedChannel {
                id: 42,
                name: "alpha".to_string(),
                status: 1,
                channel_type: 1,
                group: "default".to_string(),
                models: "gpt-4".to_string(),
                base_url: "https://upstream.test".to_string(),
                key_configured: true,
                usage_available: true,
                usage: Default::default(),
                tested_at: 0,
                response_time_ms: 0,
            }
        }
        fn create_fields() -> ManagedChannelCreateFields {
            ManagedChannelCreateFields {
                name: "alpha".to_string(),
                channel_type: 1,
                group: "default".to_string(),
                models: vec!["gpt-4".to_string()],
                base_url: "https://upstream.test".to_string(),
                status: 1,
            }
        }
        fn updated_channel() -> ManagedChannel {
            ManagedChannel {
                id: 7,
                name: "alpha-2".to_string(),
                status: 2,
                channel_type: 2,
                group: "team-a".to_string(),
                models: "gpt-4,gpt-4o".to_string(),
                base_url: "https://new.test".to_string(),
                key_configured: true,
                usage_available: true,
                usage: Default::default(),
                tested_at: 0,
                response_time_ms: 0,
            }
        }
        fn update_fields() -> ManagedChannelUpdateFields {
            ManagedChannelUpdateFields {
                channel_id: 7,
                name: "alpha-2".to_string(),
                channel_type: 2,
                group: "team-a".to_string(),
                models: vec!["gpt-4".to_string(), "gpt-4o".to_string()],
                base_url: "https://new.test".to_string(),
            }
        }
    }

    impl ChannelStatusClient for FakeClient {
        fn list_channels(&self) -> Result<Vec<ManagedChannel>, &'static str> {
            match &self.list_result {
                Ok(channels) => Ok(channels.clone()),
                Err(code) => Err(code),
            }
        }
        fn set_channel_status(&self, channel_id: i64, status: i64) -> Result<i64, &'static str> {
            self.set_calls.lock().unwrap().push((channel_id, status));
            self.set_result
        }
        fn delete_channel(&self, channel_id: i64) -> Result<(), &'static str> {
            self.delete_calls.lock().unwrap().push(channel_id);
            self.delete_result
        }
        fn create_channel(
            &self,
            _client_token: &str,
            _fields: &ManagedChannelCreateFields,
            key: &str,
        ) -> Result<ManagedChannel, &'static str> {
            self.create_calls.lock().unwrap().push(key.is_empty());
            self.create_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Err("managed_backend_unavailable"))
        }
        fn update_channel(
            &self,
            fields: &ManagedChannelUpdateFields,
        ) -> Result<ManagedChannel, &'static str> {
            self.update_calls.lock().unwrap().push(fields.clone());
            self.update_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Err("managed_backend_unavailable"))
        }
    }

    fn load_state(root: &Path, operation_id: &str) -> OperationState {
        crate::operation_identity::load_operation(root, operation_id)
            .unwrap()
            .state
    }

    #[test]
    fn update_register_and_apply_records_applied_after_readback() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![FakeClient::updated_channel()]), Ok(1));
        client
            .update_results
            .get_mut()
            .unwrap()
            .push_back(Ok(FakeClient::updated_channel()));
        let fields = FakeClient::update_fields();
        let operation_id =
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0001")
                .unwrap();
        let again = register_channel_update_intent_at(config.path(), &fields, "intent-update-0001")
            .unwrap();
        assert_eq!(operation_id, again);

        let result =
            apply_channel_update_at(config.path(), &client, &operation_id, &fields).unwrap();
        assert_eq!(result.name, "alpha-2");
        assert_eq!(result.group, "team-a");
        assert_eq!(result.models, "gpt-4,gpt-4o");
        assert_eq!(result.base_url, "https://new.test");
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
        assert_eq!(client.update_calls.lock().unwrap().len(), 1);

        // Retry after Applied reconciles by read-back without a second write.
        let retry =
            apply_channel_update_at(config.path(), &client, &operation_id, &fields).unwrap();
        assert_eq!(retry.name, "alpha-2");
        assert_eq!(client.update_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn update_readback_mismatch_stays_outcome_unknown_and_blocks_new_intent() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![FakeClient::channel(2)]), Ok(1));
        client
            .update_results
            .get_mut()
            .unwrap()
            .push_back(Ok(FakeClient::channel(2)));
        let fields = FakeClient::update_fields();
        let operation_id =
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0002")
                .unwrap();

        assert_eq!(
            apply_channel_update_at(config.path(), &client, &operation_id, &fields).unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
        assert_eq!(
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0003")
                .unwrap_err(),
            "operation_locked"
        );
    }

    #[test]
    fn update_definitive_rejection_marks_rejected() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .update_results
            .get_mut()
            .unwrap()
            .push_back(Err("managed_channel_not_found"));
        let fields = FakeClient::update_fields();
        let operation_id =
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0004")
                .unwrap();

        assert_eq!(
            apply_channel_update_at(config.path(), &client, &operation_id, &fields).unwrap_err(),
            "managed_backend_rejected"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Rejected
        );
    }

    #[test]
    fn update_transport_failure_reconciles_by_list_readback() {
        let config = tempdir().unwrap();
        // The lost response landed when the list is read back: resolve to
        // Applied without a second update dispatch.
        let mut client = FakeClient::new(Ok(vec![FakeClient::updated_channel()]), Ok(1));
        client
            .update_results
            .get_mut()
            .unwrap()
            .push_back(Err("managed_backend_unavailable"));
        let fields = FakeClient::update_fields();
        let operation_id =
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0005")
                .unwrap();

        let result =
            apply_channel_update_at(config.path(), &client, &operation_id, &fields).unwrap();
        assert_eq!(result.name, "alpha-2");
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
        assert_eq!(client.update_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn update_digest_binds_channel_and_fields() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        let fields = FakeClient::update_fields();
        let operation_id =
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0006")
                .unwrap();

        let mut changed = fields.clone();
        changed.name = "other".to_string();
        assert_eq!(
            apply_channel_update_at(config.path(), &client, &operation_id, &changed).unwrap_err(),
            "operation_conflict"
        );
        assert!(client.update_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn update_rejects_incomplete_fields() {
        let config = tempdir().unwrap();
        let mut fields = FakeClient::update_fields();
        fields.group = "  ".to_string();
        assert_eq!(
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0007")
                .unwrap_err(),
            "invalid_channel_update"
        );
        fields = FakeClient::update_fields();
        fields.models = vec![];
        assert_eq!(
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0008")
                .unwrap_err(),
            "invalid_channel_update"
        );
        fields = FakeClient::update_fields();
        fields.channel_id = 0;
        assert_eq!(
            register_channel_update_intent_at(config.path(), &fields, "intent-update-0009")
                .unwrap_err(),
            "invalid_channel_update"
        );
    }

    #[test]
    fn register_and_apply_records_applied_after_readback() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![FakeClient::channel(2)]), Ok(2));
        let operation_id =
            register_channel_intent_at(config.path(), 7, 2, "intent-channel-0001").unwrap();
        let again = register_channel_intent_at(config.path(), 7, 2, "intent-channel-0001").unwrap();
        assert_eq!(operation_id, again);

        let result = apply_channel_status_at(config.path(), &client, &operation_id, 7, 2).unwrap();
        assert_eq!(result.status, 2);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
        assert_eq!(*client.set_calls.lock().unwrap(), vec![(7, 2)]);

        // Retry after Applied reconciles by readback without a second write.
        let retry = apply_channel_status_at(config.path(), &client, &operation_id, 7, 2).unwrap();
        assert_eq!(retry.status, 2);
        assert_eq!(client.set_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn readback_mismatch_stays_outcome_unknown_and_blocks_new_intent() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![FakeClient::channel(2)]), Ok(1));
        let operation_id =
            register_channel_intent_at(config.path(), 7, 2, "intent-channel-0002").unwrap();

        assert_eq!(
            apply_channel_status_at(config.path(), &client, &operation_id, 7, 2).unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
        assert_eq!(
            register_channel_intent_at(config.path(), 7, 1, "intent-channel-0003").unwrap_err(),
            "operation_locked"
        );
    }

    #[test]
    fn definitive_rejection_marks_rejected_and_unlocks() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Err("managed_channel_not_found"));
        let operation_id =
            register_channel_intent_at(config.path(), 7, 2, "intent-channel-0004").unwrap();

        assert_eq!(
            apply_channel_status_at(config.path(), &client, &operation_id, 7, 2).unwrap_err(),
            "managed_channel_not_found"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Rejected
        );
        let next = register_channel_intent_at(config.path(), 7, 1, "intent-channel-0005").unwrap();
        assert_ne!(next, operation_id);
    }

    #[test]
    fn transport_failure_is_outcome_unknown_not_rejected() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Err("managed_backend_unavailable"));
        let operation_id =
            register_channel_intent_at(config.path(), 7, 2, "intent-channel-0006").unwrap();

        assert_eq!(
            apply_channel_status_at(config.path(), &client, &operation_id, 7, 2).unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
    }

    #[test]
    fn delete_records_applied_and_retry_reconciles_without_second_write() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![]), Ok(1));
        client.delete_result = Ok(());
        let operation_id =
            register_channel_delete_intent_at(config.path(), 7, "intent-channel-0010").unwrap();

        let result = apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap();
        assert!(result.deleted);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
        assert_eq!(*client.delete_calls.lock().unwrap(), vec![7]);

        let retry = apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap();
        assert!(retry.deleted);
        assert_eq!(client.delete_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn delete_transport_failure_reconciles_by_list_readback() {
        let config = tempdir().unwrap();
        // Channel already gone when the list is read back: the lost response
        // still resolves to Applied instead of a second delete attempt.
        let mut client = FakeClient::new(Ok(vec![]), Ok(1));
        client.delete_result = Err("managed_backend_unavailable");
        let operation_id =
            register_channel_delete_intent_at(config.path(), 7, "intent-channel-0011").unwrap();
        let result = apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap();
        assert!(result.deleted);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );

        // Channel still present and delete unreachable: outcome unknown.
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![FakeClient::channel(1)]), Ok(1));
        client.delete_result = Err("managed_channel_not_found");
        let operation_id =
            register_channel_delete_intent_at(config.path(), 7, "intent-channel-0012").unwrap();
        assert_eq!(
            apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
    }

    #[derive(Default)]
    struct RecordingCleanup {
        calls: StdMutex<Vec<(std::path::PathBuf, i64)>>,
    }

    impl ChannelCredentialCleanup for RecordingCleanup {
        fn revoke(&self, config_root: &Path, channel_id: i64) {
            self.calls
                .lock()
                .unwrap()
                .push((config_root.to_path_buf(), channel_id));
        }
    }

    #[test]
    fn delete_success_revokes_the_local_credential_binding() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![]), Ok(1));
        client.delete_result = Ok(());
        let cleanup = RecordingCleanup::default();
        let operation_id =
            register_channel_delete_intent_at(config.path(), 7, "intent-channel-0014").unwrap();

        let result =
            apply_channel_delete_at_with(config.path(), &client, &operation_id, 7, &cleanup)
                .unwrap();
        assert!(result.deleted);
        assert_eq!(
            *cleanup.calls.lock().unwrap(),
            vec![(config.path().to_path_buf(), 7)]
        );

        // A transport-lost retry that reads back as deleted must revoke again
        // idempotently at the store level.
        apply_channel_delete_at_with(config.path(), &client, &operation_id, 7, &cleanup).unwrap();
        assert_eq!(cleanup.calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn failed_delete_does_not_revoke_the_binding() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![FakeClient::channel(1)]), Ok(1));
        client.delete_result = Err("managed_channel_not_found");
        let cleanup = RecordingCleanup::default();
        let operation_id =
            register_channel_delete_intent_at(config.path(), 7, "intent-channel-0015").unwrap();

        assert_eq!(
            apply_channel_delete_at_with(config.path(), &client, &operation_id, 7, &cleanup)
                .unwrap_err(),
            "operation_outcome_unknown"
        );
        assert!(cleanup.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn delete_definitive_rejection_is_terminal() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![FakeClient::channel(1)]), Ok(1));
        client.delete_result = Err("managed_backend_rejected");
        let operation_id =
            register_channel_delete_intent_at(config.path(), 7, "intent-channel-0013").unwrap();

        assert_eq!(
            apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap_err(),
            "managed_backend_rejected"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Rejected
        );
        assert_eq!(
            register_channel_delete_intent_at(config.path(), 0, "intent-channel-0014").unwrap_err(),
            "invalid_channel_id"
        );
    }

    fn register_delete_unknown(config: &Path, intent_key: &str) -> String {
        let operation_id = register_channel_delete_intent_at(config, 7, intent_key).unwrap();
        crate::operation_identity::mark_submitted(config, &operation_id).unwrap();
        crate::operation_identity::mark_outcome_unknown(config, &operation_id).unwrap();
        operation_id
    }

    #[test]
    fn recovery_unknown_absent_never_redispatches() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![]), Ok(1));
        client.delete_result = Err("managed_backend_unavailable");
        let operation_id = register_delete_unknown(config.path(), "intent-channel-0020");

        let result = apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap();
        assert!(result.deleted);
        assert!(client.delete_calls.lock().unwrap().is_empty());
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
    }

    #[test]
    fn recovery_unknown_present_dispatches_once() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Ok(vec![FakeClient::channel(1)]), Ok(1));
        client.delete_result = Ok(());
        let operation_id = register_delete_unknown(config.path(), "intent-channel-0021");

        let result = apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap();
        assert!(result.deleted);
        assert_eq!(*client.delete_calls.lock().unwrap(), vec![7]);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
    }

    #[test]
    fn recovery_unknown_list_failure_never_dispatches() {
        let config = tempdir().unwrap();
        let mut client = FakeClient::new(Err("managed_backend_unavailable"), Ok(1));
        client.delete_result = Ok(());
        let operation_id = register_delete_unknown(config.path(), "intent-channel-0022");

        assert_eq!(
            apply_channel_delete_at(config.path(), &client, &operation_id, 7).unwrap_err(),
            "operation_outcome_unknown"
        );
        assert!(client.delete_calls.lock().unwrap().is_empty());
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
    }

    #[test]
    fn create_records_applied_after_field_readback() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Ok(FakeClient::created_channel()));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0030")
                .unwrap();

        let view =
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap();
        assert_eq!(view.id, 42);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
        assert_eq!(*client.create_calls.lock().unwrap(), vec![false]);

        // Retry reconciles by token replay: no key needed, no second Applied write.
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Ok(FakeClient::created_channel()));
        let retry =
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "").unwrap();
        assert_eq!(retry.id, 42);
        assert_eq!(*client.create_calls.lock().unwrap(), vec![false, true]);
    }

    #[test]
    fn create_transport_failure_reconciles_by_token_replay() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_backend_unavailable"));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Ok(FakeClient::created_channel()));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0031")
                .unwrap();

        let view =
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap();
        assert_eq!(view.id, 42);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
        assert_eq!(*client.create_calls.lock().unwrap(), vec![false, true]);
    }

    #[test]
    fn create_recovery_dispatches_only_after_key_required_proves_absent() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_channel_key_required"));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Ok(FakeClient::created_channel()));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0032")
                .unwrap();
        crate::operation_identity::mark_submitted(config.path(), &operation_id).unwrap();
        crate::operation_identity::mark_outcome_unknown(config.path(), &operation_id).unwrap();

        let view =
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap();
        assert_eq!(view.id, 42);
        assert_eq!(*client.create_calls.lock().unwrap(), vec![true, false]);
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
    }

    #[test]
    fn create_mismatch_and_definitive_rejection() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        let mut mismatch = FakeClient::created_channel();
        mismatch.name = "other".to_string();
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Ok(mismatch));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0033")
                .unwrap();
        assert_eq!(
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );

        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_backend_rejected"));
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0034")
                .unwrap();
        assert_eq!(
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap_err(),
            "managed_backend_rejected"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Rejected
        );

        let mut invalid = fields.clone();
        invalid.status = 3;
        assert_eq!(
            register_channel_create_intent_at(config.path(), &invalid, "intent-channel-0035")
                .unwrap_err(),
            "invalid_channel_create"
        );
    }

    #[test]
    fn create_dispatch_reconcile_redispatches_only_on_key_required() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_backend_unavailable"));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_channel_key_required"));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Ok(FakeClient::created_channel()));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0040")
                .unwrap();

        let view =
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap();
        assert_eq!(view.id, 42);
        assert_eq!(
            *client.create_calls.lock().unwrap(),
            vec![false, true, false]
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::Applied
        );
    }

    #[test]
    fn create_replay_rejection_stays_unknown() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_backend_unavailable"));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_backend_rejected"));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0041")
                .unwrap();

        // The empty-key replay was refused, which proves nothing about the
        // first dispatch: stay unknown and never dispatch again here.
        assert_eq!(
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
        assert_eq!(*client.create_calls.lock().unwrap(), vec![false, true]);
    }

    #[test]
    fn create_recovery_replay_rejection_stays_unknown() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        client
            .create_results
            .lock()
            .unwrap()
            .push_back(Err("managed_backend_rejected"));
        let fields = FakeClient::create_fields();
        let operation_id =
            register_channel_create_intent_at(config.path(), &fields, "intent-channel-0042")
                .unwrap();
        crate::operation_identity::mark_submitted(config.path(), &operation_id).unwrap();
        crate::operation_identity::mark_outcome_unknown(config.path(), &operation_id).unwrap();

        // Replay refused: the channel may still have been created by the
        // unknown attempt, so stay unknown and do not dispatch with the key.
        assert_eq!(
            apply_channel_create_at(config.path(), &client, &operation_id, &fields, "sk-secret")
                .unwrap_err(),
            "operation_outcome_unknown"
        );
        assert_eq!(
            load_state(config.path(), &operation_id),
            OperationState::OutcomeUnknown
        );
        assert_eq!(*client.create_calls.lock().unwrap(), vec![true]);
    }

    #[test]
    fn create_digest_distinguishes_field_boundaries() {
        let config = tempdir().unwrap();
        let mut a = FakeClient::create_fields();
        a.models = vec!["a|b".to_string()];
        a.base_url = "c".to_string();
        let mut b = FakeClient::create_fields();
        b.models = vec!["a".to_string()];
        b.base_url = "b|c".to_string();
        assert_ne!(create_digest(&a), create_digest(&b));

        let first =
            register_channel_create_intent_at(config.path(), &a, "intent-channel-0050").unwrap();
        assert_eq!(
            register_channel_create_intent_at(config.path(), &b, "intent-channel-0050")
                .unwrap_err(),
            "intent_conflict"
        );
        assert_eq!(
            register_channel_create_intent_at(config.path(), &a, "intent-channel-0050").unwrap(),
            first
        );
    }

    #[test]
    fn apply_rejects_a_binding_mismatch_without_dispatch() {
        let config = tempdir().unwrap();
        let client = FakeClient::new(Ok(vec![]), Ok(1));
        let operation_id =
            register_channel_intent_at(config.path(), 7, 2, "intent-channel-0007").unwrap();

        assert_eq!(
            apply_channel_status_at(config.path(), &client, &operation_id, 7, 1).unwrap_err(),
            "operation_conflict"
        );
        assert!(client.set_calls.lock().unwrap().is_empty());
        assert_eq!(
            register_channel_intent_at(config.path(), 7, 3, "intent-channel-0008").unwrap_err(),
            "invalid_channel_status"
        );
    }
}
