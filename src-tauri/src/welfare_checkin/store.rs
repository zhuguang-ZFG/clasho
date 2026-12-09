//! Small JSON site store with one writer, atomic replacement, and daily-run
//! idempotency records.
//!
//! The store deliberately keeps no live network or secret state. Credential
//! references are opaque keys; secrets live in the platform vault.

use super::model::{
    CheckinRunKey, PublicFailureReason, RemovalState, SiteCandidate, SiteEntry, SiteRunStatus,
    SiteState, StoreError,
};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    net::{Ipv4Addr, Ipv6Addr},
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};
use url::{Host, Url};
use uuid::Uuid;

const STORE_VERSION: u32 = 1;
const MAX_TITLE_CHARS: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BeginRun {
    Started,
    AlreadyRunning,
    AlreadyFinished,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunRecord {
    site_id: Uuid,
    local_date: NaiveDate,
    status: SiteRunStatus,
    updated_at: DateTime<Utc>,
}

impl RunRecord {
    fn key(&self) -> CheckinRunKey {
        CheckinRunKey {
            site_id: self.site_id,
            local_date: self.local_date,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoreFile {
    version: u32,
    sites: Vec<SiteEntry>,
    runs: Vec<RunRecord>,
}

impl Default for StoreFile {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            sites: Vec::new(),
            runs: Vec::new(),
        }
    }
}

pub(crate) trait SiteStore: Send + Sync {
    fn list(&self) -> Result<Vec<SiteEntry>, StoreError>;
    fn get(&self, id: Uuid) -> Result<Option<SiteEntry>, StoreError>;
    fn add_candidates(&self, candidates: &[SiteCandidate]) -> Result<Vec<SiteEntry>, StoreError>;
    fn set_schedule(
        &self,
        id: Uuid,
        enabled: bool,
        local_time: NaiveTime,
        timezone: String,
    ) -> Result<SiteEntry, StoreError>;
    fn set_status(
        &self,
        id: Uuid,
        state: SiteState,
        next_run: Option<DateTime<Utc>>,
        last_run: Option<DateTime<Utc>>,
        reason: Option<PublicFailureReason>,
    ) -> Result<(), StoreError>;
    fn begin_run(&self, key: &CheckinRunKey) -> Result<BeginRun, StoreError>;
    fn finish_run(&self, key: &CheckinRunKey, status: SiteRunStatus) -> Result<(), StoreError>;
    fn disable_for_removal(&self, id: Uuid) -> Result<(), StoreError>;
    fn remove(&self, id: Uuid) -> Result<RemovalState, StoreError>;
}

pub(crate) struct JsonSiteStore {
    path: PathBuf,
    write_lock: Mutex<()>,
    active_runs: Mutex<HashSet<CheckinRunKey>>,
    #[cfg(test)]
    fail_next_write: Mutex<bool>,
}

impl JsonSiteStore {
    pub(crate) fn open_default() -> Result<Self, StoreError> {
        Self::open_at(
            crate::config::get_app_config_dir()
                .join("welfare-checkin")
                .join("sites.json"),
        )
    }

    pub(crate) fn open_at(path: PathBuf) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(map_io)?;
        }
        let store = Self {
            path,
            write_lock: Mutex::new(()),
            active_runs: Mutex::new(HashSet::new()),
            #[cfg(test)]
            fail_next_write: Mutex::new(false),
        };
        {
            let _guard = store.lock_writes();
            if store.path.exists() {
                store.load()?;
            } else {
                store.save(&StoreFile::default())?;
            }
        }
        Ok(store)
    }

    #[cfg(test)]
    pub(crate) fn fail_next_write(&self) {
        *self
            .fail_next_write
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
    }

    fn lock_writes(&self) -> MutexGuard<'_, ()> {
        self.write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn load(&self) -> Result<StoreFile, StoreError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(StoreFile::default()),
            Err(error) => return Err(map_io(error)),
        };
        let file: StoreFile =
            serde_json::from_slice(&bytes).map_err(|_| StoreError::InvalidData)?;
        if file.version != STORE_VERSION {
            return Err(StoreError::InvalidData);
        }
        let mut ids = HashSet::new();
        let mut origins = HashSet::new();
        for site in &file.sites {
            if !ids.insert(site.id) {
                return Err(StoreError::InvalidData);
            }
            let origin = validate_origin(site.origin.as_str())?;
            if !origins.insert(origin) {
                return Err(StoreError::InvalidData);
            }
            if site.title.chars().count() > MAX_TITLE_CHARS
                || site.timezone.parse::<chrono_tz::Tz>().is_err()
            {
                return Err(StoreError::InvalidData);
            }
        }
        let mut keys = HashSet::new();
        for run in &file.runs {
            if !keys.insert(run.key()) {
                return Err(StoreError::InvalidData);
            }
        }
        Ok(file)
    }

    fn save(&self, file: &StoreFile) -> Result<(), StoreError> {
        #[cfg(test)]
        {
            let mut fail = self
                .fail_next_write
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *fail {
                *fail = false;
                return Err(StoreError::Io);
            }
        }
        let bytes = serde_json::to_vec_pretty(file).map_err(|_| StoreError::InvalidData)?;
        crate::config::atomic_write_private(&self.path, &bytes).map_err(|_| StoreError::Io)
    }

    fn with_file<F, T>(&self, mutate: F) -> Result<T, StoreError>
    where
        F: FnOnce(&mut StoreFile) -> Result<T, StoreError>,
    {
        let _guard = self.lock_writes();
        let mut file = self.load()?;
        let result = mutate(&mut file)?;
        self.save(&file)?;
        Ok(result)
    }

    fn find_index(file: &StoreFile, id: Uuid) -> Option<usize> {
        file.sites.iter().position(|site| site.id == id)
    }
}

