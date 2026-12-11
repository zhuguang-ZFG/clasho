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
    fn missing_directory_is_unavailable() {
        let temp = tempdir().unwrap();
        let missing = temp.path().join("missing");
        assert_eq!(acquire(&missing).err(), Some(LockError::Unavailable));
    }
}
