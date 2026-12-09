//! Platform credential vault.
//!
//! Secrets are stored only in the platform vault. The JSON site store keeps an
//! opaque [`CredentialRef`]; no command, DTO, log, or export includes the bytes.

use super::model::{CredentialRef, VaultError};
use std::fmt;
use uuid::Uuid;

/// Windows Credential Manager accepts at most 2560 bytes for one generic blob.
pub(crate) const MAX_SECRET_BYTES: usize = 2560;

pub(crate) struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub(crate) fn new(bytes: Vec<u8>) -> Result<Self, VaultError> {
        if bytes.is_empty() || bytes.len() > MAX_SECRET_BYTES {
            return Err(VaultError::InvalidSecret);
        }
        Ok(Self(bytes))
    }

    pub(crate) fn expose_to_connector(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBytes([redacted])")
    }
}

pub(crate) trait CredentialVault: Send + Sync {
    fn put(&self, site_id: Uuid, secret: &[u8]) -> Result<CredentialRef, VaultError>;
    fn get(&self, reference: &CredentialRef) -> Result<SecretBytes, VaultError>;
    fn delete(&self, reference: &CredentialRef) -> Result<(), VaultError>;
}

fn vault_key(site_id: Uuid) -> String {
    format!("welfare-checkin-v1-{site_id}")
}

#[derive(Default)]
pub(crate) struct SystemCredentialVault;

#[cfg(windows)]
impl SystemCredentialVault {
    fn read_raw(&self, reference: &CredentialRef) -> Result<Vec<u8>, VaultError> {
        use std::ptr;
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let mut target = wide(reference.expose_to_vault());
        let mut credential: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe {
            CredReadW(
                target.as_mut_ptr(),
                CRED_TYPE_GENERIC,
                0,
                &mut credential as *mut *mut CREDENTIALW,
            )
        };
        target.fill(0);
        if ok == 0 {
            return Err(map_read_error(unsafe { GetLastError() }));
        }
        if credential.is_null() {
            return Err(VaultError::ReadFailed);
        }

        let result = unsafe {
            let raw = &*credential;
            let size = raw.CredentialBlobSize as usize;
            if raw.CredentialBlob.is_null() || size == 0 || size > MAX_SECRET_BYTES {
                Err(if size > MAX_SECRET_BYTES {
                    VaultError::InvalidSecret
                } else {
                    VaultError::ReadFailed
                })
            } else {
                let source = std::slice::from_raw_parts(raw.CredentialBlob, size);
                let copy = source.to_vec();
                // Do not leave the secret in the process heap longer than the
                // Credential Manager buffer itself.
                ptr::write_bytes(raw.CredentialBlob, 0, size);
                Ok(copy)
            }
        };
        unsafe { CredFree(credential.cast()) };
        result
    }
}

#[cfg(windows)]
impl CredentialVault for SystemCredentialVault {
    fn put(&self, site_id: Uuid, secret: &[u8]) -> Result<CredentialRef, VaultError> {
        use std::ptr;
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        if secret.is_empty() || secret.len() > MAX_SECRET_BYTES {
            return Err(VaultError::InvalidSecret);
        }
        let reference = CredentialRef::from_vault_key(vault_key(site_id))?;
        let mut target = wide(reference.expose_to_vault());
        let mut blob = secret.to_vec();
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: ptr::null_mut(),
        };
        let ok = unsafe { CredWriteW(&credential, 0) };
        blob.fill(0);
        target.fill(0);
        if ok == 0 {
            return Err(map_write_error(unsafe {
                windows_sys::Win32::Foundation::GetLastError()
            }));
        }

