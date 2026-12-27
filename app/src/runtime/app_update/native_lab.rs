//! Private signed QA artifact only. The normal updater never reads this input.
//! Real Settings actions, confirmation, package verification, installer and
//! startup health transaction remain unchanged; only transport/signing trust
//! are replaced for the explicitly isolated laboratory.
use super::*;
use netcatty_domain::release_check::{self as release, ReleaseInfo};
use serde::Deserialize;
use std::{
    ffi::{CStr, OsStr},
    io::{self, Write},
    net::{Ipv4Addr, SocketAddrV4},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    port: u16,
    public_key_hex: String,
    isolation_token: String,
}

struct Lab {
    address: SocketAddrV4,
    public: [u8; 32],
    candidate: Mutex<Option<UpdateAsset>>,
}

static LAB: OnceLock<Lab> = OnceLock::new();

fn refuse(message: &str) -> io::Error {
    io::Error::other(message)
}

fn raw_hex(value: &str) -> io::Result<[u8; 32]> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(refuse("Expected 32-byte hexadecimal value"));
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16)
            .map_err(|_| refuse("Invalid hexadecimal value"))?;
    }
    Ok(bytes)
}

fn private_directory(path: &Path, uid: u32) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir()
        || meta.uid() != uid
        || meta.mode() & 0o077 != 0
        || path.canonicalize()? != path
    {
        return Err(refuse("Expected canonical private laboratory directory"));
    }
    Ok(())
}

fn private_file(path: &Path, uid: u32, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != uid
        || meta.mode() & 0o077 != 0
        || meta.nlink() != 1
        || meta.len() > limit
        || path.canonicalize()? != path
    {
        return Err(refuse("Expected private laboratory file"));
    }
    let mut result = Vec::new();
    Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut result)?;
    if result.len() as u64 > limit {
        return Err(refuse("Laboratory file is too large"));
    }
    Ok(result)
}

fn user_home() -> io::Result<(u32, PathBuf)> {
    // SAFETY: passwd home bytes are copied immediately.
    let uid = unsafe { libc::getuid() };
    if uid == 0 || uid != unsafe { libc::geteuid() } {
        return Err(refuse("Laboratory must run under the ordinary GUI user"));
    }
    let record = unsafe { libc::getpwuid(uid) };
    if record.is_null() || unsafe { (*record).pw_dir }.is_null() {
        return Err(refuse("Cannot resolve ordinary user's home"));
    }
    let home = PathBuf::from(OsStr::from_bytes(
        unsafe { CStr::from_ptr((*record).pw_dir) }.to_bytes(),
    ))
    .canonicalize()?;
    let inherited = std::env::var_os("HOME").ok_or_else(|| refuse("Missing HOME"))?;
    if Path::new(&inherited).canonicalize()? != home || home.symlink_metadata()?.uid() != uid {
        return Err(refuse("HOME does not match ordinary user"));
    }
    Ok((uid, home))
}

pub(crate) fn initialize() -> io::Result<()> {
    if std::env::args_os().len() != 2 {
        return Err(refuse("Use --native-successor-lab alone"));
    }
    let (uid, home) = user_home()?;
    let root = home.join("NetcattyNativeSuccessorLab");
    private_directory(&root, uid)?;
    private_directory(&root.join("profile-backup"), uid)?;
    let base = home.join("Library/Application Support").canonicalize()?;
    let actual = dirs::data_dir()
        .ok_or_else(|| refuse("Missing Application Support"))?
        .canonicalize()?;
    if base != actual || !base.is_dir() || base.symlink_metadata()?.uid() != uid {
        return Err(refuse("Application Support differs from the ordinary user"));
    }
    // The operator creates this token only after atomically moving real profiles
    // into profile-backup and establishing synthetic profiles for the lab.
    // Never read or restore the private backup from this binary.
    let config: Config =
        serde_json::from_slice(&private_file(&root.join("config.json"), uid, 4096)?)
            .map_err(io::Error::other)?;
    if config.port == 0 {
        return Err(refuse("Invalid loopback port"));
    }
    raw_hex(&config.isolation_token)?;
    let marker = private_file(&base.join(".netcatty-native-successor-lab"), uid, 128)?;
    if marker != config.isolation_token.as_bytes() {
        return Err(refuse("Missing matching isolated profile marker"));
    }
    for profile in ["netcatty", "netcatty-gpui", ".netcatty-upgrade"] {
        let path = base.join(profile);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() && meta.uid() == uid && path.canonicalize()? == path => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(refuse("Unsafe laboratory profile path")),
        }
    }
    let app = root.join("Netcatty.app");
    if std::env::current_exe()?.canonicalize()? != app.join(crate::upgrade_macos::install::MAIN) {
        return Err(refuse("Not the private packaged laboratory application"));
    }
    crate::upgrade_macos::install::validate_bundle(&app)?;
    if crate::upgrade_macos::install::field(&app, "NetcattyPrivateLab")? != "native-successor-v1" {
        return Err(refuse("Missing sealed private laboratory bundle marker"));
    }
    if crate::upgrade_macos::install::field(&app, "CFBundleShortVersionString")?
        != env!("CARGO_PKG_VERSION")
    {
        return Err(refuse(
            "Laboratory executable version differs from its signed bundle",
        ));
    }
    LAB.set(Lab {
        // There is no configurable hostname, scheme, redirect, or public endpoint.
        address: SocketAddrV4::new(Ipv4Addr::LOCALHOST, config.port),
        public: raw_hex(&config.public_key_hex)?,
        candidate: Mutex::new(None),
    })
    .map_err(|_| refuse("Laboratory already initialized"))?;
    eprintln!("Private native successor lab: loopback transport only; real installer enabled");
    Ok(())
}

