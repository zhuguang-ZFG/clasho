//! Creates and verifies the per-instance private data directory.
//!
//! The managed NewAPI instance may only receive its administrator credential
//! and start after the directory has been created with a restrictive access
//! control list and the list has been read back. Verification is strict:
//! unknown allow entries, inherited entries, a missing or unprotected DACL, an
//! owner other than the token's default owner, or a missing full-control entry
//! for the current user all fail closed.
//!
//! On Windows the directory is protected with exactly two inheritable
//! full-control entries: the current user and SYSTEM. On Unix the directory is
//! mode `0700` and must be owned by the effective user.

use std::io;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrivateDirError {
    Io,
    Missing,
    NotDirectory,
    Symlink,
    SecurityUnavailable,
    DaclMissing,
    DaclUnprotected,
    ForeignOwner,
    ForeignAce,
    MissingOwnerAccess,
}

pub(crate) fn ensure_private_dir(path: &Path) -> Result<(), PrivateDirError> {
    imp::ensure(path)
}

pub(crate) fn verify_private_dir(path: &Path) -> Result<(), PrivateDirError> {
    imp::verify(path)
}

fn check_existing(path: &Path) -> Result<(), PrivateDirError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                Err(PrivateDirError::Symlink)
            } else if !metadata.is_dir() {
                Err(PrivateDirError::NotDirectory)
            } else {
                Ok(())
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(PrivateDirError::Missing),
        Err(_) => Err(PrivateDirError::Io),
    }
}