        // Readback catches a truncated or mismatched write before the app
        // treats the credential as usable.
        let observed = self.read_raw(&reference)?;
        let matches = observed.len() == secret.len()
            && observed
                .iter()
                .zip(secret.iter())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0;
        if !matches {
            return Err(VaultError::WriteFailed);
        }
        Ok(reference)
    }

    fn get(&self, reference: &CredentialRef) -> Result<SecretBytes, VaultError> {
        let bytes = self.read_raw(reference)?;
        SecretBytes::new(bytes)
    }

    fn delete(&self, reference: &CredentialRef) -> Result<(), VaultError> {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
        use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let mut target = wide(reference.expose_to_vault());
        let ok = unsafe { CredDeleteW(target.as_mut_ptr(), CRED_TYPE_GENERIC, 0) };
        target.fill(0);
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_NOT_FOUND {
                return Ok(());
            }
            return Err(VaultError::DeleteFailed);
        }
        Ok(())
    }
}

#[cfg(not(windows))]
impl CredentialVault for SystemCredentialVault {
    fn put(&self, _site_id: Uuid, _secret: &[u8]) -> Result<CredentialRef, VaultError> {
        Err(VaultError::Unavailable)
    }

    fn get(&self, _reference: &CredentialRef) -> Result<SecretBytes, VaultError> {
        Err(VaultError::Unavailable)
    }

    fn delete(&self, _reference: &CredentialRef) -> Result<(), VaultError> {
        Err(VaultError::Unavailable)
    }
}

#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

#[cfg(windows)]
fn map_read_error(code: u32) -> VaultError {
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_NOT_FOUND, ERROR_NO_SUCH_LOGON_SESSION,
    };
    match code {
        ERROR_NOT_FOUND => VaultError::NotFound,
        ERROR_NO_SUCH_LOGON_SESSION => VaultError::Locked,
        ERROR_ACCESS_DENIED => VaultError::Unavailable,
        _ => VaultError::ReadFailed,
    }
}

