use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{ser::Serializer, Deserialize, Serialize};
use std::fmt;
use thiserror::Error;
use url::Url;
use uuid::Uuid;

/// Opaque key for a credential in the platform vault.
///
/// The key never contains the secret and is safe to persist in the site store.
#[derive(Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct CredentialRef(String);

impl CredentialRef {
    pub(crate) fn from_vault_key(value: String) -> Result<Self, VaultError> {
        if value.is_empty()
            || value.len() > 240
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
        {
            return Err(VaultError::InvalidReference);
        }
        Ok(Self(value))
    }

    pub(crate) fn expose_to_vault(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CredentialRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CredentialRef([redacted])")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SiteState {
    Disabled,
    Unsupported,
    NeedsAuth,
    NeedsUser,
    Scheduled,
    Running,
    Succeeded,
    AlreadyCheckedIn,
    RateLimited,
    Failed,
    PendingCleanup,
}

impl SiteState {
    pub(crate) fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::AlreadyCheckedIn | Self::NeedsUser | Self::RateLimited
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SiteEntry {
    pub id: Uuid,
    pub title: String,
    pub origin: Url,
    pub connector_id: Option<String>,
    pub credential_ref: Option<CredentialRef>,
    pub enabled: bool,
    pub local_time: NaiveTime,
    pub timezone: String,
    pub state: SiteState,
    pub next_run: Option<DateTime<Utc>>,
    pub last_run: Option<DateTime<Utc>>,
    pub last_reason: Option<PublicFailureReason>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PublicFailureReason {
    Network,
    Tls,
    InvalidResponse,
    Rejected,
    RateLimited,
    AuthenticationExpired,
    Captcha,
    Mfa,
    TermsChanged,
    AccountActionRequired,
    CredentialUnavailable,
    Internal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BookmarkRejectReason {
    UnsupportedScheme,
    EmbeddedCredentials,
    LocalOrPrivateAddress,
    QueryOrFragment,
    InvalidUrl,
    TooLong,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SiteCandidate {
    pub title: String,
    pub origin: String,
    pub folder_path: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RejectedBookmark {
    pub title: String,
    pub reason: BookmarkRejectReason,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BookmarkImportPreview {
    pub candidates: Vec<SiteCandidate>,
    pub rejected: Vec<RejectedBookmark>,
    pub duplicate_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BookmarkPreviewView {
    pub preview_id: Uuid,
    pub candidates: Vec<SiteCandidate>,
    pub rejected: Vec<RejectedBookmark>,
    pub duplicate_count: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct TimedBookmarkPreview {
    pub expires_at: DateTime<Utc>,
    pub preview: BookmarkImportPreview,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BookmarkImportError {
    InvalidJson,
    UnsupportedFormat,
    TooLarge,
    TooManyNodes,
    TooDeep,
    Io,
    UnsafeFile,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BookmarkCommandError {
    AccessDenied,
    PickerFailed,
    UnsafeFile,
    ReadFailed,
    InvalidPreview,
    PreviewExpired,
    InvalidSelection,
    Store(StoreError),
    Parse(BookmarkImportError),
}

impl BookmarkCommandError {
    pub(crate) fn key(self) -> String {
        match self {
            Self::AccessDenied => "access_denied".into(),
            Self::PickerFailed => "picker_failed".into(),
            Self::UnsafeFile => "unsafe_file".into(),
            Self::ReadFailed => "read_failed".into(),
            Self::InvalidPreview => "invalid_preview".into(),
            Self::PreviewExpired => "preview_expired".into(),
            Self::InvalidSelection => "invalid_selection".into(),
            Self::Store(error) => store_error_key(error).into(),
            Self::Parse(error) => bookmark_import_error_key(error).into(),
        }
    }
}

impl From<StoreError> for BookmarkCommandError {
    fn from(value: StoreError) -> Self {
        Self::Store(value)
    }
}

impl From<BookmarkImportError> for BookmarkCommandError {
    fn from(value: BookmarkImportError) -> Self {
        Self::Parse(value)
    }
}

impl Serialize for BookmarkCommandError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.key())
    }
}

fn bookmark_import_error_key(error: BookmarkImportError) -> &'static str {
    match error {
        BookmarkImportError::InvalidJson => "invalid_json",
        BookmarkImportError::UnsupportedFormat => "unsupported_format",
        BookmarkImportError::TooLarge => "too_large",
        BookmarkImportError::TooManyNodes => "too_many_nodes",
        BookmarkImportError::TooDeep => "too_deep",
        BookmarkImportError::Io => "read_failed",
        BookmarkImportError::UnsafeFile => "unsafe_file",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub(crate) enum StoreError {
    #[error("local store IO failure")]
    Io,
    #[error("local store contains invalid data")]
    InvalidData,
    #[error("site already exists")]
    AlreadyExists,
    #[error("site was not found")]
    NotFound,
    #[error("private storage is unavailable")]
    PermissionDenied,
}

fn store_error_key(error: StoreError) -> &'static str {
    match error {
        StoreError::Io => "store_io",
        StoreError::InvalidData => "store_invalid_data",
        StoreError::AlreadyExists => "store_already_exists",
        StoreError::NotFound => "store_not_found",
        StoreError::PermissionDenied => "store_permission_denied",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RemovalState {
    Removed,
    PendingCleanup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub(crate) enum VaultError {
    #[error("credential vault is locked")]
    Locked,
    #[error("credential vault is unavailable")]
    Unavailable,
    #[error("credential was not found")]
    NotFound,
    #[error("credential read failed")]
    ReadFailed,
    #[error("credential write failed")]
    WriteFailed,
    #[error("credential deletion failed")]
    DeleteFailed,
    #[error("credential reference is invalid")]
    InvalidReference,
    #[error("credential secret size is invalid")]
    InvalidSecret,
}

fn vault_error_key(error: VaultError) -> &'static str {
    match error {
        VaultError::Locked => "vault_locked",
        VaultError::Unavailable => "vault_unavailable",
        VaultError::NotFound => "vault_not_found",
        VaultError::ReadFailed => "vault_read_failed",
        VaultError::WriteFailed => "vault_write_failed",
        VaultError::DeleteFailed => "vault_delete_failed",
        VaultError::InvalidReference => "vault_invalid_reference",
        VaultError::InvalidSecret => "vault_invalid_secret",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NeedsUserReason {
    AuthenticationExpired,
    Captcha,
    Mfa,
    TermsChanged,
    AccountActionRequired,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CheckinResult {
    Succeeded { checked_at: DateTime<Utc> },
    AlreadyCheckedIn,
    NeedsUser { reason: NeedsUserReason },
    RateLimited { retry_at: DateTime<Utc> },
    Failed { reason: PublicFailureReason },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TransportError {
    PathNotAllowed,
    Timeout,
    DnsRejected,
    TlsFailed,
    RedirectRejected,
    NetworkUnknown,
    BodyTooLarge,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PinnedResponse {
    pub status: u16,
    pub retry_after_seconds: Option<u64>,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SiteRunStatus {
    Running,
    Succeeded,
    AlreadyCheckedIn,
    NeedsUser,
    RateLimited,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckinRunKey {
    pub site_id: Uuid,
    pub local_date: NaiveDate,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SiteRunUpdate {
    pub site_id: Uuid,
    pub local_date: NaiveDate,
    pub state: SiteState,
}

#[derive(Clone, Debug)]
pub(crate) struct SchedulerConfig {
    pub time: NaiveTime,
    pub timezone: chrono_tz::Tz,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CommandError {
    AccessDenied,
    InvalidInput,
    Store(StoreError),
    Vault(VaultError),
    SchedulerUnavailable,
}

impl CommandError {
    pub(crate) fn key(&self) -> String {
        match self {
            Self::AccessDenied => "access_denied".into(),
            Self::InvalidInput => "invalid_input".into(),
            Self::Store(error) => store_error_key(*error).into(),
            Self::Vault(error) => vault_error_key(*error).into(),
            Self::SchedulerUnavailable => "scheduler_unavailable".into(),
        }
    }
}

impl From<StoreError> for CommandError {
    fn from(value: StoreError) -> Self {
        Self::Store(value)
    }
}

impl From<VaultError> for CommandError {
    fn from(value: VaultError) -> Self {
        Self::Vault(value)
    }
}

impl Serialize for CommandError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.key())
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SiteView {
    pub id: Uuid,
    pub title: String,
    pub origin: String,
    pub connector_available: bool,
    pub state: SiteState,
    pub enabled: bool,
    pub local_time: String,
    pub timezone: String,
    pub next_run: Option<DateTime<Utc>>,
    pub last_run: Option<DateTime<Utc>>,
    pub reason: Option<PublicFailureReason>,
}

pub(crate) fn site_view(site: &SiteEntry, connector_available: bool) -> SiteView {
    SiteView {
        id: site.id,
        title: site.title.clone(),
        origin: site.origin.origin().ascii_serialization(),
        connector_available,
        state: if connector_available {
            site.state
        } else {
            SiteState::Unsupported
        },
        enabled: site.enabled && connector_available,
        local_time: site.local_time.format("%H:%M").to_string(),
        timezone: site.timezone.clone(),
        next_run: site.next_run,
        last_run: site.last_run,
        reason: site.last_reason,
    }
}