#[cfg(windows)]
mod imp {
    use super::{check_existing, PrivateDirError};
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree, ERROR_SUCCESS, HANDLE},
        Security::Authorization::{GetNamedSecurityInfoW, SetNamedSecurityInfoW, SE_FILE_OBJECT},
        Security::{
            AclSizeInformation, AddAccessAllowedAceEx, CreateWellKnownSid, EqualSid, GetAce,
            GetAclInformation, GetLengthSid, GetSecurityDescriptorControl, GetTokenInformation,
            InitializeAcl, TokenOwner, TokenUser, WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACL,
            ACL_REVISION, ACL_SIZE_INFORMATION, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION,
            INHERITED_ACE, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PRESENT,
            SE_DACL_PROTECTED, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
        },
        Storage::FileSystem::FILE_ALL_ACCESS,
        System::SystemServices::ACCESS_ALLOWED_ACE_TYPE,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    const INHERIT_FLAGS: u32 = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;

    struct OwnedSid {
        words: Vec<u64>,
        offset: usize,
    }

    impl OwnedSid {
        fn psid(&self) -> PSID {
            unsafe {
                self.words
                    .as_ptr()
                    .cast::<u8>()
                    .add(self.offset)
                    .cast_mut()
                    .cast()
            }
        }
    }

    fn token_sid(class: TOKEN_INFORMATION_CLASS) -> Result<Option<OwnedSid>, PrivateDirError> {
        // Both `TOKEN_USER` and `TOKEN_OWNER` start with a single `PSID`, so
        // the first pointer of the returned buffer is the SID for either class.
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(PrivateDirError::SecurityUnavailable);
            }
            let mut length = 0_u32;
            let _ = GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut length);
            if length == 0 {
                CloseHandle(token);
                return Err(PrivateDirError::SecurityUnavailable);
            }
            let mut words = vec![0_u64; (length as usize).div_ceil(8)];
            let ok =
                GetTokenInformation(token, class, words.as_mut_ptr().cast(), length, &mut length);
            CloseHandle(token);
            if ok == 0 {
                return Err(PrivateDirError::SecurityUnavailable);
            }
            let sid: PSID = *words.as_ptr().cast::<PSID>();
            if sid.is_null() {
                return Ok(None);
            }
            let sid_len = GetLengthSid(sid) as usize;
            if sid_len == 0 {
                return Err(PrivateDirError::SecurityUnavailable);
            }
            let base = words.as_ptr() as usize;
            let offset = (sid as usize)
                .checked_sub(base)
                .ok_or(PrivateDirError::SecurityUnavailable)?;
            if offset + sid_len > words.len() * 8 {
                return Err(PrivateDirError::SecurityUnavailable);
            }
            Ok(Some(OwnedSid { words, offset }))
        }
    }

    fn current_user_sid() -> Result<OwnedSid, PrivateDirError> {
        token_sid(TokenUser)?.ok_or(PrivateDirError::SecurityUnavailable)
    }

    /// The SID the OS uses as owner for objects created by this token. An
    /// elevated token defaults to `BUILTIN\Administrators`, so ownership must
    /// be checked against this value rather than the user SID.
    fn default_owner_sid() -> Result<Option<OwnedSid>, PrivateDirError> {
        token_sid(TokenOwner)
    }

    fn system_sid() -> Result<OwnedSid, PrivateDirError> {
        let mut words = vec![0_u64; 9];
        let mut length = (words.len() * 8) as u32;
        let ok = unsafe {
            CreateWellKnownSid(
                WinLocalSystemSid,
                std::ptr::null_mut(),
                words.as_mut_ptr().cast(),
                &mut length,
            )
        };
        if ok == 0 {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        Ok(OwnedSid { words, offset: 0 })
    }

    fn private_acl(user: &OwnedSid, system: &OwnedSid) -> Result<Vec<u64>, PrivateDirError> {
        acl_with(&[user.psid(), system.psid()])
    }

    fn acl_with(sids: &[PSID]) -> Result<Vec<u64>, PrivateDirError> {
        let extra = sids
            .iter()
            .map(|sid| unsafe { GetLengthSid(*sid) } as usize)
            .sum::<usize>();
        let ace_overhead = std::mem::size_of::<ACCESS_ALLOWED_ACE>() - std::mem::size_of::<u32>();
        let acl_len = std::mem::size_of::<ACL>() + sids.len() * ace_overhead + extra;
        let mut words = vec![0_u64; acl_len.div_ceil(8) + 1];
        let acl = words.as_mut_ptr().cast::<ACL>();
        let byte_len = (words.len() * 8) as u32;
        if unsafe { InitializeAcl(acl, byte_len, ACL_REVISION) } == 0 {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        for sid in sids {
            if unsafe {
                AddAccessAllowedAceEx(acl, ACL_REVISION, INHERIT_FLAGS, FILE_ALL_ACCESS, *sid)
            } == 0
            {
                return Err(PrivateDirError::SecurityUnavailable);
            }
        }
        Ok(words)
    }

    fn apply_acl(path: &Path, acl: &[u64]) -> Result<(), PrivateDirError> {
        let name = wide(path)?;
        let status = unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl.as_ptr() as *const ACL,
                std::ptr::null(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        Ok(())
    }

    fn wide(path: &Path) -> Result<Vec<u16>, PrivateDirError> {
        let mut buffer: Vec<u16> = path.as_os_str().encode_wide().collect();
        if buffer.is_empty() {
            return Err(PrivateDirError::Io);
        }
        buffer.push(0);
        Ok(buffer)
    }

    fn apply_private_acl(path: &Path) -> Result<(), PrivateDirError> {
        let user = current_user_sid()?;
        let system = system_sid()?;
        let acl = private_acl(&user, &system)?;
        apply_acl(path, &acl)
    }

    #[cfg(test)]
    pub(super) fn test_add_everyone(path: &Path) -> Result<(), PrivateDirError> {
        let user = current_user_sid()?;
        let system = system_sid()?;
        let mut everyone_words = vec![0_u64; 9];
        let mut length = (everyone_words.len() * 8) as u32;
        let ok = unsafe {
            CreateWellKnownSid(
                windows_sys::Win32::Security::WinWorldSid,
                std::ptr::null_mut(),
                everyone_words.as_mut_ptr().cast(),
                &mut length,
            )
        };
        if ok == 0 {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        let everyone = OwnedSid {
            words: everyone_words,
            offset: 0,
        };
        let acl = acl_with(&[user.psid(), system.psid(), everyone.psid()])?;
        apply_acl(path, &acl)
    }

    fn inspect(
        descriptor: PSECURITY_DESCRIPTOR,
        owner: PSID,
        dacl: *mut ACL,
        user: &OwnedSid,
        default_owner: Option<&OwnedSid>,
        system: &OwnedSid,
    ) -> Result<(), PrivateDirError> {
        if descriptor.is_null() {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        let mut control = 0_u16;
        let mut revision = 0_u32;
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        if control & SE_DACL_PRESENT == 0 || dacl.is_null() {
            return Err(PrivateDirError::DaclMissing);
        }
        if control & SE_DACL_PROTECTED == 0 {
            return Err(PrivateDirError::DaclUnprotected);
        }
        if owner.is_null() {
            return Err(PrivateDirError::ForeignOwner);
        }
        // An elevated token creates objects owned by its default owner
        // (`BUILTIN\Administrators`), so only the user SID or that SID are ours.
        let owned_by_user = unsafe { EqualSid(owner, user.psid()) } != 0;
        let owned_by_default =
            default_owner.is_some_and(|sid| unsafe { EqualSid(owner, sid.psid()) } != 0);
        if !owned_by_user && !owned_by_default {
            return Err(PrivateDirError::ForeignOwner);
        }
        let mut info = ACL_SIZE_INFORMATION::default();
        if unsafe {
            GetAclInformation(
                dacl,
                (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        } == 0
        {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        let mut owner_full = false;
        let mut system_full = false;
        for index in 0..info.AceCount {
            let mut ace: *mut c_void = std::ptr::null_mut();
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                return Err(PrivateDirError::SecurityUnavailable);
            }
            let header = unsafe { &*(ace.cast::<windows_sys::Win32::Security::ACE_HEADER>()) };
            if header.AceType as u32 != ACCESS_ALLOWED_ACE_TYPE
                || u32::from(header.AceFlags) & INHERITED_ACE != 0
            {
                return Err(PrivateDirError::ForeignAce);
            }
            let allowed = unsafe { &*(ace.cast::<ACCESS_ALLOWED_ACE>()) };
            let sid: PSID = std::ptr::addr_of!(allowed.SidStart).cast_mut().cast();
            if unsafe { EqualSid(sid, user.psid()) } != 0 {
                if allowed.Mask & FILE_ALL_ACCESS != FILE_ALL_ACCESS
                    || u32::from(header.AceFlags) & INHERIT_FLAGS != INHERIT_FLAGS
                {
                    return Err(PrivateDirError::MissingOwnerAccess);
                }
                owner_full = true;
            } else if unsafe { EqualSid(sid, system.psid()) } != 0 {
                if allowed.Mask & FILE_ALL_ACCESS != FILE_ALL_ACCESS {
                    return Err(PrivateDirError::ForeignAce);
                }
                system_full = true;
            } else {
                return Err(PrivateDirError::ForeignAce);
            }
        }
        if !owner_full || !system_full {
            return Err(PrivateDirError::MissingOwnerAccess);
        }
        Ok(())
    }

    pub(super) fn verify(path: &Path) -> Result<(), PrivateDirError> {
        check_existing(path)?;
        let user = current_user_sid()?;
        let default_owner = default_owner_sid()?;
        let system = system_sid()?;
        let name = wide(path)?;
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | OWNER_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(PrivateDirError::SecurityUnavailable);
        }
        let result = inspect(
            descriptor,
            owner,
            dacl,
            &user,
            default_owner.as_ref(),
            &system,
        );
        unsafe {
            LocalFree(descriptor);
        }
        result
    }

    pub(super) fn ensure(path: &Path) -> Result<(), PrivateDirError> {
        match check_existing(path) {
            Ok(()) => {}
            Err(PrivateDirError::Missing) => {
                std::fs::create_dir_all(path).map_err(|_| PrivateDirError::Io)?;
            }
            Err(error) => return Err(error),
        }
        apply_private_acl(path)?;
        verify(path)
    }
}

#[cfg(unix)]
mod imp {
    use super::{check_existing, PrivateDirError};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;

    pub(super) fn verify(path: &Path) -> Result<(), PrivateDirError> {
        check_existing(path)?;
        let metadata = std::fs::symlink_metadata(path).map_err(|_| PrivateDirError::Io)?;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(PrivateDirError::ForeignAce);
        }
        let effective = unsafe { libc::geteuid() };
        if metadata.uid() != effective {
            return Err(PrivateDirError::ForeignOwner);
        }
        Ok(())
    }

    pub(super) fn ensure(path: &Path) -> Result<(), PrivateDirError> {
        match check_existing(path) {
            Ok(()) => {}
            Err(PrivateDirError::Missing) => {
                std::fs::create_dir_all(path).map_err(|_| PrivateDirError::Io)?;
            }
            Err(error) => return Err(error),
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| PrivateDirError::Io)?;
        verify(path)
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use super::PrivateDirError;
    use std::path::Path;

    pub(super) fn verify(_path: &Path) -> Result<(), PrivateDirError> {
        Err(PrivateDirError::SecurityUnavailable)
    }

    pub(super) fn ensure(_path: &Path) -> Result<(), PrivateDirError> {
        Err(PrivateDirError::SecurityUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn ensure_creates_and_verifies_a_private_directory() {
        let temp = tempdir().unwrap();
        let dir = temp.path().join("managed").join("newapi").join("instance");
        ensure_private_dir(&dir).unwrap();
        verify_private_dir(&dir).unwrap();
        assert!(dir.is_dir());
        ensure_private_dir(&dir).unwrap();
    }

    #[test]
    fn verify_rejects_a_missing_or_foreign_directory() {
        let temp = tempdir().unwrap();
        let missing = temp.path().join("missing");
        assert_eq!(
            verify_private_dir(&missing).err(),
            Some(PrivateDirError::Missing)
        );

        let file = temp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            verify_private_dir(&file).err(),
            Some(PrivateDirError::NotDirectory)
        );
        assert_eq!(
            ensure_private_dir(&file).err(),
            Some(PrivateDirError::NotDirectory)
        );
    }

    #[cfg(windows)]
    #[test]
    fn verify_rejects_a_directory_with_a_foreign_allow_entry() {
        let temp = tempdir().unwrap();
        let dir = temp.path().join("shared");
        ensure_private_dir(&dir).unwrap();

        // Rebuild the DACL with an extra Everyone entry to prove the read-back
        // actually inspects ACE SIDs rather than trusting creation.
        imp::test_add_everyone(&dir).unwrap();
        assert!(matches!(
            verify_private_dir(&dir).err(),
            Some(PrivateDirError::ForeignAce | PrivateDirError::MissingOwnerAccess)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn verify_rejects_group_or_other_access() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempdir().unwrap();
        let dir = temp.path().join("shared");
        ensure_private_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            verify_private_dir(&dir).err(),
            Some(PrivateDirError::ForeignAce)
        );
    }
}
