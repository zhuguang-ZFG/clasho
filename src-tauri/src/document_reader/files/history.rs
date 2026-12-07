//! Per-user Windows credential for opaque, versioned reading-history indices.

use std::{ptr, sync::Mutex};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NOT_FOUND},
    Security::Credentials::{
        CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    },
};

use super::FileError;
use crate::sync_utils::MutexExt;

pub(in crate::document_reader) struct Key {
    target: Vec<u16>,
    cached: Mutex<Option<hmac::Key>>,
}

impl Key {
    pub(in crate::document_reader) fn new(identifier: &str) -> Self {
        let target = format!("{identifier}:reader-history/v1")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        Self {
            target,
            cached: Mutex::new(None),
        }
    }

    pub(super) fn index(
        &self,
        volume: u64,
        file_id: &[u8; 16],
        digest: &[u8],
    ) -> Result<String, FileError> {
        let mut cached = self.cached.lock_recover();
        if cached.is_none() {
            *cached = Some(self.load_or_create()?);
        }
        let mut state =
            hmac::Context::with_key(cached.as_ref().expect("reader history key loaded"));
        state.update(b"reader-history/v1\0");
        state.update(&volume.to_le_bytes());
        state.update(file_id);
        state.update(digest);
        Ok(URL_SAFE_NO_PAD.encode(state.sign().as_ref()))
    }

    fn load_or_create(&self) -> Result<hmac::Key, FileError> {
        let mut credential = ptr::null_mut::<CREDENTIALW>();
        // The target is NUL-terminated and the returned structure belongs to CredFree.
        if unsafe { CredReadW(self.target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } != 0 {
            return unsafe {
                let blob = &*credential;
                let result = if blob.CredentialBlobSize == 32 && !blob.CredentialBlob.is_null() {
                    let bytes = std::slice::from_raw_parts(blob.CredentialBlob, 32);
                    Ok(hmac::Key::new(hmac::HMAC_SHA256, bytes))
                } else {
                    Err(FileError::IdentityFailed)
                };
                CredFree(credential.cast());
                result
            };
        }
        if unsafe { GetLastError() } != ERROR_NOT_FOUND {
            return Err(FileError::IdentityFailed);
        }
        let mut bytes = [0u8; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| FileError::IdentityFailed)?;
        let mut user = [
            b'R' as u16,
            b'e' as u16,
            b'a' as u16,
            b'd' as u16,
            b'e' as u16,
            b'r' as u16,
            0,
        ];
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: self.target.as_ptr().cast_mut(),
            CredentialBlobSize: bytes.len() as u32,
            CredentialBlob: bytes.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user.as_mut_ptr(),
            ..Default::default()
        };
        // CredWriteW consumes the input during the call; all buffers are alive.
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            return Err(FileError::IdentityFailed);
        }
        Ok(hmac::Key::new(hmac::HMAC_SHA256, &bytes))
    }
}
