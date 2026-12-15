//! Windows reader boundary regressions. All documents and paths are synthetic.

use std::{fs, path::Path, task::Poll, time::Duration};

use tauri::http::{Request, StatusCode, Uri};
use tauri::{PhysicalSize, Url};
use uuid::Uuid;
use windows::Win32::Foundation::{STG_E_REVERTED, S_OK};

use std::sync::Arc;

use super::{
    asset_response,
    file_ipc::accept_selection,
    files::{self, FileError, Files, PickKind},
    handle_window_destroyed, page_url, revoke_binding, stream, trusted_origin, Binding,
    MountReceipt, Phase, ReaderArea, Reason, Store, ENTRY, ORIGIN,
};
use crate::sync_utils::MutexExt;

const MIB: u64 = 1024 * 1024;

mod limits;
mod sources;

fn local_scratch() -> tempfile::TempDir {
    // The Windows-under-WSL job intentionally points TEMP at a network path.
    // The positive controls here must be on a local volume.
    tempfile::Builder::new()
        .prefix("clasho-reader-test-")
        .tempdir_in(dirs::data_local_dir().expect("Windows local application data"))
        .expect("temporary local reader fixtures")
}

fn pdf(text: &str) -> Vec<u8> {
    use std::fmt::Write;

    let contents = format!("BT /F1 18 Tf 20 40 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Length {} >>\nstream\n{contents}\nendstream", contents.len()),
    ];
    let mut document = String::from("%PDF-1.4\n");
    let mut offsets = [0; 5];
    for (i, object) in objects.iter().enumerate() {
        offsets[i] = document.len();
        write!(document, "{} 0 obj\n{object}\nendobj\n", i + 1).unwrap();
    }
    let xref = document.len();
    document.push_str("xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(document, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        document,
        "trailer\n<< /Root 1 0 R /Size 6 >>\nstartxref\n{xref}\n%%EOF\n"
    )
    .unwrap();
    document.into_bytes()
}

fn open(files: &Files, path: &Path) -> Uuid {
    let grant = serde_json::to_value(files.open(path).expect("file selected")).unwrap();
    Uuid::parse_str(grant["sessionId"].as_str().unwrap()).unwrap()
}

