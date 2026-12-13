//! Persistent operation identity for Pi takeover apply.
//!
//! The store keeps a per-config-root authority id plus a ledger of intents and
//! operations. Intents make retries idempotent: the same intent key with the
//! same binding resolves to the same operation, while a diverging binding is a
//! conflict. A live operation (submitted or outcome unknown) for the same
//! kind/subject blocks a new intent so an unreadable write is never silently
//! duplicated.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const KIND_PI_TAKEOVER_APPLY: &str = "pi_takeover.apply";
pub(crate) const KIND_MANAGED_CHANNEL_SET_STATUS: &str = "managed_channel.set_status";
pub(crate) const KIND_MANAGED_CHANNEL_DELETE: &str = "managed_channel.delete";
pub(crate) const KIND_MANAGED_CHANNEL_CREATE: &str = "managed_channel.create";
pub(crate) const KIND_MANAGED_CHANNEL_UPDATE: &str = "managed_channel.update";

const SCHEMA_VERSION: u32 = 1;
const INTENT_KEY_MIN_LEN: usize = 16;
const INTENT_KEY_MAX_LEN: usize = 128;

static LEDGER_LOCK: Mutex<()> = Mutex::new(());

fn lock_ledger() -> MutexGuard<'static, ()> {
    LEDGER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OperationState {
    Registered,
    Submitted,
    Applied,
    Rejected,
    OutcomeUnknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OperationRecord {
    pub(crate) operation_id: String,
    pub(crate) authority_id: String,
    pub(crate) intent_key: String,
    pub(crate) kind: String,
    pub(crate) subject: String,
    pub(crate) input_digest: String,
    pub(crate) state: OperationState,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) readback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IdentityError {
    IntentKeyInvalid,
    IntentConflict,
    OperationLocked,
    OperationNotFound,
    OperationConflict,
    AuthorityMissing,
    AuthorityMismatch,
    LedgerCorrupt,
    OperationLogFailed(String),
}

impl IdentityError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            IdentityError::IntentKeyInvalid => "intent_key_invalid",
            IdentityError::IntentConflict => "intent_conflict",
            IdentityError::OperationLocked => "operation_locked",
            IdentityError::OperationNotFound => "operation_not_found",
            IdentityError::OperationConflict => "operation_conflict",
            IdentityError::AuthorityMissing => "authority_missing",
            IdentityError::AuthorityMismatch => "authority_mismatch",
            IdentityError::LedgerCorrupt => "ledger_corrupt",
            IdentityError::OperationLogFailed(_) => "operation_log_failed",
        }
    }
}

impl std::fmt::Display for IdentityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdentityError::IntentKeyInvalid => write!(
                f,
                "intent key must be {INTENT_KEY_MIN_LEN}..={INTENT_KEY_MAX_LEN} ascii alphanumeric, '_' or '-'"
            ),
            IdentityError::IntentConflict => {
                write!(f, "intent key is already bound to a different operation")
            }
            IdentityError::OperationLocked => write!(
                f,
                "a submitted or outcome-unknown operation already exists for this subject"
            ),
            IdentityError::OperationNotFound => write!(f, "operation not found"),
            IdentityError::OperationConflict => {
                write!(f, "operation state does not allow this transition")
            }
            IdentityError::AuthorityMissing => {
                write!(f, "operation ledger exists without an authority id")
            }
            IdentityError::AuthorityMismatch => {
                write!(f, "operation ledger authority does not match the stored authority")
            }
            IdentityError::LedgerCorrupt => write!(f, "operation ledger is corrupt"),
            IdentityError::OperationLogFailed(detail) => {
                write!(f, "operation identity write failed: {detail}")
            }
        }
    }
}

