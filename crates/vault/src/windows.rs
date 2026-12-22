//! DPAPI, the part of Windows that encrypts small secrets for one Windows account.

use std::io::Error;
use std::ptr::{null, null_mut};
use std::slice;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::{Zeroize, Zeroizing};

pub fn protect(secret: &[u8]) -> Result<Vec<u8>, Error> {
    let secret = blob(secret);
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `secret` points to a slice that outlives the call, and Windows only reads it.
    // The other pointers may be null.
    let ok = unsafe {
        CryptProtectData(
            &raw const secret,
            null(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    };
    take(ok, output).map(|output| output.to_vec())
}

pub fn unprotect(protected: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    let protected = blob(protected);
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: as in `protect`.
    let ok = unsafe {
        CryptUnprotectData(
            &raw const protected,
            null_mut(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    };
    take(ok, output)
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    let length = bytes.len().try_into().expect("secrets are short");
    CRYPT_INTEGER_BLOB { cbData: length, pbData: bytes.as_ptr().cast_mut() }
}

/// Copies what Windows made, then wipes and frees the original.
fn take(ok: i32, output: CRYPT_INTEGER_BLOB) -> Result<Zeroizing<Vec<u8>>, Error> {
    if ok == 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: the call succeeded, so `output` is a buffer of `cbData` bytes that is ours until
    // we free it.
    let bytes = unsafe { slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
    let copy = Zeroizing::new(bytes.to_vec());
    bytes.zeroize();
    // SAFETY: Windows asks for exactly this, and nothing uses the buffer afterwards.
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(copy)
}
