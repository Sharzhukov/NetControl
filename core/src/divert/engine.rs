//! Windows packet-shaping engine.
//!
//! One WinDivert handle receives every IPv4/IPv6 TCP and UDP packet. Each
//! packet is attributed to a process, matched against the rule set, then
//! forwarded, delayed, duplicated or dropped. Delayed packets wait in a small
//! priority queue serviced by a second thread, so a long delay never blocks
//! packet capture.
use super::{
    flows::FlowTable,
    packet,
    windivert::{self, Address, Dll},
    DoctorReport, Probe, ShaperStats,
};
use crate::{
    policy::{self, Decision, EngineConfig},
    process,
    shape::{self, Rng, TokenBucket},
    Settings,
};
use std::{
    collections::{BinaryHeap, HashMap},
    ffi::c_void,
    net::IpAddr,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex, RwLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Refuse to buffer more than this many delayed packets or bytes: a delayed
/// flood must cost bounded memory, not gigabytes.
const MAX_DELAYED_PACKETS: usize = 20_000;
const MAX_DELAYED_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PACKET: usize = 65_535;

/// `NETCONTROL_TRACE=1` makes the engine explain each decision on stderr.
/// Attribution problems are invisible in the counters alone.
fn trace() -> bool {
    use std::sync::OnceLock;
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| {
        std::env::var_os("NETCONTROL_TRACE").is_some_and(|value| value != "0" && !value.is_empty())
    })
}

#[derive(Default)]
struct Stats {
    inspected: AtomicU64,
    shaped: AtomicU64,
    dropped: AtomicU64,
    delayed: AtomicU64,
    duplicated: AtomicU64,
    unknown_process: AtomicU64,
}

impl Stats {
    fn snapshot(&self) -> ShaperStats {
        ShaperStats {
            inspected: self.inspected.load(Ordering::Relaxed),
            shaped: self.shaped.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            delayed: self.delayed.load(Ordering::Relaxed),
            duplicated: self.duplicated.load(Ordering::Relaxed),
            unknown_process: self.unknown_process.load(Ordering::Relaxed),
        }
    }
}

struct RawHandle {
    handle: *mut c_void,
    dll: Arc<Dll>,
}

unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

impl RawHandle {
    fn send(&self, packet: &[u8], address: &Address) -> bool {
        let mut written = 0u32;
        let ok = unsafe {
            (self.dll.send)(
                self.handle,
                packet.as_ptr(),
                packet.len() as u32,
                &mut written,
                address,
            )
        };
        ok != 0
    }
}

impl Drop for RawHandle {
    fn drop(&mut self) {
        windivert::close(&self.dll, self.handle);
    }
}

struct Delayed {
    due: Instant,
    sequence: u64,
    packet: Vec<u8>,
    address: Address,
}

impl PartialEq for Delayed {
    fn eq(&self, other: &Self) -> bool {
        self.due == other.due && self.sequence == other.sequence
    }
}

impl Eq for Delayed {}

impl PartialOrd for Delayed {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Delayed {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // `BinaryHeap` is a max-heap; the earliest deadline must sort greatest.
        other
            .due
            .cmp(&self.due)
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

struct DelayQueue {
    heap: Mutex<BinaryHeap<Delayed>>,
    ready: Condvar,
    sequence: AtomicU64,
    bytes: AtomicU64,
}

impl DelayQueue {
    fn new() -> Self {
        Self {
            heap: Mutex::new(BinaryHeap::new()),
            ready: Condvar::new(),
            sequence: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
        }
    }

    /// Returns false when the backlog is full; the caller then drops the packet.
    fn push(&self, due: Instant, packet: &[u8], address: Address) -> bool {
        let Ok(mut heap) = self.heap.lock() else {
            return false;
        };
        let size = packet.len() as u64;
        if heap.len() >= MAX_DELAYED_PACKETS
            || self.bytes.load(Ordering::Relaxed) + size > MAX_DELAYED_BYTES
        {
            return false;
        }
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        heap.push(Delayed {
            due,
            sequence,
            packet: packet.to_vec(),
            address,
        });
        self.bytes.fetch_add(size, Ordering::Relaxed);
        self.ready.notify_one();
        true
    }

    /// Remove every delayed packet so it can be released immediately.
    ///
    /// Used when the engine stops: dropping the backlog would break every
    /// active connection that had a packet in flight, and TCP would have to
    /// recover with retransmissions.
    fn drain(&self) -> Vec<Delayed> {
        let Ok(mut heap) = self.heap.lock() else {
            return Vec::new();
        };
        let items: Vec<Delayed> = heap.drain().collect();
        self.bytes.store(0, Ordering::Relaxed);
        items
    }

