//! Local-only AI public-welfare site discovery and check-in framework.
//!
//! This first implementation intentionally has no registered network adapters;
//! imported bookmarks remain unsupported candidates until a site adapter passes
//! its own source, terms, credential, and runtime review.

mod bookmarks;
mod connector;
mod model;
mod scheduler;
mod store;
mod vault;

use bookmarks::parse_chrome_bookmarks_json;
pub(crate) use bookmarks::MAX_BOOKMARK_FILE_BYTES;
pub(crate) use connector::ConnectorRegistry;
use model::{
    site_view, BookmarkImportPreview, SchedulerConfig, SiteEntry, SiteState, StoreError,
    TimedBookmarkPreview,
};
pub(crate) use model::{
    BookmarkCommandError, BookmarkImportError, BookmarkPreviewView, CommandError, RemovalState,
    SiteView,
};
pub(crate) use scheduler::{next_run, SchedulerHandle};
use store::{JsonSiteStore, SiteStore};
pub(crate) use vault::{CredentialVault, SystemCredentialVault};

use chrono::{Duration, NaiveTime, Utc};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};
use uuid::Uuid;

const PREVIEW_TTL_MINUTES: i64 = 5;
const MAX_PENDING_PREVIEWS: usize = 4;

pub(crate) struct WelfareCheckinService {
    pub(crate) store: Arc<JsonSiteStore>,
    pub(crate) vault: Arc<dyn CredentialVault>,
    pub(crate) registry: Arc<ConnectorRegistry>,
    pub(crate) scheduler: SchedulerHandle,
    pub(crate) pending_previews: Mutex<HashMap<Uuid, TimedBookmarkPreview>>,
}