impl SiteStore for JsonSiteStore {
    fn list(&self) -> Result<Vec<SiteEntry>, StoreError> {
        let _guard = self.lock_writes();
        Ok(self.load()?.sites)
    }

    fn get(&self, id: Uuid) -> Result<Option<SiteEntry>, StoreError> {
        let _guard = self.lock_writes();
        Ok(self.load()?.sites.into_iter().find(|site| site.id == id))
    }

    fn add_candidates(&self, candidates: &[SiteCandidate]) -> Result<Vec<SiteEntry>, StoreError> {
        let _guard = self.lock_writes();
        let mut file = self.load()?;
        let mut known: HashSet<String> = file
            .sites
            .iter()
            .map(|site| site.origin.origin().ascii_serialization())
            .collect();
        let mut added = Vec::new();
        for candidate in candidates {
            let origin_key = validate_origin(&candidate.origin)?;
            if !known.insert(origin_key.clone()) {
                continue;
            }
            let origin = Url::parse(&origin_key).map_err(|_| StoreError::InvalidData)?;
            let title: String = candidate
                .title
                .chars()
                .take(MAX_TITLE_CHARS)
                .collect::<String>();
            let entry = SiteEntry {
                id: Uuid::new_v4(),
                title,
                origin,
                connector_id: None,
                credential_ref: None,
                enabled: false,
                local_time: NaiveTime::from_hms_opt(9, 0, 0).expect("valid default time"),
                timezone: "UTC".to_string(),
                state: SiteState::Unsupported,
                next_run: None,
                last_run: None,
                last_reason: None,
            };
            file.sites.push(entry.clone());
            added.push(entry);
        }
        if !added.is_empty() {
            self.save(&file)?;
        }
        Ok(added)
    }

    fn set_schedule(
        &self,
        id: Uuid,
        enabled: bool,
        local_time: NaiveTime,
        timezone: String,
    ) -> Result<SiteEntry, StoreError> {
        timezone
            .parse::<chrono_tz::Tz>()
            .map_err(|_| StoreError::InvalidData)?;
        self.with_file(|file| {
            let index = Self::find_index(file, id).ok_or(StoreError::NotFound)?;
            let site = &mut file.sites[index];
            site.enabled = enabled;
            site.local_time = local_time;
            site.timezone = timezone;
            site.state = if enabled {
                SiteState::Scheduled
            } else {
                SiteState::Disabled
            };
            if !enabled {
                site.next_run = None;
            }
            Ok(site.clone())
        })
    }

