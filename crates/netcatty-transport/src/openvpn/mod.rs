//! An IP-only OpenVPN device. No OS interface, route changes, local listener or
//! fallback resolver. Only sockets opened on this Net enter the tunnel.
mod dns;
mod stream;

use crate::types::{ProxyConfig, TransportError};
use openvpn_rust_bindings::{
    CoreEvent, Credentials, Engine, EngineConfig, EngineEvents, SignRequest, TunSettings,
};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io,
    net::SocketAddr,
    path::Path,
    sync::{Arc, LazyLock, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    sync::{mpsc, oneshot, OnceCell},
    time::timeout,
};
use tokio_smoltcp::{
    smoltcp::{
        iface::Config,
        phy::{DeviceCapabilities, Medium},
        wire::{HardwareAddress, IpCidr},
    },
    Net, NetConfig,
};
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, Zeroizing};

type Result<T> = std::result::Result<T, TransportError>;
fn failure(reason: &str) -> TransportError {
    TransportError::Connect(format!("OpenVPN: {reason}"))
}

struct Events {
    engine: OnceLock<Weak<Engine>>,
    ready: Mutex<Option<oneshot::Sender<Result<TunSettings>>>>,
    packets: mpsc::Sender<io::Result<Vec<u8>>>,
    closed: CancellationToken,
}

impl Events {
    fn finish(&self, error: TransportError) {
        if let Some(tx) = self.ready.lock().take() {
            let _ = tx.send(Err(error));
        }
        self.closed.cancel();
    }
}

impl EngineEvents for Events {
    fn event(&self, event: CoreEvent) {
        // Core info and log lines can contain credentials and server-supplied text.
        if event.name == "AUTH_FAILED" {
            self.finish(TransportError::Auth("OpenVPN credentials rejected".into()));
        } else if event.fatal {
            self.finish(failure("session failed; check the server and certificates"));
        }
    }
    fn log(&self, _: &str) {}
    fn sign(&self, _: SignRequest) -> std::result::Result<String, String> {
        Err("External PKI is unsupported".into())
    }
    fn tun_up(&self, settings: std::result::Result<TunSettings, String>) {
        if let Some(tx) = self.ready.lock().take() {
            let result = settings.map_err(|_| failure("invalid tunnel settings"));
            // Core ignores stop() until its reactor starts. If cancellation
            // raced startup, repeat the asynchronous stop once it is ready.
            if tx.send(result).is_err() {
                if let Some(core) = self.engine.get().and_then(Weak::upgrade) {
                    core.stop();
                }
            }
        }
    }
    fn packet(&self, packet: &[u8]) -> bool {
        self.packets.try_send(Ok(packet.to_vec())).is_ok()
    }
    fn tun_down(&self) {
        self.finish(failure("tunnel closed"));
    }
}

// Stop Core on cancellation during setup as well as after the final socket.
// The blocking connect thread owns a separate Arc until it has unwound.
struct Session(Arc<Engine>);
impl Drop for Session {
    fn drop(&mut self) {
        self.0.stop();
    }
}

struct Tunnel {
    net: Net,
    dns: Vec<SocketAddr>,
    closed: CancellationToken,
    _session: Session,
}