impl std::error::Error for IdentityError {}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthorityFile {
    schema_version: u32,
    authority_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntentBinding {
    kind: String,
    subject: String,
    input_digest: String,
    operation_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerFile {
    schema_version: u32,
    authority_id: String,
    operations: BTreeMap<String, OperationRecord>,
    intents: BTreeMap<String, IntentBinding>,
}

struct Store {
    authority_id: String,
    ledger: LedgerFile,
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn validate_intent_key(intent_key: &str) -> Result<(), IdentityError> {
    if intent_key.len() < INTENT_KEY_MIN_LEN || intent_key.len() > INTENT_KEY_MAX_LEN {
        return Err(IdentityError::IntentKeyInvalid);
    }
    let valid = intent_key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !valid {
        return Err(IdentityError::IntentKeyInvalid);
    }
    Ok(())
}

fn operations_dir(config_root: &Path) -> PathBuf {
    config_root.join("operations")
}

fn authority_path(config_root: &Path) -> PathBuf {
    operations_dir(config_root).join("authority.json")
}

fn ledger_path(config_root: &Path) -> PathBuf {
    operations_dir(config_root).join("ledger.json")
}

fn path_exists(path: &Path) -> Result<bool, IdentityError> {
    path.try_exists()
        .map_err(|e| IdentityError::OperationLogFailed(format!("stat {}: {e}", path.display())))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), IdentityError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| {
        IdentityError::OperationLogFailed(format!("serialize {}: {e}", path.display()))
    })?;
    crate::config::atomic_write_private(path, &bytes)
        .map_err(|e| IdentityError::OperationLogFailed(format!("write {}: {e}", path.display())))
}

fn read_authority(config_root: &Path) -> Result<AuthorityFile, IdentityError> {
    let path = authority_path(config_root);
    let bytes = std::fs::read(&path)
        .map_err(|e| IdentityError::OperationLogFailed(format!("read {}: {e}", path.display())))?;
    let file: AuthorityFile =
        serde_json::from_slice(&bytes).map_err(|_| IdentityError::AuthorityMismatch)?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(IdentityError::AuthorityMismatch);
    }
    Ok(file)
}

fn read_ledger(config_root: &Path) -> Result<LedgerFile, IdentityError> {
    let path = ledger_path(config_root);
    let bytes = std::fs::read(&path)
        .map_err(|e| IdentityError::OperationLogFailed(format!("read {}: {e}", path.display())))?;
    let file: LedgerFile =
        serde_json::from_slice(&bytes).map_err(|_| IdentityError::LedgerCorrupt)?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(IdentityError::LedgerCorrupt);
    }
    Ok(file)
}

/// Loads the authority/ledger pair. Only `register_intent` initializes the pair;
/// every other entry point requires existing state.
fn load_store(config_root: &Path, initialize: bool) -> Result<Store, IdentityError> {
    let dir = operations_dir(config_root);
    let authority_file = authority_path(config_root);
    let ledger_file = ledger_path(config_root);

    let has_authority = path_exists(&authority_file)?;
    let has_ledger = path_exists(&ledger_file)?;

    if !has_authority && !has_ledger {
        if !initialize {
            return Err(IdentityError::OperationNotFound);
        }
        std::fs::create_dir_all(&dir).map_err(|e| {
            IdentityError::OperationLogFailed(format!("create {}: {e}", dir.display()))
        })?;
        let authority_id = Uuid::new_v4().to_string();
        let ledger = LedgerFile {
            schema_version: SCHEMA_VERSION,
            authority_id: authority_id.clone(),
            operations: BTreeMap::new(),
            intents: BTreeMap::new(),
        };
        // Ledger first, authority second: a crash in between leaves a ledger
        // without authority, which blocks instead of regenerating.
        write_json(&ledger_file, &ledger)?;
        write_json(
            &authority_file,
            &AuthorityFile {
                schema_version: SCHEMA_VERSION,
                authority_id: authority_id.clone(),
            },
        )?;
        return Ok(Store {
            authority_id,
            ledger,
        });
    }

    if !has_authority {
        return Err(IdentityError::AuthorityMissing);
    }
    if !has_ledger {
        return Err(IdentityError::LedgerCorrupt);
    }

    let authority = read_authority(config_root)?;
    let ledger = read_ledger(config_root)?;
    if ledger.authority_id != authority.authority_id {
        return Err(IdentityError::AuthorityMismatch);
    }

    Ok(Store {
        authority_id: authority.authority_id,
        ledger,
    })
}

fn persist_ledger(config_root: &Path, ledger: &LedgerFile) -> Result<(), IdentityError> {
    write_json(&ledger_path(config_root), ledger)
}