    fn pop_due(&self, cancel: &AtomicBool) -> Option<Delayed> {
        let mut heap = self.heap.lock().ok()?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let now = Instant::now();
            let due = heap.peek().map(|item| item.due);
            match due {
                Some(due) if due <= now => {
                    let item = heap.pop()?;
                    self.bytes
                        .fetch_sub(item.packet.len() as u64, Ordering::Relaxed);
                    return Some(item);
                }
                Some(due) => {
                    let (guard, _) = self.ready.wait_timeout(heap, due - now).ok()?;
                    heap = guard;
                }
                None => {
                    let (guard, _) = self
                        .ready
                        .wait_timeout(heap, Duration::from_millis(200))
                        .ok()?;
                    heap = guard;
                }
            }
        }
    }
}

struct Engine {
    raw: Arc<RawHandle>,
    stats: Arc<Stats>,
    config: Arc<RwLock<EngineConfig>>,
    flows: Mutex<FlowTable>,
    processes: Mutex<HashMap<u32, (Option<String>, String)>>,
    queue: Arc<DelayQueue>,
    own_pid: u32,
}

/// Local and remote endpoints of a captured packet.
///
/// Outbound packets already list the local side as the source; inbound packets
/// are reversed. Getting this wrong attributes every inbound packet to an
/// unknown process, so it is kept as a separate, testable function.
fn endpoints(info: &packet::PacketInfo, outbound: bool) -> (IpAddr, u16, IpAddr, u16) {
    if outbound {
        (
            info.source,
            info.source_port,
            info.destination,
            info.destination_port,
        )
    } else {
        (
            info.destination,
            info.destination_port,
            info.source,
            info.source_port,
        )
    }
}

impl Engine {
    fn forward(&self, packet: &[u8], address: &Address) {
        let _ = self.raw.send(packet, address);
    }

    /// Resolve the owning PID, rebuilding the socket table if the flow is new.
    ///
    /// A connection appears in the socket table as soon as it is created, but
    /// the background refresh runs on its own cadence. Without an immediate
    /// refresh the first packets of a short connection would all be forwarded
    /// unshaped, which made shaping look like it did nothing.
    fn lookup_pid(
        &self,
        protocol: u8,
        local: IpAddr,
        local_port: u16,
        remote: IpAddr,
        remote_port: u16,
    ) -> Option<u32> {
        if let Some(pid) = self.resolve_cached(protocol, local, local_port, remote, remote_port) {
            return Some(pid);
        }
        let allowed = match self.flows.lock() {
            Ok(table) => table.may_refresh_now(),
            Err(_) => false,
        };
        if !allowed {
            return None;
        }
        match FlowTable::capture() {
            Ok(fresh) => {
                if let Ok(mut table) = self.flows.lock() {
                    *table = fresh;
                }
            }
            Err(error) => {
                if trace() {
                    eprintln!("netcontrol: socket table refresh failed: {error}");
                }
                return None;
            }
        }
        self.resolve_cached(protocol, local, local_port, remote, remote_port)
    }

    fn resolve_cached(
        &self,
        protocol: u8,
        local: IpAddr,
        local_port: u16,
        remote: IpAddr,
        remote_port: u16,
    ) -> Option<u32> {
        match self.flows.lock() {
            Ok(mut table) => table.resolve(protocol, local, local_port, remote, remote_port),
            Err(_) => None,
        }
    }

    /// Run `decide` with the executable identity of `pid`.
    ///
    /// The identity is read from the cache while holding the lock, so the
    /// common case allocates nothing. A PID that is not cached yet (a program
    /// that was started after the last refresh) is resolved in-process and
    /// stored, which is what makes a freshly launched application shapeable on
    /// its first packet.
    fn with_identity<R>(
        &self,
        pid: u32,
        decide: impl FnOnce(Option<&str>, &str) -> R,
    ) -> Option<R> {
        if let Ok(processes) = self.processes.lock() {
            if let Some((path, name)) = processes.get(&pid) {
                if !name.is_empty() {
                    return Some(decide(path.as_deref(), name));
                }
            }
        }
        let (path, name) = process::identity(pid)?;
        let path = path.map(|path| policy::normalize_app(&path));
        let name = policy::normalize_app(&name);
        if let Ok(mut processes) = self.processes.lock() {
            processes.insert(pid, (path.clone(), name.clone()));
        }
        if trace() {
            eprintln!("netcontrol: pid {pid} resolved to {name}");
        }
        Some(decide(path.as_deref(), &name))
    }

