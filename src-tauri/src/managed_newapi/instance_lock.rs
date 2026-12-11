//! Exclusive lock for one managed NewAPI instance generation.
//!
//! The lock lives inside the instance's private data directory. On Windows the
//! file is opened without sharing, so a second opener fails while the first
//! handle is alive. On Unix an exclusive non-blocking `flock` is used. Dropping
//! the guard releases the lock; the lock file may remain.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockError {
    Busy,
    Unavailable,
}

pub(crate) struct InstanceLock {
    _guard: imp::Guard,
}

pub(crate) fn acquire(instance_dir: &Path) -> Result<InstanceLock, LockError> {
    imp::acquire(instance_dir).map(|guard| InstanceLock { _guard: guard })
}

#[cfg(windows)]
mod imp {
    use super::LockError;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE, HANDLE,
            INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_ALWAYS},
    };

    pub(super) struct Guard(HANDLE);

    // SAFETY: the guard owns one file handle and is only moved.
    unsafe impl Send for Guard {}

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub(super) fn acquire(instance_dir: &Path) -> Result<Guard, LockError> {
        let path = instance_dir.join("instance.lock");
        let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
        name.push(0);
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(match std::io::Error::last_os_error().raw_os_error() {
                Some(code) if code as u32 == ERROR_SHARING_VIOLATION => LockError::Busy,
                _ => LockError::Unavailable,
            });
        }
        Ok(Guard(handle))
    }
}

#[cfg(unix)]
mod imp {
    use super::LockError;
    use std::os::unix::io::RawFd;
    use std::path::Path;

    pub(super) struct Guard(RawFd);

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                libc::flock(self.0, libc::LOCK_UN);
                libc::close(self.0);
            }
        }
    }

    pub(super) fn acquire(instance_dir: &Path) -> Result<Guard, LockError> {
        let path = instance_dir.join("instance.lock");
        let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
        let mut name = bytes.to_vec();
        name.push(0);
        let fd = unsafe {
            libc::open(
                name.as_ptr().cast(),
                libc::O_CREAT | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(LockError::Unavailable);
        }
        if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            unsafe {
                libc::close(fd);
            }
            return Err(match std::io::Error::last_os_error().raw_os_error() {
                Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN => LockError::Busy,
                _ => LockError::Unavailable,
            });
        }
        Ok(Guard(fd))
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use super::LockError;
    use std::path::Path;

    pub(super) struct Guard;

    pub(super) fn acquire(_instance_dir: &Path) -> Result<Guard, LockError> {
        Err(LockError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn second_acquirer_is_rejected_until_the_guard_drops() {
        let temp = tempdir().unwrap();
        let guard = acquire(temp.path()).unwrap();
        assert_eq!(acquire(temp.path()).err(), Some(LockError::Busy));
        drop(guard);
        let second = acquire(temp.path()).unwrap();
        drop(second);
    }

    #[test]
    fn cross_process_lock_blocks_overlap_and_releases_when_owner_exits() {
        const ROOT_ENV: &str = "CLASHO_TEST_INSTANCE_LOCK_ROOT";
        const MODE_ENV: &str = "CLASHO_TEST_INSTANCE_LOCK_MODE";

        if let (Some(root), Some(mode)) = (
            std::env::var_os(ROOT_ENV),
            std::env::var_os(MODE_ENV).and_then(|mode| mode.into_string().ok()),
        ) {
            let acquired = acquire(Path::new(&root));
            match mode.as_str() {
                "busy" => assert_eq!(acquired.err(), Some(LockError::Busy)),
                "hold-and-exit" => {
                    let _guard = acquired.expect("child process should acquire the lock");
                    // Exercise kernel handle cleanup on application termination,
                    // without relying on Rust's normal guard drop path.
                    std::process::exit(0);
                }
                _ => panic!("unexpected lock test mode"),
            }
            return;
        }

        let temp = tempdir().unwrap();
        let guard = acquire(temp.path()).unwrap();
        let busy_status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "managed_newapi::instance_lock::tests::cross_process_lock_blocks_overlap_and_releases_when_owner_exits",
            ])
            .env(ROOT_ENV, temp.path())
            .env(MODE_ENV, "busy")
            .status()
            .expect("spawn competing lock process");
        assert!(
            busy_status.success(),
            "competing process did not observe the lock"
        );
        drop(guard);

        let owner_status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "managed_newapi::instance_lock::tests::cross_process_lock_blocks_overlap_and_releases_when_owner_exits",
            ])
            .env(ROOT_ENV, temp.path())
            .env(MODE_ENV, "hold-and-exit")
            .status()
            .expect("spawn lock owner process");
        assert!(
            owner_status.success(),
            "lock owner process did not exit cleanly"
        );
        assert!(
            acquire(temp.path()).is_ok(),
            "process exit did not release the lock"
        );
    }

    #[test]
    fn missing_directory_is_unavailable() {
        let temp = tempdir().unwrap();
        let missing = temp.path().join("missing");
        assert_eq!(acquire(&missing).err(), Some(LockError::Unavailable));
    }
}
