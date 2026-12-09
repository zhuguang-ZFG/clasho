//! Process-wide admission. Only granted block permits own space in the byte budget.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{LazyLock, Mutex},
    time::Duration,
};

use tokio::{sync::oneshot, time::timeout};
use uuid::Uuid;

use crate::sync_utils::MutexExt;

use super::FileError;

#[cfg(test)]
mod tests;

pub(super) const CHUNK: usize = 1024 * 1024;
const BUDGET: usize = 8 * CHUNK;
const READS: usize = 8;
const READS_PER_FILE: usize = 4;
const READ_QUEUE: usize = 16;
const READ_QUEUE_PER_FILE: usize = 8;
const HASHES: usize = 2;
const HASH_QUEUE: usize = 10;

static IO: LazyLock<Mutex<Scheduler>> = LazyLock::new(Mutex::default);

#[derive(Clone, Copy)]
enum Kind {
    Read(usize),
    Identity,
    HashBlock(usize),
}

pub(super) struct Permit {
    session: Uuid,
    kind: Option<Kind>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(kind) = self.kind.take() {
            let mut io = IO.lock_recover();
            io.release(self.session, kind);
            io.pump();
        }
    }
}

struct Waiter {
    ticket: u64,
    session: Uuid,
    kind: Kind,
    reply: oneshot::Sender<Permit>,
}

struct Waiting(u64);

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut io = IO.lock_recover();
        let ticket = self.0;
        io.remove(|job| job.ticket == ticket);
        io.pump();
    }
}

#[derive(Default)]
struct Scheduler {
    next: u64,
    read_queue: VecDeque<Waiter>,
    read_turns: VecDeque<Uuid>,
    identity_queue: VecDeque<Waiter>,
    blocks: VecDeque<Waiter>,
    reading: HashMap<Uuid, usize>,
    hashing: HashSet<Uuid>,
    reads: usize,
    read_bytes: usize,
    hash_bytes: usize,
    reads_since_hash: u8,
}

impl Scheduler {
    fn push(
        &mut self,
        session: Uuid,
        kind: Kind,
    ) -> Result<(Waiting, oneshot::Receiver<Permit>), FileError> {
        match kind {
            Kind::Read(_) => {
                let queued = self
                    .read_queue
                    .iter()
                    .filter(|job| job.session == session)
                    .count();
                if queued >= READ_QUEUE_PER_FILE || self.read_queue.len() >= READ_QUEUE {
                    return Err(FileError::Busy);
                }
                if queued == 0 {
                    self.read_turns.push_back(session);
                }
            }
            Kind::Identity => {
                if self.hashing.contains(&session)
                    || self.identity_queue.len() >= HASH_QUEUE
                    || self.identity_queue.iter().any(|job| job.session == session)
                {
                    return Err(FileError::Busy);
                }
            }
            Kind::HashBlock(_) => {}
        }
        self.next += 1;
        let (reply, receiver) = oneshot::channel();
        let waiter = Waiter {
            ticket: self.next,
            session,
            kind,
            reply,
        };
        match kind {
            Kind::Read(_) => self.read_queue.push_back(waiter),
            Kind::Identity => self.identity_queue.push_back(waiter),
            Kind::HashBlock(_) => self.blocks.push_back(waiter),
        }
        let waiting = Waiting(self.next);
        self.pump();
        Ok((waiting, receiver))
    }

    fn remove(&mut self, cancelled: impl Fn(&Waiter) -> bool) {
        self.read_queue.retain(|job| !cancelled(job));
        self.identity_queue.retain(|job| !cancelled(job));
        self.blocks.retain(|job| !cancelled(job));
        self.read_turns
            .retain(|id| self.read_queue.iter().any(|job| job.session == *id));
    }

    fn release(&mut self, session: Uuid, kind: Kind) {
        match kind {
            Kind::Read(size) => {
                let count = self.reading.get_mut(&session).expect("granted read");
                *count -= 1;
                if *count == 0 {
                    self.reading.remove(&session);
                }
                self.reads -= 1;
                self.read_bytes -= size;
            }
            Kind::Identity => {
                self.hashing.remove(&session);
            }
            Kind::HashBlock(size) => {
                self.hash_bytes -= size;
            }
        }
    }

