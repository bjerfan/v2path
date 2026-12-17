#![cfg(windows)]
use std::path::Path;
use v2path_engine::validate;

#[test]
fn session_serves_socks_and_releases_port_on_stop() {
    use std::{
        fs,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::{Duration, Instant},
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // Windows reserves different port ranges for UDP and TCP. Xray needs both.
    let (socket, udp, addr) = (23000..33000)
        .find_map(|p| {
            let udp = std::net::UdpSocket::bind(("127.0.0.1", p)).ok()?;
            let addr = udp.local_addr().ok()?;
            let socket = TcpListener::bind(addr).ok()?;
            Some((socket, udp, addr))
        })
        .expect("no loopback port available for both protocols");
    let config = std::env::temp_dir().join(format!(
        "v2path-test-{}-{}.json",
        std::process::id(),
        addr.port()
    ));
    let template = include_str!("../../tests/fixtures/hysteria2-xray.json");
    fs::write(&config, template.replace("10807", &addr.port().to_string())).unwrap();
    drop(socket);
    drop(udp);
    let mut session = v2path_engine::Session::start(&root.join("tools/xray.exe"), &config).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut stream = loop {
        if let Ok(stream) = TcpStream::connect(addr) {
            break stream;
        }
        assert!(Instant::now() < deadline && session.status().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(20));
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream.write_all(&[5, 1, 0]).unwrap();
    let mut reply = [0; 2];
    stream.read_exact(&mut reply).unwrap();
    assert_eq!(reply, [5, 0]);
    drop(stream);
    session.stop().unwrap();
    fs::remove_file(config).unwrap();
    assert!(session.status().unwrap().is_some());
    assert!(TcpStream::connect(addr).is_err());
}

#[test]
fn bundled_core_accepts_hysteria2_without_sing_box() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    validate(
        &root.join("tools/xray.exe"),
        &root.join("tests/fixtures/hysteria2-xray.json"),
    )
    .unwrap();
}

#[test]
fn invalid_configuration_is_rejected() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    assert!(validate(&root.join("tools/xray.exe"), &root.join("README.md")).is_err());
}
