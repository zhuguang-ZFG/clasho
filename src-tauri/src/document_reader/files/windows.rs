use std::{
    ffi::OsString,
    fs::File,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, Prefix},
    ptr::{null, null_mut},
};

use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            NtCreateFile, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN,
            FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
        },
    },
    Win32::{
        Foundation::{
            HANDLE, INVALID_HANDLE_VALUE, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE,
            STATUS_FILE_IS_A_DIRECTORY, STATUS_IO_REPARSE_TAG_NOT_HANDLED, STATUS_NOT_A_DIRECTORY,
            STATUS_REPARSE_POINT_ENCOUNTERED, UNICODE_STRING,
        },
        Storage::FileSystem::{
            CreateFileW, FileAttributeTagInfo, FileBasicInfo, FileIdInfo, FileStandardInfo,
            GetDriveTypeW, GetFileInformationByHandleEx, GetFileType,
            GetVolumeNameForVolumeMountPointW, FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_DIRECTORY,
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
            FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FILE_STANDARD_INFO, FILE_TRAVERSE, FILE_TYPE_DISK, OPEN_EXISTING, SYNCHRONIZE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

use super::{FileError, PickKind};

// DRIVE_REMOVABLE and DRIVE_FIXED, as defined by GetDriveTypeW.
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

pub(super) struct Opened {
    pub(super) file: File,
    pub(super) name: String,
    pub(super) size: u64,
    pub(super) volume: u64,
    pub(super) file_id: [u8; 16],
    stamp: [i64; 2],
}

fn checked_parts(path: &Path) -> Result<(u8, Vec<OsString>), FileError> {
    let mut path_parts = path.components();
    let drive = match path_parts.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            _ => return Err(FileError::SourceNotLocal),
        },
        _ => return Err(FileError::SourceNotLocal),
    };
    if path_parts.next() != Some(Component::RootDir) {
        return Err(FileError::SourceNotLocal);
    }
    // Components normalizes interior dot segments. Reject those in the input before walking.
    let raw: Vec<_> = path.as_os_str().encode_wide().collect();
    let suffix = raw
        .iter()
        .position(|c| *c == u16::from(b':'))
        .ok_or(FileError::SourceNotLocal)?
        + 1;
    for part in raw[suffix..]
        .split(|c| matches!(*c, 47 | 92))
        .filter(|part| !part.is_empty())
    {
        if part == [46]
            || part == [46, 46]
            || part.iter().any(|c| matches!(*c, 0 | 58))
            || part.last().is_some_and(|c| matches!(*c, 32 | 46))
        {
            return Err(FileError::NotRegularFile);
        }
    }
    let mut result = Vec::new();
    for part in path_parts {
        let Component::Normal(part) = part else {
            return Err(FileError::NotRegularFile);
        };
        result.push(part.to_os_string());
    }
    if result.is_empty() {
        return Err(FileError::NotRegularFile);
    }
    Ok((drive, result))
}