#[test]
fn rounded_viewport_cannot_extend_the_native_surface() {
    for (scale, viewport, client) in [(1.25, 651.0, 813), (1.50, 651.0, 976)] {
        let area = ReaderArea {
            x: 0.0,
            y: 90.0,
            width: 940.0,
            height: viewport - 90.0,
            layout_revision: 1,
            geometry_epoch: 1,
        };
        let size = PhysicalSize::new((940.0_f64 * scale).round() as u32, client);
        let rect = area.physical_bounds(size, scale).unwrap().unwrap();
        let origin = rect.position.to_physical::<i32>(scale);
        let extent = rect.size.to_physical::<u32>(scale);
        assert_eq!(origin.y, (90.0 * scale).round() as i32);
        assert_eq!(
            (extent.width, origin.y as u32 + extent.height),
            (size.width, client)
        );
        assert!(matches!(
            ReaderArea {
                height: area.height + 2.0,
                ..area
            }
            .physical_bounds(size, scale),
            Err(Reason::LayoutInvalid)
        ));
    }
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn positioned_reads_stay_on_the_selected_object_and_generation() {
    let scratch = local_scratch();
    let first = scratch.path().join("alpha.pdf");
    let second = scratch.path().join("bravo.pdf");
    let a = pdf("alpha");
    let b = pdf("bravo");
    fs::write(&first, &a).unwrap();
    fs::write(&second, &b).unwrap();
    let files = Files::default();
    let next = Files::default();
    let id = open(&files, &first);
    let other_id = open(&files, &second);
    assert_eq!(
        files.session(Uuid::new_v4()).err(),
        Some(FileError::SessionClosed)
    );
    assert_eq!(next.session(id).err(), Some(FileError::SessionClosed));
    let session = files.session(id).unwrap();
    let other = files.session(other_id).unwrap();
    let (head, tail, entire_other) = tokio::join!(
        files::read(session.clone(), 0, 27),
        files::read(session.clone(), 27, a.len() as u64 - 27),
        files::read(other, 0, b.len() as u64),
    );
    head.unwrap()
        .while_open(|bytes| assert_eq!(bytes, &a[..27]))
        .unwrap();
    tail.unwrap()
        .while_open(|bytes| assert_eq!(bytes, &a[27..]))
        .unwrap();
    entire_other
        .unwrap()
        .while_open(|bytes| assert_eq!(bytes, &b))
        .unwrap();
    for (offset, length) in [(0, 0), (0, MIB + 1), (u64::MAX, 2), (a.len() as u64, 1)] {
        assert_eq!(
            files::read(session.clone(), offset, length).await.err(),
            Some(FileError::RangeInvalid)
        );
    }
    files::read(session.clone(), a.len() as u64 - 1, 1)
        .await
        .unwrap()
        .while_open(|bytes| assert_eq!(bytes, &a[a.len() - 1..]))
        .unwrap();

    let renamed = scratch.path().join("retired.pdf");
    assert_eq!(
        fs::rename(&first, &renamed).unwrap_err().raw_os_error(),
        Some(32)
    );
    let closed = serde_json::to_value(files.close(id).await.unwrap()).unwrap();
    assert_eq!(
        closed,
        serde_json::json!({"revoked": true,"released": true})
    );
    assert_eq!(
        files::read(session, 0, 1).await.err(),
        Some(FileError::SessionClosed)
    );
    fs::rename(&first, renamed).unwrap();
    fs::write(&first, &b).unwrap();
    let replacement = open(&next, &first);
    assert_ne!(replacement, id);
    files::read(next.session(replacement).unwrap(), 0, b.len() as u64)
        .await
        .unwrap()
        .while_open(|bytes| assert_eq!(bytes, &b))
        .unwrap();
    files.revoke();
    assert!(files.drained());
    assert_eq!(
        files.session(other_id).err(),
        Some(FileError::SessionClosed)
    );
}

/// Tearing down the reader page revokes every session it owns. Nothing may
/// depend on the frontend having called `close` first.
#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn revoking_the_generation_releases_every_open_session_without_a_close() {
    let scratch = local_scratch();
    let docs: Vec<_> = (0..3)
        .map(|index| {
            let path = scratch.path().join(format!("doc-{index}.pdf"));
            fs::write(&path, pdf(&format!("doc {index}"))).unwrap();
            path
        })
        .collect();
    let files = Files::default();
    let ids: Vec<_> = docs.iter().map(|path| open(&files, path)).collect();
    let sessions: Vec<_> = ids.iter().map(|id| files.session(*id).unwrap()).collect();
    // All three are live and readable before the teardown.
    for session in &sessions {
        assert!(session.is_open());
        files::read(session.clone(), 0, 1)
            .await
            .unwrap()
            .while_open(|bytes| assert_eq!(bytes, b"%"))
            .unwrap();
    }
    // No `close` call anywhere: the page was destroyed.
    files.revoke();
    assert!(files.drained(), "every slot returns on revoke alone");
    for id in &ids {
        assert_eq!(files.session(*id).err(), Some(FileError::SessionClosed));
    }
    for session in &sessions {
        assert!(!session.is_open());
        assert_eq!(
            files::read(session.clone(), 0, 1).await.err(),
            Some(FileError::SessionClosed)
        );
    }
    // A revoked generation refuses new selections and cannot be reused.
    assert_eq!(files.open(&docs[0]).err(), Some(FileError::SessionClosed));
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn file_count_is_shared_by_reader_generations() {
    let scratch = local_scratch();
    let path = scratch.path().join("fixture.pdf");
    fs::write(&path, pdf("fixture")).unwrap();
    let first = Files::default();
    let second = Files::default();
    for _ in 0..3 {
        let sessions: Vec<_> = (0..12).map(|_| open(&first, &path)).collect();
        assert_eq!(second.open(&path).err(), Some(FileError::LimitExceeded));
        for id in sessions {
            assert_eq!(
                serde_json::to_value(first.close(id).await.unwrap()).unwrap()["released"],
                true
            );
        }
        let id = open(&second, &path);
        second.close(id).await.unwrap();
    }
    fs::rename(&path, scratch.path().join("reopened.pdf")).unwrap();
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn response_stream_holds_read_capacity_and_revocation_rejects_unread_bytes() {
    let scratch = local_scratch();
    let path = scratch.path().join("fixture.pdf");
    let expected = pdf("queued response");
    fs::write(&path, &expected).unwrap();
    let files = Files::default();
    let id = open(&files, &path);
    let session = files.session(id).unwrap();
    let mut streams = Vec::new();
    for _ in 0..4 {
        streams.push(stream::response_stream(
            files::read(session.clone(), 0, expected.len() as u64)
                .await
                .unwrap(),
        ));
    }
    let mut queued: Vec<_> = (0..8)
        .map(|_| Box::pin(files::read(session.clone(), 0, 1)))
        .collect();
    for read in &mut queued {
        assert!(matches!(futures::poll!(read), Poll::Pending));
    }
    assert_eq!(
        files::read(session.clone(), 0, 1).await.err(),
        Some(FileError::Busy)
    );

    let mut output = vec![0u8; expected.len()];
    let mut count = 0;
    let completed = streams.pop().unwrap();
    assert_eq!(
        unsafe {
            completed.Read(
                output.as_mut_ptr().cast(),
                output.len() as u32,
                Some(&mut count),
            )
        },
        S_OK
    );
    assert_eq!(count as usize, expected.len());
    assert_eq!(output, expected);
    let first = queued.remove(0).await.unwrap();
    first.while_open(|bytes| assert_eq!(bytes, b"%")).unwrap();
    // Hold the newly admitted result so no queue entry can get ahead of close.
    files.close(id).await.unwrap();
    for read in queued {
        assert_eq!(read.await.err(), Some(FileError::SessionClosed));
    }
    let held = streams.pop().unwrap();
    count = 8;
    assert_eq!(
        unsafe { held.Read(output.as_mut_ptr().cast(), 8, Some(&mut count)) },
        STG_E_REVERTED
    );
    assert_eq!(count, 0);
    assert_eq!(
        first.while_open(|_| ()).err(),
        Some(FileError::SessionClosed)
    );
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn queued_read_deadline_does_not_release_an_in_flight_response() {
    let scratch = local_scratch();
    let path = scratch.path().join("fixture.pdf");
    fs::write(&path, pdf("timeout")).unwrap();
    let files = Files::default();
    let session = files.session(open(&files, &path)).unwrap();
    let mut held = Vec::new();
    for _ in 0..4 {
        held.push(files::read(session.clone(), 0, 1).await.unwrap());
    }
    tokio::time::pause();
    let mut queued = Box::pin(files::read(session.clone(), 1, 1));
    assert!(matches!(futures::poll!(&mut queued), Poll::Pending));
    tokio::time::advance(Duration::from_millis(4_999)).await;
    assert!(matches!(futures::poll!(&mut queued), Poll::Pending));
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(queued.await.err(), Some(FileError::Busy));
    tokio::time::resume();
    drop(held.pop());
    files::read(session, 1, 1)
        .await
        .unwrap()
        .while_open(|bytes| assert_eq!(bytes, b"P"))
        .unwrap();
}

/// The picker's cancel outcome is `Ok(None)`: no grant, no session, no bytes.
#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn a_cancelled_picker_yields_no_grant_and_leaves_every_slot_free() {
    let scratch = local_scratch();
    let path = scratch.path().join("after-cancel.pdf");
    fs::write(&path, pdf("after cancel")).unwrap();
    let files = Arc::new(Files::default());
    let before = files::READ_CALLS.load(std::sync::atomic::Ordering::SeqCst);
    let cancelled = match accept_selection(Arc::clone(&files), None, PickKind::Document).await {
        Ok(None) => true,
        Ok(Some(_)) => panic!("a cancelled picker must not yield a grant"),
        Err(failure) => panic!("cancellation must stay Ok(None), got {:?}", failure.code),
    };
    assert!(cancelled);
    assert_eq!(
        files::READ_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        before
    );
    // Nothing was reserved: all twelve slots still open and close cleanly.
    let ids: Vec<_> = (0..12).map(|_| open(&files, &path)).collect();
    for id in ids {
        files.close(id).await.unwrap();
    }
    assert_eq!(
        files::READ_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        before
    );
}

/// An accepted local selection opens exactly one session and reads no bytes.
#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn an_accepted_selection_opens_one_session_without_reading() {
    let scratch = local_scratch();
    let path = scratch.path().join("accepted.pdf");
    let document = pdf("accepted");
    fs::write(&path, &document).unwrap();
    let files = Arc::new(Files::default());
    let before = files::READ_CALLS.load(std::sync::atomic::Ordering::SeqCst);
    let granted = accept_selection(Arc::clone(&files), Some(path), PickKind::Document)
        .await
        .map(|grant| grant.map(|g| serde_json::to_value(g).unwrap()));
    let granted = match granted {
        Ok(Some(grant)) => grant,
        Ok(None) => panic!("acceptance must yield one grant"),
        Err(failure) => panic!("a local document must be accepted: {:?}", failure.code),
    };
    // Release the slot even if an assertion below unwinds, so a failure cannot
    // starve the shared twelve-session pool for later serial tests.
    let id = Uuid::parse_str(granted["sessionId"].as_str().unwrap()).unwrap();
    let guard = AutoClose {
        files: Arc::clone(&files),
        id: Some(id),
    };
    assert_eq!(granted["byteLength"].as_u64(), Some(document.len() as u64));
    assert_eq!(
        files::READ_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        before
    );
    guard.close().await;
}

/// Closes its session on drop unless `close` already ran, so an early panic
/// cannot leave a slot reserved in the shared session pool.
struct AutoClose {
    files: Arc<Files>,
    id: Option<Uuid>,
}

impl AutoClose {
    async fn close(mut self) {
        if let Some(id) = self.id.take() {
            self.files.close(id).await.unwrap();
        }
    }
}

impl Drop for AutoClose {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            // The runtime may be unavailable during unwind; `revoke` is
            // synchronous and always returns the slot.
            self.files.release(id);
        }
    }
}

