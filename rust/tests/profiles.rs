use base64::{Engine, engine::general_purpose::STANDARD};
use v2path_engine::profiles::parse;
#[test]
fn tls_names_are_separate_from_sni() {
    let vmess=STANDARD.encode(br#"{"add":"server.test","port":443,"id":"example","tls":"tls","sni":"edge.test","vcn":"cert.test"}"#);
    for link in [
        "vless://sample@server.test:443?security=tls&sni=edge.test&vcn=cert.test",
        "hy2://pw@server.test?sni=edge.test&vcn=cert.test",
        "trojan://pw@server.test:443?sni=edge.test&verifyPeerCertByName=cert.test",
        &format!("vmess://{vmess}"),
    ] {
        let p = parse(link).unwrap();
        let tls = &p.outbound["streamSettings"]["tlsSettings"];
        assert_eq!(tls["serverName"], "edge.test");
        assert_eq!(tls["verifyPeerCertByName"], "cert.test");
    }
}
#[test]
fn reject_insecure_and_unsupported_combinations() {
    for link in [
        "hy2://pw@test?insecure=1&vcn=cert.test",
        "hysteria://test",
        "vless://id@test:443?security=reality&vcn=bad",
        "hy2://pw@test?obfs=salamander",
    ] {
        assert!(parse(link).is_err())
    }
}
