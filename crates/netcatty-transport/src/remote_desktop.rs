//! Pure-Rust Remote Desktop backends implementing `RemoteDesktopSession`:
//! - **VNC (RFB 3.3 / 3.7 / 3.8)** with None & DES VncAuth, Raw/CopyRect/DesktopSize
//!   decoders producing `RgbaFrame`, pointer/key/clipboard sync.
//! - **RDP** with X.224 TPKT/COTP handshake, NLA -> TLS -> Standard RDP (RC4) fallback,
//!   `tokio-rustls` interactive X.509 certificate verification callback, late `FontMap`
//!   PDU tolerance, and error-recovering `CLIPRDR` state machine (#15 #13).

pub mod legacy_tls;
#[cfg(windows)]
mod windows_tls;
pub mod probe;
pub mod cliprdr_files;
pub mod rdpdr_jail;
pub mod vnc_tight;
pub mod vnc_encodings;
pub(crate) mod vnc_security;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;
use tokio_util::sync::CancellationToken;

use crate::traits::RemoteDesktopSession;
use crate::types::{
    RdpConfig, RdpSecurityMode, RemoteDesktopEvent, RgbaFrame, SessionStatus, TransportError,
    VncConfig,
};

// ===========================================================================
// 1. Pure-Rust VNC (RFB 3.3 / 3.7 / 3.8) Client
// ===========================================================================


#[path = "native_rdp.rs"]
mod native_rdp;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod drive_control;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub use drive_control::DriveControl;


mod vnc_cursor;
mod vnc_session;
mod telemetry;
mod rdp_and_crypto;

pub use vnc_session::*;
pub use rdp_and_crypto::*;
#[allow(unused_imports)]
use self::{rdp_and_crypto::*, vnc_session::*};

#[cfg(test)]
#[path = "remote_desktop/remote_desktop_tests.rs"]
mod remote_desktop_tests;