fn root(drive: u8) -> Result<File, FileError> {
    let root = [u16::from(drive), 58, 92, 0];
    let mut volume_name = [0u16; 64];
    // Resolve a local volume mount point rather than opening through a mutable drive mapping.
    let handle = unsafe {
        if !matches!(GetDriveTypeW(root.as_ptr()), DRIVE_FIXED | DRIVE_REMOVABLE)
            || GetVolumeNameForVolumeMountPointW(
                root.as_ptr(),
                volume_name.as_mut_ptr(),
                volume_name.len() as u32,
            ) == 0
            || !matches!(
                GetDriveTypeW(volume_name.as_ptr()),
                DRIVE_FIXED | DRIVE_REMOVABLE
            )
        {
            return Err(FileError::SourceNotLocal);
        }
        CreateFileW(
            volume_name.as_ptr(),
            FILE_READ_ATTRIBUTES | FILE_TRAVERSE | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(FileError::SourceNotLocal);
    }
    // SAFETY: The successful CreateFileW handle is owned by this call.
    let directory = unsafe { File::from_raw_handle(handle) };
    attributes(&directory, true)?;
    Ok(directory)
}

fn child(
    parent: &File,
    name: &OsString,
    directory: bool,
    read_data: bool,
) -> Result<File, FileError> {
    let mut buffer: Vec<_> = name.encode_wide().collect();
    let bytes =
        u16::try_from(buffer.len().saturating_mul(2)).map_err(|_| FileError::NotRegularFile)?;
    let entry = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: buffer.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: (&entry as *const UNICODE_STRING).cast_mut(),
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        SecurityDescriptor: null_mut(),
        SecurityQualityOfService: null_mut(),
    };
    let mut handle: HANDLE = null_mut();
    let mut status = IO_STATUS_BLOCK::default();
    let access = FILE_READ_ATTRIBUTES
        | SYNCHRONIZE
        | (if directory {
            FILE_TRAVERSE
        } else if read_data {
            FILE_READ_DATA
        } else {
            0
        });
    let options = FILE_OPEN_REPARSE_POINT
        | FILE_SYNCHRONOUS_IO_NONALERT
        | if directory {
            FILE_DIRECTORY_FILE
        } else {
            FILE_NON_DIRECTORY_FILE
        };
    // SAFETY: all NT structures point to live memory and the root handle stays open.
    let code = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut status,
            null(),
            0,
            if directory {
                FILE_SHARE_READ | FILE_SHARE_WRITE
            } else {
                FILE_SHARE_READ
            },
            FILE_OPEN,
            options,
            null(),
            0,
        )
    };
    if code < 0 {
        return Err(match code {
            STATUS_REPARSE_POINT_ENCOUNTERED | STATUS_IO_REPARSE_TAG_NOT_HANDLED => {
                FileError::ReparseRejected
            }
            STATUS_FILE_IS_A_DIRECTORY | STATUS_NOT_A_DIRECTORY => FileError::NotRegularFile,
            _ => FileError::FileUnreadable,
        });
    }
    // SAFETY: a successful NtCreateFile returned a distinct owned handle.
    let file = unsafe { File::from_raw_handle(handle) };
    self::attributes(&file, directory)?;
    Ok(file)
}

fn attributes(file: &File, directory: bool) -> Result<(), FileError> {
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: `tag` is writable for the exact requested structure size.
    if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK
        || unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileAttributeTagInfo,
                (&mut tag as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
                size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
            )
        } == 0
    {
        return Err(FileError::NotRegularFile);
    }
    let flags = tag.FileAttributes;
    if flags
        & (FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN)
        != 0
    {
        return Err(FileError::PlaceholderRejected);
    }
    if flags & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(FileError::ReparseRejected);
    }
    if flags & FILE_ATTRIBUTE_DEVICE != 0 || (flags & FILE_ATTRIBUTE_DIRECTORY != 0) != directory {
        return Err(FileError::NotRegularFile);
    }
    Ok(())
}

fn file_id(file: &File) -> Result<FILE_ID_INFO, FileError> {
    let mut id = FILE_ID_INFO::default();
    // SAFETY: the handle is valid, and the requested structure is properly sized.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut id as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0
    {
        return Err(FileError::FileUnreadable);
    }
    Ok(id)
}

fn state(file: &File) -> Result<(u64, [i64; 2]), FileError> {
    let (mut standard, mut basic) = (FILE_STANDARD_INFO::default(), FILE_BASIC_INFO::default());
    // SAFETY: Windows writes into live, correctly sized structures.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&mut standard as *mut FILE_STANDARD_INFO).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        ) == 0
            || GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&mut basic as *mut FILE_BASIC_INFO).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            ) == 0
    } || standard.DeletePending
        || standard.Directory
        || standard.EndOfFile < 0
    {
        return Err(FileError::FileUnreadable);
    }
    Ok((
        standard.EndOfFile as u64,
        [basic.LastWriteTime, basic.ChangeTime],
    ))
}

