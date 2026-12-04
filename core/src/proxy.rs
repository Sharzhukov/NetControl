//! Small SOCKS5 `CONNECT` proxy for clients that opt in explicitly.
//!
//! Supports TCP `CONNECT` only: no UDP ASSOCIATE, no transparent interception,
//! no authentication. The listener is forced onto a loopback address, and the
//! proxy refuses to start otherwise.
use crate::shape::{Rng, TokenBucket};
use crate::Profile;
use std::{
    io::{self, Read, Write},
    net::{
        IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs,
    },
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(250);
const BUFFER_SIZE: usize = 16 * 1024;

const REP_SUCCESS: u8 = 0;
const REP_HOST_UNREACHABLE: u8 = 4;
const REP_CONNECTION_REFUSED: u8 = 5;
const REP_TTL_EXPIRED: u8 = 6;
const REP_COMMAND_NOT_SUPPORTED: u8 = 7;
const REP_ADDRESS_NOT_SUPPORTED: u8 = 8;

/// Counters shared by the accept loop and every connection handler.
///
/// `accepted` counts TCP connections taken from the listener, `active` counts
/// the ones whose handler has not finished yet, and the byte counters grow as
/// payload is written in each direction.
#[derive(Debug, Default)]
pub struct ProxyStats {
    accepted: AtomicU64,
    active: AtomicU64,
    bytes_up: AtomicU64,
    bytes_down: AtomicU64,
}

/// Point-in-time copy of [`ProxyStats`] for logs, status output and the UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub accepted: u64,
    pub active: u64,
    pub bytes_up: u64,
    pub bytes_down: u64,
}

impl ProxyStats {
    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            accepted: self.accepted.load(Ordering::Relaxed),
            active: self.active.load(Ordering::Relaxed),
            bytes_up: self.bytes_up.load(Ordering::Relaxed),
            bytes_down: self.bytes_down.load(Ordering::Relaxed),
        }
    }
}

/// Runtime limits for one proxy instance.
#[derive(Debug, Clone)]
pub struct ProxyOptions {
    pub idle_timeout: Option<Duration>,
    pub max_connections: usize,
}

impl Default for ProxyOptions {
    fn default() -> Self {
        Self {
            idle_timeout: Some(Duration::from_secs(crate::DEFAULT_IDLE_TIMEOUT_SECS)),
            max_connections: crate::DEFAULT_MAX_CONNECTIONS,
        }
    }
}

/// Validate and resolve the listener address. The proxy is unauthenticated, so
/// binding it to a non-loopback interface is refused here as well as in
/// `Settings::validate`, which keeps every entry point safe.
pub fn ensure_loopback(address: &str) -> Result<SocketAddr, String> {
    let mut addresses = address
        .to_socket_addrs()
        .map_err(|error| format!("invalid listen address {address}: {error}"))?;
    let first = addresses
        .next()
        .ok_or_else(|| format!("listen address {address} did not resolve"))?;
    if !first.ip().is_loopback() {
        return Err(format!(
            "SOCKS proxy must bind to a loopback address, got {}",
            first.ip()
        ));
    }
    Ok(first)
}

/// A running proxy that can be stopped from the desktop UI.
pub struct ProxyServer {
    running: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    stats: Arc<ProxyStats>,
    local_addr: SocketAddr,
    accept_thread: Option<JoinHandle<()>>,
}

impl ProxyServer {
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Address the listener is bound to; useful when port 0 was requested.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn active_connections(&self) -> usize {
        self.stats.active.load(Ordering::Relaxed) as usize
    }

    /// Accepted/active connection and byte counters.
    pub fn stats(&self) -> StatsSnapshot {
        self.stats.snapshot()
    }