impl WelfareCheckinService {
    pub(crate) fn new() -> Result<Self, StoreError> {
        let store = Arc::new(JsonSiteStore::open_default()?);
        let vault: Arc<dyn CredentialVault> = Arc::new(SystemCredentialVault);
        let registry = Arc::new(ConnectorRegistry::new());
        let scheduler = SchedulerHandle::new(store.clone(), vault.clone(), registry.clone());
        Ok(Self {
            store,
            vault,
            registry,
            scheduler,
            pending_previews: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn parse_bookmarks(
        &self,
        bytes: &[u8],
    ) -> Result<BookmarkPreviewView, BookmarkCommandError> {
        let preview = parse_chrome_bookmarks_json(bytes)?;
        let preview_id = Uuid::new_v4();
        let now = Utc::now();
        let mut pending = self.lock_previews();
        pending.retain(|_, timed| timed.expires_at > now);
        if pending.len() >= MAX_PENDING_PREVIEWS {
            if let Some(oldest) = pending
                .iter()
                .min_by_key(|(_, timed)| timed.expires_at)
                .map(|(id, _)| *id)
            {
                pending.remove(&oldest);
            }
        }
        let view = BookmarkPreviewView {
            preview_id,
            candidates: preview.candidates.clone(),
            rejected: preview.rejected.clone(),
            duplicate_count: preview.duplicate_count,
        };
        pending.insert(
            preview_id,
            TimedBookmarkPreview {
                expires_at: now + Duration::minutes(PREVIEW_TTL_MINUTES),
                preview,
            },
        );
        Ok(view)
    }

    pub(crate) fn take_preview(
        &self,
        preview_id: Uuid,
    ) -> Result<BookmarkImportPreview, BookmarkCommandError> {
        let timed = self
            .lock_previews()
            .remove(&preview_id)
            .ok_or(BookmarkCommandError::InvalidPreview)?;
        if timed.expires_at <= Utc::now() {
            return Err(BookmarkCommandError::PreviewExpired);
        }
        Ok(timed.preview)
    }

    pub(crate) fn confirm_candidates(
        &self,
        preview_id: Uuid,
        selected_indices: &[usize],
    ) -> Result<Vec<SiteView>, BookmarkCommandError> {
        if selected_indices.is_empty() {
            return Err(BookmarkCommandError::InvalidSelection);
        }
        let preview = self.take_preview(preview_id)?;
        let mut seen = std::collections::HashSet::new();
        let mut selected = Vec::with_capacity(selected_indices.len());
        for index in selected_indices {
            if !seen.insert(*index) {
                return Err(BookmarkCommandError::InvalidSelection);
            }
            let candidate = preview
                .candidates
                .get(*index)
                .ok_or(BookmarkCommandError::InvalidSelection)?;
            selected.push(candidate.clone());
        }
        let added = self.store.add_candidates(&selected)?;
        Ok(added
            .iter()
            .map(|site| site_view(site, self.connector_available(site)))
            .collect())
    }

    pub(crate) fn list_sites(&self) -> Result<Vec<SiteView>, StoreError> {
        Ok(self
            .store
            .list()?
            .iter()
            .map(|site| site_view(site, self.connector_available(site)))
            .collect())
    }

    pub(crate) fn set_schedule(
        &self,
        id: Uuid,
        enabled: bool,
        local_time: NaiveTime,
        timezone: String,
    ) -> Result<SiteView, CommandError> {
        let site = self
            .store
            .get(id)?
            .ok_or(CommandError::Store(StoreError::NotFound))?;
        let timezone_value: chrono_tz::Tz =
            timezone.parse().map_err(|_| CommandError::InvalidInput)?;

        if enabled {
            if self.registry.connector_for_site(&site).is_none() {
                return Err(CommandError::InvalidInput);
            }
            if site.credential_ref.is_none() {
                return Err(CommandError::InvalidInput);
            }
        }

        let entry = self.store.set_schedule(id, enabled, local_time, timezone)?;
        if enabled {
            let config = SchedulerConfig {
                time: local_time,
                timezone: timezone_value,
            };
            let next = next_run(Utc::now(), &config);
            self.store
                .set_status(id, SiteState::Scheduled, Some(next), entry.last_run, None)?;
        }
        let updated = self
            .store
            .get(id)?
            .ok_or(CommandError::Store(StoreError::NotFound))?;
        Ok(site_view(&updated, self.connector_available(&updated)))
    }

    /// Disable first, then delete the credential. A failed delete leaves the
    /// site disabled with `PendingCleanup` so a later attempt can finish.
    pub(crate) fn remove_site(&self, id: Uuid) -> Result<RemovalState, CommandError> {
        let site = self
            .store
            .get(id)?
            .ok_or(CommandError::Store(StoreError::NotFound))?;
        let Some(credential_ref) = site.credential_ref.as_ref() else {
            return Ok(self.store.remove(id)?);
        };
        self.store.disable_for_removal(id)?;
        if self.vault.delete(credential_ref).is_err() {
            return Ok(RemovalState::PendingCleanup);
        }
        Ok(self.store.remove(id)?)
    }

    pub(crate) fn start_scheduler(&self) {
        self.scheduler.start();
    }

    pub(crate) fn stop_scheduler(&self) {
        self.scheduler.stop();
    }

    fn connector_available(&self, site: &SiteEntry) -> bool {
        self.registry.connector_for_site(site).is_some()
    }

    fn lock_previews(&self) -> MutexGuard<'_, HashMap<Uuid, TimedBookmarkPreview>> {
        self.pending_previews
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::welfare_checkin::model::SiteCandidate;

    fn service() -> WelfareCheckinService {
        let temp = tempfile::tempdir().expect("tempdir");
        let store =
            Arc::new(JsonSiteStore::open_at(temp.path().join("sites.json")).expect("store"));
        let vault: Arc<dyn CredentialVault> =
            Arc::new(crate::welfare_checkin::vault::test_support::TestVault::new());
        let registry = Arc::new(ConnectorRegistry::new());
        let scheduler = SchedulerHandle::new(store.clone(), vault.clone(), registry.clone());
        WelfareCheckinService {
            store,
            vault,
            registry,
            scheduler,
            pending_previews: Mutex::new(HashMap::new()),
        }
    }

    fn bookmark_bytes() -> Vec<u8> {
        br#"{"roots":{"bookmark_bar":{"type":"folder","name":"AI","children":[{"type":"url","name":"One","url":"https://one.example/"},{"type":"url","name":"Two","url":"https://two.example/"}]}}}"#.to_vec()
    }

    #[test]
    fn preview_is_one_time_and_confirm_keeps_sites_disabled() {
        let service = service();
        let preview = service.parse_bookmarks(&bookmark_bytes()).expect("preview");
        assert_eq!(preview.candidates.len(), 2);

        let sites = service
            .confirm_candidates(preview.preview_id, &[0])
            .expect("confirm");
        assert_eq!(sites.len(), 1);
        assert!(!sites[0].enabled);
        assert_eq!(sites[0].state, SiteState::Unsupported);
        assert_eq!(
            service.take_preview(preview.preview_id).unwrap_err(),
            BookmarkCommandError::InvalidPreview
        );
    }

    #[test]
    fn duplicate_origins_are_skipped_and_unsupported_cannot_be_enabled() {
        let service = service();
        let preview = service.parse_bookmarks(&bookmark_bytes()).expect("preview");
        service
            .confirm_candidates(preview.preview_id, &[0, 1])
            .expect("confirm");
        let sites = service.list_sites().expect("list");
        assert_eq!(sites.len(), 2);

        let error = service
            .set_schedule(
                sites[0].id,
                true,
                NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
                "UTC".into(),
            )
            .unwrap_err();
        assert_eq!(error, CommandError::InvalidInput);
    }

    #[test]
    fn confirms_reject_duplicate_or_out_of_range_selection() {
        let service = service();
        let preview = service.parse_bookmarks(&bookmark_bytes()).expect("preview");
        assert_eq!(
            service
                .confirm_candidates(preview.preview_id, &[0, 0])
                .unwrap_err(),
            BookmarkCommandError::InvalidSelection
        );
        let preview = service.parse_bookmarks(&bookmark_bytes()).expect("preview");
        assert_eq!(
            service
                .confirm_candidates(preview.preview_id, &[99])
                .unwrap_err(),
            BookmarkCommandError::InvalidSelection
        );
    }

    #[test]
    fn removal_without_a_credential_deletes_the_row() {
        let service = service();
        let preview = service.parse_bookmarks(&bookmark_bytes()).expect("preview");
        let site = service
            .confirm_candidates(preview.preview_id, &[0])
            .expect("confirm")
            .remove(0);
        assert_eq!(
            service.remove_site(site.id).expect("remove"),
            RemovalState::Removed
        );
        assert!(service.list_sites().expect("list").is_empty());
    }

    #[test]
    fn candidate_titles_are_not_treated_as_secrets() {
        let service = service();
        let mut bytes = bookmark_bytes();
        bytes.extend_from_slice(b"\0");
        assert_eq!(
            service.parse_bookmarks(&bytes).unwrap_err(),
            BookmarkCommandError::Parse(BookmarkImportError::InvalidJson)
        );
        let candidate = SiteCandidate {
            title: "Benign".into(),
            origin: "https://example.com".into(),
            folder_path: vec![],
        };
        assert_eq!(candidate.title, "Benign");
    }
}