    fn grant(&mut self, waiter: Waiter) {
        let Waiter {
            session,
            kind,
            reply,
            ..
        } = waiter;
        #[cfg(test)]
        let hash_ready_before = self.blocks.front().is_some_and(|job| {
            matches!(job.kind, Kind::HashBlock(size) if self.read_bytes + self.hash_bytes + size <= BUDGET)
        });
        match kind {
            Kind::Read(size) => {
                *self.reading.entry(session).or_default() += 1;
                self.reads += 1;
                self.read_bytes += size;
            }
            Kind::Identity => {
                self.hashing.insert(session);
            }
            Kind::HashBlock(size) => self.hash_bytes += size,
        }
        #[cfg(test)]
        tests::record(
            session,
            kind,
            hash_ready_before,
            self.reads,
            self.hashing.len(),
            self.read_bytes + self.hash_bytes,
        );
        if let Err(mut permit) = reply.send(Permit {
            session,
            kind: Some(kind),
        }) {
            // The caller disappeared before receiving it. Roll back without locking IO again.
            permit.kind = None;
            self.release(session, kind);
        }
    }

    fn next_read(&mut self) -> Option<Waiter> {
        if self.reads == READS {
            return None;
        }
        let identity_pending = !self.hashing.is_empty() || !self.identity_queue.is_empty();
        let reserve = if identity_pending {
            self.hash_bytes.max(CHUNK)
        } else {
            self.hash_bytes
        };
        let available = BUDGET.saturating_sub(self.read_bytes + reserve);
        for _ in 0..self.read_turns.len() {
            let id = self.read_turns.pop_front()?;
            let index = self
                .read_queue
                .iter()
                .position(|job| job.session == id)
                .expect("queued read turn");
            let Kind::Read(size) = self.read_queue[index].kind else {
                unreachable!()
            };
            if size <= available && self.reading.get(&id).copied().unwrap_or(0) < READS_PER_FILE {
                let job = self.read_queue.remove(index);
                if self.read_queue.iter().any(|job| job.session == id) {
                    self.read_turns.push_back(id);
                }
                return job;
            }
            self.read_turns.push_back(id);
        }
        None
    }

    fn pump(&mut self) {
        while self.hashing.len() < HASHES {
            let Some(job) = self.identity_queue.pop_front() else {
                break;
            };
            if self.hashing.is_empty() {
                self.reads_since_hash = 0;
            }
            self.grant(job);
        }
        loop {
            let hash_ready = self.blocks.front().is_some_and(|job| {
                matches!(job.kind, Kind::HashBlock(size) if self.read_bytes + self.hash_bytes + size <= BUDGET)
            });
            if !hash_ready || self.reads_since_hash < 4 {
                if let Some(job) = self.next_read() {
                    self.reads_since_hash = (self.reads_since_hash + 1).min(4);
                    self.grant(job);
                    continue;
                }
            }
            if !hash_ready {
                break;
            }
            self.reads_since_hash = 0;
            let job = self.blocks.pop_front().expect("runnable digest block");
            self.grant(job);
        }
    }
}

pub(super) struct Admission {
    _waiting: Waiting,
    receiver: oneshot::Receiver<Permit>,
}

impl Admission {
    pub(super) async fn acquire(self) -> Result<Permit, FileError> {
        let Self { _waiting, receiver } = self;
        receiver.await.map_err(|_| FileError::SessionClosed)
    }
}

pub(super) fn read(session: Uuid, size: usize) -> Result<Admission, FileError> {
    admit(session, Kind::Read(size))
}

pub(super) async fn acquire_read(admission: Admission) -> Result<Permit, FileError> {
    timeout(Duration::from_secs(5), admission.acquire())
        .await
        .map_err(|_| FileError::Busy)?
}

pub(super) fn identity(session: Uuid) -> Result<Admission, FileError> {
    admit(session, Kind::Identity)
}

pub(super) fn hash_block(session: Uuid, size: usize) -> Result<Admission, FileError> {
    admit(session, Kind::HashBlock(size))
}

fn admit(session: Uuid, kind: Kind) -> Result<Admission, FileError> {
    let (_waiting, receiver) = IO.lock_recover().push(session, kind)?;
    Ok(Admission { _waiting, receiver })
}

pub(super) fn cancel(session: Uuid) {
    let mut io = IO.lock_recover();
    io.remove(|job| job.session == session);
    io.pump();
}
