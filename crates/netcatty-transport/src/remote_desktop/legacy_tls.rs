//! Dynamic OpenSSL (`libssl`) legacy TLS 1.0/1.1 & TLS 1.2 kRSA client stream
//! bridged through an OpenSSL memory BIO pair (`BIO_new_bio_pair`) to any
//! Tokio `AsyncRead + AsyncWrite` transport (Direct TCP, HTTP/SOCKS5 proxy,
//! ProxyCommand, or SSH direct-tcpip tunnel).
//!
//! Matches Electron's `upgradeToTls` / `connectTlsWithCipherFallback` behavior
//! in `electron/bridges/rdpCleanPathProxy.cjs` without adding external crates
//! or link-time `-lssl` dependencies.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use rustls::pki_types::ServerName;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::types::TransportError;

/// Windows 10/11/Server default self-signed RDP certificates set Key Usage to
/// `keyEncipherment` only (no `digitalSignature`). TLS 1.2 RSA key exchange
/// (`kRSA`) matches `keyEncipherment` cleanly.
pub const WINDOWS_RDP_KRSA_CIPHERS: &str =
    "AES256-GCM-SHA384:AES128-GCM-SHA256:AES256-SHA256:AES128-SHA256:AES256-SHA:AES128-SHA";

/// Options controlling OpenSSL protocol versions and cipher fallbacks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LegacyTlsOptions {
    pub allow_legacy_tls: bool,
    pub prefer_rsa_key_exchange: bool,
}

/// Returns `Some(hostname)` suitable for TLS SNI when `host` is a DNS hostname,
/// or `None` for IPv4/IPv6 literals (matching Electron `net.isIP(host) === 0`).
pub fn sni_hostname(host: &str) -> Option<String> {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    if trimmed.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    if let Some((addr, _zone)) = trimmed.split_once('%') {
        if addr.parse::<std::net::Ipv6Addr>().is_ok() {
            return None;
        }
    }
    Some(trimmed.to_string())
}

/// Converts a hostname or IPv4/IPv6 literal (including bracketed IPv6 or zone
/// IDs) into a `rustls::pki_types::ServerName<'static>`. IP literals map to
/// `ServerName::IpAddress` so rustls never sends an invalid SNI extension.
pub fn rustls_server_name(host: &str) -> Result<ServerName<'static>, TransportError> {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.is_empty() {
        return Err(TransportError::Protocol("Empty TLS server name".into()));
    }
    let ip_part = trimmed.split('%').next().unwrap_or(trimmed);
    if let Ok(ip) = ip_part.parse::<std::net::IpAddr>() {
        return Ok(ServerName::IpAddress(ip.into()));
    }
    let sni = sni_hostname(host)
        .ok_or_else(|| TransportError::Protocol(format!("Invalid TLS server name: {host}")))?;
    ServerName::try_from(sni)
        .map_err(|err| TransportError::Protocol(format!("Invalid TLS server name '{host}': {err}")))
}

/// Formats a DER-encoded X.509 certificate SHA-256 fingerprint matching
/// Netcatty's `SHA256:AA:BB:...` TOFU format.
pub fn format_sha256_fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    format!(
        "SHA256:{}",
        digest
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    )
}

/// Returns `true` when a TLS handshake error indicates a server certificate
/// key-usage or cipher-suite incompatibility that warrants a single retry with
/// TLS 1.2 RSA key exchange (`kRSA`), matching Electron's `isBoringSslKeyUsageError`
/// plus rustls equivalents.
pub fn is_rsa_key_exchange_retryable_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("key_usage_bit_incorrect")
        || lower.contains("invalid peer certificate")
        || lower.contains("unsupportedsignaturealgorithm")
        || lower.contains("alertreceived(handshakefailure)")
        || lower.contains("handshakefailure")
        || lower.contains("handshake_failure")
        || lower.contains("handshake failure")
}

