//! Local-only check-in scheduler.
//!
//! The scheduler never talks to the network itself: every attempt is delegated
//! to a connector registered in [`ConnectorRegistry`]. In production that
//! registry stays empty, so imported sites can only reach `Unsupported`.
//!
//! A tick performs local prechecks before claiming the daily run slot, so a
//! site without a connector or credential never produces a `Running` record.
//! Claims are keyed by `(site_id, local_date)` and every completed claim is
//! finished exactly once, even if the connector panics.

use super::connector::{ConnectorRegistry, PinnedSiteTransport, SiteConnector};
use super::model::{
    CheckinResult, CheckinRunKey, NeedsUserReason, PublicFailureReason, SchedulerConfig, SiteEntry,
    SiteRunStatus, SiteRunUpdate, SiteState,
};
use super::store::{BeginRun, JsonSiteStore, SiteStore};
use super::vault::{CredentialVault, SecretBytes};
use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use futures::FutureExt;
use std::{
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex, MutexGuard},
    thread::JoinHandle,
    time::Duration as StdDuration,
};
use tokio::sync::watch;

/// Background loop cadence.
const TICK_INTERVAL: StdDuration = StdDuration::from_secs(60);
/// A rate-limit hint is never trusted beyond one day.
const RATE_LIMIT_CAP_HOURS: i64 = 24;
/// Widest DST gap (or skipped day) we scan before giving up on a local date.
const DST_GAP_SCAN_MINUTES: i64 = 48 * 60;
/// How many consecutive local dates we try before falling back.
const MAX_LOCAL_DATE_ATTEMPTS: usize = 8;

pub(crate) trait Clock: Send + Sync {
    fn now_utc(&self) -> DateTime<Utc>;
}

pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[derive(Clone)]
pub(crate) struct SchedulerDeps {
    pub store: Arc<dyn SiteStore>,
    pub vault: Arc<dyn CredentialVault>,
    pub registry: Arc<ConnectorRegistry>,
    pub clock: Arc<dyn Clock>,
}

/// Next occurrence of the scheduled local time, strictly after `now`.
///
/// A local time that falls into a DST gap rolls forward to the first instant
/// that exists on the wall clock; an ambiguous local time chooses the earliest
/// UTC instant. The result is never in the past and never a nonexistent local
/// time.
pub(crate) fn next_run(now: DateTime<Utc>, config: &SchedulerConfig) -> DateTime<Utc> {
    let mut date = now.with_timezone(&config.timezone).date_naive();
    for _ in 0..MAX_LOCAL_DATE_ATTEMPTS {
        if let Some(candidate) = local_occurrence(date, config.time, config.timezone) {
            if candidate > now {
                return candidate;
            }
        }
        match date.succ_opt() {
            Some(next) => date = next,
            None => break,
        }
    }
    // Unreachable for a valid zone; still pick a future instant instead of
    // panicking so a bad row cannot break the whole tick.
    now + Duration::days(1)
}

fn local_occurrence(date: NaiveDate, time: NaiveTime, timezone: Tz) -> Option<DateTime<Utc>> {
    let naive = date.and_time(time);
    if let Some(resolved) = earliest_instant(timezone.from_local_datetime(&naive)) {
        return Some(resolved);
    }
    // `LocalResult::None` means the wall-clock time does not exist (DST gap or
    // an entirely skipped local day). Walk forward to the first instant that
    // does exist.
    for minutes in 1..=DST_GAP_SCAN_MINUTES {
        let shifted = naive + Duration::minutes(minutes);
        if let Some(resolved) = earliest_instant(timezone.from_local_datetime(&shifted)) {
            return Some(resolved);
        }
    }
    None
}

fn earliest_instant(result: LocalResult<DateTime<Tz>>) -> Option<DateTime<Utc>> {
    result.earliest().map(|local| local.with_timezone(&Utc))
}