fn update_operation(
    config_root: &Path,
    operation_id: &str,
    apply: impl FnOnce(&mut OperationRecord) -> Result<bool, IdentityError>,
) -> Result<OperationRecord, IdentityError> {
    let _guard = lock_ledger();
    let mut store = load_store(config_root, false)?;
    let record = store
        .ledger
        .operations
        .get_mut(operation_id)
        .ok_or(IdentityError::OperationNotFound)?;
    let changed = apply(record)?;
    let result = record.clone();
    if changed {
        persist_ledger(config_root, &store.ledger)?;
    }
    Ok(result)
}

/// Registers an intent. The first call for a binding creates the operation and
/// the persistent authority/ledger pair.
pub(crate) fn register_intent(
    config_root: &Path,
    intent_key: &str,
    kind: &str,
    subject: &str,
    input_digest: &str,
) -> Result<OperationRecord, IdentityError> {
    validate_intent_key(intent_key)?;

    let _guard = lock_ledger();
    let mut store = load_store(config_root, true)?;

    if let Some(binding) = store.ledger.intents.get(intent_key) {
        if binding.kind == kind
            && binding.subject == subject
            && binding.input_digest == input_digest
        {
            return store
                .ledger
                .operations
                .get(&binding.operation_id)
                .cloned()
                .ok_or(IdentityError::LedgerCorrupt);
        }
        return Err(IdentityError::IntentConflict);
    }

    let locked = store.ledger.operations.values().any(|operation| {
        operation.kind == kind
            && operation.subject == subject
            && matches!(
                operation.state,
                OperationState::Submitted | OperationState::OutcomeUnknown
            )
    });
    if locked {
        return Err(IdentityError::OperationLocked);
    }

    let now = now_rfc3339();
    let record = OperationRecord {
        operation_id: Uuid::new_v4().to_string(),
        authority_id: store.authority_id.clone(),
        intent_key: intent_key.to_string(),
        kind: kind.to_string(),
        subject: subject.to_string(),
        input_digest: input_digest.to_string(),
        state: OperationState::Registered,
        created_at: now.clone(),
        updated_at: now,
        readback: None,
    };

    store.ledger.intents.insert(
        intent_key.to_string(),
        IntentBinding {
            kind: kind.to_string(),
            subject: subject.to_string(),
            input_digest: input_digest.to_string(),
            operation_id: record.operation_id.clone(),
        },
    );
    store
        .ledger
        .operations
        .insert(record.operation_id.clone(), record.clone());
    persist_ledger(config_root, &store.ledger)?;
    Ok(record)
}