/// Returns `true` if a compatible system `libssl` can be loaded dynamically.
pub fn is_available() -> bool {
    #[cfg(unix)]
    {
        unix_impl::load_openssl().is_ok()
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Async TLS stream backed by a dynamically loaded OpenSSL `SSL` session and
/// memory BIO pair.
pub struct LegacyTlsStream<S> {
    #[cfg(unix)]
    io: S,
    #[cfg(unix)]
    tls: unix_impl::OpenSslHandle,
    #[cfg(unix)]
    read_buf: Vec<u8>,
    #[cfg(unix)]
    read_pos: usize,
    #[cfg(unix)]
    write_buf: Vec<u8>,
    #[cfg(unix)]
    write_pos: usize,
    #[cfg(unix)]
    eof: bool,
    #[cfg(unix)]
    shutdown_sent: bool,
    #[cfg(not(unix))]
    _io: S,
    protocol_version: String,
    cipher_name: String,
    peer_cert_der: Option<Vec<u8>>,
}

impl<S> LegacyTlsStream<S> {
    pub fn protocol_version(&self) -> String {
        self.protocol_version.clone()
    }

    pub fn cipher_name(&self) -> String {
        self.cipher_name.clone()
    }

    pub fn peer_cert_der(&self) -> Option<&[u8]> {
        self.peer_cert_der.as_deref()
    }

    pub fn peer_cert_sha256_fingerprint(&self) -> Option<String> {
        self.peer_cert_der.as_deref().map(format_sha256_fingerprint)
    }
}

/// Upgrades an arbitrary async transport `io` to TLS via dynamic `libssl`.
pub async fn connect_tls<S: AsyncRead + AsyncWrite + Unpin + Send>(
    io: S,
    host: &str,
    options: LegacyTlsOptions,
) -> Result<LegacyTlsStream<S>, TransportError> {
    #[cfg(unix)]
    {
        unix_impl::connect_tls(io, host, options).await
    }
    #[cfg(not(unix))]
    {
        let _ = (io, host, options);
        Err(TransportError::Protocol(
            "Legacy TLS / RSA key exchange via dynamic libssl is not supported on this platform"
                .into(),
        ))
    }
}

#[cfg(not(unix))]
impl<S: AsyncRead + Unpin> AsyncRead for LegacyTlsStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Legacy TLS stream is not supported on this platform",
        )))
    }
}