/// Run every due site once. Failures are contained per site: a bad row never
/// prevents the remaining sites from being processed.
pub(crate) async fn tick_once(now: DateTime<Utc>, deps: &SchedulerDeps) -> Vec<SiteRunUpdate> {
    let sites = match deps.store.list() {
        Ok(sites) => sites,
        Err(_) => return Vec::new(),
    };
    let mut updates = Vec::new();
    for site in sites {
        if let Some(update) = process_site(now, deps, &site).await {
            updates.push(update);
        }
    }
    updates
}

async fn process_site(
    now: DateTime<Utc>,
    deps: &SchedulerDeps,
    site: &SiteEntry,
) -> Option<SiteRunUpdate> {
    if !site.enabled {
        return None;
    }

    let config = site_config(site);
    let local_date = now.with_timezone(&config.timezone).date_naive();
    let due = site.next_run.is_none_or(|next| next <= now);

    let Some(connector) = deps.registry.connector_for_site(site) else {
        record_state(
            deps,
            site,
            SiteState::Unsupported,
            None,
            site.last_run,
            None,
        );
        return Some(SiteRunUpdate {
            site_id: site.id,
            local_date,
            state: SiteState::Unsupported,
        });
    };

    if !due {
        return None;
    }

    // Precheck the credential before claiming so there is no dangling run slot
    // when the user still has to supply or unlock it.
    let credential = site
        .credential_ref
        .as_ref()
        .and_then(|reference| deps.vault.get(reference).ok());
    let Some(credential) = credential else {
        record_state(
            deps,
            site,
            SiteState::NeedsUser,
            Some(next_run(now, &config)),
            site.last_run,
            Some(PublicFailureReason::CredentialUnavailable),
        );
        return Some(SiteRunUpdate {
            site_id: site.id,
            local_date,
            state: SiteState::NeedsUser,
        });
    };

    let key = CheckinRunKey {
        site_id: site.id,
        local_date,
    };
    match deps.store.begin_run(&key) {
        Ok(BeginRun::Started) => {}
        Ok(BeginRun::AlreadyRunning | BeginRun::AlreadyFinished) | Err(_) => return None,
    }

    record_state(
        deps,
        site,
        SiteState::Running,
        site.next_run,
        site.last_run,
        None,
    );

    let result = run_check_in(connector.as_ref(), &credential).await;
    let (state, status, reason) = classify_result(&result);
    let (next, last) = schedule_after(&result, now, &config);

    // Finish the claim before publishing the new state; releasing the claim
    // must never depend on the status write.
    let _ = deps.store.finish_run(&key, status);
    record_state(deps, site, state, next, last, reason);

    Some(SiteRunUpdate {
        site_id: site.id,
        local_date,
        state,
    })
}

fn site_config(site: &SiteEntry) -> SchedulerConfig {
    SchedulerConfig {
        time: site.local_time,
        timezone: site.timezone.parse().unwrap_or(chrono_tz::UTC),
    }
}

fn record_state(
    deps: &SchedulerDeps,
    site: &SiteEntry,
    state: SiteState,
    next_run: Option<DateTime<Utc>>,
    last_run: Option<DateTime<Utc>>,
    reason: Option<PublicFailureReason>,
) {
    let _ = deps
        .store
        .set_status(site.id, state, next_run, last_run, reason);
}

async fn run_check_in(connector: &dyn SiteConnector, credential: &SecretBytes) -> CheckinResult {
    let first = call_connector(connector, credential).await;
    if connector.operation_is_idempotent() && is_network_failure(&first) {
        return call_connector(connector, credential).await;
    }
    first
}

fn is_network_failure(result: &CheckinResult) -> bool {
    matches!(
        result,
        CheckinResult::Failed {
            reason: PublicFailureReason::Network
        }
    )
}

async fn call_connector(connector: &dyn SiteConnector, credential: &SecretBytes) -> CheckinResult {
    let transport = PinnedSiteTransport::for_connector(connector);
    match AssertUnwindSafe(connector.check_in(credential, &transport))
        .catch_unwind()
        .await
    {
        Ok(result) => result,
        // A connector panic must not leave the run slot claimed forever.
        Err(_) => CheckinResult::Failed {
            reason: PublicFailureReason::Internal,
        },
    }
}