fn reader_binding(mount_id: Uuid, files: Arc<Files>) -> Binding {
    Binding {
        receipt: MountReceipt {
            mount_id,
            generation: 1,
        },
        label: "reader".into(),
        phase: Phase::Ready,
        creating: false,
        waiting_for_files: false,
        failure: None,
        revision: 0,
        bounds: None,
        files,
        completion: None,
    }
}

/// Two synthetic documents open in one reader binding, ready for teardown.
fn teardown_fixture() -> (tempfile::TempDir, Arc<Files>, Vec<Uuid>, Store) {
    let scratch = local_scratch();
    let files = Arc::new(Files::default());
    let ids: Vec<_> = (0..2)
        .map(|index| {
            let path = scratch.path().join(format!("teardown-{index}.pdf"));
            fs::write(&path, pdf(&format!("teardown {index}"))).unwrap();
            open(&files, &path)
        })
        .collect();
    let store = Store::default();
    store.lock_recover().binding = Some(reader_binding(Uuid::new_v4(), Arc::clone(&files)));
    (scratch, files, ids, store)
}

/// The window-destroyed path revokes every session its binding owns and clears
/// the binding so nothing can address it again.
#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn window_destroyed_revokes_every_open_session_and_clears_the_binding() {
    let (_scratch, files, ids, store) = teardown_fixture();
    let mount_id = store
        .lock_recover()
        .binding
        .as_ref()
        .unwrap()
        .receipt
        .mount_id;
    let epoch = store.lock_recover().geometry_epoch;
    let removed = handle_window_destroyed(&store).expect("a live binding is torn down");
    assert_eq!(removed.receipt.mount_id, mount_id);
    assert!(store.lock_recover().binding.is_none());
    assert_eq!(store.lock_recover().geometry_epoch, epoch + 1);
    for id in &ids {
        assert_eq!(files.session(*id).err(), Some(FileError::SessionClosed));
    }
    // A second destroy with no binding is a no-op.
    assert!(handle_window_destroyed(&store).is_none());
}

