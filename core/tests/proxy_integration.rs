//! Protocol-level integration tests for the SOCKS5 CONNECT proxy.
//!
//! Every test uses loopback only: an echo server stands in for the remote host
//! and the proxy is started on port zero, so no fixed port or external network
//! is required.

use netcontrol_core::{proxy, Profile};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

const PAYLOAD: &[u8] = b"hello through socks5";

/// Starts a loopback echo server and returns its address.
fn echo_server() -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind echo server");
    let address = listener.local_addr().expect("echo server address");
    thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(mut stream) = incoming else { break };
            thread::spawn(move || {
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if stream.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    address
}

fn start() -> proxy::ProxyServer {
    proxy::start(
        "127.0.0.1:0",
        Profile::default(),
        proxy::ProxyOptions::default(),
    )
    .expect("start proxy")
}

fn connect(proxy: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(proxy).expect("connect to proxy");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("write timeout");
    stream
}

/// Performs the no-auth greeting and returns the negotiated stream.
fn greet(mut client: TcpStream) -> TcpStream {
    client.write_all(&[5, 1, 0]).expect("greeting");
    let mut method = [0u8; 2];
    client.read_exact(&mut method).expect("method reply");
    assert_eq!(method, [5, 0], "server must select no-auth");
    client
}

fn connect_request(target: SocketAddr) -> Vec<u8> {
    let ip = match target.ip() {
        std::net::IpAddr::V4(v4) => v4,
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().expect("IPv4 target"),
    };
    let mut request = vec![5, 1, 0, 1];
    request.extend_from_slice(&ip.octets());
    request.extend_from_slice(&target.port().to_be_bytes());
    request
}

fn wait_for(predicate: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    predicate()
}

#[test]
fn relays_bytes_between_client_and_remote_and_counts_them() {
    let echo = echo_server();
    let server = start();
    assert!(server.is_running());
    assert_ne!(server.local_addr().port(), 0, "bound port must be known");

    let mut client = greet(connect(server.local_addr()));
    client
        .write_all(&connect_request(echo))
        .expect("connect request");
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).expect("connect reply");
    assert_eq!(&reply[..2], &[5, 0], "CONNECT must succeed");

    client.write_all(PAYLOAD).expect("write payload");
    let mut echoed = vec![0u8; PAYLOAD.len()];
    client.read_exact(&mut echoed).expect("read echo");
    assert_eq!(echoed, PAYLOAD);

    let stats = server.stats();
    assert_eq!(stats.accepted, 1);
    assert_eq!(stats.active, 1);
    assert!(wait_for(|| {
        let stats = server.stats();
        stats.bytes_up >= PAYLOAD.len() as u64 && stats.bytes_down >= PAYLOAD.len() as u64
    }));

    drop(client);
    assert!(
        wait_for(|| server.stats().active == 0),
        "active count must drop back to zero"
    );
}

#[test]
fn rejects_greeting_without_no_auth_method() {
    let server = start();
    let mut client = connect(server.local_addr());
    client
        .write_all(&[5, 1, 2])
        .expect("greeting without no-auth");
    let mut method = [0u8; 2];
    client.read_exact(&mut method).expect("method reply");
    assert_eq!(method, [5, 255], "unsupported method must be refused");
}

#[test]
fn rejects_commands_other_than_connect() {
    let server = start();
    let mut client = greet(connect(server.local_addr()));
    // Only the four-byte request header: the proxy rejects the command before
    // reading the address, and leaving unread bytes in the socket would make
    // the close reset the connection and discard the reply.
    client.write_all(&[5, 2, 0, 1]).expect("bind request");
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).expect("reply");
    assert_eq!(reply[1], 7, "reply must be command-not-supported");
}

#[test]
fn reports_refused_connection_for_closed_destination() {
    // Bind and immediately drop a listener to get a loopback port that refuses.
    let closed = {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        listener.local_addr().expect("address")
    };
    let server = start();
    let mut client = greet(connect(server.local_addr()));
    client
        .write_all(&connect_request(closed))
        .expect("connect request");
    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).expect("reply");
    assert_eq!(reply[1], 5, "reply must be connection-refused");
}