pub(crate) fn active() -> bool {
    LAB.get().is_some()
}

impl Lab {
    fn endpoint(&self, route: &str) -> String {
        format!("http://{}/{route}", self.address)
    }
    fn client(&self) -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(180))
            .build()
            .expect("loopback laboratory client")
    }
}

pub(crate) async fn announcement(current: &str) -> Option<ReleaseInfo> {
    announcement_with(LAB.get()?, current).await
}

async fn announcement_with(lab: &Lab, current: &str) -> Option<ReleaseInfo> {
    *lab.candidate.lock().ok()? = None;
    let client = lab.client();
    let response = read(&client, &lab.endpoint("release"), 65536).await?;
    let info = release::parse_github_release(std::str::from_utf8(&response).ok()?).ok()?;
    let verified = async {
        let manifest = read(&client, &lab.endpoint("manifest"), 65536).await?;
        let sig = read(&client, &lab.endpoint("signature"), 64).await?;
        release::fixture::verify_with_fixture_key(&info, current, &manifest, &sig, &lab.public)
    }
    .await;
    if let Some(verified) = verified {
        let candidate = release::select_update_asset(&verified, "macos", std::env::consts::ARCH);
        *lab.candidate.lock().ok()? = candidate;
        eprintln!("Native successor lab: manifest signature verified");
        Some(verified)
    } else {
        eprintln!("Native successor lab: rejected manifest; announcement only");
        Some(info)
    }
}

pub(crate) async fn download(
    url: String,
    dest: PathBuf,
    size: u64,
    sha: Option<String>,
    progress: Arc<AtomicU8>,
) -> Result<(), String> {
    download_with(
        LAB.get().ok_or("Laboratory unavailable")?,
        url,
        dest,
        size,
        sha,
        progress,
    )
    .await
}