impl Tunnel {
    async fn start(profile: String, proxy: &ProxyConfig, budget: Duration) -> Result<Self> {
        let (ready, settings) = oneshot::channel();
        let (packets, rx) = mpsc::channel(512);
        let closed = CancellationToken::new();
        let events = Arc::new(Events {
            engine: OnceLock::new(),
            ready: Mutex::new(Some(ready)),
            packets,
            closed: closed.clone(),
        });
        let core = Arc::new(
            Engine::new(events.clone()).map_err(|_| failure("cannot initialize OpenVPN Core"))?,
        );
        let _ = events.engine.set(Arc::downgrade(&core));
        let mut config = EngineConfig {
            profile,
            gui_version: format!("Netcatty {}", env!("CARGO_PKG_VERSION")),
            conn_timeout_secs: budget.as_secs().clamp(1, 3600) as i32,
            ..Default::default()
        };
        let evaluated = core.eval(&config);
        config.profile.zeroize();
        let evaluated = evaluated.map_err(|_| failure("invalid profile; use a self-contained .ovpn file with inline certificates and keys"))?;
        if evaluated.external_pki || evaluated.static_challenge.is_some() {
            return Err(failure(
                "external PKI and interactive challenges are unsupported",
            ));
        }
        if !evaluated.autologin {
            let username = proxy
                .username
                .clone()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| TransportError::Auth("OpenVPN username required".into()))?;
            core.provide_credentials(&Credentials {
                username,
                password: proxy.password.clone().unwrap_or_default().into(),
                ..Default::default()
            })
            .map_err(|_| failure("invalid credentials"))?;
        }
        let session = Session(core.clone());
        std::thread::Builder::new()
            .name("netcatty-openvpn".into())
            .spawn(move || {
                if events
                    .ready
                    .lock()
                    .as_ref()
                    .is_some_and(oneshot::Sender::is_closed)
                {
                    return;
                }
                let _ = core.connect();
                events.finish(failure("connection ended before the tunnel was ready"));
            })
            .map_err(|_| failure("cannot start connection worker"))?;
        let settings = settings.await.map_err(|_| failure("worker stopped"))??;
        let (ip, prefix) = settings
            .addr4
            .filter(|_| !settings.block4)
            .ok_or_else(|| failure("server did not assign a usable IPv4 address"))?;
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = settings.mtu.unwrap_or(1500).clamp(576, 65535) as usize;
        let device = stream::Device {
            rx,
            caps,
            core: session.0.clone(),
        };
        let mut config = Config::new(HardwareAddress::Ip);
        config.random_seed = uuid::Uuid::new_v4().as_u128() as u64;
        // A point-to-point IP device needs no ARP or physical gateway.
        let route = settings.gw4.unwrap_or(ip);
        let mut stack = NetConfig::new(config, IpCidr::new(ip.into(), prefix), vec![route.into()]);
        // The default 8 KiB receive window throttles SFTP over high-latency links.
        stack.buffer_size.tcp_rx_size = 256 * 1024;
        stack.buffer_size.tcp_tx_size = 256 * 1024;
        let net = Net::new(device, stack);
        Ok(Self {
            net,
            dns: settings.dns,
            closed,
            _session: session,
        })
    }
}

// Concurrent SSH, SFTP and desktop dials share a handshake. Keep reactors
// scoped to their Tokio runtime and never reuse a dead session or changed file.
type Slot = OnceCell<Tunnel>;
type Key = (tokio::runtime::Id, [u8; 32]);
static POOL: LazyLock<Mutex<HashMap<Key, Weak<Slot>>>> = LazyLock::new(Default::default);

fn slot(key: Key) -> Arc<Slot> {
    let mut pool = POOL.lock();
    pool.retain(|_, weak| {
        weak.upgrade()
            .is_some_and(|s| s.get().is_none_or(|t| !t.closed.is_cancelled()))
    });
    if let Some(existing) = pool.get(&key).and_then(Weak::upgrade) {
        return existing;
    }
    let fresh = Arc::new(Slot::new());
    pool.insert(key, Arc::downgrade(&fresh));
    fresh
}

async fn read_profile(path: &Path) -> Result<Zeroizing<String>> {
    const LIMIT: u64 = 1024 * 1024;
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ovpn"))
    {
        return Err(failure("select a local .ovpn file"));
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| failure("cannot open the local .ovpn file"))?;
    let mut profile = Zeroizing::new(String::new());
    file.take(LIMIT + 1)
        .read_to_string(&mut profile)
        .await
        .map_err(|_| failure("cannot read the local .ovpn file"))?;
    if profile.len() > LIMIT as usize || profile.contains('\0') {
        return Err(failure("invalid or oversized .ovpn file"));
    }
    Ok(profile)
}

pub(crate) async fn connect(
    proxy: &ProxyConfig,
    host: &str,
    port: u16,
    budget: Duration,
) -> Result<stream::Stream> {
    timeout(budget, async {
        let mut profile = read_profile(Path::new(&proxy.host)).await?;
        let hash = Sha256::new()
            .chain_update(crate::ssh::pool::fingerprint_proxy(Some(proxy)))
            .chain_update(profile.as_bytes())
            .finalize();
        let owner = slot((tokio::runtime::Handle::current().id(), hash.into()));
        let tunnel = owner
            .get_or_try_init(|| Tunnel::start(std::mem::take(&mut *profile), proxy, budget))
            .await?;
        let socket = tokio::select! {
            biased;
            _ = tunnel.closed.cancelled() => return Err(failure("tunnel disconnected")),
            result = async {
                let ip = dns::resolve(&tunnel.net, &tunnel.dns, host).await?;
                tunnel.net.tcp_connect(SocketAddr::new(ip.into(), port))
                    .await.map_err(|_| failure("destination TCP connection failed"))
            } => result?,
        };
        Ok(stream::Stream::new(socket, owner))
    })
    .await
    .map_err(|_| TransportError::Timeout("OpenVPN connection timed out".into()))?
}

#[cfg(test)]
mod tests;