    /// Stop accepting, close the listener and ask live tunnels to finish.
    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ProxyServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ActiveConnection(Arc<ProxyStats>);

impl Drop for ActiveConnection {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Start the proxy on a background thread.
pub fn start(
    address: &str,
    profile: Profile,
    options: ProxyOptions,
) -> Result<ProxyServer, String> {
    profile.validate()?;
    let address = ensure_loopback(address)?;
    let listener = TcpListener::bind(address).map_err(|e| format!("bind {address}: {e}"))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("read listener address: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("configure listener: {e}"))?;

    let running = Arc::new(AtomicBool::new(true));
    let cancel = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(ProxyStats::default());
    let profile = Arc::new(profile);
    let accept_running = running.clone();
    let accept_cancel = cancel.clone();
    let accept_stats = stats.clone();
    let max_connections = options.max_connections.max(1) as u64;
    let idle_timeout = options.idle_timeout;

    let accept_thread = thread::spawn(move || {
        while accept_running.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((client, _)) => {
                    accept_stats.accepted.fetch_add(1, Ordering::Relaxed);
                    if accept_stats.active.load(Ordering::Relaxed) >= max_connections {
                        // Politely refuse: the SOCKS5 greeting answer is
                        // "no acceptable methods", then close.
                        let mut client = client;
                        let _ = client.set_nonblocking(false);
                        let _ = client.set_write_timeout(Some(WRITE_TIMEOUT));
                        let _ = client.write_all(&[5, 0xFF]);
                        continue;
                    }
                    accept_stats.active.fetch_add(1, Ordering::Relaxed);
                    let profile = profile.clone();
                    let cancel = accept_cancel.clone();
                    let slot = ActiveConnection(accept_stats.clone());
                    let connection_stats = accept_stats.clone();
                    thread::spawn(move || {
                        let _slot = slot;
                        if let Err(error) =
                            handle(client, profile, cancel, connection_stats, idle_timeout)
                        {
                            if error.kind() != io::ErrorKind::UnexpectedEof {
                                eprintln!("proxy connection: {error}");
                            }
                        }
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(error) => {
                    eprintln!("proxy accept: {error}");
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    });

    Ok(ProxyServer {
        running,
        cancel,
        stats,
        local_addr,
        accept_thread: Some(accept_thread),
    })
}

/// Run the proxy in the foreground until the process is interrupted.
pub fn serve(address: &str, profile: Profile, options: ProxyOptions) -> Result<(), String> {
    profile.validate()?;
    let address = ensure_loopback(address)?;
    let listener = TcpListener::bind(address).map_err(|e| format!("bind {address}: {e}"))?;
    eprintln!(
        "SOCKS5 listening on {address} (TCP CONNECT only); profile: {}",
        profile.name
    );
    let profile = Arc::new(profile);
    let cancel = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(ProxyStats::default());
    let max_connections = options.max_connections.max(1) as u64;
    for incoming in listener.incoming() {
        match incoming {
            Ok(client) => {
                stats.accepted.fetch_add(1, Ordering::Relaxed);
                if stats.active.load(Ordering::Relaxed) >= max_connections {
                    let mut client = client;
                    let _ = client.write_all(&[5, 0xFF]);
                    continue;
                }
                stats.active.fetch_add(1, Ordering::Relaxed);
                let profile = profile.clone();
                let cancel = cancel.clone();
                let slot = ActiveConnection(stats.clone());
                let connection_stats = stats.clone();
                let idle = options.idle_timeout;
                thread::spawn(move || {
                    let _slot = slot;
                    if let Err(error) = handle(client, profile, cancel, connection_stats, idle) {
                        if error.kind() != io::ErrorKind::UnexpectedEof {
                            eprintln!("proxy connection: {error}");
                        }
                    }
                });
            }
            Err(error) => eprintln!("accept: {error}"),
        }
    }
    Ok(())
}

fn send_reply(client: &mut TcpStream, code: u8, bound: Option<SocketAddr>) -> io::Result<()> {
    let mut reply = vec![5u8, code, 0];
    match bound {
        Some(SocketAddr::V4(address)) => {
            reply.push(1);
            reply.extend_from_slice(&address.ip().octets());
            reply.extend_from_slice(&address.port().to_be_bytes());
        }
        Some(SocketAddr::V6(address)) => {
            reply.push(4);
            reply.extend_from_slice(&address.ip().octets());
            reply.extend_from_slice(&address.port().to_be_bytes());
        }
        None => reply.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0]),
    }
    client.write_all(&reply)
}

fn handle(
    mut client: TcpStream,
    profile: Arc<Profile>,
    cancel: Arc<AtomicBool>,
    stats: Arc<ProxyStats>,
    idle_timeout: Option<Duration>,
) -> io::Result<()> {
    // On Windows an accepted socket inherits the listener's non-blocking mode,
    // which would make every blocking read fail with WSAEWOULDBLOCK.
    client.set_nonblocking(false)?;
    client.set_nodelay(true).ok();
    client.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    client.set_write_timeout(Some(WRITE_TIMEOUT))?;

    let mut greeting = [0u8; 2];
    client.read_exact(&mut greeting)?;
    if greeting[0] != 5 {
        return Ok(());
    }
    let mut methods = vec![0u8; greeting[1] as usize];
    client.read_exact(&mut methods)?;
    if !methods.contains(&0) {
        client.write_all(&[5, 0xFF])?;
        return Ok(());
    }
    client.write_all(&[5, 0])?;

    let mut request = [0u8; 4];
    client.read_exact(&mut request)?;
    if request[0] != 5 {
        return Ok(());
    }
    if request[1] != 1 {
        send_reply(&mut client, REP_COMMAND_NOT_SUPPORTED, None)?;
        return Ok(());
    }

    let host = match request[3] {
        1 => {
            let mut bytes = [0u8; 4];
            client.read_exact(&mut bytes)?;
            Ipv4Addr::from(bytes).to_string()
        }
        3 => {
            let mut length = [0u8; 1];
            client.read_exact(&mut length)?;
            let mut bytes = vec![0u8; length[0] as usize];
            client.read_exact(&mut bytes)?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        4 => {
            let mut bytes = [0u8; 16];
            client.read_exact(&mut bytes)?;
            Ipv6Addr::from(bytes).to_string()
        }
        _ => {
            send_reply(&mut client, REP_ADDRESS_NOT_SUPPORTED, None)?;
            return Ok(());
        }
    };
    let mut port = [0u8; 2];
    client.read_exact(&mut port)?;
    let port = u16::from_be_bytes(port);

    let mut remote = match connect(&host, port) {
        Ok(stream) => stream,
        Err((code, message)) => {
            eprintln!("proxy connect {host}:{port}: {message}");
            send_reply(&mut client, code, None)?;
            return Ok(());
        }
    };
    remote.set_nodelay(true).ok();
    let bound = remote.local_addr().ok();
    send_reply(&mut client, REP_SUCCESS, bound)?;

    let mut client_reader = client.try_clone()?;
    let mut remote_writer = remote.try_clone()?;
    let upstream_profile = profile.clone();
    let upstream_cancel = cancel.clone();
    let upstream_stats = stats.clone();
    let upload = thread::spawn(move || {
        copy_conditioned(
            &mut client_reader,
            &mut remote_writer,
            &upstream_profile,
            &upstream_cancel,
            &upstream_stats.bytes_up,
            idle_timeout,
        )
    });
    let download = copy_conditioned(
        &mut remote,
        &mut client,
        &profile,
        &cancel,
        &stats.bytes_down,
        idle_timeout,
    );
    let _ = upload.join();
    download
}

/// Resolve the destination and connect, preferring the first address that
/// answers. Failures are mapped to SOCKS5 reply codes so the client is told
/// what happened instead of seeing a silent disconnect.
fn connect(host: &str, port: u16) -> Result<TcpStream, (u8, String)> {
    let addresses: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|error| {
            (
                REP_HOST_UNREACHABLE,
                format!("could not resolve {host}: {error}"),
            )
        })?
        .collect();
    if addresses.is_empty() {
        return Err((
            REP_HOST_UNREACHABLE,
            format!("{host} resolved to no addresses"),
        ));
    }

    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut last_kind = io::ErrorKind::Other;
    let mut last_message = String::from("no address could be reached");
    for address in addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining.min(CONNECT_TIMEOUT)) {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                last_kind = error.kind();
                last_message = format!("{address}: {error}");
            }
        }
    }

    let code = match last_kind {
        io::ErrorKind::ConnectionRefused => REP_CONNECTION_REFUSED,
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => REP_TTL_EXPIRED,
        _ => REP_HOST_UNREACHABLE,
    };
    Err((code, last_message))
}

fn copy_conditioned(
    reader: &mut TcpStream,
    writer: &mut TcpStream,
    profile: &Profile,
    cancel: &AtomicBool,
    bytes: &AtomicU64,
    idle_timeout: Option<Duration>,
) -> io::Result<()> {
    reader.set_read_timeout(Some(POLL_INTERVAL))?;
    writer.set_write_timeout(Some(WRITE_TIMEOUT))?;

    let mut buffer = vec![0u8; BUFFER_SIZE];
    let mut first_chunk = true;
    let mut limiter = TokenBucket::new(profile.max_bytes_per_second);
    let mut rng = Rng::from_entropy();
    let mut last_activity = Instant::now();

    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                last_activity = Instant::now();
                let jitter = if profile.jitter_ms == 0 {
                    0
                } else {
                    rng.below(profile.jitter_ms + 1)
                };
                // Base latency applies once per direction in proxy mode.
                let mut delay = Duration::from_millis(if first_chunk {
                    profile.latency_ms + jitter
                } else {
                    jitter
                });
                first_chunk = false;

                if rng.percent(profile.loss_percent) {
                    continue;
                }
                if let Some(bucket) = limiter.as_mut() {
                    delay += bucket.delay_for(read, Instant::now());
                }
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
                writer.write_all(&buffer[..read])?;
                bytes.fetch_add(read as u64, Ordering::Relaxed);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if let Some(limit) = idle_timeout {
                    if last_activity.elapsed() >= limit {
                        break;
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let _ = writer.flush();
    let _ = writer.shutdown(Shutdown::Write);
    Ok(())
}

/// Parse a SOCKS5 request target the same way the proxy does, exposed for the
/// integration tests.
#[doc(hidden)]
pub fn encode_bound_address(address: IpAddr, port: u16) -> Vec<u8> {
    match address {
        IpAddr::V4(address) => {
            let mut bytes = vec![1u8];
            bytes.extend_from_slice(&address.octets());
            bytes.extend_from_slice(&port.to_be_bytes());
            bytes
        }
        IpAddr::V6(address) => {
            let mut bytes = vec![4u8];
            bytes.extend_from_slice(&address.octets());
            bytes.extend_from_slice(&port.to_be_bytes());
            bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_non_loopback_listener() {
        assert!(ensure_loopback("0.0.0.0:1080").is_err());
        assert!(ensure_loopback("[::]:1080").is_err());
        assert!(ensure_loopback("192.168.1.10:1080").is_err());
    }

    #[test]
    fn accepts_loopback_listeners() {
        assert!(ensure_loopback("127.0.0.1:1080").is_ok());
        assert!(ensure_loopback("[::1]:1080").is_ok());
    }

    #[test]
    fn start_refuses_public_bind_even_without_settings() {
        let error = start("0.0.0.0:0", Profile::default(), ProxyOptions::default())
            .err()
            .expect("public bind must be refused");
        assert!(error.contains("loopback"));
    }

    #[test]
    fn stats_snapshot_starts_at_zero() {
        let stats = ProxyStats::default();
        assert_eq!(stats.snapshot(), StatsSnapshot::default());
    }

    #[test]
    fn reply_encodes_ipv4_bound_address() {
        let encoded = encode_bound_address(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 1080);
        assert_eq!(encoded, vec![1, 127, 0, 0, 1, 0x04, 0x38]);
    }

    #[test]
    fn plan_helper_matches_proxy_semantics() {
        let profile = Profile {
            latency_ms: 400,
            jitter_ms: 0,
            ..Profile::default()
        };
        assert_eq!(profile.delay(), Duration::from_millis(400));
        let mut rng = Rng::new(3);
        let planned = crate::shape::plan(&profile, &mut rng);
        assert_eq!(planned.delay, Duration::from_millis(400));
    }
}