async fn download_with(
    lab: &Lab,
    url: String,
    dest: PathBuf,
    size: u64,
    sha: Option<String>,
    progress: Arc<AtomicU8>,
) -> Result<(), String> {
    let asset = lab
        .candidate
        .lock()
        .map_err(|_| "Laboratory state unavailable")?
        .clone()
        .ok_or("No authenticated laboratory candidate")?;
    if url != asset.url || size != asset.size || sha.as_deref() != Some(asset.sha256.as_str()) {
        return Err("Laboratory request does not match the authenticated candidate".into());
    }
    let client = lab.client();
    let mut response = client
        .get(lab.endpoint("package"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .content_length()
            .is_some_and(|length| length != size)
    {
        return Err("Invalid laboratory package response".into());
    }
    let mut file = tempfile::NamedTempFile::new_in(dest.parent().ok_or("No package destination")?)
        .map_err(|e| e.to_string())?;
    let mut total = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        total = total
            .checked_add(chunk.len() as u64)
            .ok_or("Invalid laboratory package size")?;
        if total > size {
            return Err("Laboratory package exceeds authenticated size".into());
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        progress.store((total * 100 / size) as u8, Ordering::Relaxed);
    }
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    if total != size || !verify_package(file.path(), &asset) {
        return Err("Invalid laboratory package digest".into());
    }
    file.persist_noclobber(dest)
        .map_err(|e| e.error.to_string())?;
    eprintln!("Native successor lab: authenticated package bytes downloaded");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_lab_requires_owned_regular_nonlinked_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let stage = tempfile::tempdir().unwrap();
        let root = stage.path().canonicalize().unwrap();
        let uid = root.symlink_metadata().unwrap().uid();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        private_directory(&root, uid).unwrap();
        let config = root.join("config");
        std::fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&config)
            .unwrap()
            .write_all(b"fixture")
            .unwrap();
        assert_eq!(private_file(&config, uid, 7).unwrap(), b"fixture");
        assert!(private_file(&config, uid, 6).is_err());
        assert!(private_file(&config, uid + 1, 7).is_err());
        symlink(&config, root.join("symlink")).unwrap();
        assert!(private_file(&root.join("symlink"), uid, 7).is_err());
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(private_file(&config, uid, 7).is_err());
    }

    #[tokio::test]
    async fn lab_transport_binds_manifest_key_and_real_package_bytes() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        netcatty_transport::init_tls_crypto_provider();
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let std::net::SocketAddr::V4(address) = listener.local_addr().unwrap() else {
            unreachable!()
        };
        let data = b"fixture!"; // never execute test payload
        let arch = std::env::consts::ARCH;
        let cpu = if arch == "aarch64" { "arm64" } else { "x64" };
        let name = format!("Netcatty-2.0.1-mac-{cpu}.zip");
        let url = format!("https://github.com/binaricat/Netcatty/releases/download/v2.0.1/{name}");
        let hash = format!("{:x}", Sha256::digest(data));
        let manifest =
            serde_json::json!({"schema":1,"product":"com.netcatty.app","channel":"stable",
            "version":"2.0.1","tag":"v2.0.1","assets":[{"os":"macos","arch":arch,
            "name":name,"url":url,"size":data.len(),"sha256":hash}]})
            .to_string()
            .into_bytes();
        let (public, signature) = release::fixture::ephemeral_fixture_signature(&manifest);
        let mut bad_signature = signature.clone();
        bad_signature[0] ^= 1;
        let announcement = br#"{"tag_name":"v2.0.1"}"#.to_vec();
        let server = tokio::spawn(async move {
            for (route, body) in [
                ("release", announcement.clone()),
                ("manifest", manifest.clone()),
                ("signature", signature),
                ("package", b"corrupt!".to_vec()),
                ("package", data.to_vec()),
                ("release", announcement),
                ("manifest", manifest),
                ("signature", bad_signature),
            ] {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = tokio::io::BufReader::new(socket);
                let mut line = String::new();
                socket.read_line(&mut line).await.unwrap();
                assert_eq!(line, format!("GET /{route} HTTP/1.1\r\n"));
                while line != "\r\n" {
                    line.clear();
                    assert_ne!(socket.read_line(&mut line).await.unwrap(), 0);
                }
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        let lab = Lab {
            address,
            public,
            candidate: Mutex::new(None),
        };
        let checked = announcement_with(&lab, "2.0.0").await.unwrap();
        let asset = release::select_update_asset(&checked, "macos", arch).unwrap();
        let stage = tempfile::tempdir().unwrap();
        let dest = stage.path().join("candidate.zip");
        let fetch = |link: String| {
            download_with(
                &lab,
                link,
                dest.clone(),
                asset.size,
                Some(asset.sha256.clone()),
                Arc::new(AtomicU8::new(0)),
            )
        };
        assert!(fetch("https://example.invalid/a".into()).await.is_err());
        assert!(fetch(asset.url.clone()).await.is_err());
        assert!(!dest.exists());
        assert!(fetch(asset.url.clone()).await.is_ok());
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        let rejected = announcement_with(&lab, "2.0.0").await.unwrap();
        assert!(release::select_update_asset(&rejected, "macos", arch).is_none());
        assert!(fetch(asset.url.clone()).await.is_err());
        server.await.unwrap();
    }

    #[test]
    fn private_lab_key_and_token_require_exact_hex() {
        assert_eq!(raw_hex(&"a1".repeat(32)).unwrap(), [0xa1; 32]);
        for value in ["", "xx", &"a1".repeat(33), &"é".repeat(32)] {
            assert!(raw_hex(value).is_err());
        }
    }
}
