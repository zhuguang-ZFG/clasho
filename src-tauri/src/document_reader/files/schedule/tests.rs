//! Exercise production admission with held permits, not a second scheduler model.
use std::task::Poll;

use super::*;

struct Grant {
    session: Uuid,
    kind: Kind,
    hash_ready: bool,
    reads: usize,
    hashes: usize,
    bytes: usize,
}

static GRANTS: Mutex<Vec<Grant>> = Mutex::new(Vec::new());

pub(super) fn record(
    session: Uuid,
    kind: Kind,
    hash_ready: bool,
    reads: usize,
    hashes: usize,
    bytes: usize,
) {
    GRANTS.lock_recover().push(Grant {
        session,
        kind,
        hash_ready,
        reads,
        hashes,
        bytes,
    });
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn queued_reads_rotate_between_sessions_as_execution_slots_return() {
    let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    let mut held = Vec::new();
    for id in &ids[..2] {
        for _ in 0..4 {
            held.push(read(*id, 1).unwrap().acquire().await.unwrap());
        }
    }
    let mut first = Box::pin(read(ids[0], 1).unwrap().acquire());
    let mut first_again = Box::pin(read(ids[0], 1).unwrap().acquire());
    let mut second = Box::pin(read(ids[1], 1).unwrap().acquire());
    let mut third = Box::pin(read(ids[2], 1).unwrap().acquire());
    for task in [&mut first, &mut first_again, &mut second, &mut third] {
        assert!(matches!(futures::poll!(task), Poll::Pending));
    }
    drop(held.remove(0));
    let first_result = first.await.unwrap();
    assert!(matches!(futures::poll!(&mut first_again), Poll::Pending));
    assert!(matches!(futures::poll!(&mut second), Poll::Pending));
    assert!(matches!(futures::poll!(&mut third), Poll::Pending));
    drop(held.pop());
    let _second_result = second.await.unwrap();
    assert!(matches!(futures::poll!(&mut first_again), Poll::Pending));
    assert!(matches!(futures::poll!(&mut third), Poll::Pending));
    drop(first_result);
    let _third_result = third.await.unwrap();
    assert!(matches!(futures::poll!(&mut first_again), Poll::Pending));
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn identity_has_two_execution_slots_ten_waiters_and_no_duplicate_tasks() {
    let ids: Vec<_> = (0..13).map(|_| Uuid::new_v4()).collect();
    let mut active = vec![
        identity(ids[0]).unwrap().acquire().await.unwrap(),
        identity(ids[1]).unwrap().acquire().await.unwrap(),
    ];
    let mut queued: Vec<_> = ids[2..12]
        .iter()
        .map(|id| Box::pin(identity(*id).unwrap().acquire()))
        .collect();
    for task in &mut queued {
        assert!(matches!(futures::poll!(task), Poll::Pending));
    }
    assert_eq!(identity(ids[0]).err(), Some(FileError::Busy));
    assert_eq!(identity(ids[2]).err(), Some(FileError::Busy));
    assert_eq!(identity(ids[12]).err(), Some(FileError::Busy));
    // Dropping a waiting task frees queue capacity without freeing either executing task.
    drop(queued.pop());
    let mut replacement = Box::pin(identity(ids[12]).unwrap().acquire());
    assert!(matches!(futures::poll!(&mut replacement), Poll::Pending));
    for mut task in queued {
        drop(active.remove(0));
        let permit = match futures::poll!(&mut task) {
            Poll::Ready(Ok(permit)) => permit,
            _ => panic!("the first queued identity must acquire the released execution slot"),
        };
        active.push(permit);
        assert!(matches!(futures::poll!(&mut replacement), Poll::Pending));
    }
    drop(active.remove(0));
    active.push(replacement.await.unwrap());
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn cancelling_digest_waiters_keeps_live_blocks_charged_until_drop() {
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let _identity = identity(first).unwrap().acquire().await.unwrap();
    let mut held = Vec::new();
    for _ in 0..4 {
        held.push(read(first, CHUNK).unwrap().acquire().await.unwrap());
    }
    for _ in 0..3 {
        held.push(read(second, CHUNK).unwrap().acquire().await.unwrap());
    }
    let digest = hash_block(first, CHUNK).unwrap().acquire().await.unwrap();
    let mut another_block = Box::pin(hash_block(first, CHUNK).unwrap().acquire());
    assert!(matches!(futures::poll!(&mut another_block), Poll::Pending));
    let mut queued_read = Box::pin(read(second, CHUNK).unwrap().acquire());
    assert!(matches!(futures::poll!(&mut queued_read), Poll::Pending));
    cancel(first);
    assert_eq!(another_block.await.err(), Some(FileError::SessionClosed));
    assert!(matches!(futures::poll!(&mut queued_read), Poll::Pending));
    // Cancellation leaves the actual digest and its execution slot alive until work ends.
    drop(digest);
    assert!(matches!(futures::poll!(&mut queued_read), Poll::Pending));
    drop(_identity);
    queued_read.await.unwrap();
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn finite_digests_complete_fifo_under_continuous_foreground_reads() {
    GRANTS.lock_recover().clear();
    let ids: Vec<_> = (0..12).map(|_| Uuid::new_v4()).collect();
    // Fill the response budget before identities arrive, as a slow consumer could.
    let mut held = Vec::new();
    for id in &ids[..2] {
        for _ in 0..4 {
            held.push(read(*id, CHUNK).unwrap().acquire().await.unwrap());
        }
    }
    let mut tasks = Vec::new();
    // Admit synchronously to give the FIFO assertion an unambiguous arrival order.
    for id in &ids {
        let id = *id;
        let admitted = identity(id).unwrap();
        tasks.push(tokio::spawn(async move {
            let _identity = admitted.acquire().await.unwrap();
            for _ in 0..12 {
                let block = hash_block(id, CHUNK).unwrap().acquire().await.unwrap();
                tokio::task::yield_now().await;
                drop(block);
            }
        }));
    }
    for _ in 0..4 {
        let id = Uuid::new_v4();
        tasks.push(tokio::spawn(async move {
            for _ in 0..96 {
                let block = read(id, CHUNK / 4).unwrap().acquire().await.unwrap();
                tokio::task::yield_now().await;
                drop(block);
            }
        }));
    }
    // Poll all producers while every response is still held.
    tokio::task::yield_now().await;
    drop(held.pop());
    tokio::task::yield_now().await;
    drop(held);
    tokio::time::timeout(Duration::from_secs(5), async {
        for task in tasks {
            task.await.unwrap();
        }
    })
    .await
    .expect("finite digests cannot starve while foreground I/O keeps completing");

    let grants = std::mem::take(&mut *GRANTS.lock_recover());
    let admitted: Vec<_> = grants
        .iter()
        .filter(|grant| matches!(grant.kind, Kind::Identity))
        .map(|grant| grant.session)
        .collect();
    assert_eq!(admitted, ids, "waiting identities enter in arrival order");
    let mut read_run = 0;
    let mut contended_reads = 0;
    for grant in &grants {
        assert!(grant.reads <= 8);
        assert!(grant.hashes <= 2);
        assert!(
            grant.bytes <= 8 * CHUNK,
            "read and digest buffers share one budget"
        );
        match grant.kind {
            Kind::Read(_) if grant.hash_ready => {
                contended_reads += 1;
                read_run += 1;
                assert!(
                    read_run <= 4,
                    "a runnable digest must follow at most four reads"
                );
            }
            Kind::Read(_) | Kind::HashBlock(_) => read_run = 0,
            Kind::Identity => {}
        }
    }
    assert!(
        contended_reads > 0,
        "positive control must exercise read/digest contention"
    );
    assert!(grants.iter().any(|grant| grant.bytes == 8 * CHUNK));
    for id in ids {
        assert_eq!(
            grants
                .iter()
                .filter(|grant| grant.session == id && matches!(grant.kind, Kind::HashBlock(_)))
                .count(),
            12,
            "each admitted digest must finish every finite block"
        );
    }
}