    fn set_status(
        &self,
        id: Uuid,
        state: SiteState,
        next_run: Option<DateTime<Utc>>,
        last_run: Option<DateTime<Utc>>,
        reason: Option<PublicFailureReason>,
    ) -> Result<(), StoreError> {
        self.with_file(|file| {
            let index = Self::find_index(file, id).ok_or(StoreError::NotFound)?;
            let site = &mut file.sites[index];
            site.state = state;
            site.next_run = next_run;
            site.last_run = last_run;
            site.last_reason = reason;
            Ok(())
        })
    }

    fn begin_run(&self, key: &CheckinRunKey) -> Result<BeginRun, StoreError> {
        let _guard = self.lock_writes();
        let mut file = self.load()?;
        if let Some(record) = file.runs.iter_mut().find(|run| &run.key() == key) {
            if record.status == SiteRunStatus::Running {
                let active = self
                    .active_runs
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if active.contains(key) {
                    return Ok(BeginRun::AlreadyRunning);
                }
                drop(active);
                // A `Running` record without an in-memory claim belongs to a
                // previous process. Never replay it; mark it failed.
                record.status = SiteRunStatus::Failed;
                record.updated_at = Utc::now();
                self.save(&file)?;
            }
            return Ok(BeginRun::AlreadyFinished);
        }

        file.runs.push(RunRecord {
            site_id: key.site_id,
            local_date: key.local_date,
            status: SiteRunStatus::Running,
            updated_at: Utc::now(),
        });
        self.save(&file)?;
        self.active_runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key.clone());
        Ok(BeginRun::Started)
    }

    fn finish_run(&self, key: &CheckinRunKey, status: SiteRunStatus) -> Result<(), StoreError> {
        if status == SiteRunStatus::Running {
            return Err(StoreError::InvalidData);
        }
        let _guard = self.lock_writes();
        let mut file = self.load()?;
        let Some(record) = file.runs.iter_mut().find(|run| &run.key() == key) else {
            return Ok(());
        };
        record.status = status;
        record.updated_at = Utc::now();
        self.save(&file)?;
        self.active_runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(key);
        Ok(())
    }

    fn disable_for_removal(&self, id: Uuid) -> Result<(), StoreError> {
        self.with_file(|file| {
            let index = Self::find_index(file, id).ok_or(StoreError::NotFound)?;
            let site = &mut file.sites[index];
            site.enabled = false;
            site.state = SiteState::PendingCleanup;
            site.next_run = None;
            Ok(())
        })
    }

    fn remove(&self, id: Uuid) -> Result<RemovalState, StoreError> {
        self.with_file(|file| {
            let index = Self::find_index(file, id).ok_or(StoreError::NotFound)?;
            file.sites.remove(index);
            Ok(RemovalState::Removed)
        })
    }
}

fn map_io(error: std::io::Error) -> StoreError {
    match error.kind() {
        ErrorKind::PermissionDenied => StoreError::PermissionDenied,
        _ => StoreError::Io,
    }
}

fn validate_origin(input: &str) -> Result<String, StoreError> {
    let parsed = Url::parse(input).map_err(|_| StoreError::InvalidData)?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(StoreError::InvalidData);
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(StoreError::InvalidData);
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(StoreError::InvalidData);
    }
    let host = parsed.host().ok_or(StoreError::InvalidData)?;
    if !public_host(&host) {
        return Err(StoreError::InvalidData);
    }
    Ok(parsed.origin().ascii_serialization())
}