/// The unmount path marks the binding as destroying and revokes all sessions
/// immediately, without waiting for the frontend to close anything.
#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn unmount_marks_destroying_and_revokes_every_open_session() {
    let (_scratch, files, ids, store) = teardown_fixture();
    let mount_id = store
        .lock_recover()
        .binding
        .as_ref()
        .unwrap()
        .receipt
        .mount_id;
    assert_eq!(revoke_binding(&store), Some(mount_id));
    {
        let host = store.lock_recover();
        let binding = host.binding.as_ref().expect("binding stays until release");
        assert!(matches!(binding.phase, Phase::Destroying));
    }
    for id in &ids {
        assert_eq!(files.session(*id).err(), Some(FileError::SessionClosed));
    }
    // Nothing to revoke when no binding exists.
    assert!(revoke_binding(&Store::default()).is_none());
}

/// Spec §2.2/§2.4: only the published reader origin and entry page are trusted;
/// forged sources, extra ports, queries and userinfo are refused.
#[test]
fn only_the_published_reader_origin_and_entry_are_trusted() {
    assert!(page_url(&Url::parse(ENTRY).unwrap()));
    for rejected in [
        "http://clasho-reader.localhost/index.html",
        "https://clasho-reader.localhost:444/index.html",
        "https://clasho-reader.localhost/index.html?x=1",
        "https://clasho-reader.localhost/other.html",
        "https://user@clasho-reader.localhost/index.html",
        "https://clasho-reader.localhost.evil.test/index.html",
        "https://clasho.localhost/index.html",
        "https://127.0.0.1/index.html",
    ] {
        assert!(!page_url(&Url::parse(rejected).unwrap()), "{rejected}");
    }

    let with_origin = |origin: Option<&str>| {
        let mut builder = Request::builder().uri(ENTRY);
        if let Some(origin) = origin {
            builder = builder.header("origin", origin);
        }
        builder.body(Vec::new()).unwrap()
    };
    assert!(trusted_origin(&with_origin(Some(ORIGIN))).is_some());
    assert!(trusted_origin(&with_origin(Some("https://clasho-reader.localhost:443"))).is_some());
    assert!(trusted_origin(&with_origin(None)).is_none());
    for forged in [
        "http://clasho-reader.localhost",
        "https://clasho-reader.localhost:444",
        "https://evil.test",
        "null",
    ] {
        assert!(
            trusted_origin(&with_origin(Some(forged))).is_none(),
            "{forged}"
        );
    }
    let duplicate = Request::builder()
        .uri(ENTRY)
        .header("origin", ORIGIN)
        .header("origin", ORIGIN)
        .body(Vec::new())
        .unwrap();
    assert!(trusted_origin(&duplicate).is_none());

    for accepted in [
        "https://clasho-reader.localhost/index.html",
        "https://clasho-reader.localhost:443/index.html",
    ] {
        let uri: Uri = accepted.parse().unwrap();
        assert!(super::transport::reader_uri(&uri), "{accepted}");
    }
    for rejected in [
        "http://clasho-reader.localhost/index.html",
        "https://clasho-reader.localhost:444/index.html",
        "https://clasho-reader.localhost.evil.test/index.html",
        "https://clasho.localhost/index.html",
        "https://user@clasho-reader.localhost/index.html",
        "https://127.0.0.1/index.html",
    ] {
        let uri: Uri = rejected.parse().unwrap();
        assert!(!super::transport::reader_uri(&uri), "{rejected}");
    }
}

