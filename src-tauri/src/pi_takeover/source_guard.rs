use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    mem::size_of,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Storage::FileSystem::{
    FileAttributeTagInfo, FileIdInfo, GetFileInformationByHandleEx, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_SHARE_READ,
};

use super::{TakeoverError, MAX_SOURCE_FILE_BYTES};

pub(super) struct Guard {
    pub(super) models: Option<Vec<u8>>,
    pub(super) settings: Option<Vec<u8>>,
    pub(super) identity_digest: String,
    pub(super) handles: Vec<File>,
}

struct Input {
    bytes: Option<Vec<u8>>,
    identity: Option<[u8; 24]>,
    handle: Option<File>,
}

pub(super) fn read(source_dir: &Path, require_present: bool) -> Result<Guard, TakeoverError> {
    let canonical = source_dir
        .canonicalize()
        .map_err(|_| TakeoverError::InvalidSource)?;
    if !canonical.is_dir() {
        return Err(TakeoverError::InvalidSource);
    }

    // Keep the directory object open so its identity remains available while
    // the file handles below pin the actual configuration objects.
    let root = open_directory(&canonical)?;
    let root_identity = file_identity(&root)?;
    let models = read_input(&canonical.join("models.json"), require_present)?;
    let settings = read_input(&canonical.join("settings.json"), require_present)?;

    // Reopen through the selected path after resolving both inputs. If the
    // directory was replaced during snapshot creation, reject the mixed view.
    let current_root = open_directory(&canonical)?;
    if file_identity(&current_root)? != root_identity {
        return Err(TakeoverError::SourceChanged);
    }

    let identity_digest = digest_identities(
        &root_identity,
        models.identity.as_ref(),
        settings.identity.as_ref(),
    );
    let mut handles = Vec::with_capacity(4);
    handles.push(root);
    handles.push(current_root);
    handles.extend(models.handle);
    handles.extend(settings.handle);
    Ok(Guard {
        models: models.bytes,
        settings: settings.bytes,
        identity_digest,
        handles,
    })
}

fn open_directory(path: &Path) -> Result<File, TakeoverError> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let file = options
        .open(path)
        .map_err(|_| TakeoverError::InvalidSource)?;
    if !file
        .metadata()
        .map_err(|_| TakeoverError::InvalidSource)?
        .is_dir()
        || attributes(&file)? & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(file)
}

fn read_input(path: &Path, require_present: bool) -> Result<Input, TakeoverError> {
    match fs::symlink_metadata(path) {
        Ok(metadata)
            if metadata.file_type().is_file() && metadata.len() <= MAX_SOURCE_FILE_BYTES => {}
        Ok(_) => return Err(TakeoverError::InvalidSource),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !require_present => {
            return Ok(Input {
                bytes: None,
                identity: None,
                handle: None,
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // Windows cannot lock an absent directory entry against creation
            // without writing into the user's Pi directory. Fail closed.
            return Err(TakeoverError::SourceChanged);
        }
        Err(_) => return Err(TakeoverError::InvalidSource),
    }

    let mut options = OpenOptions::new();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            TakeoverError::SourceChanged
        } else {
            TakeoverError::InvalidSource
        }
    })?;
    let metadata = file.metadata().map_err(|_| TakeoverError::InvalidSource)?;
    if !metadata.is_file()
        || metadata.len() > MAX_SOURCE_FILE_BYTES
        || attributes(&file)? & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return Err(TakeoverError::InvalidSource);
    }
    let identity = file_identity(&file)?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    (&file)
        .take(MAX_SOURCE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| TakeoverError::InvalidSource)?;
    if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(Input {
        bytes: Some(bytes),
        identity: Some(identity),
        handle: Some(file),
    })
}

fn attributes(file: &File) -> Result<u32, TakeoverError> {
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            (&mut tag as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(TakeoverError::InvalidSource);
    }
    Ok(tag.FileAttributes)
}

fn file_identity(file: &File) -> Result<[u8; 24], TakeoverError> {
    let mut info = FILE_ID_INFO::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(TakeoverError::InvalidSource);
    }
    let mut identity = [0_u8; 24];
    identity[..8].copy_from_slice(&info.VolumeSerialNumber.to_le_bytes());
    identity[8..].copy_from_slice(&info.FileId.Identifier);
    Ok(identity)
}

fn digest_identities(
    root: &[u8; 24],
    models: Option<&[u8; 24]>,
    settings: Option<&[u8; 24]>,
) -> String {
    let mut digest = Sha256::new();
    digest.update(b"clasho-pi-source-objects-v1");
    for (name, identity) in [
        ("root", Some(root)),
        ("models.json", models),
        ("settings.json", settings),
    ] {
        digest.update(name.as_bytes());
        digest.update([0]);
        match identity {
            Some(identity) => {
                digest.update([1]);
                digest.update(identity);
            }
            None => digest.update([0]),
        }
    }
    format!("{:x}", digest.finalize())
}