fn classify_result(
    result: &CheckinResult,
) -> (SiteState, SiteRunStatus, Option<PublicFailureReason>) {
    match result {
        CheckinResult::Succeeded { .. } => (SiteState::Succeeded, SiteRunStatus::Succeeded, None),
        CheckinResult::AlreadyCheckedIn => (
            SiteState::AlreadyCheckedIn,
            SiteRunStatus::AlreadyCheckedIn,
            None,
        ),
        CheckinResult::NeedsUser { reason } => (
            SiteState::NeedsUser,
            SiteRunStatus::NeedsUser,
            Some(public_reason_for_needs_user(*reason)),
        ),
        CheckinResult::RateLimited { .. } => (
            SiteState::RateLimited,
            SiteRunStatus::RateLimited,
            Some(PublicFailureReason::RateLimited),
        ),
        CheckinResult::Failed { reason } => {
            (SiteState::Failed, SiteRunStatus::Failed, Some(*reason))
        }
    }
}

fn public_reason_for_needs_user(reason: NeedsUserReason) -> PublicFailureReason {
    match reason {
        NeedsUserReason::AuthenticationExpired => PublicFailureReason::AuthenticationExpired,
        NeedsUserReason::Captcha => PublicFailureReason::Captcha,
        NeedsUserReason::Mfa => PublicFailureReason::Mfa,
        NeedsUserReason::TermsChanged => PublicFailureReason::TermsChanged,
        NeedsUserReason::AccountActionRequired => PublicFailureReason::AccountActionRequired,
    }
}

fn schedule_after(
    result: &CheckinResult,
    now: DateTime<Utc>,
    config: &SchedulerConfig,
) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
    match result {
        CheckinResult::Succeeded { checked_at } => (Some(next_run(now, config)), Some(*checked_at)),
        CheckinResult::RateLimited { retry_at } => {
            let cap = now + Duration::hours(RATE_LIMIT_CAP_HOURS);
            (Some((*retry_at).min(cap)), Some(now))
        }
        _ => (Some(next_run(now, config)), Some(now)),
    }
}

#[derive(Default)]
struct Inner {
    stop: Option<watch::Sender<bool>>,
    worker: Option<JoinHandle<()>>,
}

/// Owns the background tick loop. Cloning is intentionally not supported: the
/// service keeps exactly one handle.
pub(crate) struct SchedulerHandle {
    deps: SchedulerDeps,
    inner: Mutex<Inner>,
}

impl SchedulerHandle {
    pub(crate) fn new(
        store: Arc<JsonSiteStore>,
        vault: Arc<dyn CredentialVault>,
        registry: Arc<ConnectorRegistry>,
    ) -> Self {
        let store: Arc<dyn SiteStore> = store;
        Self {
            deps: SchedulerDeps {
                store,
                vault,
                registry,
                clock: Arc::new(SystemClock),
            },
            inner: Mutex::new(Inner::default()),
        }
    }

    /// Start the loop. Calling `start` while a live worker exists is a no-op.
    pub(crate) fn start(&self) {
        let mut inner = self.lock_inner();
        if let Some(worker) = inner.worker.as_ref() {
            if !worker.is_finished() {
                return;
            }
        }
        // Drop any finished worker and its channel before replacing them.
        inner.worker = None;
        inner.stop = None;

        let (stop, stop_rx) = watch::channel(false);
        let deps = self.deps.clone();
        let worker = std::thread::Builder::new()
            .name("welfare-checkin-scheduler".to_string())
            .spawn(move || run_scheduler_loop(deps, stop_rx));
        if let Ok(worker) = worker {
            inner.stop = Some(stop);
            inner.worker = Some(worker);
        }
        // On spawn failure the handle stays stopped so `start` can be retried.
    }

    /// Ask the loop to stop and wait for it to exit. Safe to call repeatedly.
    pub(crate) fn stop(&self) {
        let (stop, worker) = {
            let mut inner = self.lock_inner();
            (inner.stop.take(), inner.worker.take())
        };
        if let Some(stop) = stop {
            let _ = stop.send(true);
        }
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }

    fn lock_inner(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for SchedulerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_scheduler_loop(deps: SchedulerDeps, mut stop_rx: watch::Receiver<bool>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async move {
        let mut interval = tokio::time::interval(TICK_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let now = deps.clock.now_utc();
                    let _ = tick_once(now, &deps).await;
                }
                // The sender only ever sends `true` and dropping it also means
                // stop, so any completion of `changed` ends the loop.
                _ = stop_rx.changed() => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::welfare_checkin::model::{
        CredentialRef, RemovalState, SiteCandidate, StoreError, VaultError,
    };
    use chrono::NaiveTime;
    use std::{
        collections::{HashMap, VecDeque},
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use url::Url;
    use uuid::Uuid;

    const CONNECTOR_ID: &str = "fake";
    const CONNECTOR_ORIGIN: &str = "https://fake.example";
    const ALLOWED_PATHS: &[&str] = &["/checkin"];

    type StatusRecord = (
        Uuid,
        SiteState,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
        Option<PublicFailureReason>,
    );

    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, 0)
            .unwrap()
    }

    fn site_entry(id: Uuid, credential_ref: Option<CredentialRef>, enabled: bool) -> SiteEntry {
        SiteEntry {
            id,
            title: "Fake site".to_string(),
            origin: Url::parse(CONNECTOR_ORIGIN).unwrap(),
            connector_id: Some(CONNECTOR_ID.to_string()),
            credential_ref,
            enabled,
            local_time: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            timezone: "UTC".to_string(),
            state: SiteState::Scheduled,
            next_run: None,
            last_run: None,
            last_reason: None,
        }
    }

    struct FakeVault {
        secrets: Mutex<HashMap<String, Vec<u8>>>,
        fail: AtomicBool,
    }

    impl Default for FakeVault {
        fn default() -> Self {
            Self {
                secrets: Mutex::new(HashMap::new()),
                fail: AtomicBool::new(false),
            }
        }
    }

    impl FakeVault {
        fn seed(&self, site_id: Uuid) -> CredentialRef {
            let reference =
                CredentialRef::from_vault_key(format!("test-{site_id}")).expect("reference");
            self.secrets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(reference.expose_to_vault().to_string(), b"secret".to_vec());
            reference
        }
    }

    impl CredentialVault for FakeVault {
        fn put(&self, site_id: Uuid, secret: &[u8]) -> Result<CredentialRef, VaultError> {
            let reference = CredentialRef::from_vault_key(format!("test-{site_id}"))?;
            self.secrets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(reference.expose_to_vault().to_string(), secret.to_vec());
            Ok(reference)
        }

        fn get(&self, reference: &CredentialRef) -> Result<SecretBytes, VaultError> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(VaultError::Locked);
            }
            let bytes = self
                .secrets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(reference.expose_to_vault())
                .cloned()
                .ok_or(VaultError::NotFound)?;
            SecretBytes::new(bytes)
        }

        fn delete(&self, reference: &CredentialRef) -> Result<(), VaultError> {
            self.secrets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(reference.expose_to_vault());
            Ok(())
        }
    }

    struct FakeConnector {
        idempotent: bool,
        results: Mutex<VecDeque<CheckinResult>>,
        calls: AtomicUsize,
    }

    impl FakeConnector {
        fn new(idempotent: bool, results: Vec<CheckinResult>) -> Self {
            assert!(!results.is_empty(), "fake connector needs a result");
            Self {
                idempotent,
                results: Mutex::new(results.into_iter().collect()),
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl SiteConnector for FakeConnector {
        fn id(&self) -> &'static str {
            CONNECTOR_ID
        }

        fn version(&self) -> &'static str {
            "0.0.0"
        }

        fn origin(&self) -> &'static str {
            CONNECTOR_ORIGIN
        }

        fn allowed_paths(&self) -> &'static [&'static str] {
            ALLOWED_PATHS
        }

        fn operation_is_idempotent(&self) -> bool {
            self.idempotent
        }