/// Spec §7.4: the protocol handler serves only allow-listed assets; traversal,
/// unknown paths, queries, wrong sources and write methods are refused.
#[test]
fn asset_responses_refuse_everything_outside_the_allowlist() {
    let request = |method: &str, target: &str| {
        Request::builder()
            .method(method)
            .uri(target)
            .body(Vec::new())
            .unwrap()
    };
    for (target, allowed) in [
        (ENTRY, false),
        ("http://clasho-reader.localhost/index.html", true),
        ("https://clasho-reader.localhost:444/index.html", true),
        ("https://clasho.localhost/index.html", true),
    ] {
        let response = asset_response(&request("GET", target), allowed);
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{target}");
    }
    let post = asset_response(&request("POST", ENTRY), true);
    assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(post.headers().get("allow").unwrap(), "GET, HEAD");

    for target in [
        "https://clasho-reader.localhost/index.html?cache=1",
        "https://clasho-reader.localhost/../index.html",
        "https://clasho-reader.localhost/assets/../index.html",
        "https://clasho-reader.localhost/%2e%2e/index.html",
        "https://clasho-reader.localhost/%5cindex.html",
        "https://clasho-reader.localhost//server/share",
        "https://clasho-reader.localhost/unknown.exe",
        "https://clasho-reader.localhost/pdf-resources/",
    ] {
        let response = asset_response(&request("GET", target), true);
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{target}");
    }

    let entry = asset_response(&request("GET", ENTRY), true);
    assert_eq!(
        entry.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(entry.headers().get("cache-control").unwrap(), "no-store");
    assert_eq!(
        entry.headers().get("cross-origin-resource-policy").unwrap(),
        "same-origin"
    );
    assert_eq!(
        entry.headers().get("referrer-policy").unwrap(),
        "no-referrer"
    );
    assert_eq!(
        entry.headers().get("content-security-policy").unwrap(),
        super::CSP
    );

    let worker = asset_response(
        &request(
            "GET",
            "https://clasho-reader.localhost/assets/pdf.worker.min-abc123.mjs",
        ),
        true,
    );
    assert_eq!(
        worker.headers().get("content-security-policy").unwrap(),
        super::WORKER_CSP
    );

    // With bundled assets present, the listed file is served byte-for-byte and
    // HEAD returns headers without a body.
    #[cfg(feature = "bundled-reader")]
    assert!(
        !super::ASSETS.is_empty(),
        "bundled-reader builds must embed the reader assets"
    );
    if let Some((path, mime, bytes)) = super::ASSETS.first() {
        // Generated manifests already include the leading slash.
        let target = format!("https://clasho-reader.localhost{path}");
        let get = asset_response(&request("GET", &target), true);
        assert_eq!(get.status(), StatusCode::OK, "{target}");
        assert_eq!(get.body().as_ref(), *bytes);
        assert_eq!(
            get.headers().get("content-type").unwrap().to_str().unwrap(),
            *mime
        );
        let head = asset_response(&request("HEAD", &target), true);
        assert_eq!(head.status(), StatusCode::OK);
        assert!(head.body().is_empty());
    }
}

/// Spec §6: failures expose only the documented snake_case code; no path,
/// document body, password or internal handle may appear on the wire.
#[test]
fn failures_expose_only_the_documented_error_code() {
    for (error, code) in [
        (FileError::AccessDenied, "access_denied"),
        (FileError::SourceNotLocal, "source_not_local"),
        (FileError::NotRegularFile, "not_regular_file"),
        (FileError::ReparseRejected, "reparse_rejected"),
        (FileError::PlaceholderRejected, "placeholder_rejected"),
        (FileError::FileUnreadable, "file_unreadable"),
        (FileError::RangeInvalid, "range_invalid"),
        (FileError::SessionClosed, "session_closed"),
        (FileError::LimitExceeded, "limit_exceeded"),
        (FileError::IdentityFailed, "identity_failed"),
        (FileError::Busy, "busy"),
        (FileError::UnsupportedType, "unsupported_type"),
    ] {
        let value = serde_json::to_value(super::file_ipc::Failure::from(error)).unwrap();
        let object = value.as_object().expect("failure is a JSON object");
        assert_eq!(object.len(), 1, "{code} must expose exactly one field");
        assert_eq!(
            object.get("code").and_then(|code| code.as_str()),
            Some(code)
        );
        let wire = value.to_string();
        assert!(
            !wire.contains('/') && !wire.contains('\\'),
            "{code} leaked a path-like token: {wire}"
        );
    }
}
