//! Selection grants are bound to their originating reader; capacity is process-wide.

use std::{
    collections::{HashMap, VecDeque},
    os::windows::fs::FileExt,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::async_runtime::spawn_blocking;
use tokio::{
    sync::{watch, Semaphore, SemaphorePermit},
    time::timeout,
};
use uuid::Uuid;

use crate::sync_utils::MutexExt;

mod history;
mod schedule;
mod windows;

pub(in crate::document_reader) use history::Key;

const MAX_SESSIONS: usize = 12;
const RELEASE_HISTORY: usize = 64;
static FILE_SLOTS: Semaphore = Semaphore::const_new(MAX_SESSIONS);

// Counts actual positioned I/O, including digest blocks, rather than admitted requests.
#[cfg(test)]
pub(super) static READ_CALLS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FileError {
    AccessDenied,
    SourceNotLocal,
    NotRegularFile,
    UnsupportedType,
    ReparseRejected,
    PlaceholderRejected,
    FileUnreadable,
    RangeInvalid,
    SessionClosed,
    LimitExceeded,
    IdentityFailed,
    Busy,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PickKind {
    #[default]
    Document,
    Image,
}

impl PickKind {
    const DOCUMENTS: &[&str] = &["pdf", "md", "markdown"];
    const IMAGES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];

    pub(super) fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Document => ("PDF / Markdown", Self::DOCUMENTS),
            Self::Image => ("PNG / JPEG / GIF / WebP", Self::IMAGES),
        }
    }

    fn file_limit(self, name: &Path) -> Result<u64, FileError> {
        let extension = name.extension().ok_or(FileError::UnsupportedType)?;
        let is = |extensions: &[&str]| {
            extensions
                .iter()
                .any(|ext| extension.eq_ignore_ascii_case(ext))
        };
        match self {
            Self::Document if extension.eq_ignore_ascii_case("pdf") => Ok(256 * 1024 * 1024),
            Self::Document if is(Self::DOCUMENTS) => Ok(2 * 1024 * 1024),
            Self::Image if is(Self::IMAGES) => Ok(8 * 1024 * 1024),
            _ => Err(FileError::UnsupportedType),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileGrant {
    session_id: Uuid,
    display_name: String,
    byte_length: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Identity {
    index: String,
    version: u8,
    byte_length: u64,
}

#[derive(Serialize)]
pub(crate) struct Closed {
    revoked: bool,
    released: bool,
}

struct OpenFile {
    opened: windows::Opened,
    // Drop the handle before returning this process-wide slot.
    _slot: SemaphorePermit<'static>,
}

struct SessionInner {
    file: Option<Arc<OpenFile>>,
    running: usize,
}

pub(super) struct Session {
    id: Uuid,
    inner: Mutex<SessionInner>,
    released: watch::Sender<bool>,
}

impl Session {
    fn new(id: Uuid, opened: windows::Opened, slot: SemaphorePermit<'static>) -> Self {
        Self {
            id,
            inner: Mutex::new(SessionInner {
                file: Some(Arc::new(OpenFile {
                    opened,
                    _slot: slot,
                })),
                running: 0,
            }),
            released: watch::Sender::new(false),
        }
    }

    fn while_open<T>(&self, apply: impl FnOnce(&OpenFile) -> T) -> Result<T, FileError> {
        let state = self.inner.lock_recover();
        let file = state.file.as_deref().ok_or(FileError::SessionClosed)?;
        Ok(apply(file))
    }

    pub(super) fn validate_range(&self, offset: u64, length: u64) -> Result<(), FileError> {
        self.while_open(|file| validate_range(file.opened.size, offset, length))?
    }
    pub(super) fn is_open(&self) -> bool {
        self.inner.lock_recover().file.is_some()
    }

    fn revoke(&self) {
        let mut state = self.inner.lock_recover();
        if let Some(file) = state.file.take() {
            schedule::cancel(self.id);
            drop(file);
            if state.running == 0 {
                self.released.send_replace(true);
            }
        }
    }

    fn lease(self: &Arc<Self>) -> Result<Lease, FileError> {
        let mut state = self.inner.lock_recover();
        let file = Arc::clone(state.file.as_ref().ok_or(FileError::SessionClosed)?);
        state.running += 1;
        Ok(Lease {
            file: Some(file),
            session: Arc::clone(self),
        })
    }
}

struct Lease {
    file: Option<Arc<OpenFile>>,
    session: Arc<Session>,
}

impl Lease {
    fn file(&self) -> &windows::Opened {
        &self.file.as_deref().expect("active file lease").opened
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        drop(self.file.take());
        let mut state = self.session.inner.lock_recover();
        state.running -= 1;
        if state.running == 0 && state.file.is_none() {
            self.session.released.send_replace(true);
        }
    }
}

#[derive(Default)]
struct Entries {
    revoked: bool,
    opening: usize,
    sessions: HashMap<Uuid, Arc<Session>>,
    closed: VecDeque<Uuid>,
}

#[derive(Default)]
pub(super) struct Files {
    entries: Mutex<Entries>,
    opened: tokio::sync::Notify,
}

struct Opening<'a>(&'a Files);
impl Drop for Opening<'_> {
    fn drop(&mut self) {
        self.0.entries.lock_recover().opening -= 1;
        self.0.opened.notify_waiters();
    }
}

impl Files {
    fn sweep(entries: &mut Entries) {
        entries.sessions.retain(|id, session| {
            if !*session.released.borrow() {
                return true;
            }
            if entries.closed.len() == RELEASE_HISTORY {
                entries.closed.pop_front();
            }
            entries.closed.push_back(*id);
            false
        });
    }

    pub(super) fn check_capacity(&self) -> Result<(), FileError> {
        if self.entries.lock_recover().revoked {
            Err(FileError::SessionClosed)
        } else if FILE_SLOTS.available_permits() == 0 {
            Err(FileError::LimitExceeded)
        } else {
            Ok(())
        }
    }

    pub(super) fn revoke(&self) {
        let mut entries = self.entries.lock_recover();
        entries.revoked = true;
        for session in entries.sessions.values() {
            session.revoke();
        }
    }

    pub(super) fn drained(&self) -> bool {
        let entries = self.entries.lock_recover();
        entries.opening == 0
            && entries
                .sessions
                .values()
                .all(|session| *session.released.borrow())
    }

    pub(super) async fn wait_drained(&self) {
        loop {
            let notified = self.opened.notified();
            let ready = self.entries.lock_recover().opening == 0;
            if ready {
                break;
            }
            notified.await;
        }
        // No new files enter a revoked generation.
        let waiting: Vec<_> = self
            .entries
            .lock_recover()
            .sessions
            .values()
            .filter(|session| !*session.released.borrow())
            .map(|session| session.released.subscribe())
            .collect();
        for mut released in waiting {
            let _ = released.wait_for(|done| *done).await;
        }
    }

    pub(super) fn open(&self, path: &Path) -> Result<FileGrant, FileError> {
        self.open_as(path, PickKind::Document)
    }

    pub(super) fn open_as(&self, path: &Path, kind: PickKind) -> Result<FileGrant, FileError> {
        let (_opening, slot) = {
            let mut entries = self.entries.lock_recover();
            if entries.revoked {
                return Err(FileError::SessionClosed);
            }
            let slot = FILE_SLOTS
                .try_acquire()
                .map_err(|_| FileError::LimitExceeded)?;
            Self::sweep(&mut entries);
            entries.opening += 1;
            (Opening(self), slot)
        };
        let opened = windows::open(path, kind)?;
        let mut entries = self.entries.lock_recover();
        if entries.revoked {
            return Err(FileError::SessionClosed);
        }
        let session_id = Uuid::new_v4();
        let grant = FileGrant {
            session_id,
            display_name: opened.name.clone(),
            byte_length: opened.size,
        };
        entries
            .sessions
            .insert(session_id, Arc::new(Session::new(session_id, opened, slot)));
        Ok(grant)
    }

    pub(super) fn session(&self, id: Uuid) -> Result<Arc<Session>, FileError> {
        let entries = self.entries.lock_recover();
        if entries.revoked {
            return Err(FileError::SessionClosed);
        }
        entries
            .sessions
            .get(&id)
            .cloned()
            .ok_or(FileError::SessionClosed)
    }

    /// Synchronous single-session release for cleanup paths that cannot await,
    /// such as unwinding test failures. Never revokes the whole generation.
    #[cfg(test)]
    pub(super) fn release(&self, id: Uuid) {
        let session = self.entries.lock_recover().sessions.get(&id).cloned();
        if let Some(session) = session {
            session.revoke();
        }
    }

    pub(super) async fn close(&self, id: Uuid) -> Result<Closed, FileError> {
        let mut released = {
            let entries = self.entries.lock_recover();
            if entries.revoked {
                return Err(FileError::SessionClosed);
            }
            let Some(session) = entries.sessions.get(&id) else {
                if entries.closed.contains(&id) {
                    return Ok(Closed {
                        revoked: true,
                        released: true,
                    });
                }
                return Err(FileError::SessionClosed);
            };
            session.revoke();
            session.released.subscribe()
        };
        let drained = timeout(Duration::from_secs(1), released.wait_for(|done| *done)).await;
        Ok(Closed {
            revoked: true,
            released: matches!(drained, Ok(Ok(_))),
        })
    }
}

fn read_chunk(file: &windows::Opened, buf: &mut [u8], offset: u64) -> Result<(), FileError> {
    #[cfg(test)]
    READ_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    match file.file.seek_read(buf, offset) {
        Ok(count) if count == buf.len() => Ok(()),
        _ => Err(FileError::FileUnreadable),
    }
}

pub(super) struct ReadBlock {
    bytes: Vec<u8>,
    session: Arc<Session>,
    _permit: schedule::Permit,
}

impl ReadBlock {
    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(super) fn is_open(&self) -> bool {
        self.session.is_open()
    }

    pub(super) fn while_open<T>(&self, apply: impl FnOnce(&[u8]) -> T) -> Result<T, FileError> {
        self.session.while_open(|_| apply(&self.bytes))
    }
}

fn validate_range(size: u64, offset: u64, length: u64) -> Result<(), FileError> {
    if !(1..=schedule::CHUNK as u64).contains(&length)
        || offset.checked_add(length).is_none_or(|end| end > size)
    {
        Err(FileError::RangeInvalid)
    } else {
        Ok(())
    }
}

pub(super) async fn read(
    session: Arc<Session>,
    offset: u64,
    length: u64,
) -> Result<ReadBlock, FileError> {
    let admission = session.while_open(|file| {
        validate_range(file.opened.size, offset, length)?;
        schedule::read(session.id, length as usize)
    })??;
    let permit = schedule::acquire_read(admission).await?;
    spawn_blocking(move || {
        let lease = session.lease()?;
        let file = lease.file();
        let result = (|| {
            windows::verify(file)?;
            let mut bytes = vec![0; length as usize];
            read_chunk(file, &mut bytes, offset)?;
            windows::verify(file)?;
            Ok(bytes)
        })();
        if result.is_err() {
            session.revoke();
        }
        let bytes = result?;
        if !session.is_open() {
            return Err(FileError::SessionClosed);
        }
        Ok(ReadBlock {
            bytes,
            session,
            _permit: permit,
        })
    })
    .await
    .map_err(|_| FileError::FileUnreadable)?
}

pub(super) async fn identity(
    session: Arc<Session>,
    app: tauri::AppHandle,
) -> Result<Identity, FileError> {
    use tauri::Manager;
    let (size, task) =
        session.while_open(|file| (file.opened.size, schedule::identity(session.id)))?;
    let _task = task?.acquire().await?;
    let mut digest = Sha256::new();
    let mut offset = 0;
    while offset < size {
        let count = (size - offset).min(schedule::CHUNK as u64) as usize;
        let admission = session.while_open(|_| schedule::hash_block(session.id, count))??;
        let permit = admission.acquire().await?;
        let source = Arc::clone(&session);
        digest = spawn_blocking(move || {
            let _permit = permit;
            let lease = source.lease()?;
            let file = lease.file();
            windows::verify(file).map_err(|_| FileError::IdentityFailed)?;
            let mut buffer = vec![0; count];
            read_chunk(file, &mut buffer, offset).map_err(|_| FileError::IdentityFailed)?;
            windows::verify(file).map_err(|_| FileError::IdentityFailed)?;
            digest.update(buffer);
            Ok::<_, FileError>(digest)
        })
        .await
        .map_err(|_| FileError::IdentityFailed)??;
        offset += count as u64;
    }
    let (volume, id) = session.while_open(|file| (file.opened.volume, file.opened.file_id))?;
    let index = spawn_blocking(move || app.state::<Key>().index(volume, &id, &digest.finalize()))
        .await
        .map_err(|_| FileError::IdentityFailed)??;
    Ok(Identity {
        index,
        version: 1,
        byte_length: size,
    })
}

#[cfg(test)]
mod close_tests {
    use super::*;

    fn lease_scratch() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("clasho-reader-lease-")
            .tempdir_in(dirs::data_local_dir().expect("Windows local application data"))
            .expect("temporary local reader fixture")
    }

    /// Spec §7.3: a close that cannot drain an in-flight lease reports
    /// `released: false`, and a retry after the lease drops releases the file so
    /// it can be renamed immediately.
    #[tokio::test]
    #[serial_test::serial(reader_sessions)]
    async fn close_reports_unreleased_while_a_lease_is_held_then_releases_on_retry() {
        const ERROR_SHARING_VIOLATION: i32 = 32;

        let scratch = lease_scratch();
        let path = scratch.path().join("leased.pdf");
        std::fs::write(&path, b"%PDF-1.4\n%%EOF\n").unwrap();
        let files = Files::default();
        let grant = files.open(&path).expect("local fixture opens");
        let id = grant.session_id;
        let session = files.session(id).expect("session is live");

        let lease = session.lease().expect("take an in-flight lease");
        let first = files.close(id).await.expect("close while leased");
        assert!(first.revoked);
        assert!(!first.released, "a live lease keeps the handle open");

        // Still pinned: the file cannot be renamed until the lease is gone.
        let renamed = scratch.path().join("leased-renamed.pdf");
        assert_eq!(
            std::fs::rename(&path, &renamed).unwrap_err().raw_os_error(),
            Some(ERROR_SHARING_VIOLATION)
        );

        drop(lease);
        let second = files.close(id).await.expect("retry after drain");
        assert!(second.revoked);
        assert!(second.released, "draining the lease releases the file");

        std::fs::rename(&path, &renamed).expect("released file renames immediately");
    }
}
