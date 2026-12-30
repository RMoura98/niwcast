//! Encryption tied to the signed-in Windows user (DPAPI). No key to store or lose.

use windows::core::w;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

fn blob(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB, String> {
    let len = u32::try_from(data.len()).map_err(|_| "too large to encrypt")?;
    Ok(CRYPT_INTEGER_BLOB { cbData: len, pbData: data.as_ptr().cast_mut() })
}

/// Copies what Windows returned and frees its buffer.
unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return vec![];
    }
    let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
    LocalFree(Some(HLOCAL(out.pbData.cast())));
    data
}

pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let input = blob(plain)?;
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` is only read, and `out` is copied and freed by `take`.
    unsafe {
        CryptProtectData(&input, w!("Niwcast clipboard"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            .map_err(|e| format!("couldn't encrypt: {}", e.message()))?;
        Ok(take(out))
    }
}

pub fn unprotect(secret: &[u8]) -> Result<Vec<u8>, String> {
    let input = blob(secret)?;
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            .map_err(|e| format!("couldn't decrypt: {}", e.message()))?;
        Ok(take(out))
    }
}
