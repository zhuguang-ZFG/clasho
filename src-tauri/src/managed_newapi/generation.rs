//! Durable active instance generation for the managed NewAPI sidecar.
//!
//! Callers must hold the data-root instance lock while reading or creating the
//! generation. The marker is metadata, not a credential; the protected admin
//! credential remains in the generation directory and is bound to its UUID.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

use uuid::Uuid;

use super::private_dir;

pub(super) const GENERATION_FILE: &str = "active-instance-id";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GenerationError {
    PrivateDataUnavailable,
    Invalid,
}

/// Load the active generation or atomically create its first UUID.
///
/// A malformed or linked marker is never replaced: doing so could silently
/// orphan an initialized database and generate a new administrator password.
pub(crate) fn load_or_create(data_root: &Path) -> Result<Uuid, GenerationError> {
    private_dir::ensure_private_dir(data_root)
        .map_err(|_| GenerationError::PrivateDataUnavailable)?;

    let marker = data_root.join(GENERATION_FILE);
    match fs::symlink_metadata(&marker) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(GenerationError::Invalid);
            }
            read_marker(&marker)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_marker(data_root, &marker),
        Err(_) => Err(GenerationError::PrivateDataUnavailable),
    }
}

/// Read the active generation without creating one. Read paths must never
/// initialize a database generation or its administrator credential.
pub(crate) fn load_existing(data_root: &Path) -> Result<Option<Uuid>, GenerationError> {
    let marker = data_root.join(GENERATION_FILE);
    match fs::symlink_metadata(&marker) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(GenerationError::Invalid);
            }
            read_marker(&marker).map(Some)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(GenerationError::PrivateDataUnavailable),
    }
}

fn read_marker(marker: &Path) -> Result<Uuid, GenerationError> {
    let value = fs::read_to_string(marker).map_err(|_| GenerationError::Invalid)?;
    let instance_id = Uuid::parse_str(&value).map_err(|_| GenerationError::Invalid)?;
    if instance_id.to_string() != value {
        return Err(GenerationError::Invalid);
    }
    Ok(instance_id)
}

fn create_marker(data_root: &Path, marker: &Path) -> Result<Uuid, GenerationError> {
    let instance_id = Uuid::new_v4();
    let temporary = data_root.join(format!(".active-instance-{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|_| GenerationError::PrivateDataUnavailable)?;
        file.write_all(instance_id.to_string().as_bytes())
            .map_err(|_| GenerationError::PrivateDataUnavailable)?;
        file.sync_all()
            .map_err(|_| GenerationError::PrivateDataUnavailable)?;
        drop(file);
        fs::rename(&temporary, marker).map_err(|_| GenerationError::PrivateDataUnavailable)?;
        Ok(instance_id)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn first_generation_is_durable_across_loads() {
        let temp = tempdir().unwrap();

        let first = load_or_create(temp.path()).unwrap();
        let second = load_or_create(temp.path()).unwrap();

        assert_eq!(first, second);
        assert_eq!(
            fs::read_to_string(temp.path().join(GENERATION_FILE)).unwrap(),
            first.to_string()
        );
    }

    #[test]
    fn read_only_lookup_never_creates_a_generation() {
        let temp = tempdir().unwrap();
        assert_eq!(load_existing(temp.path()).unwrap(), None);
        assert!(!temp.path().join(GENERATION_FILE).exists());

        let created = load_or_create(temp.path()).unwrap();
        assert_eq!(load_existing(temp.path()).unwrap(), Some(created));
    }

    #[test]
    fn malformed_generation_is_rejected_without_replacement() {
        let temp = tempdir().unwrap();
        private_dir::ensure_private_dir(temp.path()).unwrap();
        let marker = temp.path().join(GENERATION_FILE);
        fs::write(&marker, "not-a-uuid").unwrap();

        assert_eq!(load_or_create(temp.path()), Err(GenerationError::Invalid));
        assert_eq!(fs::read_to_string(marker).unwrap(), "not-a-uuid");
    }

    #[cfg(unix)]
    #[test]
    fn linked_generation_is_rejected() {
        use std::os::unix::fs::symlink;

        let temp = tempdir().unwrap();
        let data_root = temp.path().join("managed");
        private_dir::ensure_private_dir(&data_root).unwrap();
        let outside = temp.path().join("outside");
        fs::write(&outside, Uuid::new_v4().to_string()).unwrap();
        symlink(&outside, data_root.join(GENERATION_FILE)).unwrap();

        assert_eq!(load_or_create(&data_root), Err(GenerationError::Invalid));
    }

    #[test]
    fn incomplete_temporary_marker_does_not_replace_the_generation() {
        let temp = tempdir().unwrap();
        private_dir::ensure_private_dir(temp.path()).unwrap();
        fs::write(temp.path().join(".active-instance-orphan.tmp"), "partial").unwrap();

        let instance_id = load_or_create(temp.path()).unwrap();

        assert_eq!(load_or_create(temp.path()), Ok(instance_id));
        assert_eq!(
            fs::read_to_string(temp.path().join(GENERATION_FILE)).unwrap(),
            instance_id.to_string()
        );
    }
}
