use std::{
    fs::OpenOptions,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    sync::atomic::Ordering,
};

use windows_sys::Win32::{
    Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    },
    System::IO::DeviceIoControl,
};

use super::*;

fn attributes(path: &Path, flags: u32) {
    let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: the UTF-16 buffer is NUL-terminated and lives through the call.
    assert_ne!(unsafe { SetFileAttributesW(path.as_ptr(), flags) }, 0);
}

fn junction(path: &Path, target: &Path) {
    // Mount-point reparse data needs no symbolic-link privilege or developer mode.
    fs::create_dir(path).unwrap();
    let substitute: Vec<_> = format!(r"\??\{}", target.display())
        .encode_utf16()
        .collect();
    let print: Vec<_> = target.as_os_str().encode_wide().collect();
    let mut buffer = Vec::new();
    buffer.extend_from_slice(&0xa000_0003u32.to_le_bytes()); // IO_REPARSE_TAG_MOUNT_POINT
    let data_length = (8 + (substitute.len() + print.len() + 2) * 2) as u16;
    buffer.extend_from_slice(&data_length.to_le_bytes());
    buffer.extend_from_slice(&0u16.to_le_bytes());
    for value in [
        0,
        substitute.len() * 2,
        (substitute.len() + 1) * 2,
        print.len() * 2,
    ] {
        buffer.extend_from_slice(&(value as u16).to_le_bytes());
    }
    for value in substitute
        .into_iter()
        .chain(Some(0))
        .chain(print)
        .chain(Some(0))
    {
        buffer.extend_from_slice(&value.to_le_bytes());
    }
    let directory = OpenOptions::new()
        .access_mode(0x4000_0000) // GENERIC_WRITE, only for the synthetic fixture.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .unwrap();
    let mut returned = 0;
    // SAFETY: the opened directory handle and reparse buffer are valid for this synchronous call.
    assert_ne!(
        unsafe {
            DeviceIoControl(
                directory.as_raw_handle(),
                0x0009_00a4, // FSCTL_SET_REPARSE_POINT
                buffer.as_ptr().cast(),
                buffer.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        },
        0,
        "create synthetic junction: {}",
        std::io::Error::last_os_error()
    );
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn rejected_sources_never_read_bytes_or_leak_session_slots() {
    let scratch = local_scratch();
    let files = Files::default();
    let before = files::READ_CALLS.load(Ordering::SeqCst);
    let valid = scratch.path().join("control.PDF");
    fs::write(&valid, pdf("local source positive control")).unwrap();
    let empty = scratch.path().join("empty.pdf");
    fs::write(&empty, []).unwrap();
    let directory = scratch.path().join("directory.pdf");
    fs::create_dir(&directory).unwrap();
    let unsupported = scratch.path().join("unsupported.svg");
    fs::write(&unsupported, b"<svg/>").unwrap();
    for (path, error) in [
        (empty, FileError::NotRegularFile),
        (directory, FileError::NotRegularFile),
        (unsupported, FileError::UnsupportedType),
        (
            Path::new(r"\\clasho-reader.invalid\fixtures\absent.pdf").to_owned(),
            FileError::SourceNotLocal,
        ),
        (
            Path::new(r"\\?\UNC\clasho-reader.invalid\fixtures\absent.pdf").to_owned(),
            FileError::SourceNotLocal,
        ),
        (Path::new(r"\\.\NUL").to_owned(), FileError::SourceNotLocal),
        (
            Path::new(r"C:relative.pdf").to_owned(),
            FileError::SourceNotLocal,
        ),
        (
            valid.with_file_name("control.PDF:secret"),
            FileError::NotRegularFile,
        ),
    ] {
        assert_eq!(files.open(&path).err(), Some(error), "{path:?}");
    }

    for (name, size, kind) in [
        ("large.pdf", 256 * MIB + 1, files::PickKind::Document),
        ("large.markdown", 2 * MIB + 1, files::PickKind::Document),
        ("large.png", 8 * MIB + 1, files::PickKind::Image),
    ] {
        let path = scratch.path().join(name);
        fs::File::create(&path).unwrap().set_len(size).unwrap();
        assert_eq!(
            files.open_as(&path, kind).err(),
            Some(FileError::LimitExceeded)
        );
    }
    assert_eq!(
        files.open_as(&valid, files::PickKind::Image).err(),
        Some(FileError::UnsupportedType)
    );
    let offline = scratch.path().join("offline.pdf");
    fs::write(&offline, pdf("offline fixture")).unwrap();
    attributes(&offline, FILE_ATTRIBUTE_OFFLINE);
    let rejection = files.open(&offline).err();
    attributes(&offline, FILE_ATTRIBUTE_NORMAL);
    assert_eq!(rejection, Some(FileError::PlaceholderRejected));

    let target = scratch.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("nested.pdf"), pdf("junction target")).unwrap();
    let link = scratch.path().join("junction");
    junction(&link, &target);
    let rejection = files.open(&link.join("nested.pdf")).err();
    fs::remove_dir(&link).unwrap();
    assert_eq!(rejection, Some(FileError::ReparseRejected));
    assert_eq!(files::READ_CALLS.load(Ordering::SeqCst), before);

    // All failed opens must return their reservations; all twelve remain usable.
    let ids: Vec<_> = (0..12).map(|_| open(&files, &valid)).collect();
    files::read(files.session(ids[0]).unwrap(), 0, 1)
        .await
        .unwrap()
        .while_open(|bytes| assert_eq!(bytes, b"%"))
        .unwrap();
    assert_eq!(files::READ_CALLS.load(Ordering::SeqCst), before + 1);
    for id in ids {
        files.close(id).await.unwrap();
    }
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn an_open_document_denies_writers_and_reads_exact_pinned_bytes() {
    const ERROR_SHARING_VIOLATION: i32 = 32;

    let scratch = local_scratch();
    let files = Files::default();
    let before = files::READ_CALLS.load(Ordering::SeqCst);
    let path = scratch.path().join("pinned.pdf");
    let original = pdf("pinned source");
    fs::write(&path, &original).unwrap();
    let id = open(&files, &path);
    let session = files.session(id).unwrap();

    // The grant is open with FILE_SHARE_READ, so no writer can truncate or
    // replace the bytes the pinned offsets already address.
    let denied = OpenOptions::new().write(true).open(&path).unwrap_err();
    assert_eq!(denied.raw_os_error(), Some(ERROR_SHARING_VIOLATION));
    assert_eq!(fs::read(&path).unwrap(), original);

    // Reads still return exactly the selected bytes across both halves.
    let size = original.len() as u64;
    let (head, tail) = tokio::join!(
        files::read(session.clone(), 0, 27),
        files::read(session.clone(), 27, size - 27),
    );
    head.unwrap()
        .while_open(|bytes| assert_eq!(bytes, &original[..27]))
        .unwrap();
    tail.unwrap()
        .while_open(|bytes| assert_eq!(bytes, &original[27..]))
        .unwrap();
    assert_eq!(files::READ_CALLS.load(Ordering::SeqCst), before + 2);

    // Revocation stops further reads without issuing positioned I/O.
    files.close(id).await.unwrap();
    assert_eq!(
        files::read(session, 0, 1).await.err(),
        Some(FileError::SessionClosed)
    );
    assert_eq!(files::READ_CALLS.load(Ordering::SeqCst), before + 2);
}

#[tokio::test]
#[serial_test::serial(reader_sessions)]
async fn a_document_that_turns_into_a_placeholder_revokes_without_positioned_reads() {
    let scratch = local_scratch();
    let files = Files::default();
    let before = files::READ_CALLS.load(Ordering::SeqCst);
    let path = scratch.path().join("dehydrated.pdf");
    fs::write(&path, pdf("dehydrated source")).unwrap();
    let id = open(&files, &path);
    let session = files.session(id).unwrap();
    // A cloud placeholder becomes unavoidable after selection.
    attributes(&path, FILE_ATTRIBUTE_OFFLINE);
    let error = files::read(session.clone(), 0, 1).await.err();
    attributes(&path, FILE_ATTRIBUTE_NORMAL);
    assert_eq!(error, Some(FileError::FileUnreadable));
    assert!(!session.is_open());
    assert_eq!(files::READ_CALLS.load(Ordering::SeqCst), before);
    assert_eq!(
        files::read(session, 0, 1).await.err(),
        Some(FileError::SessionClosed)
    );
    assert_eq!(files::READ_CALLS.load(Ordering::SeqCst), before);
}