#[cfg(not(unix))]
impl<S: AsyncWrite + Unpin> AsyncWrite for LegacyTlsStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Legacy TLS stream is not supported on this platform",
        )))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void, CStr, CString};
    use std::ptr;
    use std::sync::OnceLock;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const TLS1_VERSION: c_long = 0x0301;
    const TLS1_2_VERSION: c_long = 0x0303;
    const SSL_CTRL_MODE: c_int = 33;
    const SSL_CTRL_SET_TLSEXT_HOSTNAME: c_int = 55;
    const SSL_CTRL_SET_MIN_PROTO_VERSION: c_int = 123;
    const SSL_CTRL_SET_MAX_PROTO_VERSION: c_int = 124;
    const TLSEXT_NAMETYPE_HOST_NAME: c_long = 0;
    const SSL_VERIFY_NONE: c_int = 0x00;
    const SSL_MODE_ENABLE_PARTIAL_WRITE: c_long = 0x0000_0001;
    const SSL_MODE_ACCEPT_MOVING_WRITE_BUFFER: c_long = 0x0000_0002;
    const SSL_MODE_AUTO_RETRY: c_long = 0x0000_0004;
    const SSL_ERROR_WANT_READ: c_int = 2;
    const SSL_ERROR_WANT_WRITE: c_int = 3;
    const SSL_ERROR_SYSCALL: c_int = 5;
    const SSL_ERROR_ZERO_RETURN: c_int = 6;
    const BIO_PAIR_BUF_SIZE: usize = 32 * 1024;
    const IO_CHUNK_SIZE: usize = 16 * 1024;

    pub(super) struct OpenSslApi {
        tls_client_method: unsafe extern "C" fn() -> *const c_void,
        ssl_ctx_new: unsafe extern "C" fn(*const c_void) -> *mut c_void,
        ssl_ctx_free: unsafe extern "C" fn(*mut c_void),
        ssl_ctx_ctrl: unsafe extern "C" fn(*mut c_void, c_int, c_long, *mut c_void) -> c_long,
        ssl_ctx_set_cipher_list: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
        ssl_ctx_set_verify: unsafe extern "C" fn(*mut c_void, c_int, *const c_void),
        ssl_new: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        ssl_free: unsafe extern "C" fn(*mut c_void),
        ssl_set_connect_state: unsafe extern "C" fn(*mut c_void),
        ssl_set_bio: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void),
        ssl_ctrl: unsafe extern "C" fn(*mut c_void, c_int, c_long, *mut c_void) -> c_long,
        ssl_do_handshake: unsafe extern "C" fn(*mut c_void) -> c_int,
        ssl_read: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int,
        ssl_write: unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int,
        ssl_shutdown: unsafe extern "C" fn(*mut c_void) -> c_int,
        ssl_get_error: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
        ssl_get_version: unsafe extern "C" fn(*const c_void) -> *const c_char,
        ssl_get_current_cipher: unsafe extern "C" fn(*const c_void) -> *const c_void,
        ssl_cipher_get_name: unsafe extern "C" fn(*const c_void) -> *const c_char,
        ssl_get_peer_cert: unsafe extern "C" fn(*const c_void) -> *mut c_void,
        bio_new_bio_pair:
            unsafe extern "C" fn(*mut *mut c_void, usize, *mut *mut c_void, usize) -> c_int,
        bio_free: unsafe extern "C" fn(*mut c_void) -> c_int,
        bio_read: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int,
        bio_write: unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int,
        bio_ctrl_pending: unsafe extern "C" fn(*mut c_void) -> usize,
        i2d_x509: unsafe extern "C" fn(*mut c_void, *mut *mut c_uchar) -> c_int,
        x509_free: unsafe extern "C" fn(*mut c_void),
        err_get_error: unsafe extern "C" fn() -> c_ulong,
        err_clear_error: Option<unsafe extern "C" fn()>,
        err_error_string_n: unsafe extern "C" fn(c_ulong, *mut c_char, usize),
    }

    unsafe impl Send for OpenSslApi {}
    unsafe impl Sync for OpenSslApi {}

    pub(super) struct OpenSslHandle {
        api: &'static OpenSslApi,
        ctx: *mut c_void,
        ssl: *mut c_void,
        net_bio: *mut c_void,
    }

    // SAFETY: OpenSslHandle exposes no `&self` methods that touch raw pointers;
    // all OpenSSL FFI calls happen exclusively through `&mut self` or `Drop`.
    unsafe impl Send for OpenSslHandle {}
    unsafe impl Sync for OpenSslHandle {}

    impl Drop for OpenSslHandle {
        fn drop(&mut self) {
            unsafe {
                if !self.ssl.is_null() {
                    // `SSL_set_bio` transferred ownership of `internal_bio` to `ssl`.
                    (self.api.ssl_free)(self.ssl);
                    self.ssl = ptr::null_mut();
                }
                if !self.net_bio.is_null() {
                    (self.api.bio_free)(self.net_bio);
                    self.net_bio = ptr::null_mut();
                }
                if !self.ctx.is_null() {
                    (self.api.ssl_ctx_free)(self.ctx);
                    self.ctx = ptr::null_mut();
                }
            }
        }
    }

    static OPENSSL_API: OnceLock<Result<OpenSslApi, String>> = OnceLock::new();

    // macOS aborts the process if dlopen resolves the unversioned system
    // libcrypto stub. In an app only use the signed, bundled library. Its
    // dependent libcrypto symbols are visible through the same dlopen handle.
    #[cfg(target_os = "macos")]
    fn mac_ssl() -> Option<*mut c_void> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        if dir.ends_with("Contents/MacOS") {
            let library = dir.parent()?.join("Frameworks/libssl.dylib");
            return dlopen_first(&[library.to_str()?]);
        }
        dlopen_first(&[
            "/opt/homebrew/opt/openssl@3/lib/libssl.3.dylib",
            "/usr/local/opt/openssl@3/lib/libssl.3.dylib",
            "/opt/homebrew/opt/openssl@4/lib/libssl.4.dylib",
            "/usr/local/opt/openssl@4/lib/libssl.4.dylib",
        ])
    }

    #[cfg(not(target_os = "macos"))]
    const SSL_CANDIDATES: &[&str] = &["libssl.so.3", "libssl.so.1.1", "libssl.so"];
    #[cfg(not(target_os = "macos"))]
    const CRYPTO_CANDIDATES: &[&str] = &["libcrypto.so.3", "libcrypto.so.1.1", "libcrypto.so"];

    fn dlopen_first(candidates: &[&str]) -> Option<*mut c_void> {
        for name in candidates {
            let Ok(c_name) = CString::new(*name) else {
                continue;
            };
            let handle = unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
            if !handle.is_null() {
                return Some(handle);
            }
        }
        None
    }

    unsafe fn dlsym_opt(
        primary: *mut c_void,
        fallback: Option<*mut c_void>,
        name: &[u8],
    ) -> Option<*mut c_void> {
        let sym = unsafe { libc::dlsym(primary, name.as_ptr().cast()) };
        if !sym.is_null() {
            return Some(sym);
        }
        if let Some(fb) = fallback {
            let sym = unsafe { libc::dlsym(fb, name.as_ptr().cast()) };
            if !sym.is_null() {
                return Some(sym);
            }
        }
        None
    }

    unsafe fn load_sym<T: Copy>(
        primary: *mut c_void,
        fallback: Option<*mut c_void>,
        name: &[u8],
    ) -> Result<T, String> {
        let ptr = unsafe { dlsym_opt(primary, fallback, name) }.ok_or_else(|| {
            let label = String::from_utf8_lossy(&name[..name.len().saturating_sub(1)]);
            format!("Missing OpenSSL symbol: {label}")
        })?;
        Ok(unsafe { std::mem::transmute_copy(&ptr) })
    }

    pub(super) fn load_openssl() -> Result<&'static OpenSslApi, String> {
        OPENSSL_API
            .get_or_init(|| {
                #[cfg(target_os = "macos")]
                let (ssl, crypto) = (mac_ssl().ok_or("Missing compatible OpenSSL runtime")?, None);
                #[cfg(not(target_os = "macos"))]
                let ssl = dlopen_first(SSL_CANDIDATES).ok_or_else(|| {
                    "Could not dynamically load OpenSSL (libssl.so.3 / libssl.so.1.1 / libssl.so)"
                        .to_string()
                })?;
                #[cfg(not(target_os = "macos"))]
                let crypto = dlopen_first(CRYPTO_CANDIDATES);
                unsafe {
                    let peer_cert_ptr = dlsym_opt(ssl, crypto, b"SSL_get1_peer_certificate\0")
                        .or_else(|| dlsym_opt(ssl, crypto, b"SSL_get_peer_certificate\0"))
                        .ok_or_else(|| {
                            "Missing OpenSSL symbol: SSL_get1_peer_certificate / SSL_get_peer_certificate"
                                .to_string()
                        })?;
                    let err_clear_error = dlsym_opt(ssl, crypto, b"ERR_clear_error\0")
                        .map(|p| std::mem::transmute_copy(&p));
                    Ok(OpenSslApi {
                        tls_client_method: load_sym(ssl, None, b"TLS_client_method\0")?,
                        ssl_ctx_new: load_sym(ssl, None, b"SSL_CTX_new\0")?,
                        ssl_ctx_free: load_sym(ssl, None, b"SSL_CTX_free\0")?,
                        ssl_ctx_ctrl: load_sym(ssl, None, b"SSL_CTX_ctrl\0")?,
                        ssl_ctx_set_cipher_list: load_sym(ssl, None, b"SSL_CTX_set_cipher_list\0")?,
                        ssl_ctx_set_verify: load_sym(ssl, None, b"SSL_CTX_set_verify\0")?,
                        ssl_new: load_sym(ssl, None, b"SSL_new\0")?,
                        ssl_free: load_sym(ssl, None, b"SSL_free\0")?,
                        ssl_set_connect_state: load_sym(ssl, None, b"SSL_set_connect_state\0")?,
                        ssl_set_bio: load_sym(ssl, None, b"SSL_set_bio\0")?,
                        ssl_ctrl: load_sym(ssl, None, b"SSL_ctrl\0")?,
                        ssl_do_handshake: load_sym(ssl, None, b"SSL_do_handshake\0")?,
                        ssl_read: load_sym(ssl, None, b"SSL_read\0")?,
                        ssl_write: load_sym(ssl, None, b"SSL_write\0")?,
                        ssl_shutdown: load_sym(ssl, None, b"SSL_shutdown\0")?,
                        ssl_get_error: load_sym(ssl, None, b"SSL_get_error\0")?,
                        ssl_get_version: load_sym(ssl, None, b"SSL_get_version\0")?,
                        ssl_get_current_cipher: load_sym(ssl, None, b"SSL_get_current_cipher\0")?,
                        ssl_cipher_get_name: load_sym(ssl, None, b"SSL_CIPHER_get_name\0")?,
                        ssl_get_peer_cert: std::mem::transmute_copy(&peer_cert_ptr),
                        bio_new_bio_pair: load_sym(ssl, crypto, b"BIO_new_bio_pair\0")?,
                        bio_free: load_sym(ssl, crypto, b"BIO_free\0")?,
                        bio_read: load_sym(ssl, crypto, b"BIO_read\0")?,
                        bio_write: load_sym(ssl, crypto, b"BIO_write\0")?,
                        bio_ctrl_pending: load_sym(ssl, crypto, b"BIO_ctrl_pending\0")?,
                        i2d_x509: load_sym(ssl, crypto, b"i2d_X509\0")?,
                        x509_free: load_sym(ssl, crypto, b"X509_free\0")?,
                        err_get_error: load_sym(ssl, crypto, b"ERR_get_error\0")?,
                        err_clear_error,
                        err_error_string_n: load_sym(ssl, crypto, b"ERR_error_string_n\0")?,
                    })
                }
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn clear_openssl_errors(api: &OpenSslApi) {
        if let Some(clear) = api.err_clear_error {
            unsafe { clear() };
        } else {
            while unsafe { (api.err_get_error)() } != 0 {}
        }
    }

    fn drain_openssl_error(api: &OpenSslApi, fallback: &str) -> String {
        let mut messages = Vec::new();
        loop {
            let code = unsafe { (api.err_get_error)() };
            if code == 0 {
                break;
            }
            let mut buf = [0u8; 256];
            unsafe {
                (api.err_error_string_n)(code, buf.as_mut_ptr().cast(), buf.len());
            }
            let text = unsafe { CStr::from_ptr(buf.as_ptr().cast()) }
                .to_string_lossy()
                .trim()
                .to_owned();
            if !text.is_empty() {
                messages.push(text);
            }
        }
        if messages.is_empty() {
            fallback.to_string()
        } else {
            messages.join("; ")
        }
    }

    fn set_cipher_list_with_fallback(
        api: &OpenSslApi,
        ctx: *mut c_void,
        candidates: &[&str],
    ) -> Result<(), TransportError> {
        for cipher_list in candidates {
            let c_str = CString::new(*cipher_list)
                .map_err(|_| TransportError::Protocol("Invalid OpenSSL cipher list".into()))?;
            clear_openssl_errors(api);
            let ok = unsafe { (api.ssl_ctx_set_cipher_list)(ctx, c_str.as_ptr()) };
            if ok == 1 {
                return Ok(());
            }
        }
        Err(TransportError::Protocol(format!(
            "Failed to configure OpenSSL cipher list: {}",
            drain_openssl_error(api, "SSL_CTX_set_cipher_list failed")
        )))
    }

    fn create_handle(host: &str, options: LegacyTlsOptions) -> Result<OpenSslHandle, TransportError> {
        let api = load_openssl().map_err(TransportError::Protocol)?;
        clear_openssl_errors(api);
        let method = unsafe { (api.tls_client_method)() };
        if method.is_null() {
            return Err(TransportError::Protocol("TLS_client_method returned null".into()));
        }
        let ctx = unsafe { (api.ssl_ctx_new)(method) };
        if ctx.is_null() {
            return Err(TransportError::Protocol(drain_openssl_error(
                api,
                "SSL_CTX_new failed",
            )));
        }
        let mut handle = OpenSslHandle {
            api,
            ctx,
            ssl: ptr::null_mut(),
            net_bio: ptr::null_mut(),
        };

        unsafe {
            (api.ssl_ctx_set_verify)(ctx, SSL_VERIFY_NONE, ptr::null());
            (api.ssl_ctx_ctrl)(
                ctx,
                SSL_CTRL_MODE,
                SSL_MODE_ENABLE_PARTIAL_WRITE
                    | SSL_MODE_ACCEPT_MOVING_WRITE_BUFFER
                    | SSL_MODE_AUTO_RETRY,
                ptr::null_mut(),
            );
        }

        if options.prefer_rsa_key_exchange {
            let min_ver = if options.allow_legacy_tls {
                TLS1_VERSION
            } else {
                TLS1_2_VERSION
            };
            unsafe {
                (api.ssl_ctx_ctrl)(ctx, SSL_CTRL_SET_MIN_PROTO_VERSION, min_ver, ptr::null_mut());
                (api.ssl_ctx_ctrl)(
                    ctx,
                    SSL_CTRL_SET_MAX_PROTO_VERSION,
                    TLS1_2_VERSION,
                    ptr::null_mut(),
                );
            }
            let krsa_seclevel0 = format!("{WINDOWS_RDP_KRSA_CIPHERS}:@SECLEVEL=0");
            set_cipher_list_with_fallback(
                api,
                ctx,
                &[
                    krsa_seclevel0.as_str(),
                    WINDOWS_RDP_KRSA_CIPHERS,
                    "ALL:!aNULL:!eNULL",
                ],
            )?;
        } else if options.allow_legacy_tls {
            unsafe {
                (api.ssl_ctx_ctrl)(
                    ctx,
                    SSL_CTRL_SET_MIN_PROTO_VERSION,
                    TLS1_VERSION,
                    ptr::null_mut(),
                );
            }
            set_cipher_list_with_fallback(api, ctx, &["DEFAULT:@SECLEVEL=0", "ALL:!aNULL:!eNULL"])?;
        } else {
            unsafe {
                (api.ssl_ctx_ctrl)(
                    ctx,
                    SSL_CTRL_SET_MIN_PROTO_VERSION,
                    TLS1_2_VERSION,
                    ptr::null_mut(),
                );
            }
        }

        let ssl = unsafe { (api.ssl_new)(ctx) };
        if ssl.is_null() {
            return Err(TransportError::Protocol(drain_openssl_error(
                api,
                "SSL_new failed",
            )));
        }
        handle.ssl = ssl;
        unsafe { (api.ssl_set_connect_state)(ssl) };

        if let Some(sni) = sni_hostname(host) {
            if let Ok(c_sni) = CString::new(sni) {
                unsafe {
                    (api.ssl_ctrl)(
                        ssl,
                        SSL_CTRL_SET_TLSEXT_HOSTNAME,
                        TLSEXT_NAMETYPE_HOST_NAME,
                        c_sni.as_ptr() as *mut c_void,
                    );
                }
            }
        }

        let mut internal_bio = ptr::null_mut();
        let mut net_bio = ptr::null_mut();
        let pair_ok = unsafe {
            (api.bio_new_bio_pair)(&mut internal_bio, BIO_PAIR_BUF_SIZE, &mut net_bio, BIO_PAIR_BUF_SIZE)
        };
        if pair_ok != 1 || internal_bio.is_null() || net_bio.is_null() {
            if !internal_bio.is_null() {
                unsafe { (api.bio_free)(internal_bio) };
            }
            if !net_bio.is_null() {
                unsafe { (api.bio_free)(net_bio) };
            }
            return Err(TransportError::Protocol(drain_openssl_error(
                api,
                "BIO_new_bio_pair failed",
            )));
        }
        // `SSL_set_bio` transfers ownership of `internal_bio` to `ssl`.
        unsafe { (api.ssl_set_bio)(ssl, internal_bio, internal_bio) };
        handle.net_bio = net_bio;

        Ok(handle)
    }

    async fn flush_net_bio_async<S: AsyncWrite + Unpin>(
        io: &mut S,
        tls: &mut OpenSslHandle,
    ) -> Result<(), TransportError> {
        let mut out = [0u8; IO_CHUNK_SIZE];
        loop {
            let pending = unsafe { (tls.api.bio_ctrl_pending)(tls.net_bio) };
            if pending == 0 {
                break;
            }
            let want = pending.min(out.len()) as c_int;
            let n = unsafe { (tls.api.bio_read)(tls.net_bio, out.as_mut_ptr().cast(), want) };
            if n <= 0 {
                break;
            }
            io.write_all(&out[..n as usize]).await?;
        }
        io.flush().await?;
        Ok(())
    }

    fn extract_peer_cert_der(tls: &mut OpenSslHandle) -> Option<Vec<u8>> {
        let cert = unsafe { (tls.api.ssl_get_peer_cert)(tls.ssl) };
        if cert.is_null() {
            return None;
        }
        let len = unsafe { (tls.api.i2d_x509)(cert, ptr::null_mut()) };
        let der = if len > 0 {
            let mut buf = vec![0u8; len as usize];
            let mut ptr_out = buf.as_mut_ptr();
            let written = unsafe { (tls.api.i2d_x509)(cert, &mut ptr_out) };
            (written == len).then_some(buf)
        } else {
            None
        };
        unsafe { (tls.api.x509_free)(cert) };
        der
    }

    unsafe fn cstr_to_string(ptr: *const c_char) -> String {
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        }
    }

    fn extract_negotiated_metadata(tls: &mut OpenSslHandle) -> (String, String, Option<Vec<u8>>) {
        let version = unsafe { cstr_to_string((tls.api.ssl_get_version)(tls.ssl)) };
        let cipher = unsafe {
            let cipher_ptr = (tls.api.ssl_get_current_cipher)(tls.ssl);
            if cipher_ptr.is_null() {
                String::new()
            } else {
                cstr_to_string((tls.api.ssl_cipher_get_name)(cipher_ptr))
            }
        };
        (version, cipher, extract_peer_cert_der(tls))
    }

    pub(super) async fn connect_tls<S: AsyncRead + AsyncWrite + Unpin + Send>(
        mut io: S,
        host: &str,
        options: LegacyTlsOptions,
    ) -> Result<LegacyTlsStream<S>, TransportError> {
        let mut tls = create_handle(host, options)?;
        let mut read_buf = Vec::new();
        let mut read_pos = 0usize;

        loop {
            clear_openssl_errors(tls.api);
            let ret = unsafe { (tls.api.ssl_do_handshake)(tls.ssl) };
            if ret == 1 {
                flush_net_bio_async(&mut io, &mut tls).await?;
                break;
            }
            let err_code = unsafe { (tls.api.ssl_get_error)(tls.ssl, ret) };
            match err_code {
                SSL_ERROR_WANT_WRITE => flush_net_bio_async(&mut io, &mut tls).await?,
                SSL_ERROR_WANT_READ => {
                    // Always flush outgoing handshake records (e.g. ClientHello) before reading.
                    flush_net_bio_async(&mut io, &mut tls).await?;
                    if read_pos >= read_buf.len() {
                        read_buf.resize(IO_CHUNK_SIZE, 0);
                        let n = io.read(&mut read_buf).await?;
                        if n == 0 {
                            return Err(TransportError::Protocol(
                                "TLS socket closed during handshake".into(),
                            ));
                        }
                        read_buf.truncate(n);
                        read_pos = 0;
                    }
                    let slice = &read_buf[read_pos..];
                    let written = unsafe {
                        (tls.api.bio_write)(
                            tls.net_bio,
                            slice.as_ptr().cast(),
                            slice.len().min(c_int::MAX as usize) as c_int,
                        )
                    };
                    if written <= 0 {
                        return Err(TransportError::Protocol(
                            "OpenSSL BIO pair buffer stalled during handshake".into(),
                        ));
                    }
                    read_pos += written as usize;
                    if read_pos >= read_buf.len() {
                        read_buf.clear();
                        read_pos = 0;
                    }
                }
                _ => {
                    let _ = flush_net_bio_async(&mut io, &mut tls).await;
                    let detail = drain_openssl_error(
                        tls.api,
                        &format!("TLS handshake failed (SSL_get_error={err_code})"),
                    );
                    return Err(TransportError::Protocol(detail));
                }
            }
        }

        let (protocol_version, cipher_name, peer_cert_der) = extract_negotiated_metadata(&mut tls);
        Ok(LegacyTlsStream {
            io,
            tls,
            read_buf,
            read_pos,
            write_buf: Vec::new(),
            write_pos: 0,
            eof: false,
            shutdown_sent: false,
            protocol_version,
            cipher_name,
            peer_cert_der,
        })
    }

    impl<S: AsyncRead + AsyncWrite + Unpin> LegacyTlsStream<S> {
        fn has_pending_outgoing(&mut self) -> bool {
            self.write_pos < self.write_buf.len()
                || unsafe { (self.tls.api.bio_ctrl_pending)(self.tls.net_bio) } > 0
        }

        fn pull_net_bio_to_write_buf(&mut self) {
            if self.write_pos >= self.write_buf.len() {
                self.write_buf.clear();
                self.write_pos = 0;
            }
            loop {
                let pending = unsafe { (self.tls.api.bio_ctrl_pending)(self.tls.net_bio) };
                if pending == 0 {
                    break;
                }
                let start = self.write_buf.len();
                let want = pending.min(IO_CHUNK_SIZE);
                self.write_buf.resize(start + want, 0);
                let n = unsafe {
                    (self.tls.api.bio_read)(
                        self.tls.net_bio,
                        self.write_buf[start..].as_mut_ptr().cast(),
                        want as c_int,
                    )
                };
                if n <= 0 {
                    self.write_buf.truncate(start);
                    break;
                }
                self.write_buf.truncate(start + n as usize);
            }
        }

        fn poll_flush_net_bio(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            loop {
                if self.write_pos >= self.write_buf.len() {
                    self.pull_net_bio_to_write_buf();
                    if self.write_buf.is_empty() {
                        return Poll::Ready(Ok(()));
                    }
                }
                let n = std::task::ready!(
                    Pin::new(&mut self.io).poll_write(cx, &self.write_buf[self.write_pos..])
                )?;
                if n == 0 {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "Underlying transport closed while writing TLS data",
                    )));
                }
                self.write_pos += n;
                if self.write_pos >= self.write_buf.len() {
                    self.write_buf.clear();
                    self.write_pos = 0;
                }
            }
        }

        fn feed_buffered_read_into_net_bio(&mut self) -> io::Result<usize> {
            if self.read_pos >= self.read_buf.len() {
                return Ok(0);
            }
            let slice = &self.read_buf[self.read_pos..];
            let written = unsafe {
                (self.tls.api.bio_write)(
                    self.tls.net_bio,
                    slice.as_ptr().cast(),
                    slice.len().min(c_int::MAX as usize) as c_int,
                )
            };
            if written <= 0 {
                return Err(io::Error::other("OpenSSL BIO pair buffer stalled on read"));
            }
            self.read_pos += written as usize;
            if self.read_pos >= self.read_buf.len() {
                self.read_buf.clear();
                self.read_pos = 0;
            }
            Ok(written as usize)
        }

        fn poll_feed_net_bio(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
            if self.read_pos < self.read_buf.len() {
                return Poll::Ready(self.feed_buffered_read_into_net_bio());
            }
            if self.eof {
                return Poll::Ready(Ok(0));
            }
            let mut tmp = [0u8; IO_CHUNK_SIZE];
            let mut rbuf = ReadBuf::new(&mut tmp);
            std::task::ready!(Pin::new(&mut self.io).poll_read(cx, &mut rbuf))?;
            let filled = rbuf.filled();
            if filled.is_empty() {
                self.eof = true;
                return Poll::Ready(Ok(0));
            }
            self.read_buf.clear();
            self.read_buf.extend_from_slice(filled);
            self.read_pos = 0;
            Poll::Ready(self.feed_buffered_read_into_net_bio())
        }
    }

    impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for LegacyTlsStream<S> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let this = self.as_mut().get_mut();
            if buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            loop {
                // Opportunistically flush pending encrypted writes so callers that omit
                // explicit `flush()` before reading never deadlock.
                if this.has_pending_outgoing() {
                    if let Poll::Ready(Err(err)) = this.poll_flush_net_bio(cx) {
                        return Poll::Ready(Err(err));
                    }
                }
                let max_len = buf.remaining().min(IO_CHUNK_SIZE);
                let mut plain = [0u8; IO_CHUNK_SIZE];
                clear_openssl_errors(this.tls.api);
                let n = unsafe {
                    (this.tls.api.ssl_read)(this.tls.ssl, plain.as_mut_ptr().cast(), max_len as c_int)
                };
                if n > 0 {
                    buf.put_slice(&plain[..n as usize]);
                    return Poll::Ready(Ok(()));
                }
                let err_code = unsafe { (this.tls.api.ssl_get_error)(this.tls.ssl, n) };
                match err_code {
                    SSL_ERROR_ZERO_RETURN => return Poll::Ready(Ok(())),
                    SSL_ERROR_WANT_WRITE => std::task::ready!(this.poll_flush_net_bio(cx))?,
                    SSL_ERROR_WANT_READ => {
                        if this.has_pending_outgoing() {
                            std::task::ready!(this.poll_flush_net_bio(cx))?;
                        }
                        if std::task::ready!(this.poll_feed_net_bio(cx))? == 0 {
                            return Poll::Ready(Ok(()));
                        }
                    }
                    SSL_ERROR_SYSCALL if this.eof => return Poll::Ready(Ok(())),
                    _ => {
                        let detail = drain_openssl_error(
                            this.tls.api,
                            &format!("OpenSSL read failed (SSL_get_error={err_code})"),
                        );
                        return Poll::Ready(Err(io::Error::other(detail)));
                    }
                }
            }
        }
    }

    impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for LegacyTlsStream<S> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<io::Result<usize>> {
            let this = self.as_mut().get_mut();
            if buf.is_empty() {
                return Poll::Ready(Ok(0));
            }
            loop {
                if this.has_pending_outgoing() {
                    std::task::ready!(this.poll_flush_net_bio(cx))?;
                }
                let to_write = buf.len().min(IO_CHUNK_SIZE) as c_int;
                clear_openssl_errors(this.tls.api);
                let n = unsafe {
                    (this.tls.api.ssl_write)(this.tls.ssl, buf.as_ptr().cast(), to_write)
                };
                if n > 0 {
                    this.pull_net_bio_to_write_buf();
                    // Best-effort non-blocking flush; bytes are already committed to OpenSSL.
                    if let Poll::Ready(Err(err)) = this.poll_flush_net_bio(cx) {
                        return Poll::Ready(Err(err));
                    }
                    return Poll::Ready(Ok(n as usize));
                }
                let err_code = unsafe { (this.tls.api.ssl_get_error)(this.tls.ssl, n) };
                match err_code {
                    SSL_ERROR_WANT_WRITE => std::task::ready!(this.poll_flush_net_bio(cx))?,
                    SSL_ERROR_WANT_READ => {
                        if this.has_pending_outgoing() {
                            std::task::ready!(this.poll_flush_net_bio(cx))?;
                        }
                        if std::task::ready!(this.poll_feed_net_bio(cx))? == 0 {
                            return Poll::Ready(Err(io::Error::new(
                                io::ErrorKind::UnexpectedEof,
                                "TLS peer closed during renegotiation write",
                            )));
                        }
                    }
                    SSL_ERROR_ZERO_RETURN => {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::WriteZero,
                            "TLS peer closed connection",
                        )));
                    }
                    _ => {
                        let detail = drain_openssl_error(
                            this.tls.api,
                            &format!("OpenSSL write failed (SSL_get_error={err_code})"),
                        );
                        return Poll::Ready(Err(io::Error::other(detail)));
                    }
                }
            }
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            let this = self.as_mut().get_mut();
            std::task::ready!(this.poll_flush_net_bio(cx))?;
            Pin::new(&mut this.io).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            let this = self.as_mut().get_mut();
            if !this.shutdown_sent {
                this.shutdown_sent = true;
                clear_openssl_errors(this.tls.api);
                let _ = unsafe { (this.tls.api.ssl_shutdown)(this.tls.ssl) };
                this.pull_net_bio_to_write_buf();
            }
            std::task::ready!(this.poll_flush_net_bio(cx))?;
            Pin::new(&mut this.io).poll_shutdown(cx)
        }
    }
}

#[cfg(test)]
#[path = "legacy_tls_tests.rs"]
mod legacy_tls_tests;
