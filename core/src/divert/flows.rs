//! Maps a live flow back to the process that owns it.
//!
//! Windows does not expose the owning PID on a captured packet, so the engine
//! keeps a table of local sockets. On Windows the table comes from the
//! `GetExtendedTcpTable` / `GetExtendedUdpTable` calls in `iphlpapi`, which are
//! in-process, locale independent and fast; `netstat -ano` is only used as a
//! fallback when those calls fail.
//!
//! Lookups happen on the packet path and are therefore pure in-memory
//! operations. The expensive refresh runs on a background thread, which builds
//! a new table without holding the lock and then swaps it in, so packet capture
//! is never blocked by a table rebuild.
use std::{
    collections::HashMap,
    net::IpAddr,
    time::{Duration, Instant},
};

const MAX_AGE: Duration = Duration::from_secs(1);
const ON_DEMAND_INTERVAL: Duration = Duration::from_millis(250);
/// Minimum spacing between synchronous refreshes triggered by an unknown flow.
/// The socket table is queried in-process, so a refresh costs well under a
/// millisecond; this limit only prevents a miss storm from hammering it.
const IMMEDIATE_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TcpKey {
    pub local: IpAddr,
    pub local_port: u16,
    pub remote: IpAddr,
    pub remote_port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UdpKey {
    pub local: IpAddr,
    pub local_port: u16,
}

pub struct FlowTable {
    tcp: HashMap<TcpKey, u32>,
    udp: HashMap<UdpKey, u32>,
    /// UDP sockets bound to a wildcard address still need to be matched by port.
    udp_by_port: HashMap<u16, u32>,
    last_refresh: Instant,
    /// Lookups that found nothing since the last refresh; drives on-demand
    /// refresh for newly opened connections.
    misses: u64,
}

impl FlowTable {
    pub fn new() -> Self {
        Self {
            tcp: HashMap::new(),
            udp: HashMap::new(),
            udp_by_port: HashMap::new(),
            // In the past, so the first `needs_refresh` is always true.
            last_refresh: Instant::now() - MAX_AGE,
            misses: 0,
        }
    }

    /// Resolve the owning PID from the cached table. Never performs I/O.
    pub fn resolve(
        &mut self,
        protocol: u8,
        local: IpAddr,
        local_port: u16,
        remote: IpAddr,
        remote_port: u16,
    ) -> Option<u32> {
        let found = self.lookup(protocol, local, local_port, remote, remote_port);
        if found.is_none() {
            self.misses = self.misses.saturating_add(1);
        }
        found
    }

    /// True when the table should be rebuilt: it is stale, or a flow was not
    /// found and the on-demand interval has elapsed.
    pub fn needs_refresh(&self) -> bool {
        let age = self.last_refresh.elapsed();
        age >= MAX_AGE || (self.misses > 0 && age >= ON_DEMAND_INTERVAL)
    }

    /// True when a synchronous refresh is allowed right now.
    ///
    /// A connection appears in the socket table the moment it is created, so
    /// refreshing on the first unknown packet attributes it correctly instead
    /// of letting the whole short connection through unshaped.
    pub fn may_refresh_now(&self) -> bool {
        self.last_refresh.elapsed() >= IMMEDIATE_INTERVAL
    }

    /// Build a table from a fresh snapshot without touching `self`, so the
    /// caller can swap it in while holding the lock for a short time. Call this
    /// from a background thread: it queries the OS and must never run on the
    /// packet path.
    pub fn capture() -> Result<Self, String> {
        let (tcp, udp) = capture_tables()?;
        let mut udp_by_port = HashMap::with_capacity(udp.len());
        for key in udp.keys() {
            udp_by_port.insert(key.local_port, udp[key]);
        }
        Ok(Self {
            tcp,
            udp,
            udp_by_port,
            last_refresh: Instant::now(),
            misses: 0,
        })
    }

    fn lookup(
        &self,
        protocol: u8,
        local: IpAddr,
        local_port: u16,
        remote: IpAddr,
        remote_port: u16,
    ) -> Option<u32> {
        match protocol {
            6 => self
                .tcp
                .get(&TcpKey {
                    local,
                    local_port,
                    remote,
                    remote_port,
                })
                .copied(),
            17 => self
                .udp
                .get(&UdpKey { local, local_port })
                .copied()
                .or_else(|| self.udp_by_port.get(&local_port).copied()),
            _ => None,
        }
    }
}

type Tables = (HashMap<TcpKey, u32>, HashMap<UdpKey, u32>);

#[cfg(windows)]
fn capture_tables() -> Result<Tables, String> {
    match sys::tables() {
        Ok(tables) => Ok(tables),
        Err(error) => {
            // The API is normally available to any user, but a hardened or
            // unusual system may refuse it; the text output is a safety net.
            eprintln!("netcontrol: socket table query failed ({error}); using netstat");
            Ok(parse(&run_netstat()?))
        }
    }
}

#[cfg(not(windows))]
fn capture_tables() -> Result<Tables, String> {
    Err("process attribution is only implemented on Windows".into())
}

/// `iphlpapi` bindings and table decoding.
///
/// The structures are decoded from raw bytes with explicit offsets instead of
/// mirrored `#[repr(C)]` structs: the rows are variable-length lists inside one
/// buffer, and byte offsets keep the parsing testable without unsafe casts.
#[cfg(windows)]
mod sys {
    use super::{Tables, TcpKey, UdpKey};
    use std::{
        collections::HashMap,
        ffi::c_void,
        net::{IpAddr, Ipv4Addr, Ipv6Addr},
    };

    pub const AF_INET: u32 = 2;
    pub const AF_INET6: u32 = 23;
    const TCP_TABLE_OWNER_PID_ALL: u32 = 5;
    const UDP_TABLE_OWNER_PID: u32 = 1;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const NO_ERROR: u32 = 0;

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetExtendedTcpTable(
            table: *mut c_void,
            size: *mut u32,
            order: i32,
            family: u32,
            class: u32,
            reserved: u32,
        ) -> u32;
        fn GetExtendedUdpTable(
            table: *mut c_void,
            size: *mut u32,
            order: i32,
            family: u32,
            class: u32,
            reserved: u32,
        ) -> u32;
    }

    /// Call one of the table functions twice: once to learn the size and once
    /// to fill a buffer of that size.
    fn query(mut call: impl FnMut(*mut c_void, *mut u32) -> u32) -> Result<Vec<u8>, String> {
        let mut size = 0u32;
        let code = call(std::ptr::null_mut(), &mut size);
        if code != NO_ERROR && code != ERROR_INSUFFICIENT_BUFFER {
            return Err(describe(code));
        }
        let mut buffer = vec![0u8; size.max(4) as usize];
        let code = call(buffer.as_mut_ptr().cast(), &mut size);
        if code != NO_ERROR {
            return Err(describe(code));
        }
        buffer.truncate(size as usize);
        Ok(buffer)
    }

    fn describe(code: u32) -> String {
        format!(
            "socket table error: {}",
            std::io::Error::from_raw_os_error(code as i32)
        )
    }

    pub fn tables() -> Result<Tables, String> {
        let mut tcp = HashMap::new();
        let mut udp = HashMap::new();
        for family in [AF_INET, AF_INET6] {
            let table = query(|table, size| unsafe {
                GetExtendedTcpTable(table, size, 0, family, TCP_TABLE_OWNER_PID_ALL, 0)
            })?;
            let rows = if family == AF_INET {
                parse_tcp_v4(&table)
            } else {
                parse_tcp_v6(&table)
            };
            tcp.extend(rows);
            let table = query(|table, size| unsafe {
                GetExtendedUdpTable(table, size, 0, family, UDP_TABLE_OWNER_PID, 0)
            })?;
            let rows = if family == AF_INET {
                parse_udp_v4(&table)
            } else {
                parse_udp_v6(&table)
            };
            udp.extend(rows);
        }
        Ok((tcp, udp))
    }

    /// Split a table buffer into rows: a native `u32` count followed by
    /// fixed-size rows.
    fn rows(bytes: &[u8], row_size: usize) -> Vec<&[u8]> {
        let Some(header) = bytes.get(..4) else {
            return Vec::new();
        };
        let count = u32::from_ne_bytes([header[0], header[1], header[2], header[3]]) as usize;
        bytes[4..].chunks_exact(row_size).take(count).collect()
    }

    fn u32_at(row: &[u8], offset: usize) -> u32 {
        u32::from_ne_bytes([
            row[offset],
            row[offset + 1],
            row[offset + 2],
            row[offset + 3],
        ])
    }

    /// `dwLocalPort` stores the port in network byte order in its low 16 bits.
    fn port_at(row: &[u8], offset: usize) -> u16 {
        u16::from_be(u32_at(row, offset) as u16)
    }

    fn ipv4_at(row: &[u8], offset: usize) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(
            row[offset],
            row[offset + 1],
            row[offset + 2],
            row[offset + 3],
        ))
    }

    fn ipv6_at(row: &[u8], offset: usize) -> IpAddr {
        let mut octets = [0u8; 16];
        octets.copy_from_slice(&row[offset..offset + 16]);
        IpAddr::V6(Ipv6Addr::from(octets))
    }

    /// `MIB_TCPROW_OWNER_PID`: state, local address, local port, remote
    /// address, remote port, owning PID (24 bytes).
    pub fn parse_tcp_v4(bytes: &[u8]) -> Vec<(TcpKey, u32)> {
        rows(bytes, 24)
            .into_iter()
            .filter_map(|row| {
                let key = TcpKey {
                    local: ipv4_at(row, 4),
                    local_port: port_at(row, 8),
                    remote: ipv4_at(row, 12),
                    remote_port: port_at(row, 16),
                };
                // Listening sockets have a zero remote port and no peer.
                (key.remote_port != 0).then(|| (key, u32_at(row, 20)))
            })
            .collect()
    }

    /// `MIB_TCP6ROW_OWNER_PID`: local address, local scope, local port, remote
    /// address, remote scope, remote port, state, owning PID (56 bytes).
    pub fn parse_tcp_v6(bytes: &[u8]) -> Vec<(TcpKey, u32)> {
        rows(bytes, 56)
            .into_iter()
            .filter_map(|row| {
                let key = TcpKey {
                    local: ipv6_at(row, 0),
                    local_port: port_at(row, 20),
                    remote: ipv6_at(row, 24),
                    remote_port: port_at(row, 44),
                };
                (key.remote_port != 0).then(|| (key, u32_at(row, 52)))
            })
            .collect()
    }

    /// `MIB_UDPROW_OWNER_PID`: local address, local port, owning PID (12).
    pub fn parse_udp_v4(bytes: &[u8]) -> Vec<(UdpKey, u32)> {
        rows(bytes, 12)
            .into_iter()
            .map(|row| {
                (
                    UdpKey {
                        local: ipv4_at(row, 0),
                        local_port: port_at(row, 4),
                    },
                    u32_at(row, 8),
                )
            })
            .collect()
    }

    /// `MIB_UDP6ROW_OWNER_PID`: local address, scope, local port, PID (28).
    pub fn parse_udp_v6(bytes: &[u8]) -> Vec<(UdpKey, u32)> {
        rows(bytes, 28)
            .into_iter()
            .map(|row| {
                (
                    UdpKey {
                        local: ipv6_at(row, 0),
                        local_port: port_at(row, 20),
                    },
                    u32_at(row, 24),
                )
            })
            .collect()
    }
}

