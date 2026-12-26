use std::{
    fs,
    net::{TcpListener, UdpSocket},
    path::Path,
};
use v2path_engine::runtime::{Active, Options};
fn port(start: u16) -> u16 {
    (start..start + 2000)
        .find(|p| {
            TcpListener::bind(("127.0.0.1", *p)).is_ok()
                && UdpSocket::bind(("127.0.0.1", *p)).is_ok()
        })
        .expect("no available port")
}
#[test]
fn temporary_dual_listener_and_profile_switch() {
    let dir = std::env::temp_dir().join(format!("v2path-probe-{}", std::process::id()));
    fs::create_dir_all(dir.join("tools")).unwrap();
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/xray.exe");
    fs::copy(&core, dir.join("tools/xray.exe")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target/v2path-core/sing-box.exe"),
        dir.join("tools/sing-box.exe"),
    )
    .unwrap();
    let (vpn, direct) = (port(34000), port(37000));
    let hy = "hy2://sample@example.test:443?sni=sni.test&vcn=sni.test&obfs=salamander&obfs-password=test";
    let mut active = Active::start(Options {
        dir: dir.clone(),
        link: hy.into(),
        interface: "Loopback Pseudo-Interface 1".into(),
        ip: "127.0.0.1".into(),
        dns: String::new(),
        vpn,
        direct,
        apps: String::new(),
        separate_udp: true,
    })
    .unwrap();
    assert!(active.logs().contains("sing-box"));
    let cfg: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("runtime/xray.json")).unwrap()).unwrap();
    assert_ne!(cfg["inbounds"][0]["port"], vpn);
    assert_eq!(cfg["inbounds"][1]["port"], direct);
    assert_eq!(cfg["outbounds"][0]["protocol"], "blackhole");
    active
        .switch("trojan://demo@example.test:443?security=tls&vcn=peer.test")
        .unwrap();
    assert!(active.logs().contains("VPN core: Xray"));
    active.switch("hy2://pw@test?sni=foo&vcn=bar").unwrap();
    active.switch("hysteria2://other@127.0.0.1:443").unwrap();
    let now = std::time::Instant::now();
    for _ in 0..10 {
        active.switch(hy).unwrap();
        active.switch("hysteria2://other@127.0.0.1:443").unwrap();
    }
    eprintln!("20 cached Hysteria 2 switches: {:?}", now.elapsed());
    active.switch(hy).unwrap();
    assert!(active.healthy());
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let mut client = TcpStream::connect(("127.0.0.1", direct)).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();
    client.write_all(&[5, 1, 0]).unwrap();
    let mut ack = [0; 2];
    client.read_exact(&mut ack).unwrap();
    assert_eq!(ack, [5, 0]);
    let mut request = vec![5, 1, 0, 1, 127, 0, 0, 1];
    request.extend(target.local_addr().unwrap().port().to_be_bytes());
    client.write_all(&request).unwrap();
    let mut response = [0; 10];
    client.read_exact(&mut response).unwrap();
    assert_eq!(response[1], 0);
    client.write_all(b"probe").unwrap();
    let mut peer = (0..60)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            target.accept().ok()
        })
        .expect("direct path did not reach local TCP server")
        .0;
    peer.set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    let mut body = [0; 5];
    peer.read_exact(&mut body).unwrap();
    assert_eq!(&body, b"probe");
    drop(active);
    for p in [vpn, direct] {
        assert!(UdpSocket::bind(("127.0.0.1", p)).is_ok())
    }
    fs::remove_file(dir.join("tools/xray.exe")).unwrap();
    fs::remove_file(dir.join("tools/sing-box.exe")).unwrap();
    for folder in ["runtime", "tools", ""] {
        fs::remove_dir(dir.join(folder)).unwrap()
    }
}