pub(crate) fn find_intent(
    config_root: &Path,
    intent_key: &str,
    kind: &str,
    subject: &str,
    input_digest: &str,
) -> Result<Option<OperationRecord>, IdentityError> {
    validate_intent_key(intent_key)?;
    let _guard = lock_ledger();
    let store = match load_store(config_root, false) {
        Ok(store) => store,
        Err(IdentityError::OperationNotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    match store.ledger.intents.get(intent_key) {
        None => Ok(None),
        Some(binding)
            if binding.kind == kind
                && binding.subject == subject
                && binding.input_digest == input_digest =>
        {
            store
                .ledger
                .operations
                .get(&binding.operation_id)
                .cloned()
                .map(Some)
                .ok_or(IdentityError::LedgerCorrupt)
        }
        Some(_) => Err(IdentityError::IntentConflict),
    }
}

pub(crate) fn has_live_operation(
    config_root: &Path,
    kind: &str,
    subject: &str,
    exclude_operation_id: &str,
) -> Result<bool, IdentityError> {
    let _guard = lock_ledger();
    let store = match load_store(config_root, false) {
        Ok(store) => store,
        Err(IdentityError::OperationNotFound) => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(store.ledger.operations.values().any(|operation| {
        operation.operation_id != exclude_operation_id
            && operation.kind == kind
            && operation.subject == subject
            && matches!(
                operation.state,
                OperationState::Submitted | OperationState::OutcomeUnknown
            )
    }))
}

pub(crate) fn load_operation(
    config_root: &Path,
    operation_id: &str,
) -> Result<OperationRecord, IdentityError> {
    let _guard = lock_ledger();
    let store = load_store(config_root, false)?;
    store
        .ledger
        .operations
        .get(operation_id)
        .cloned()
        .ok_or(IdentityError::OperationNotFound)
}

pub(crate) fn mark_submitted(
    config_root: &Path,
    operation_id: &str,
) -> Result<OperationRecord, IdentityError> {
    let now = now_rfc3339();
    update_operation(config_root, operation_id, move |record| {
        match record.state {
            OperationState::Registered | OperationState::OutcomeUnknown => {
                record.state = OperationState::Submitted;
                record.updated_at = now;
                Ok(true)
            }
            OperationState::Submitted => Ok(false),
            OperationState::Applied | OperationState::Rejected => {
                Err(IdentityError::OperationConflict)
            }
        }
    })
}

pub(crate) fn mark_rejected(
    config_root: &Path,
    operation_id: &str,
) -> Result<OperationRecord, IdentityError> {
    let now = now_rfc3339();
    update_operation(config_root, operation_id, move |record| {
        match record.state {
            OperationState::Registered | OperationState::Submitted => {
                record.state = OperationState::Rejected;
                record.updated_at = now;
                Ok(true)
            }
            OperationState::Rejected => Ok(false),
            OperationState::Applied | OperationState::OutcomeUnknown => {
                Err(IdentityError::OperationConflict)
            }
        }
    })
}

pub(crate) fn mark_applied(
    config_root: &Path,
    operation_id: &str,
    readback: &str,
) -> Result<OperationRecord, IdentityError> {
    let now = now_rfc3339();
    let readback = readback.to_string();
    update_operation(config_root, operation_id, move |record| {
        match record.state {
            OperationState::Submitted | OperationState::OutcomeUnknown => {
                record.state = OperationState::Applied;
                record.readback = Some(readback);
                record.updated_at = now;
                Ok(true)
            }
            OperationState::Applied => {
                if record.readback.as_deref() == Some(readback.as_str()) {
                    Ok(false)
                } else {
                    Err(IdentityError::OperationConflict)
                }
            }
            // Registration alone is not a dispatch: the write attempt must be
            // recorded (submitted) before its readback can be applied.
            OperationState::Registered | OperationState::Rejected => {
                Err(IdentityError::OperationConflict)
            }
        }
    })
}

pub(crate) fn mark_outcome_unknown(
    config_root: &Path,
    operation_id: &str,
) -> Result<OperationRecord, IdentityError> {
    let now = now_rfc3339();
    update_operation(config_root, operation_id, move |record| {
        match record.state {
            OperationState::Registered | OperationState::Submitted => {
                record.state = OperationState::OutcomeUnknown;
                record.updated_at = now;
                Ok(true)
            }
            OperationState::OutcomeUnknown => Ok(false),
            OperationState::Applied | OperationState::Rejected => {
                Err(IdentityError::OperationConflict)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    const KEY_A: &str = "intent-alpha-0001";
    const KEY_B: &str = "intent-beta-0002";
    const SUBJECT: &str = "pi-takeover";
    const DIGEST: &str = "sha256:abc123";

    fn register(root: &Path, key: &str) -> Result<OperationRecord, IdentityError> {
        register_intent(root, key, KIND_PI_TAKEOVER_APPLY, SUBJECT, DIGEST)
    }

    fn ledger_json(root: &Path) -> serde_json::Value {
        let text = fs::read_to_string(ledger_path(root)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn operation_count(root: &Path) -> usize {
        ledger_json(root)["operations"].as_object().unwrap().len()
    }

    fn write_state(root: &Path, authority: Option<&str>, ledger: Option<&str>) {
        fs::create_dir_all(operations_dir(root)).unwrap();
        if let Some(text) = authority {
            fs::write(authority_path(root), text).unwrap();
        }
        if let Some(text) = ledger {
            fs::write(ledger_path(root), text).unwrap();
        }
    }

    #[test]
    fn first_registration_creates_authority_and_ledger() {
        let temp = tempdir().unwrap();
        let root = temp.path();

        let record = register(root, KEY_A).unwrap();

        assert_eq!(record.state, OperationState::Registered);
        assert_eq!(record.intent_key, KEY_A);
        assert_eq!(record.kind, KIND_PI_TAKEOVER_APPLY);
        assert_eq!(record.subject, SUBJECT);
        assert_eq!(record.input_digest, DIGEST);
        assert!(record.readback.is_none());
        assert!(Uuid::parse_str(&record.operation_id).is_ok());
        assert!(Uuid::parse_str(&record.authority_id).is_ok());
        chrono::DateTime::parse_from_rfc3339(&record.created_at).unwrap();
        chrono::DateTime::parse_from_rfc3339(&record.updated_at).unwrap();

        let authority: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(authority_path(root)).unwrap()).unwrap();
        assert_eq!(authority["schemaVersion"], 1);
        assert_eq!(authority["authorityId"], record.authority_id.as_str());

        let ledger = ledger_json(root);
        assert_eq!(ledger["schemaVersion"], 1);
        assert_eq!(ledger["authorityId"], record.authority_id.as_str());
        assert_eq!(ledger["operations"].as_object().unwrap().len(), 1);
        assert_eq!(ledger["intents"].as_object().unwrap().len(), 1);
        assert_eq!(
            ledger["intents"][KEY_A]["operationId"],
            record.operation_id.as_str()
        );

        let loaded = load_operation(root, &record.operation_id).unwrap();
        assert_eq!(loaded, record);
    }

    #[test]
    fn same_intent_returns_same_operation() {
        let temp = tempdir().unwrap();
        let root = temp.path();

        let first = register(root, KEY_A).unwrap();
        let second = register(root, KEY_A).unwrap();

        assert_eq!(first.operation_id, second.operation_id);
        assert_eq!(operation_count(root), 1);
        assert_eq!(ledger_json(root)["intents"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn find_intent_returns_the_exact_binding_without_creating() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        assert_eq!(
            find_intent(root, KEY_A, KIND_PI_TAKEOVER_APPLY, SUBJECT, DIGEST).unwrap(),
            None
        );
        let record = register(root, KEY_A).unwrap();
        assert_eq!(
            find_intent(root, KEY_A, KIND_PI_TAKEOVER_APPLY, SUBJECT, DIGEST).unwrap(),
            Some(record.clone())
        );
        assert_eq!(
            find_intent(root, KEY_A, KIND_PI_TAKEOVER_APPLY, SUBJECT, "sha256:other")
                .unwrap_err()
                .code(),
            "intent_conflict"
        );
        assert_eq!(operation_count(root), 1);
        assert_eq!(
            find_intent(root, "short", KIND_PI_TAKEOVER_APPLY, SUBJECT, DIGEST)
                .unwrap_err()
                .code(),
            "intent_key_invalid"
        );
    }

    #[test]
    fn binding_change_is_intent_conflict_without_new_operations() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        register(root, KEY_A).unwrap();

        assert_eq!(
            register_intent(root, KEY_A, KIND_PI_TAKEOVER_APPLY, SUBJECT, "sha256:other")
                .unwrap_err()
                .code(),
            "intent_conflict"
        );
        assert_eq!(
            register_intent(root, KEY_A, KIND_PI_TAKEOVER_APPLY, "other-subject", DIGEST)
                .unwrap_err()
                .code(),
            "intent_conflict"
        );
        assert_eq!(
            register_intent(root, KEY_A, "pi_takeover.other", SUBJECT, DIGEST)
                .unwrap_err()
                .code(),
            "intent_conflict"
        );

        assert_eq!(operation_count(root), 1);
        assert_eq!(ledger_json(root)["intents"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn active_operation_blocks_new_intent_key() {
        let temp = tempdir().unwrap();
        let root = temp.path();

        let record = register(root, KEY_A).unwrap();

        // An applied operation no longer locks: dispatch first, then readback.
        mark_submitted(root, &record.operation_id).unwrap();
        let applied_before = mark_applied(root, &record.operation_id, "readback-1").unwrap();
        assert_eq!(applied_before.state, OperationState::Applied);
        let second = register(root, KEY_B).unwrap();
        assert_ne!(second.operation_id, record.operation_id);

        // Submitted and outcome-unknown states do lock.
        let third =
            register_intent(root, "intent-gamma-0003", "kind-2", "subject-2", DIGEST).unwrap();
        mark_submitted(root, &third.operation_id).unwrap();
        assert_eq!(
            register_intent(root, "intent-delta-0004", "kind-2", "subject-2", DIGEST)
                .unwrap_err()
                .code(),
            "operation_locked"
        );

        mark_outcome_unknown(root, &third.operation_id).unwrap();
        assert_eq!(
            register_intent(root, "intent-epsilon-0005", "kind-2", "subject-2", DIGEST)
                .unwrap_err()
                .code(),
            "operation_locked"
        );

        // Once the active operation is applied, a new key is allowed.
        mark_applied(root, &third.operation_id, "readback-2").unwrap();
        let fourth =
            register_intent(root, "intent-epsilon-0005", "kind-2", "subject-2", DIGEST).unwrap();
        assert_ne!(fourth.operation_id, third.operation_id);
        assert_eq!(operation_count(root), 4);
    }

    #[test]
    fn state_transitions_persist_across_reload() {
        let temp = tempdir().unwrap();
        let root = temp.path();

        let registered = register(root, KEY_A).unwrap();
        let id = registered.operation_id.clone();

        let submitted = mark_submitted(root, &id).unwrap();
        assert_eq!(submitted.state, OperationState::Submitted);
        assert_eq!(
            load_operation(root, &id).unwrap().state,
            OperationState::Submitted
        );

        // Submitted -> Submitted stays idempotent.
        assert_eq!(
            mark_submitted(root, &id).unwrap().state,
            OperationState::Submitted
        );

        let unknown = mark_outcome_unknown(root, &id).unwrap();
        assert_eq!(unknown.state, OperationState::OutcomeUnknown);
        assert_eq!(
            load_operation(root, &id).unwrap().state,
            OperationState::OutcomeUnknown
        );

        // OutcomeUnknown -> Submitted is allowed.
        assert_eq!(
            mark_submitted(root, &id).unwrap().state,
            OperationState::Submitted
        );

        let applied = mark_applied(root, &id, "readback-1").unwrap();
        assert_eq!(applied.state, OperationState::Applied);
        assert_eq!(applied.readback.as_deref(), Some("readback-1"));
        let reloaded = load_operation(root, &id).unwrap();
        assert_eq!(reloaded.state, OperationState::Applied);
        assert_eq!(reloaded.readback.as_deref(), Some("readback-1"));

        // Applied -> Applied only with the same readback.
        assert_eq!(
            mark_applied(root, &id, "readback-2").unwrap_err().code(),
            "operation_conflict"
        );
        assert_eq!(
            load_operation(root, &id).unwrap().readback.as_deref(),
            Some("readback-1")
        );
        assert_eq!(
            mark_applied(root, &id, "readback-1").unwrap().state,
            OperationState::Applied
        );

        // Applied must not downgrade.
        assert_eq!(
            mark_submitted(root, &id).unwrap_err().code(),
            "operation_conflict"
        );
        assert_eq!(
            mark_outcome_unknown(root, &id).unwrap_err().code(),
            "operation_conflict"
        );
        assert_eq!(
            load_operation(root, &id).unwrap().state,
            OperationState::Applied
        );
    }

    #[test]
    fn applied_requires_a_submitted_dispatch() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let record = register(root, KEY_A).unwrap();

        assert_eq!(
            mark_applied(root, &record.operation_id, "readback-1")
                .unwrap_err()
                .code(),
            "operation_conflict"
        );
        assert_eq!(
            load_operation(root, &record.operation_id).unwrap().state,
            OperationState::Registered
        );

        mark_submitted(root, &record.operation_id).unwrap();
        assert_eq!(
            mark_applied(root, &record.operation_id, "readback-1")
                .unwrap()
                .state,
            OperationState::Applied
        );
    }

    #[test]
    fn live_operation_detection_excludes_self_and_ignores_registered() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        assert!(
            !has_live_operation(root, KIND_PI_TAKEOVER_APPLY, SUBJECT, "missing-operation")
                .unwrap()
        );
        let first = register(root, KEY_A).unwrap();
        let second = register(root, KEY_B).unwrap();
        let live = |exclude: &str| {
            has_live_operation(root, KIND_PI_TAKEOVER_APPLY, SUBJECT, exclude).unwrap()
        };

        assert!(!live(&second.operation_id));
        mark_submitted(root, &first.operation_id).unwrap();
        assert!(live(&second.operation_id));
        assert!(!live(&first.operation_id));
        mark_outcome_unknown(root, &first.operation_id).unwrap();
        assert!(live(&second.operation_id));
        mark_submitted(root, &first.operation_id).unwrap();
        mark_rejected(root, &first.operation_id).unwrap();
        assert!(!live(&second.operation_id));
    }

    #[test]
    fn rejected_operation_is_terminal_and_unlocks_the_subject() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let record = register(root, KEY_A).unwrap();
        mark_submitted(root, &record.operation_id).unwrap();

        let rejected = mark_rejected(root, &record.operation_id).unwrap();
        assert_eq!(rejected.state, OperationState::Rejected);
        assert_eq!(
            load_operation(root, &record.operation_id).unwrap().state,
            OperationState::Rejected
        );
        assert_eq!(
            mark_rejected(root, &record.operation_id).unwrap().state,
            OperationState::Rejected
        );
        assert_eq!(
            mark_submitted(root, &record.operation_id)
                .unwrap_err()
                .code(),
            "operation_conflict"
        );
        assert_eq!(
            mark_applied(root, &record.operation_id, "readback")
                .unwrap_err()
                .code(),
            "operation_conflict"
        );
        assert_eq!(
            mark_outcome_unknown(root, &record.operation_id)
                .unwrap_err()
                .code(),
            "operation_conflict"
        );

        let next = register(root, KEY_B).unwrap();
        assert_ne!(next.operation_id, record.operation_id);
        assert_eq!(operation_count(root), 2);
    }

    #[test]
    fn missing_operation_is_reported() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let record = register(root, KEY_A).unwrap();

        assert_eq!(
            load_operation(root, &Uuid::new_v4().to_string())
                .unwrap_err()
                .code(),
            "operation_not_found"
        );
        assert_eq!(
            mark_submitted(root, &Uuid::new_v4().to_string())
                .unwrap_err()
                .code(),
            "operation_not_found"
        );

        let fresh = tempdir().unwrap();
        assert_eq!(
            load_operation(fresh.path(), &record.operation_id)
                .unwrap_err()
                .code(),
            "operation_not_found"
        );
    }

    #[test]
    fn authority_missing_blocks_instead_of_regenerating() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        register(root, KEY_A).unwrap();
        let ledger_before = fs::read(ledger_path(root)).unwrap();
        fs::remove_file(authority_path(root)).unwrap();

        let error = register(root, KEY_B).unwrap_err();
        assert_eq!(error.code(), "authority_missing");
        assert!(!authority_path(root).exists());
        assert_eq!(fs::read(ledger_path(root)).unwrap(), ledger_before);
        assert_eq!(operation_count(root), 1);
    }

    #[test]
    fn authority_mismatch_blocks_instead_of_regenerating() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let record = register(root, KEY_A).unwrap();
        let ledger_text = fs::read_to_string(ledger_path(root)).unwrap();
        let other_authority = Uuid::new_v4().to_string();

        write_state(
            root,
            Some(&format!(
                r#"{{"schemaVersion":1,"authorityId":"{other_authority}"}}"#
            )),
            Some(&ledger_text),
        );

        let error = register(root, KEY_B).unwrap_err();
        assert_eq!(error.code(), "authority_mismatch");

        let authority: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(authority_path(root)).unwrap()).unwrap();
        assert_eq!(authority["authorityId"], other_authority.as_str());
        assert_eq!(operation_count(root), 1);
        assert_eq!(record.authority_id, ledger_json(root)["authorityId"]);
    }

    #[test]
    fn corrupt_json_blocks_writes() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        register(root, KEY_A).unwrap();
        let authority_text = fs::read_to_string(authority_path(root)).unwrap();
        let good_ledger = fs::read_to_string(ledger_path(root)).unwrap();

        // Corrupt ledger, valid authority.
        write_state(root, Some(&authority_text), Some("{not json"));
        assert_eq!(register(root, KEY_B).unwrap_err().code(), "ledger_corrupt");
        assert_eq!(fs::read_to_string(ledger_path(root)).unwrap(), "{not json");
        assert_eq!(
            fs::read_to_string(authority_path(root)).unwrap(),
            authority_text
        );

        // Wrong ledger schema version.
        write_state(
            root,
            Some(&authority_text),
            Some(r#"{"schemaVersion":2,"authorityId":"x","operations":{},"intents":{}}"#),
        );
        assert_eq!(register(root, KEY_B).unwrap_err().code(), "ledger_corrupt");

        // Corrupt authority with a valid ledger.
        write_state(root, Some("not-json"), Some(&good_ledger));
        assert_eq!(
            register(root, KEY_B).unwrap_err().code(),
            "authority_mismatch"
        );

        // Wrong authority schema version.
        write_state(
            root,
            Some(r#"{"schemaVersion":2,"authorityId":"x"}"#),
            Some(&good_ledger),
        );
        assert_eq!(
            register(root, KEY_B).unwrap_err().code(),
            "authority_mismatch"
        );

        // Authority exists but the ledger is gone: block, do not regenerate.
        fs::remove_file(ledger_path(root)).unwrap();
        assert_eq!(register(root, KEY_B).unwrap_err().code(), "ledger_corrupt");
        assert!(!ledger_path(root).exists());
    }

    #[test]
    fn invalid_intent_key_rejected_before_write() {
        let temp = tempdir().unwrap();
        let root = temp.path();

        for invalid in [
            "",
            "short",
            "intent-key-has space",
            "intent-key-\u{e9}-0001",
            "intent-key-dot-0001.",
        ] {
            assert_eq!(
                register(root, invalid).unwrap_err().code(),
                "intent_key_invalid",
                "{invalid:?}"
            );
        }
        assert_eq!(
            register(root, &"a".repeat(INTENT_KEY_MAX_LEN + 1))
                .unwrap_err()
                .code(),
            "intent_key_invalid"
        );
        assert!(!operations_dir(root).exists());

        // Boundary lengths are accepted.
        let min = register_intent(
            root,
            &"a".repeat(INTENT_KEY_MIN_LEN),
            "kind-min",
            "s-min",
            DIGEST,
        )
        .unwrap();
        assert_eq!(min.state, OperationState::Registered);
        let max = register_intent(
            root,
            &"a".repeat(INTENT_KEY_MAX_LEN),
            "kind-max",
            "s-max",
            DIGEST,
        )
        .unwrap();
        assert_eq!(max.state, OperationState::Registered);
        assert_eq!(
            register(root, &"a".repeat(INTENT_KEY_MIN_LEN - 1))
                .unwrap_err()
                .code(),
            "intent_key_invalid"
        );
    }

    #[test]
    fn record_and_ledger_serialization_is_camel_case() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let record = register(root, KEY_A).unwrap();

        let value = serde_json::to_value(&record).unwrap();
        let object = value.as_object().unwrap();
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "authorityId",
                "createdAt",
                "inputDigest",
                "intentKey",
                "kind",
                "operationId",
                "readback",
                "state",
                "subject",
                "updatedAt",
            ]
        );
        assert_eq!(value["state"], "registered");

        mark_outcome_unknown(root, &record.operation_id).unwrap();
        let state = serde_json::to_value(load_operation(root, &record.operation_id).unwrap().state)
            .unwrap();
        assert_eq!(state, "outcome_unknown");

        let ledger = ledger_json(root);
        assert_eq!(ledger["schemaVersion"], 1);
        let intent = &ledger["intents"][KEY_A];
        for field in ["kind", "subject", "inputDigest", "operationId"] {
            assert!(intent.get(field).is_some(), "missing {field}");
        }
    }

    #[test]
    fn records_do_not_embed_paths_or_credentials() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let marker = root.file_name().unwrap().to_string_lossy().to_string();
        register(root, KEY_A).unwrap();

        let ledger_text = fs::read_to_string(ledger_path(root)).unwrap();
        assert!(!ledger_text.contains(&marker));
        assert!(!ledger_text.contains("operations/"));
        assert!(!ledger_text.contains("operations\\"));

        let record = load_operation(
            root,
            ledger_json(root)["operations"]
                .as_object()
                .unwrap()
                .keys()
                .next()
                .unwrap(),
        )
        .unwrap();
        let value = serde_json::to_value(&record).unwrap();
        assert_eq!(value["subject"], SUBJECT);
        assert_eq!(value["inputDigest"], DIGEST);
        assert_eq!(value.as_object().unwrap().len(), 10);
    }
}