#[cfg(windows)]
fn map_write_error(code: u32) -> VaultError {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_SUCH_LOGON_SESSION};
    match code {
        ERROR_NO_SUCH_LOGON_SESSION => VaultError::Locked,
        ERROR_ACCESS_DENIED => VaultError::Unavailable,
        _ => VaultError::WriteFailed,
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{
            atomic::{AtomicBool, Ordering},
            Mutex,
        },
    };

    pub(crate) struct TestVault {
        entries: Mutex<HashMap<String, Vec<u8>>>,
        fail_get: AtomicBool,
        fail_put: AtomicBool,
        fail_delete: AtomicBool,
        locked: AtomicBool,
    }

    impl TestVault {
        pub(crate) fn new() -> Self {
            Self {
                entries: Mutex::new(HashMap::new()),
                fail_get: AtomicBool::new(false),
                fail_put: AtomicBool::new(false),
                fail_delete: AtomicBool::new(false),
                locked: AtomicBool::new(false),
            }
        }

        pub(crate) fn insert(&self, site_id: Uuid, bytes: Vec<u8>) -> CredentialRef {
            let reference = CredentialRef::from_vault_key(vault_key(site_id)).expect("key");
            self.entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(reference.expose_to_vault().to_string(), bytes);
            reference
        }

        pub(crate) fn fail_get(&self) {
            self.fail_get.store(true, Ordering::SeqCst);
        }

        pub(crate) fn fail_put(&self) {
            self.fail_put.store(true, Ordering::SeqCst);
        }

        pub(crate) fn fail_delete(&self) {
            self.fail_delete.store(true, Ordering::SeqCst);
        }

        pub(crate) fn set_locked(&self) {
            self.locked.store(true, Ordering::SeqCst);
        }

        pub(crate) fn is_empty(&self) -> bool {
            self.entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty()
        }
    }

    impl CredentialVault for TestVault {
        fn put(&self, site_id: Uuid, secret: &[u8]) -> Result<CredentialRef, VaultError> {
            if self.locked.load(Ordering::SeqCst) {
                return Err(VaultError::Locked);
            }
            if self.fail_put.load(Ordering::SeqCst) {
                return Err(VaultError::WriteFailed);
            }
            if secret.is_empty() || secret.len() > MAX_SECRET_BYTES {
                return Err(VaultError::InvalidSecret);
            }
            let reference = CredentialRef::from_vault_key(vault_key(site_id))?;
            self.entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(reference.expose_to_vault().to_string(), secret.to_vec());
            Ok(reference)
        }

        fn get(&self, reference: &CredentialRef) -> Result<SecretBytes, VaultError> {
            if self.locked.load(Ordering::SeqCst) {
                return Err(VaultError::Locked);
            }
            if self.fail_get.load(Ordering::SeqCst) {
                return Err(VaultError::ReadFailed);
            }
            let bytes = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(reference.expose_to_vault())
                .cloned()
                .ok_or(VaultError::NotFound)?;
            SecretBytes::new(bytes)
        }

        fn delete(&self, reference: &CredentialRef) -> Result<(), VaultError> {
            if self.fail_delete.load(Ordering::SeqCst) {
                return Err(VaultError::DeleteFailed);
            }
            self.entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(reference.expose_to_vault())
                .map(|_| ())
                .ok_or(VaultError::NotFound)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::TestVault;
    use super::*;

    #[test]
    fn test_vault_round_trips_and_isolates_site_keys() {
        let vault = TestVault::new();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let first_ref = vault.put(first, b"first-secret").unwrap();
        vault.put(second, b"second-secret").unwrap();

        assert_eq!(
            vault.get(&first_ref).unwrap().expose_to_connector(),
            b"first-secret"
        );
        assert_ne!(
            vault.get(&first_ref).unwrap().expose_to_connector(),
            b"second-secret"
        );
        assert_eq!(first_ref.expose_to_vault(), vault_key(first));
    }

    #[test]
    fn test_vault_maps_failures_without_leaking_bytes() {
        let vault = TestVault::new();
        let site = Uuid::new_v4();
        let reference = vault.put(site, b"secret").unwrap();
        assert_eq!(vault.put(site, &[]).unwrap_err(), VaultError::InvalidSecret);

        vault.fail_get();
        assert_eq!(vault.get(&reference).unwrap_err(), VaultError::ReadFailed);

        vault.fail_delete();
        assert_eq!(
            vault.delete(&reference).unwrap_err(),
            VaultError::DeleteFailed
        );
        assert!(!vault.is_empty());
    }

    #[test]
    fn locked_vault_returns_locked() {
        let vault = TestVault::new();
        let site = Uuid::new_v4();
        let reference = vault.put(site, b"secret").unwrap();
        vault.set_locked();
        assert_eq!(vault.get(&reference).unwrap_err(), VaultError::Locked);
        assert_eq!(vault.put(site, b"secret").unwrap_err(), VaultError::Locked);
    }

    #[test]
    fn delete_missing_is_not_found() {
        let vault = TestVault::new();
        let reference = CredentialRef::from_vault_key(vault_key(Uuid::new_v4())).expect("key");
        assert_eq!(vault.delete(&reference).unwrap_err(), VaultError::NotFound);
    }

    #[test]
    fn secret_bytes_enforces_bounds_and_redacts_debug() {
        assert_eq!(
            SecretBytes::new(Vec::new()).unwrap_err(),
            VaultError::InvalidSecret
        );
        assert_eq!(
            SecretBytes::new(vec![b'x'; MAX_SECRET_BYTES + 1]).unwrap_err(),
            VaultError::InvalidSecret
        );
        let secret = SecretBytes::new(vec![b'x'; 4]).unwrap();
        assert_eq!(format!("{secret:?}"), "SecretBytes([redacted])");
    }

    #[test]
    fn system_vault_is_unavailable_off_windows() {
        #[cfg(not(windows))]
        {
            let vault = SystemCredentialVault;
            assert_eq!(
                vault.put(Uuid::new_v4(), b"secret").unwrap_err(),
                VaultError::Unavailable
            );
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the real Windows Credential Manager; run explicitly"]
    fn system_vault_round_trip_windows() {
        let vault = SystemCredentialVault;
        let site = Uuid::new_v4();
        let credential = vault.put(site, b"welfare-test-secret").unwrap();
        assert_eq!(
            vault.get(&credential).unwrap().expose_to_connector(),
            b"welfare-test-secret"
        );
        vault.delete(&credential).unwrap();
        assert_eq!(vault.get(&credential).unwrap_err(), VaultError::NotFound);
    }
}
