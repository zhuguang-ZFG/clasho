//! Protected credential storage via Windows DPAPI.
//!
//! The managed NewAPI administrator credential and the instance TLS key
//! material are written to disk only as DPAPI blobs bound to the current user
//! and to an instance-specific entropy value. A copied blob from another
//! instance, user, or machine fails to unprotect instead of yielding plaintext.

use std::{io, ptr, slice};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

pub(crate) fn protect(plaintext: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(plaintext);
    let entropy = blob(entropy);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let protected = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if protected == 0 {
        return Err(io::Error::last_os_error());
    }
    copy_and_free(output)
}

pub(crate) fn unprotect(blob_bytes: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(blob_bytes);
    let entropy = blob(entropy);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let unprotected = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if unprotected == 0 {
        return Err(io::Error::last_os_error());
    }
    copy_and_free(output)
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    debug_assert!(bytes.len() <= u32::MAX as usize);
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    }
}

fn copy_and_free(output: CRYPT_INTEGER_BLOB) -> io::Result<Vec<u8>> {
    if output.pbData.is_null() {
        return Ok(Vec::new());
    }
    let bytes = unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    const ENTROPY: &[u8] = b"instance-7f3c";

    #[test]
    fn round_trips_and_rejects_a_different_entropy() {
        let secret = b"one-time-admin-credential";
        let protected = protect(secret, ENTROPY).unwrap();
        assert!(!protected
            .windows(secret.len())
            .any(|window| window == secret));
        assert_eq!(unprotect(&protected, ENTROPY).unwrap(), secret);
        assert!(unprotect(&protected, b"other-instance").is_err());
    }

    #[test]
    fn tampered_blob_is_rejected() {
        let protected = protect(b"secret", ENTROPY).unwrap();
        let mut tampered = protected.clone();
        let index = tampered.len() / 2;
        tampered[index] ^= 0x01;
        assert!(unprotect(&tampered, ENTROPY).is_err());
    }

    #[test]
    fn empty_payload_round_trips() {
        let protected = protect(b"", ENTROPY).unwrap();
        assert_eq!(unprotect(&protected, ENTROPY).unwrap(), Vec::<u8>::new());
        assert!(size_of::<CRYPT_INTEGER_BLOB>() > 0);
    }
}
