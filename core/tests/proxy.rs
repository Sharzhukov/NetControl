//! End-to-end tests for the SOCKS5 proxy against a loopback echo server.
//!
//! These cover the paths that unit tests cannot: the greeting, the CONNECT
//! reply, conditioned relaying and listener shutdown.
use netcontrol_core::{proxy, Profile};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

/// Accept one connection and echo everything back until the peer closes.
fn echo_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind echo server");
    let address = listener.local_addr().expect("echo address");
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0u8; 4096];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if stream.write_all(&buffer[..read]).is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
    address
}

/// Perform the SOCKS5 greeting and CONNECT, returning the reply code.
fn handshake(proxy: SocketAddr, host: &str, port: u16) -> (TcpStream, u8) {
    let mut stream = TcpStream::connect(proxy).expect("connect to proxy");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    stream.write_all(&[5, 1, 0]).expect("greeting");
    let mut answer = [0u8; 2];
    stream.read_exact(&mut answer).expect("greeting reply");
    assert_eq!(answer, [5, 0], "proxy must accept the no-auth method");

    let mut request = vec![5u8, 1, 0, 3, host.len() as u8];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).expect("connect request");

    let mut header = [0u8; 4];
    stream.read_exact(&mut header).expect("connect reply");
    match header[3] {
        1 => {
            let mut rest = [0u8; 6];
            stream.read_exact(&mut rest).expect("ipv4 bound address");
        }
        3 => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length).expect("domain length");
            let mut rest = vec![0u8; length[0] as usize + 2];
            stream.read_exact(&mut rest).expect("domain bound address");
        }
        4 => {
            let mut rest = [0u8; 18];
            stream.read_exact(&mut rest).expect("ipv6 bound address");
        }
        other => panic!("unexpected address type {other}"),
    }
    (stream, header[1])
}

fn start_proxy(profile: Profile) -> proxy::ProxyServer {
    proxy::start(
        "127.0.0.1:0",
        profile,
        proxy::ProxyOptions {
            idle_timeout: Some(Duration::from_secs(10)),
            max_connections: 16,
        },
    )
    .expect("start proxy")
}

#[test]
fn relays_tcp_traffic_through_the_proxy() {
    let echo = echo_server();
    let mut server = start_proxy(Profile::default());
    let (mut client, reply) = handshake(server.local_addr(), "127.0.0.1", echo.port());
    assert_eq!(reply, 0, "CONNECT must succeed");

    client.write_all(b"ping").expect("write through proxy");
    let mut buffer = [0u8; 4];
    client.read_exact(&mut buffer).expect("read echo");
    assert_eq!(&buffer, b"ping");
    drop(client);
    server.stop();
    assert!(!server.is_running());
}

#[test]
fn applies_latency_in_both_directions() {
    let echo = echo_server();
    let profile = Profile {
        name: "Slow".into(),
        latency_ms: 400,
        ..Profile::default()
    };
    let mut server = start_proxy(profile);
    let (mut client, reply) = handshake(server.local_addr(), "127.0.0.1", echo.port());
    assert_eq!(reply, 0);

    let started = Instant::now();
    client.write_all(b"hello").expect("write");
    let mut buffer = [0u8; 5];
    client.read_exact(&mut buffer).expect("read");
    let elapsed = started.elapsed();

    // The first chunk is delayed once per direction, so at least ~800 ms.
    assert!(
        elapsed >= Duration::from_millis(700),
        "latency was not applied: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "latency was far too large: {elapsed:?}"
    );
    drop(client);
    server.stop();
}

#[test]
fn reports_connection_refused_instead_of_silent_disconnect() {
    // Grab a port that is closed again immediately.
    let closed = TcpListener::bind("127.0.0.1:0").expect("reserve port");
    let port = closed.local_addr().expect("address").port();
    drop(closed);

    let mut server = start_proxy(Profile::default());
    let (_client, reply) = handshake(server.local_addr(), "127.0.0.1", port);
    assert!(
        reply == 5 || reply == 4,
        "expected connection refused or host unreachable, got {reply}"
    );
    server.stop();
}

#[test]
fn stopping_the_proxy_closes_the_listener() {
    let mut server = start_proxy(Profile::default());
    let address = server.local_addr();
    assert!(TcpStream::connect(address).is_ok(), "listener must accept");
    server.stop();

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match TcpStream::connect(address) {
            Ok(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Ok(_) => panic!("listener still accepts connections after stop"),
            Err(_) => break,
        }
    }
}

#[test]
fn idle_timeout_closes_an_inactive_tunnel() {
    let echo = echo_server();
    let mut server = proxy::start(
        "127.0.0.1:0",
        Profile::default(),
        proxy::ProxyOptions {
            idle_timeout: Some(Duration::from_millis(300)),
            max_connections: 16,
        },
    )
    .expect("start proxy");
    let (mut client, reply) = handshake(server.local_addr(), "127.0.0.1", echo.port());
    assert_eq!(reply, 0);

    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    let mut buffer = [0u8; 16];
    // The tunnel should be closed without sending data, yielding EOF.
    let read = client.read(&mut buffer).expect("read after idle timeout");
    assert_eq!(read, 0, "idle tunnel must be closed");
    server.stop();
}
