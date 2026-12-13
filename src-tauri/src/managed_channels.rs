//! Managed channel enable/disable with persistent operation identity.
//!
//! Mirrors the Pi takeover lifecycle: the frontend mints one intent key per
//! user action, native registers the binding before any backend write, and
//! apply runs only by the returned operation id. The write itself goes
//! through the supervisor's pinned-TLS client; `Applied` is recorded only
//! after the backend reads back the target status.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{webview::Webview, State};

use crate::managed_newapi::{ManagedBackend, ManagedChannel};

pub(crate) const CHANNEL_STATUS_ENABLED: i64 = 1;
pub(crate) const CHANNEL_STATUS_MANUALLY_DISABLED: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedChannelView {
    pub id: i64,
    pub name: String,
    pub status: i64,
    #[serde(rename = "type")]
    pub channel_type: i64,
    pub group: String,
}

impl From<ManagedChannel> for ManagedChannelView {
    fn from(channel: ManagedChannel) -> Self {
        Self {
            id: channel.id,
            name: channel.name,
            status: channel.status,
            channel_type: channel.channel_type,
            group: channel.group,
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

fn apply_channel_delete_at<C: ChannelStatusClient>(
    config_root: &Path,
    client: &C,
    operation_id: &str,
    channel_id: i64,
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

    match record.state {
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
        crate::operation_identity::OperationState::Registered
        | crate::operation_identity::OperationState::Submitted
        | crate::operation_identity::OperationState::OutcomeUnknown => {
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
                            let _ = crate::operation_identity::mark_outcome_unknown(
                                config_root,
                                operation_id,
                            );
                            Err("operation_outcome_unknown".to_string())
                        }
                    }
                }
                Err(_) => reconcile_channel_deleted(config_root, client, operation_id, channel_id),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation_identity::OperationState;
    use std::sync::Mutex as StdMutex;
    use tempfile::tempdir;

    struct FakeClient {
        list_result: Result<Vec<ManagedChannel>, &'static str>,
        set_result: Result<i64, &'static str>,
        set_calls: StdMutex<Vec<(i64, i64)>>,
        delete_result: Result<(), &'static str>,
        delete_calls: StdMutex<Vec<i64>>,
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
            }
        }
        fn channel(status: i64) -> ManagedChannel {
            ManagedChannel {
                id: 7,
                name: "alpha".to_string(),
                status,
                channel_type: 1,
                group: "default".to_string(),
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
    }

    fn load_state(root: &Path, operation_id: &str) -> OperationState {
        crate::operation_identity::load_operation(root, operation_id)
            .unwrap()
            .state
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
