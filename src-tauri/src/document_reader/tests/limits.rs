use std::sync::atomic::Ordering;

use super::*;

fn reads() -> usize {
    files::READ_CALLS.load(Ordering::SeqCst)
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn invalid_ranges_never_reach_positioned_io_even_when_capacity_is_full() {
    let scratch = local_scratch();
    let path = scratch.path().join("range.pdf");
    fs::write(&path, pdf("range control")).unwrap();
    let size = fs::metadata(&path).unwrap().len();
    let files = Files::default();
    let session = files.session(open(&files, &path)).unwrap();
    let mut held = Vec::new();
    for _ in 0..4 {
        held.push(files::read(session.clone(), 0, 1).await.unwrap());
    }
    let before = reads();
    for (offset, length) in [
        (0, 0),
        (0, MIB + 1),
        (u64::MAX, 2),
        (1, u64::MAX),
        (size, 1),
        (size - 1, 2),
    ] {
        assert_eq!(
            files::read(session.clone(), offset, length).await.err(),
            Some(FileError::RangeInvalid)
        );
    }
    assert_eq!(reads(), before);
    drop(held.pop());
    files::read(session, 1, 1)
        .await
        .unwrap()
        .while_open(|bytes| assert_eq!(bytes, b"P"))
        .unwrap();
    assert_eq!(
        reads(),
        before + 1,
        "positive control reaches positioned I/O"
    );
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn global_queue_is_bounded_and_cancellation_preserves_other_generations() {
    let scratch = local_scratch();
    let path = scratch.path().join("queue.pdf");
    fs::write(&path, pdf("queue control")).unwrap();
    let old = Files::default();
    let next = Files::default();
    let first_id = open(&old, &path);
    let first = old.session(first_id).unwrap();
    let second = next.session(open(&next, &path)).unwrap();
    let third = next.session(open(&next, &path)).unwrap();
    let mut first_streams = Vec::new();
    let mut second_streams = Vec::new();
    for _ in 0..4 {
        first_streams.push(stream::response_stream(
            files::read(first.clone(), 0, 1).await.unwrap(),
        ));
        second_streams.push(stream::response_stream(
            files::read(second.clone(), 0, 1).await.unwrap(),
        ));
    }
    let before = reads();
    let mut first_queue: Vec<_> = (0..8)
        .map(|_| Box::pin(files::read(first.clone(), 1, 1)))
        .collect();
    let mut second_queue: Vec<_> = (0..8)
        .map(|_| Box::pin(files::read(second.clone(), 1, 1)))
        .collect();
    for read in first_queue.iter_mut().chain(second_queue.iter_mut()) {
        assert!(matches!(futures::poll!(read), Poll::Pending));
    }
    assert_eq!(
        files::read(third.clone(), 0, 1).await.err(),
        Some(FileError::Busy)
    );
    assert_eq!(reads(), before, "queued and rejected requests do no I/O");

    // Abandoning one request returns its queue slot, but no executing capacity.
    drop(first_queue.remove(0));
    let mut third_read = Box::pin(files::read(third.clone(), 1, 1));
    assert!(matches!(futures::poll!(&mut third_read), Poll::Pending));
    old.close(first_id).await.unwrap();
    for read in first_queue {
        assert_eq!(read.await.err(), Some(FileError::SessionClosed));
    }
    assert!(matches!(futures::poll!(&mut third_read), Poll::Pending));
    assert_eq!(
        reads(),
        before,
        "close cannot recycle held response capacity"
    );

    // Returning an actual response frees a slot for the surviving generation.
    drop(first_streams.pop());
    let delivered = tokio::time::timeout(Duration::from_secs(2), &mut third_read)
        .await
        .expect("surviving generation progresses")
        .unwrap();
    delivered
        .while_open(|bytes| assert_eq!(bytes, b"P"))
        .unwrap();
    assert_eq!(reads(), before + 1);
    // Cancelling waiters does not revoke their valid session.
    second_queue.clear();
    drop(second_streams.pop());
    files::read(second, 0, 1).await.unwrap();
    assert!(third.is_open());
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn eight_mib_of_held_responses_is_not_released_by_close_or_partial_delivery() {
    let scratch = local_scratch();
    let path = scratch.path().join("budget.pdf");
    let expected = vec![0x5a; MIB as usize];
    fs::write(&path, &expected).unwrap();
    let old = Files::default();
    let next = Files::default();
    let first_id = open(&old, &path);
    let first = old.session(first_id).unwrap();
    let second = next.session(open(&next, &path)).unwrap();
    let third = next.session(open(&next, &path)).unwrap();
    let mut held = Vec::new();
    for session in [first, second] {
        for _ in 0..4 {
            held.push(stream::response_stream(
                files::read(session.clone(), 0, MIB).await.unwrap(),
            ));
        }
    }
    let before = reads();
    let mut waiting = Box::pin(files::read(third, 0, MIB));
    assert!(matches!(futures::poll!(&mut waiting), Poll::Pending));
    let mut first_byte = 0u8;
    let mut count = 0;
    assert_eq!(
        unsafe { held[4].Read((&mut first_byte as *mut u8).cast(), 1, Some(&mut count)) },
        S_OK
    );
    assert_eq!((first_byte, count), (0x5a, 1));
    assert!(matches!(futures::poll!(&mut waiting), Poll::Pending));
    old.close(first_id).await.unwrap();
    assert!(matches!(futures::poll!(&mut waiting), Poll::Pending));
    assert_eq!(reads(), before);

    // The second session's partially copied response still owns its full block.
    let mut tail = vec![0u8; MIB as usize - 1];
    assert_eq!(
        unsafe {
            held[4].Read(
                tail.as_mut_ptr().cast(),
                tail.len() as u32,
                Some(&mut count),
            )
        },
        S_OK
    );
    assert_eq!(count as usize, tail.len());
    assert!(tail.iter().all(|byte| *byte == 0x5a));
    let result = tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .expect("complete delivery returns the byte budget")
        .unwrap();
    result
        .while_open(|bytes| assert_eq!(bytes, expected))
        .unwrap();
    assert_eq!(reads(), before + 1);
}
