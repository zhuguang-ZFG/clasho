//! Process identity for readiness checks.
//!
//! A PID alone can be reused. The identity binds the PID, the kernel creation
//! timestamp, and the full image path; a later probe must reproduce all three
//! on the same handle before the process is trusted as the one this launch
//! created.

use std::{ffi::OsString, io, os::windows::ffi::OsStringExt};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE},
    System::Threading::{GetProcessId, GetProcessTimes, QueryFullProcessImageNameW},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProcessIdentity {
    pub pid: u32,
    created_100ns: u64,
    image: OsString,
}

impl ProcessIdentity {
    pub(crate) fn capture(handle: HANDLE) -> io::Result<Self> {
        if handle.is_null() {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let pid = unsafe { GetProcessId(handle) };
        if pid == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let created_100ns =
            (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);

        let mut image = vec![0u16; 32_768];
        let mut length = image.len() as u32;
        if unsafe { QueryFullProcessImageNameW(handle, 0, image.as_mut_ptr(), &mut length) } == 0 {
            return Err(io::Error::last_os_error());
        }
        image.truncate(length as usize);
        Ok(Self {
            pid,
            created_100ns,
            image: OsString::from_wide(&image),
        })
    }

    /// Re-read the process and require an exact match. Failure to query counts
    /// as a mismatch, never as a pass.
    pub(crate) fn matches(&self, handle: HANDLE) -> bool {
        Self::capture(handle)
            .map(|current| current == *self)
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    };

    fn spawn_ping() -> std::process::Child {
        Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn ping")
    }

    fn open(pid: u32) -> HANDLE {
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_QUERY_INFORMATION,
                0,
                pid,
            )
        };
        assert!(
            !handle.is_null(),
            "OpenProcess: {}",
            io::Error::last_os_error()
        );
        handle
    }

    #[test]
    fn identity_is_stable_and_bound_to_the_handle() {
        let mut first = spawn_ping();
        let mut second = spawn_ping();
        let first_handle = open(first.id());
        let second_handle = open(second.id());
        let identity = ProcessIdentity::capture(first_handle).unwrap();
        assert_eq!(identity.pid, first.id());
        assert!(identity.matches(first_handle));
        assert!(!identity.matches(second_handle));

        // Same handle, re-read: identical.
        assert_eq!(ProcessIdentity::capture(first_handle).unwrap(), identity);

        unsafe {
            CloseHandle(first_handle);
            CloseHandle(second_handle);
        }
        let _ = first.kill();
        let _ = second.kill();
        let _ = first.wait();
        let _ = second.wait();
    }

    #[test]
    fn a_reused_pid_with_a_new_creation_time_is_rejected() {
        let mut child = spawn_ping();
        let handle = open(child.id());
        let identity = ProcessIdentity::capture(handle).unwrap();
        let mut forged = identity.clone();
        forged.created_100ns += 1;
        assert!(!forged.matches(handle));
        unsafe {
            CloseHandle(handle);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}