        async fn check_in(
            &self,
            _credential: &SecretBytes,
            _transport: &PinnedSiteTransport,
        ) -> CheckinResult {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut results = self
                .results
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if results.len() > 1 {
                results.pop_front().expect("queued result")
            } else {
                results.front().expect("queued result").clone()
            }
        }
    }

    struct FakeStore {
        sites: Mutex<Vec<SiteEntry>>,
        statuses: Mutex<Vec<StatusRecord>>,
        finished: Mutex<Vec<(CheckinRunKey, SiteRunStatus)>>,
        claims: AtomicUsize,
        claim_outcome: Mutex<Option<BeginRun>>,
    }

    impl FakeStore {
        fn new(sites: Vec<SiteEntry>) -> Self {
            Self {
                sites: Mutex::new(sites),
                statuses: Mutex::new(Vec::new()),
                finished: Mutex::new(Vec::new()),
                claims: AtomicUsize::new(0),
                claim_outcome: Mutex::new(None),
            }
        }

        fn with_claim_outcome(self, outcome: BeginRun) -> Self {
            *self
                .claim_outcome
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(outcome);
            self
        }

        fn claims(&self) -> usize {
            self.claims.load(Ordering::SeqCst)
        }

        fn statuses(&self) -> Vec<StatusRecord> {
            self.statuses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }

        fn finished(&self) -> Vec<(CheckinRunKey, SiteRunStatus)> {
            self.finished
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    impl SiteStore for FakeStore {
        fn list(&self) -> Result<Vec<SiteEntry>, StoreError> {
            Ok(self
                .sites
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone())
        }

        fn get(&self, id: Uuid) -> Result<Option<SiteEntry>, StoreError> {
            Ok(self
                .sites
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .iter()
                .find(|site| site.id == id)
                .cloned())
        }

        fn add_candidates(
            &self,
            _candidates: &[SiteCandidate],
        ) -> Result<Vec<SiteEntry>, StoreError> {
            Ok(Vec::new())
        }

        fn set_schedule(
            &self,
            id: Uuid,
            enabled: bool,
            local_time: NaiveTime,
            timezone: String,
        ) -> Result<SiteEntry, StoreError> {
            let mut sites = self
                .sites
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let site = sites
                .iter_mut()
                .find(|site| site.id == id)
                .ok_or(StoreError::NotFound)?;
            site.enabled = enabled;
            site.local_time = local_time;
            site.timezone = timezone;
            site.state = if enabled {
                SiteState::Scheduled
            } else {
                SiteState::Disabled
            };
            Ok(site.clone())
        }

        fn set_status(
            &self,
            id: Uuid,
            state: SiteState,
            next_run: Option<DateTime<Utc>>,
            last_run: Option<DateTime<Utc>>,
            reason: Option<PublicFailureReason>,
        ) -> Result<(), StoreError> {
            self.statuses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push((id, state, next_run, last_run, reason));
            if let Some(site) = self
                .sites
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .iter_mut()
                .find(|site| site.id == id)
            {
                site.state = state;
                site.next_run = next_run;
                site.last_run = last_run;
                site.last_reason = reason;
            }
            Ok(())
        }

        fn begin_run(&self, _key: &CheckinRunKey) -> Result<BeginRun, StoreError> {
            self.claims.fetch_add(1, Ordering::SeqCst);
            Ok(self
                .claim_outcome
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
                .unwrap_or(BeginRun::Started))
        }

        fn finish_run(&self, key: &CheckinRunKey, status: SiteRunStatus) -> Result<(), StoreError> {
            self.finished
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push((key.clone(), status));
            Ok(())
        }

        fn disable_for_removal(&self, id: Uuid) -> Result<(), StoreError> {
            if let Some(site) = self
                .sites
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .iter_mut()
                .find(|site| site.id == id)
            {
                site.enabled = false;
                site.state = SiteState::PendingCleanup;
            }
            Ok(())
        }

        fn remove(&self, id: Uuid) -> Result<RemovalState, StoreError> {
            self.sites
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .retain(|site| site.id != id);
            Ok(RemovalState::Removed)
        }
    }

    fn registry(connector: &Arc<FakeConnector>) -> Arc<ConnectorRegistry> {
        let mut registry = ConnectorRegistry::new();
        registry
            .register(connector.clone())
            .expect("register fake connector");
        Arc::new(registry)
    }

    fn deps(
        store: Arc<FakeStore>,
        vault: Arc<FakeVault>,
        registry: Arc<ConnectorRegistry>,
    ) -> SchedulerDeps {
        SchedulerDeps {
            store,
            vault,
            registry,
            clock: Arc::new(SystemClock),
        }
    }

    #[test]
    fn next_run_rolls_forward_through_a_dst_gap() {
        let config = SchedulerConfig {
            time: NaiveTime::from_hms_opt(2, 30, 0).unwrap(),
            timezone: "America/New_York".parse().unwrap(),
        };

        // 2026-03-08 02:30 does not exist in New York; the next valid local
        // instant is 03:00 EDT.
        assert_eq!(
            next_run(utc(2026, 3, 8, 5, 0), &config),
            utc(2026, 3, 8, 7, 0)
        );
        // Once that rolled-forward instant is in the past, the following day
        // uses the normal 02:30 EDT occurrence.
        assert_eq!(
            next_run(utc(2026, 3, 8, 12, 0), &config),
            utc(2026, 3, 9, 6, 30)
        );
    }

    #[test]
    fn next_run_chooses_earliest_instant_in_a_dst_overlap() {
        let config = SchedulerConfig {
            time: NaiveTime::from_hms_opt(1, 30, 0).unwrap(),
            timezone: "America/New_York".parse().unwrap(),
        };

        // 2026-11-01 01:30 occurs twice: 05:30Z (EDT) and 06:30Z (EST).
        assert_eq!(
            next_run(utc(2026, 11, 1, 4, 0), &config),
            utc(2026, 11, 1, 5, 30)
        );
        // The earliest occurrence is already past at 05:45Z, so the next day
        // is used rather than replaying the second occurrence.
        assert_eq!(
            next_run(utc(2026, 11, 1, 5, 45), &config),
            utc(2026, 11, 2, 6, 30)
        );
    }

    #[test]
    fn next_run_uses_the_site_timezone() {
        let config = SchedulerConfig {
            time: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
            timezone: "Asia/Tokyo".parse().unwrap(),
        };

        assert_eq!(
            next_run(utc(2026, 4, 30, 23, 0), &config),
            utc(2026, 5, 1, 0, 0)
        );
        assert_eq!(
            next_run(utc(2026, 5, 1, 0, 0), &config),
            utc(2026, 5, 2, 0, 0)
        );
    }

    #[tokio::test]
    async fn retries_idempotent_network_failure_once() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![
                CheckinResult::Failed {
                    reason: PublicFailureReason::Network,
                },
                CheckinResult::Succeeded { checked_at: now },
            ],
        ));
        let store = Arc::new(FakeStore::new(vec![site.clone()]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert_eq!(connector.calls(), 2);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].state, SiteState::Succeeded);
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.1, SiteState::Succeeded);
        assert_eq!(status.2, Some(utc(2026, 5, 2, 9, 0)));
        assert_eq!(status.3, Some(now));
        assert_eq!(
            store.finished(),
            vec![(
                CheckinRunKey {
                    site_id: id,
                    local_date: now.date_naive(),
                },
                SiteRunStatus::Succeeded,
            )]
        );
    }

    #[tokio::test]
    async fn does_not_retry_non_idempotent_network_failure() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            false,
            vec![CheckinResult::Failed {
                reason: PublicFailureReason::Network,
            }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert_eq!(connector.calls(), 1);
        assert_eq!(updates[0].state, SiteState::Failed);
        assert_eq!(store.finished()[0].1, SiteRunStatus::Failed);
    }

    #[tokio::test]
    async fn does_not_retry_idempotent_non_network_failure() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::Failed {
                reason: PublicFailureReason::Rejected,
            }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert_eq!(connector.calls(), 1);
        assert_eq!(updates[0].state, SiteState::Failed);
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.4, Some(PublicFailureReason::Rejected));
    }

    #[tokio::test]
    async fn missing_credential_marks_needs_user_without_claiming() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let site = site_entry(id, None, true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::Succeeded { checked_at: now }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(
            store.clone(),
            Arc::new(FakeVault::default()),
            registry(&connector),
        );

        let updates = tick_once(now, &deps).await;

        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].state, SiteState::NeedsUser);
        assert_eq!(connector.calls(), 0);
        assert_eq!(store.claims(), 0);
        assert!(store.finished().is_empty());
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.1, SiteState::NeedsUser);
        assert_eq!(status.4, Some(PublicFailureReason::CredentialUnavailable));
        assert!(status.2.expect("next run") > now);
    }

    #[tokio::test]
    async fn unavailable_credential_marks_needs_user_without_claiming() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        vault.fail.store(true, Ordering::SeqCst);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::Succeeded { checked_at: now }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert_eq!(updates[0].state, SiteState::NeedsUser);
        assert_eq!(connector.calls(), 0);
        assert_eq!(store.claims(), 0);
        assert!(store.finished().is_empty());
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.4, Some(PublicFailureReason::CredentialUnavailable));
    }

    #[tokio::test]
    async fn sites_without_a_connector_are_marked_unsupported() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let site = site_entry(id, None, true);
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(
            store.clone(),
            Arc::new(FakeVault::default()),
            Arc::new(ConnectorRegistry::new()),
        );

        let updates = tick_once(now, &deps).await;

        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].state, SiteState::Unsupported);
        assert_eq!(store.claims(), 0);
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.1, SiteState::Unsupported);
        assert_eq!(status.2, None);
    }

    #[tokio::test]
    async fn disabled_sites_are_skipped() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), false);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::Succeeded { checked_at: now }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert!(updates.is_empty());
        assert_eq!(connector.calls(), 0);
        assert_eq!(store.claims(), 0);
        assert!(store.statuses().is_empty());
    }

    #[tokio::test]
    async fn future_next_run_is_not_due() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let mut site = site_entry(id, Some(reference), true);
        site.next_run = Some(now + Duration::hours(1));
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::Succeeded { checked_at: now }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert!(updates.is_empty());
        assert_eq!(connector.calls(), 0);
        assert_eq!(store.claims(), 0);
        assert!(store.statuses().is_empty());
    }

    #[tokio::test]
    async fn stale_run_is_not_replayed() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::Succeeded { checked_at: now }],
        ));
        let store =
            Arc::new(FakeStore::new(vec![site]).with_claim_outcome(BeginRun::AlreadyFinished));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert!(updates.is_empty());
        assert_eq!(store.claims(), 1);
        assert_eq!(connector.calls(), 0);
        assert!(store.finished().is_empty());
    }

    #[tokio::test]
    async fn rate_limit_retry_at_is_capped_at_24_hours() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::RateLimited {
                retry_at: now + Duration::hours(48),
            }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert_eq!(updates[0].state, SiteState::RateLimited);
        assert_eq!(store.finished()[0].1, SiteRunStatus::RateLimited);
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.2, Some(now + Duration::hours(24)));
        assert_eq!(status.4, Some(PublicFailureReason::RateLimited));
    }

    #[tokio::test]
    async fn rate_limit_respects_a_shorter_retry_at() {
        let now = utc(2026, 5, 1, 12, 0);
        let id = Uuid::new_v4();
        let vault = FakeVault::default();
        let reference = vault.seed(id);
        let site = site_entry(id, Some(reference), true);
        let connector = Arc::new(FakeConnector::new(
            true,
            vec![CheckinResult::RateLimited {
                retry_at: now + Duration::hours(2),
            }],
        ));
        let store = Arc::new(FakeStore::new(vec![site]));
        let deps = deps(store.clone(), Arc::new(vault), registry(&connector));

        let updates = tick_once(now, &deps).await;

        assert_eq!(updates[0].state, SiteState::RateLimited);
        let mut statuses = store.statuses();
        let status = statuses.pop().expect("final status");
        assert_eq!(status.2, Some(now + Duration::hours(2)));
    }
}