    fn handle_packet(
        &self,
        bytes: &[u8],
        address: &Address,
        rng: &mut Rng,
        buckets: &mut HashMap<(u32, bool), TokenBucket>,
    ) {
        let Some(info) = packet::parse(bytes) else {
            self.forward(bytes, address);
            return;
        };
        if info.touches_loopback() || address.is_loopback() {
            self.forward(bytes, address);
            return;
        }
        if i32::from(address.layer()) != windivert::LAYER_NETWORK {
            // Only NETWORK-layer captures carry IP packets; anything else is
            // forwarded rather than misinterpreted.
            self.forward(bytes, address);
            return;
        }
        let outbound = address.is_outbound();
        let (local, local_port, remote, remote_port) = endpoints(&info, outbound);

        let Some(pid) = self.lookup_pid(info.protocol, local, local_port, remote, remote_port)
        else {
            self.stats.unknown_process.fetch_add(1, Ordering::Relaxed);
            if trace() {
                eprintln!(
                    "netcontrol: unknown flow {local}:{local_port} -> {remote}:{remote_port} proto {}",
                    info.protocol
                );
            }
            self.forward(bytes, address);
            return;
        };
        if pid == self.own_pid || pid <= 4 {
            self.forward(bytes, address);
            return;
        }

        // A process that started a moment ago is not in the periodic index yet;
        // resolve it on the spot (an in-process query) instead of letting its
        // first packets through unshaped.
        let config = match self.config.read() {
            Ok(config) => config,
            Err(_) => {
                self.forward(bytes, address);
                return;
            }
        };
        let Some(decision) =
            self.with_identity(pid, |path, name| config.decide_normalized(path, name))
        else {
            if trace() {
                eprintln!("netcontrol: no executable identity for pid {pid}");
            }
            self.forward(bytes, address);
            return;
        };

        match decision {
            Decision::Pass => self.forward(bytes, address),
            Decision::Block => {
                self.stats.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Decision::Shape(profile) => {
                let plan = shape::plan(profile, rng);
                if plan.drop {
                    self.stats.dropped.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                let mut delay = plan.delay;
                if profile.max_bytes_per_second > 0 {
                    let bucket = buckets.entry((pid, outbound)).or_insert_with(|| {
                        TokenBucket::new(profile.max_bytes_per_second).expect("rate is non-zero")
                    });
                    if bucket.rate() != profile.max_bytes_per_second {
                        *bucket = TokenBucket::new(profile.max_bytes_per_second)
                            .expect("rate is non-zero");
                    }
                    delay += bucket.delay_for(bytes.len(), Instant::now());
                }

                self.stats.shaped.fetch_add(1, Ordering::Relaxed);
                if delay.is_zero() {
                    self.forward(bytes, address);
                } else if self.queue.push(Instant::now() + delay, bytes, *address) {
                    self.stats.delayed.fetch_add(1, Ordering::Relaxed);
                } else {
                    // Backlog full: treat as loss instead of unbounded memory.
                    self.stats.dropped.fetch_add(1, Ordering::Relaxed);
                }

                if plan.duplicate {
                    self.forward(bytes, address);
                    self.stats.duplicated.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
}

pub struct ShaperHandle {
    raw: Arc<RawHandle>,
    cancel: Arc<AtomicBool>,
    stats: Arc<Stats>,
    config: Arc<RwLock<EngineConfig>>,
    queue: Arc<DelayQueue>,
    /// The thread that releases delayed packets. Kept apart from the others so
    /// it can be joined before the handle is shut down.
    delayer: Option<JoinHandle<()>>,
    threads: Vec<JoinHandle<()>>,
}

impl ShaperHandle {
    pub fn stop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        // Stop the releaser first, then deliver whatever it had not sent yet.
        // Closing the handle with packets still queued would drop them and
        // force every affected connection into retransmission.
        if let Some(thread) = self.delayer.take() {
            let _ = thread.join();
        }
        for item in self.queue.drain() {
            let _ = self.raw.send(&item.packet, &item.address);
        }
        windivert::shutdown(&self.raw.dll, self.raw.handle);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }

    pub fn stats(&self) -> ShaperStats {
        self.stats.snapshot()
    }

    pub fn update(&self, settings: &Settings) {
        if let Ok(mut config) = self.config.write() {
            *config = EngineConfig::from_settings(settings);
        }
    }
}

impl Drop for ShaperHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(settings: &Settings) -> Result<ShaperHandle, String> {
    if settings.rules.iter().all(|rule| !rule.enabled) {
        return Err(
            "No enabled application rules: add a rule for at least one application first".into(),
        );
    }
    let dll = windivert::load()?;
    let handle = windivert::open(&dll, "tcp or udp", windivert::LAYER_NETWORK)?;
    let raw = Arc::new(RawHandle { handle, dll });

    let stats = Arc::new(Stats::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let config = Arc::new(RwLock::new(EngineConfig::from_settings(settings)));
    let queue = Arc::new(DelayQueue::new());

    let engine = Arc::new(Engine {
        raw: raw.clone(),
        stats: stats.clone(),
        config: config.clone(),
        flows: Mutex::new(FlowTable::new()),
        processes: Mutex::new(process::executable_index()),
        queue: queue.clone(),
        own_pid: std::process::id(),
    });

    let mut threads = Vec::new();

    {
        let engine = engine.clone();
        let cancel = cancel.clone();
        threads.push(thread::spawn(move || {
            let mut buffer = vec![0u8; MAX_PACKET];
            let mut rng = Rng::from_entropy();
            let mut buckets: HashMap<(u32, bool), TokenBucket> = HashMap::new();
            while !cancel.load(Ordering::Relaxed) {
                let mut address = Address::default();
                let mut read = 0u32;
                let ok = unsafe {
                    (engine.raw.dll.recv)(
                        engine.raw.handle,
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                        &mut read,
                        &mut address,
                    )
                };
                if ok == 0 {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let code = windivert::last_error();
                    if code == windivert::ERROR_NO_DATA {
                        break;
                    }
                    eprintln!(
                        "netcontrol: WinDivert capture stopped: {}",
                        windivert::describe(code)
                    );
                    break;
                }
                engine.stats.inspected.fetch_add(1, Ordering::Relaxed);
                engine.handle_packet(&buffer[..read as usize], &address, &mut rng, &mut buckets);
            }
        }));
    }

    let delayer = {
        let engine = engine.clone();
        let cancel = cancel.clone();
        thread::spawn(move || {
            while !cancel.load(Ordering::Relaxed) {
                match engine.queue.pop_due(&cancel) {
                    Some(item) => {
                        let _ = engine.raw.send(&item.packet, &item.address);
                    }
                    None => break,
                }
            }
        })
    };

    {
        let engine = engine.clone();
        let cancel = cancel.clone();
        threads.push(thread::spawn(move || {
            // Keep the flow table warm. `netstat` runs here, never on the
            // capture path; the fresh table is built outside the lock and then
            // swapped in, so packet processing only ever does a hash lookup.
            while !cancel.load(Ordering::Relaxed) {
                let stale = match engine.flows.lock() {
                    Ok(table) => table.needs_refresh(),
                    Err(_) => true,
                };
                if stale {
                    match FlowTable::capture() {
                        Ok(fresh) => {
                            if let Ok(mut table) = engine.flows.lock() {
                                *table = fresh;
                            }
                        }
                        Err(error) => {
                            eprintln!("netcontrol: flow table refresh failed: {error}");
                            thread::sleep(Duration::from_secs(1));
                        }
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
        }));
    }

    {
        let engine = engine.clone();
        let cancel = cancel.clone();
        threads.push(thread::spawn(move || {
            // Refresh process identities often enough to catch new windows but
            // without spawning a helper process per packet.
            while !cancel.load(Ordering::Relaxed) {
                for _ in 0..20 {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                let index = process::executable_index();
                if !index.is_empty() {
                    // Normalise once per refresh: `decide_normalized` then runs
                    // without allocating on the packet path.
                    let index = index
                        .into_iter()
                        .map(|(pid, (path, name))| {
                            (
                                pid,
                                (
                                    path.map(|path| policy::normalize_app(&path)),
                                    policy::normalize_app(&name),
                                ),
                            )
                        })
                        .collect();
                    if let Ok(mut map) = engine.processes.lock() {
                        *map = index;
                    }
                }
            }
        }));
    }

    Ok(ShaperHandle {
        raw,
        cancel,
        stats,
        config,
        queue,
        delayer: Some(delayer),
        threads,
    })
}

pub fn probe() -> Probe {
    Probe {
        elevated: process::is_elevated(),
        driver_path: windivert::locate().map(|dir| dir.display().to_string()),
        error: None,
    }
}

pub fn doctor() -> DoctorReport {
    let elevated = process::is_elevated();
    let directory = windivert::locate();
    let driver_path = directory.as_ref().map(|dir| dir.display().to_string());
    let driver_sys_found = directory
        .as_ref()
        .map(|dir| windivert::driver_sys_found(dir))
        .unwrap_or(false);

    let mut driver_loaded = false;
    let mut can_open = false;
    let mut message = String::new();
    match windivert::load() {
        Ok(dll) => {
            driver_loaded = true;
            match windivert::open(&dll, "tcp or udp", windivert::LAYER_NETWORK) {
                Ok(handle) => {
                    can_open = true;
                    windivert::close(&dll, handle);
                }
                Err(error) => message = error,
            }
        }
        Err(error) => message = error,
    }
    if message.is_empty() && !elevated {
        message = "WinDivert opened without administrator rights, which is unexpected".into();
    }

    DoctorReport {
        supported: true,
        elevated,
        driver_path,
        driver_loaded,
        driver_sys_found,
        can_open,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn info(
        source: IpAddr,
        source_port: u16,
        destination: IpAddr,
        destination_port: u16,
    ) -> packet::PacketInfo {
        packet::PacketInfo {
            protocol: 6,
            source,
            destination,
            source_port,
            destination_port,
        }
    }

    #[test]
    fn outbound_packets_use_the_source_as_local_endpoint() {
        let packet = info(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            52000,
            IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
            443,
        );
        let (local, local_port, remote, remote_port) = endpoints(&packet, true);
        assert_eq!(local, IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)));
        assert_eq!(local_port, 52000);
        assert_eq!(remote, IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)));
        assert_eq!(remote_port, 443);
    }

    #[test]
    fn inbound_packets_are_reversed() {
        let packet = info(
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            443,
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            51000,
        );
        let (local, local_port, remote, remote_port) = endpoints(&packet, false);
        assert_eq!(local, IpAddr::V6(Ipv6Addr::UNSPECIFIED));
        assert_eq!(local_port, 51000);
        assert_eq!(remote, IpAddr::V6(Ipv6Addr::LOCALHOST));
        assert_eq!(remote_port, 443);
    }

    #[test]
    fn delayed_packets_are_released_in_deadline_order() {
        let queue = DelayQueue::new();
        let cancel = AtomicBool::new(false);
        let now = Instant::now();
        // Push out of order: the heap must still pop the earliest deadline.
        assert!(queue.push(
            now + Duration::from_millis(120),
            b"third",
            Address::default()
        ));
        assert!(queue.push(now, b"first", Address::default()));
        assert!(queue.push(
            now + Duration::from_millis(40),
            b"second",
            Address::default()
        ));

        let first = queue.pop_due(&cancel).expect("first");
        assert_eq!(first.packet, b"first");
        let second = queue.pop_due(&cancel).expect("second");
        assert_eq!(second.packet, b"second");
        let third = queue.pop_due(&cancel).expect("third");
        assert_eq!(third.packet, b"third");
    }

    #[test]
    fn a_cancelled_queue_stops_handing_out_packets() {
        let queue = DelayQueue::new();
        let cancel = AtomicBool::new(false);
        queue.push(Instant::now(), b"x", Address::default());
        cancel.store(true, Ordering::Release);
        assert!(queue.pop_due(&cancel).is_none());
    }

    #[test]
    fn the_delay_queue_has_a_hard_limit() {
        let queue = DelayQueue::new();
        let now = Instant::now();
        for index in 0..MAX_DELAYED_PACKETS {
            assert!(queue.push(now, &[index as u8], Address::default()));
        }
        assert!(
            !queue.push(now, b"overflow", Address::default()),
            "the queue must refuse to grow without limit"
        );
    }

    #[test]
    fn draining_releases_the_backlog_and_frees_the_budget() {
        let queue = DelayQueue::new();
        let now = Instant::now();
        assert!(queue.push(now, b"first", Address::default()));
        assert!(queue.push(now, b"second", Address::default()));
        let drained = queue.drain();
        assert_eq!(drained.len(), 2);
        assert_eq!(queue.bytes.load(Ordering::Relaxed), 0);
        assert!(queue.push(
            now,
            &vec![0u8; MAX_DELAYED_BYTES as usize],
            Address::default()
        ));
    }

    #[test]
    fn the_delay_queue_limits_buffered_bytes() {
        let queue = DelayQueue::new();
        let now = Instant::now();
        let big = vec![0u8; 1024 * 1024];
        let mut accepted = 0;
        for _ in 0..64 {
            if queue.push(now, &big, Address::default()) {
                accepted += 1;
            }
        }
        assert_eq!(
            accepted as u64,
            MAX_DELAYED_BYTES / (1024 * 1024),
            "the queue must stop at its byte budget"
        );
        // Draining frees the budget again.
        assert!(queue.pop_due(&AtomicBool::new(false)).is_some());
        assert!(queue.push(now, &big, Address::default()));
    }
}