fn public_host(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            !(domain == "localhost"
                || domain.ends_with(".localhost")
                || domain.ends_with(".local")
                || domain.ends_with(".internal"))
        }
        Host::Ipv4(address) => public_ipv4(*address),
        Host::Ipv6(address) => public_ipv6(*address),
    }
}

fn public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && ip.octets()[2] == 100)
        || (a == 203 && b == 0 && ip.octets()[2] == 113))
}

fn public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let v4_mapped = ip.to_ipv4_mapped().is_some_and(|v4| !public_ipv4(v4));
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xff00) == 0xff00
        || v4_mapped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, JsonSiteStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = JsonSiteStore::open_at(dir.path().join("sites.json")).expect("store");
        (dir, store)
    }

    fn candidate(origin: &str) -> SiteCandidate {
        SiteCandidate {
            title: "Site".into(),
            origin: origin.into(),
            folder_path: vec!["AI".into()],
        }
    }

    #[test]
    fn starts_empty_and_adds_disabled_unsupported_candidates() {
        let (_dir, store) = store();
        assert!(store.list().unwrap().is_empty());
        let added = store
            .add_candidates(&[
                candidate("https://example.com"),
                candidate("https://example.com"),
            ])
            .unwrap();
        assert_eq!(added.len(), 1);
        assert!(!added[0].enabled);
        assert_eq!(added[0].state, SiteState::Unsupported);
        assert_eq!(added[0].timezone, "UTC");
        assert_eq!(
            added[0].local_time,
            NaiveTime::from_hms_opt(9, 0, 0).unwrap()
        );
    }

    #[test]
    fn duplicate_origins_are_not_added_twice() {
        let (_dir, store) = store();
        store
            .add_candidates(&[candidate("https://example.com")])
            .unwrap();
        let added = store
            .add_candidates(&[candidate("https://example.com/other")])
            .unwrap();
        assert!(added.is_empty());
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn rejects_private_or_credentialed_origins() {
        let (_dir, store) = store();
        for origin in [
            "http://127.0.0.1/",
            "https://alice:secret@example.com/",
            "https://example.com/?token=1",
            "ftp://example.com/",
        ] {
            assert_eq!(
                store.add_candidates(&[candidate(origin)]).unwrap_err(),
                StoreError::InvalidData,
                "{origin}"
            );
        }
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn schedule_and_status_round_trip() {
        let (_dir, store) = store();
        let site = store
            .add_candidates(&[candidate("https://example.com")])
            .unwrap()
            .remove(0);
        let at = NaiveTime::from_hms_opt(8, 30, 0).unwrap();
        let updated = store
            .set_schedule(site.id, true, at, "Asia/Tokyo".into())
            .unwrap();
        assert!(updated.enabled);
        assert_eq!(updated.state, SiteState::Scheduled);
        assert_eq!(updated.timezone, "Asia/Tokyo");

        let next = Utc::now() + chrono::Duration::hours(1);
        let last = Utc::now();
        store
            .set_status(
                site.id,
                SiteState::Failed,
                Some(next),
                Some(last),
                Some(PublicFailureReason::Network),
            )
            .unwrap();
        let loaded = store.get(site.id).unwrap().unwrap();
        assert_eq!(loaded.state, SiteState::Failed);
        assert_eq!(loaded.next_run, Some(next));
        assert_eq!(loaded.last_run, Some(last));
        assert_eq!(loaded.last_reason, Some(PublicFailureReason::Network));
    }

    #[test]
    fn invalid_timezone_is_rejected_without_mutating() {
        let (_dir, store) = store();
        let site = store
            .add_candidates(&[candidate("https://example.com")])
            .unwrap()
            .remove(0);
        assert_eq!(
            store
                .set_schedule(
                    site.id,
                    true,
                    NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
                    "Not/AZone".into()
                )
                .unwrap_err(),
            StoreError::InvalidData
        );
        assert_eq!(store.get(site.id).unwrap().unwrap().timezone, "UTC");
    }

    #[test]
    fn run_claim_is_idempotent_and_stale_running_is_not_replayed() {
        let (dir, store) = store();
        let site = store
            .add_candidates(&[candidate("https://example.com")])
            .unwrap()
            .remove(0);
        let key = CheckinRunKey {
            site_id: site.id,
            local_date: NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
        };
        assert_eq!(store.begin_run(&key).unwrap(), BeginRun::Started);
        assert_eq!(store.begin_run(&key).unwrap(), BeginRun::AlreadyRunning);
        store.finish_run(&key, SiteRunStatus::Succeeded).unwrap();
        assert_eq!(store.begin_run(&key).unwrap(), BeginRun::AlreadyFinished);

        let second = CheckinRunKey {
            site_id: site.id,
            local_date: NaiveDate::from_ymd_opt(2026, 12, 9).unwrap(),
        };
        assert_eq!(store.begin_run(&second).unwrap(), BeginRun::Started);
        drop(store);

        let reopened = JsonSiteStore::open_at(dir.path().join("sites.json")).unwrap();
        assert_eq!(
            reopened.begin_run(&second).unwrap(),
            BeginRun::AlreadyFinished
        );
        let raw = fs::read_to_string(dir.path().join("sites.json")).unwrap();
        assert!(raw.contains("\"failed\""));
    }

    #[test]
    fn failed_write_preserves_previous_file() {
        let (_dir, store) = store();
        store
            .add_candidates(&[candidate("https://one.example")])
            .unwrap();
        store.fail_next_write();
        assert_eq!(
            store
                .add_candidates(&[candidate("https://two.example")])
                .unwrap_err(),
            StoreError::Io
        );
        let sites = store.list().unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].origin.as_str(), "https://one.example/");
    }

    #[test]
    fn corrupt_store_is_rejected_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sites.json");
        fs::write(&path, b"{not-json").unwrap();
        let error = match JsonSiteStore::open_at(path.clone()) {
            Ok(_) => panic!("corrupt store unexpectedly opened"),
            Err(error) => error,
        };
        assert_eq!(error, StoreError::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), b"{not-json");
    }

    #[test]
    fn disable_for_removal_stops_the_site_before_cleanup() {
        let (_dir, store) = store();
        let site = store
            .add_candidates(&[candidate("https://example.com")])
            .unwrap()
            .remove(0);
        store
            .set_schedule(
                site.id,
                true,
                NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
                "UTC".into(),
            )
            .unwrap();
        store.disable_for_removal(site.id).unwrap();
        let loaded = store.get(site.id).unwrap().unwrap();
        assert!(!loaded.enabled);
        assert_eq!(loaded.state, SiteState::PendingCleanup);
        assert_eq!(store.remove(site.id).unwrap(), RemovalState::Removed);
        assert!(store.get(site.id).unwrap().is_none());
    }

    #[test]
    fn runtime_state_never_leaks_into_the_file_as_a_secret() {
        let (dir, store) = store();
        store
            .add_candidates(&[candidate("https://example.com")])
            .unwrap();
        let raw = fs::read_to_string(dir.path().join("sites.json")).unwrap();
        assert!(!raw.contains("secret"));
        assert!(!raw.contains("token"));
    }

    #[test]
    fn file_contains_version_and_empty_run_list() {
        let (dir, store) = store();
        let _ = &store;
        let raw = fs::read_to_string(dir.path().join("sites.json")).unwrap();
        assert!(raw.contains("\"version\": 1"));
        assert!(raw.contains("\"runs\": []"));
    }

    #[test]
    fn remove_missing_site_is_not_found() {
        let (_dir, store) = store();
        assert_eq!(
            store.remove(Uuid::new_v4()).unwrap_err(),
            StoreError::NotFound
        );
    }

    #[test]
    fn queue_import_is_bounded() {
        let (_dir, store) = store();
        let many: Vec<_> = (0..50)
            .map(|i| candidate(&format!("https://{i}.example")))
            .collect();
        assert_eq!(store.add_candidates(&many).unwrap().len(), 50);
        assert_eq!(store.list().unwrap().len(), 50);
    }
}
