//! Electron Windows safeStorage. The caller owns the source lock and path checks.
use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use base64::{engine::general_purpose::STANDARD, Engine};
use rand::{rngs::OsRng, TryRngCore};
use std::ptr::null_mut;
use zeroize::{Zeroize, Zeroizing};

#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        input: *const Blob,
        description: *const u16,
        entropy: *const Blob,
        reserved: *mut (),
        prompt: *mut (),
        flags: u32,
        output: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const Blob,
        description: *mut *mut u16,
        entropy: *const Blob,
        reserved: *mut (),
        prompt: *mut (),
        flags: u32,
        output: *mut Blob,
    ) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(data: *mut u8) -> *mut u8;
}

pub(crate) fn new_profile_key() -> Result<String, ()> {
    let mut key = Zeroizing::new([0u8; 32]);
    OsRng.try_fill_bytes(&mut *key).map_err(|_| ())?;
    let wrapped = dpapi(&*key, true)?;
    Ok(STANDARD.encode([b"DPAPI".as_slice(), &wrapped].concat()))
}

fn dpapi(bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, ()> {
    let input = Blob {
        len: bytes.len().try_into().map_err(|_| ())?,
        data: bytes.as_ptr().cast_mut(),
    };
    let mut output = Blob {
        len: 0,
        data: null_mut(),
    };
    // SAFETY: input stays live; DPAPI allocates the result on success. Forbid UI.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                1,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                1,
                &mut output,
            )
        };
        if ok == 0 || output.data.is_null() {
            return Err(());
        }
        let plain = std::slice::from_raw_parts_mut(output.data, output.len as usize);
        let result = Zeroizing::new(plain.to_vec());
        plain.zeroize();
        LocalFree(output.data);
        Ok(result)
    }
}

pub(super) fn cipher(local_state: &[u8]) -> Result<Aes256Gcm, ()> {
    let state: serde_json::Value = serde_json::from_slice(local_state).map_err(|_| ())?;
    let wrapped = STANDARD
        .decode(state["os_crypt"]["encrypted_key"].as_str().ok_or(())?)
        .map_err(|_| ())?;
    let key = dpapi(wrapped.strip_prefix(b"DPAPI").ok_or(())?, false)?;
    Aes256Gcm::new_from_slice(&key).map_err(|_| ())
}

pub(crate) fn encrypt_field(local_state: &[u8], text: &str) -> Result<Vec<u8>, ()> {
    let cipher = cipher(local_state)?;
    let mut nonce = Nonce::default();
    OsRng.try_fill_bytes(&mut nonce).map_err(|_| ())?;
    let sealed = cipher.encrypt(&nonce, text.as_bytes()).map_err(|_| ())?;
    Ok([b"v10".as_slice(), &nonce, &sealed].concat())
}

pub(crate) fn decrypt_field(local_state: &[u8], blob: &[u8]) -> Result<String, ()> {
    if blob.starts_with(b"\x01\0\0\0\xd0\x8c\x9d\xdf\x01\x15\xd1\x11\x8c\x7a\0\xc0\x4f\xc2\x97\xeb")
    {
        return std::str::from_utf8(&dpapi(blob, false)?)
            .map(str::to_owned)
            .map_err(|_| ());
    }
    let body = blob
        .strip_prefix(b"v10")
        .filter(|v| v.len() >= 28)
        .ok_or(())?;
    let plain = cipher(local_state)?
        .decrypt(Nonce::from_slice(&body[..12]), &body[12..])
        .map_err(|_| ())?;
    String::from_utf8(plain).map_err(|_| ())
}

#[cfg(test)]
pub(crate) fn legacy_password_fixture(text: &str) -> String {
    format!("enc:v1:{}", STANDARD.encode(&*dpapi(text.as_bytes(), true).unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_incomplete_source() {
        assert!(encrypt_field(b"{}", "test").is_err());
        for blob in [b"v10".as_slice(), b"v11", b"plaintext", &[0; 31]] {
            assert!(decrypt_field(b"{}", blob).is_err());
        }
    }

    #[test]
    #[ignore = "Run only under an isolated Windows test account with synthetic DPAPI fixtures"]
    fn windows_dpapi_fixture() {
        let read = |name| STANDARD.decode(std::env::var(name).unwrap()).unwrap();
        let state = read("NC_TEST_STATE");
        let mut field = read("NC_TEST_FIELD");
        let text = "test-\u{4e2d}";
        let first = encrypt_field(&state, text).unwrap();
        let second = encrypt_field(&state, text).unwrap();
        assert!(first.starts_with(b"v10"));
        assert_ne!(&first[3..15], &second[3..15]);
        assert_eq!(decrypt_field(&state, &first).unwrap(), text);
        for _ in 0..2 {
            assert_eq!(decrypt_field(&state, &field).unwrap(), "synthetic-secret");
            assert_eq!(
                decrypt_field(&[], &read("NC_TEST_LEGACY")).unwrap(),
                "synthetic-secret"
            );
        }
        *field.last_mut().unwrap() ^= 1;
        assert!(decrypt_field(&state, &field).is_err());
    }
}
