//! A session-only TERMSRV credential, owned until MSTSC exits or this window closes.
use std::{ptr, sync::Mutex};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NOT_FOUND},
    Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_MAX_CREDENTIAL_BLOB_SIZE,
        CRED_PERSIST_SESSION, CRED_TYPE_GENERIC,
    },
};

static MUTATIONS: Mutex<()> = Mutex::new(());
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
pub(super) struct Credential {
    target: Vec<u16>,
    marker: Vec<u16>,
}
impl Credential {
    pub(super) fn create(
        host: &str,
        port: u16,
        user: &str,
        domain: Option<&str>,
        password: &str,
    ) -> Option<Self> {
        let _guard = MUTATIONS.lock().ok()?;
        if user.trim().is_empty()
            || password.is_empty()
            || user.contains('\0')
            || domain.is_some_and(|d| d.contains('\0'))
        {
            return None;
        }
        let target = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        let target = if port == 3389 {
            format!("TERMSRV/{target}")
        } else {
            format!("TERMSRV/{target}:{port}")
        };
        let mut target = wide(&target);
        let mut found = ptr::null_mut();
        // CredReadW allocates the result when successful. Never replace a pre-existing credential.
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) != 0 {
                CredFree(found.cast());
                return None;
            }
            if GetLastError() != ERROR_NOT_FOUND {
                return None;
            }
        }
        let mut user = wide(
            &domain
                .filter(|d| !d.is_empty())
                .map_or_else(|| user.to_owned(), |d| format!("{d}\\{user}")),
        );
        let mut secret = password.encode_utf16().collect::<Vec<_>>();
        if secret.len() * 2 > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return None;
        }
        let mut marker = wide(&format!("Netcatty {}", uuid::Uuid::new_v4()));
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            UserName: user.as_mut_ptr(),
            Comment: marker.as_mut_ptr(),
            Persist: CRED_PERSIST_SESSION,
            CredentialBlobSize: (2 * secret.len()) as u32,
            CredentialBlob: secret.as_mut_ptr().cast(),
            ..Default::default()
        };
        // The pointed-to buffers stay in scope through this synchronous copy.
        let written = unsafe { CredWriteW(&cred, 0) != 0 };
        secret.fill(0);
        if written {
            Some(Self { target, marker })
        } else {
            None
        }
    }
}
impl Drop for Credential {
    fn drop(&mut self) {
        let Ok(_guard) = MUTATIONS.lock() else { return };
        let mut found = ptr::null_mut();
        unsafe {
            if CredReadW(self.target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
                return;
            }
            let comment = (*found).Comment;
            // Compare until the first NUL. The user may have edited/replaced the credential.
            let owned = !comment.is_null()
                && self
                    .marker
                    .iter()
                    .enumerate()
                    .all(|(i, unit)| *comment.add(i) == *unit);
            CredFree(found.cast());
            if owned {
                CredDeleteW(self.target.as_ptr(), CRED_TYPE_GENERIC, 0);
            }
        }
    }
}