#[cfg(windows)]
fn run_netstat() -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("netstat")
        .arg("-ano")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("netstat failed: {error}"))?;
    if !output.status.success() {
        return Err("netstat could not list connections".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parse `netstat -ano`. State names are localised and therefore ignored.
pub fn parse(text: &str) -> (HashMap<TcpKey, u32>, HashMap<UdpKey, u32>) {
    let mut tcp = HashMap::new();
    let mut udp = HashMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 4 {
            continue;
        }
        if fields[0].eq_ignore_ascii_case("TCP") {
            if fields.len() < 5 {
                continue;
            }
            let (Some((local, local_port)), Some((remote, remote_port))) =
                (endpoint(fields[1]), endpoint(fields[2]))
            else {
                continue;
            };
            // Listening sockets have a zero remote port and no owning peer.
            if remote_port == 0 {
                continue;
            }
            if let Ok(pid) = fields[4].parse::<u32>() {
                tcp.insert(
                    TcpKey {
                        local,
                        local_port,
                        remote,
                        remote_port,
                    },
                    pid,
                );
            }
        } else if fields[0].eq_ignore_ascii_case("UDP") {
            if fields.len() < 4 {
                continue;
            }
            let Some((local, local_port)) = endpoint(fields[1]) else {
                continue;
            };
            if let Ok(pid) = fields[3].parse::<u32>() {
                udp.insert(UdpKey { local, local_port }, pid);
            }
        }
    }
    (tcp, udp)
}

/// Parse `1.2.3.4:80`, `[::1]:80` or `*:*`.
fn endpoint(value: &str) -> Option<(IpAddr, u16)> {
    if let Some(rest) = value.strip_prefix('[') {
        let close = rest.find(']')?;
        let address: IpAddr = rest[..close].parse().ok()?;
        let port = rest[close + 1..].strip_prefix(':')?.parse().ok()?;
        return Some((address, port));
    }
    let colon = value.rfind(':')?;
    let address: IpAddr = value[..colon].parse().ok()?;
    let port = value[colon + 1..].parse().ok()?;
    Some((address, port))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    192.168.1.5:52000      93.184.216.34:443      ESTABLISHED     4242
  TCP    192.168.1.5:52001      93.184.216.34:443      УСТАНОВЛЕНО     4242
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       900
  TCP    [::1]:53000            [::1]:1080             ESTABLISHED     777
  UDP    0.0.0.0:5353           *:*                                    1500
  UDP    192.168.1.5:5004       13.107.1.1:3478                         3100
"#;

    fn table() -> FlowTable {
        let (tcp, udp) = parse(SAMPLE);
        let mut udp_by_port = HashMap::new();
        for key in udp.keys() {
            udp_by_port.insert(key.local_port, udp[key]);
        }
        FlowTable {
            tcp,
            udp,
            udp_by_port,
            last_refresh: Instant::now(),
            misses: 0,
        }
    }

    #[test]
    fn parses_tcp_and_udp_rows() {
        let (tcp, udp) = parse(SAMPLE);
        let key = TcpKey {
            local: "192.168.1.5".parse().unwrap(),
            local_port: 52000,
            remote: "93.184.216.34".parse().unwrap(),
            remote_port: 443,
        };
        assert_eq!(tcp.get(&key), Some(&4242));
        assert_eq!(udp.len(), 2);
        assert_eq!(
            udp.get(&UdpKey {
                local: "0.0.0.0".parse().unwrap(),
                local_port: 5353
            }),
            Some(&1500)
        );
    }

    #[test]
    fn ignores_listening_sockets_and_headers() {
        let (tcp, _) = parse(SAMPLE);
        assert!(tcp.values().all(|pid| *pid != 900));
        assert_eq!(tcp.len(), 3);
    }

    #[test]
    fn parses_ipv6_endpoints() {
        assert_eq!(
            endpoint("[::1]:53000"),
            Some(("::1".parse().unwrap(), 53000))
        );
        assert_eq!(endpoint("*:*"), None);
        assert_eq!(endpoint("0.0.0.0:0"), Some(("0.0.0.0".parse().unwrap(), 0)));
    }

    #[test]
    fn resolves_tcp_and_udp_flows() {
        let mut table = table();
        assert_eq!(
            table.resolve(
                6,
                "192.168.1.5".parse().unwrap(),
                52000,
                "93.184.216.34".parse().unwrap(),
                443
            ),
            Some(4242)
        );
        assert_eq!(
            table.resolve(
                17,
                "192.168.1.5".parse().unwrap(),
                5004,
                "13.107.1.1".parse().unwrap(),
                3478
            ),
            Some(3100)
        );
    }

    #[test]
    fn lookup_falls_back_to_the_udp_port() {
        let mut table = table();
        // The wildcard-bound mDNS socket still resolves by port.
        assert_eq!(
            table.resolve(
                17,
                "192.168.1.5".parse().unwrap(),
                5353,
                "224.0.0.251".parse().unwrap(),
                5353
            ),
            Some(1500)
        );
    }

    #[test]
    fn unknown_flows_are_counted_and_never_block() {
        let mut table = table();
        assert_eq!(
            table.resolve(
                6,
                "10.0.0.1".parse().unwrap(),
                1111,
                "10.0.0.2".parse().unwrap(),
                2222
            ),
            None
        );
        assert_eq!(table.misses, 1);
        assert!(table.needs_refresh() || table.last_refresh.elapsed() < ON_DEMAND_INTERVAL);
    }

    #[test]
    fn a_fresh_table_does_not_ask_for_a_refresh() {
        let table = table();
        assert!(!table.needs_refresh());
    }

    /// Build a table buffer the way `iphlpapi` lays it out.
    fn buffer(row_size: usize, rows: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = (rows.len() as u32).to_ne_bytes().to_vec();
        for row in rows {
            assert_eq!(row.len(), row_size);
            bytes.extend_from_slice(row);
        }
        bytes
    }

    fn tcp_row_v4(
        local: [u8; 4],
        local_port: u16,
        remote: [u8; 4],
        remote_port: u16,
        pid: u32,
    ) -> Vec<u8> {
        let mut row = Vec::new();
        row.extend_from_slice(&5u32.to_ne_bytes()); // state: ESTABLISHED
        row.extend_from_slice(&local);
        row.extend_from_slice(&u32::from(local_port.to_be()).to_ne_bytes());
        row.extend_from_slice(&remote);
        row.extend_from_slice(&u32::from(remote_port.to_be()).to_ne_bytes());
        row.extend_from_slice(&pid.to_ne_bytes());
        row
    }

    #[test]
    fn decodes_the_tcp_table_layout() {
        let bytes = buffer(
            24,
            &[
                tcp_row_v4([192, 168, 1, 5], 52000, [93, 184, 216, 34], 443, 4242),
                tcp_row_v4([0, 0, 0, 0], 135, [0, 0, 0, 0], 0, 900),
            ],
        );
        let parsed = sys::parse_tcp_v4(&bytes);
        assert_eq!(parsed.len(), 1, "listening sockets must be skipped");
        assert_eq!(
            parsed[0].0,
            TcpKey {
                local: "192.168.1.5".parse().unwrap(),
                local_port: 52000,
                remote: "93.184.216.34".parse().unwrap(),
                remote_port: 443,
            }
        );
        assert_eq!(parsed[0].1, 4242);
    }

    #[test]
    fn decodes_the_udp_table_layout() {
        let mut row = Vec::new();
        row.extend_from_slice(&[0, 0, 0, 0]);
        row.extend_from_slice(&u32::from(5353u16.to_be()).to_ne_bytes());
        row.extend_from_slice(&1500u32.to_ne_bytes());
        let parsed = sys::parse_udp_v4(&buffer(12, &[row]));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].1, 1500);
        assert_eq!(parsed[0].0.local_port, 5353);
    }

    #[test]
    fn decodes_the_ipv6_table_layout() {
        let mut row = Vec::new();
        let mut local = [0u8; 16];
        local[15] = 1; // ::1
        row.extend_from_slice(&local);
        row.extend_from_slice(&0u32.to_ne_bytes()); // scope
        row.extend_from_slice(&u32::from(53000u16.to_be()).to_ne_bytes());
        let mut remote = [0u8; 16];
        remote[0] = 0xfe;
        remote[1] = 0x80;
        row.extend_from_slice(&remote);
        row.extend_from_slice(&0u32.to_ne_bytes()); // scope
        row.extend_from_slice(&u32::from(443u16.to_be()).to_ne_bytes());
        row.extend_from_slice(&5u32.to_ne_bytes()); // state
        row.extend_from_slice(&777u32.to_ne_bytes());
        let parsed = sys::parse_tcp_v6(&buffer(56, &[row]));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].0.local, "::1".parse::<IpAddr>().unwrap());
        assert_eq!(parsed[0].0.local_port, 53000);
        assert_eq!(parsed[0].0.remote_port, 443);
        assert_eq!(parsed[0].1, 777);
    }

    #[test]
    fn malformed_tables_do_not_panic() {
        assert!(sys::parse_tcp_v4(&[]).is_empty());
        assert!(sys::parse_tcp_v4(&[1, 0, 0, 0, 0]).is_empty());
        // The count claims more rows than the buffer holds.
        assert!(sys::parse_udp_v4(&[9, 0, 0, 0]).is_empty());
    }

    #[test]
    fn the_live_socket_table_can_be_read() {
        // Works without administrator rights; catches layout regressions that
        // synthetic buffers cannot (for example a changed row size).
        let table = FlowTable::capture().expect("capture the live socket table");
        assert!(
            !table.udp_by_port.is_empty(),
            "a running system always has bound UDP sockets"
        );
    }

    #[test]
    fn attributes_a_real_tcp_connection_to_this_process() {
        use std::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = listener.local_addr().unwrap();
        let client = TcpStream::connect(server).unwrap();
        let _accepted = listener.accept().unwrap();
        let local = client.local_addr().unwrap();

        let mut table = FlowTable::capture().expect("capture the live socket table");
        assert_eq!(
            table.resolve(6, local.ip(), local.port(), server.ip(), server.port()),
            Some(std::process::id()),
            "a live TCP connection must resolve to its owner"
        );
    }

    #[test]
    fn attributes_a_real_udp_socket_to_this_process() {
        use std::net::UdpSocket;
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        let local = socket.local_addr().unwrap();

        let mut table = FlowTable::capture().expect("capture the live socket table");
        assert_eq!(
            table.resolve(
                17,
                "192.0.2.1".parse().unwrap(),
                local.port(),
                "198.51.100.1".parse().unwrap(),
                3478
            ),
            Some(std::process::id()),
            "UDP sockets are matched by port because they are bound to a wildcard"
        );
    }
}