pub(super) fn open(path: &Path, kind: PickKind) -> Result<Opened, FileError> {
    let (drive, parts) = checked_parts(path)?;
    let (name, directories) = parts.split_last().ok_or(FileError::NotRegularFile)?;
    let max_size = kind.file_limit(Path::new(name))?;
    let name_text = name.to_string_lossy().into_owned();
    let mut chain = vec![root(drive)?];
    let volume = file_id(&chain[0])?.VolumeSerialNumber;
    for directory in directories {
        let entry = child(chain.last().expect("pinned root"), directory, true, false)?;
        if file_id(&entry)?.VolumeSerialNumber != volume {
            return Err(FileError::SourceNotLocal);
        }
        chain.push(entry);
    }
    let parent = chain.last().expect("pinned root");
    // Inspect without requesting data access; keep that handle pinned across the data open.
    let metadata = child(parent, name, false, false)?;
    let id = file_id(&metadata)?;
    if id.VolumeSerialNumber != volume {
        return Err(FileError::SourceNotLocal);
    }
    let (size, stamp) = state(&metadata)?;
    if size == 0 {
        return Err(FileError::NotRegularFile);
    }
    if size > max_size {
        return Err(FileError::LimitExceeded);
    }
    let file = child(parent, name, false, true)?;
    let actual = file_id(&file)?;
    if actual.VolumeSerialNumber != volume
        || actual.FileId.Identifier != id.FileId.Identifier
        || state(&file)? != (size, stamp)
    {
        return Err(FileError::FileUnreadable);
    }
    Ok(Opened {
        file,
        name: name_text,
        size,
        volume,
        file_id: actual.FileId.Identifier,
        stamp,
    })
}

pub(super) fn verify(opened: &Opened) -> Result<(), FileError> {
    attributes(&opened.file, false).map_err(|_| FileError::FileUnreadable)?;
    let id = file_id(&opened.file)?;
    if id.VolumeSerialNumber != opened.volume
        || id.FileId.Identifier != opened.file_id
        || state(&opened.file)? != (opened.size, opened.stamp)
    {
        return Err(FileError::FileUnreadable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (tempfile::TempDir, Opened) {
        let scratch = tempfile::Builder::new()
            .prefix("clasho-reader-verify-")
            .tempdir_in(dirs::data_local_dir().expect("Windows local application data"))
            .expect("temporary local reader fixture");
        let path = scratch.path().join(name);
        std::fs::write(&path, b"%PDF-1.4\n%%EOF\n").expect("synthetic document");
        let opened = open(&path, PickKind::Document).expect("local fixture opens");
        (scratch, opened)
    }

    fn drifted(opened: &Opened) -> Opened {
        Opened {
            file: opened.file.try_clone().expect("clone the pinned handle"),
            name: opened.name.clone(),
            size: opened.size,
            volume: opened.volume,
            file_id: opened.file_id,
            stamp: opened.stamp,
        }
    }

    #[test]
    fn verify_accepts_an_unchanged_snapshot() {
        let (_scratch, opened) = fixture("stable.pdf");
        assert_eq!(verify(&opened), Ok(()));
    }

    #[test]
    fn verify_rejects_a_changed_file_identity() {
        let (_scratch, opened) = fixture("identity.pdf");
        let mut changed = drifted(&opened);
        changed.file_id[0] ^= 0xff;
        assert_eq!(verify(&changed), Err(FileError::FileUnreadable));
    }

    #[test]
    fn verify_rejects_a_changed_size() {
        let (_scratch, opened) = fixture("size.pdf");
        let mut changed = drifted(&opened);
        changed.size += 1;
        assert_eq!(verify(&changed), Err(FileError::FileUnreadable));
    }

    #[test]
    fn verify_rejects_a_changed_timestamp() {
        let (_scratch, opened) = fixture("timestamp.pdf");
        let mut changed = drifted(&opened);
        changed.stamp[0] ^= 1;
        assert_eq!(verify(&changed), Err(FileError::FileUnreadable));
    }
}
