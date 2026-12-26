use crate::runtime::Result;
use serde_json::{Value, json};

// Keep share-link parsing and validation in profiles, including both HY2 aliases.
pub fn options(profile: &Value, interface: &str) -> Result<Value> {
    let stream = &profile["streamSettings"];
    let tls = &stream["tlsSettings"];
    let mut outbound = json!({
        "server":profile["settings"]["address"],
        "server_port":profile["settings"]["port"],
        "password":stream["hysteriaSettings"]["auth"],
        "bind_interface":interface,
        "domain_resolver":{"server":"resolver","strategy":"ipv4_only"},
        "tls":{"enabled":true,"server_name":tls["serverName"]}
    });
    if let Some(peer) = tls["verifyPeerCertByName"].as_str() {
        outbound["verify_peer_cert_by_name"] = json!(peer.split(',').collect::<Vec<_>>());
    }
    if tls["allowInsecure"] == true {
        outbound["tls"]["insecure"] = json!(true);
    }
    if tls["alpn"].is_array() {
        outbound["tls"]["alpn"] = tls["alpn"].clone();
    }
    let mask = &stream["finalmask"];
    if let Some(password) = mask["udp"][0]["settings"]["password"].as_str() {
        outbound["obfs"] = json!({"type":"salamander","password":password});
    }
    for (from, to) in [("brutalUp", "up_mbps"), ("brutalDown", "down_mbps")] {
        if let Some(rate) = mask["quicParams"][from].as_str() {
            outbound[to] = json!(rate.trim_end_matches("mbps").parse::<u32>()?);
        }
    }
    Ok(outbound)
}

pub fn config(profile: &Value, interface: &str, dns: &str, port: u16) -> Result<Value> {
    let mut outbound = options(profile, interface)?;
    outbound["type"] = json!("hysteria2");
    Ok(json!({
        "log":{"level":"warn","timestamp":false},
        "dns":{"servers":[{"type":"udp","tag":"resolver","server":dns,"bind_interface":interface}]},
        "inbounds":[{"type":"socks","listen":"127.0.0.1","listen_port":port}],
        "outbounds":[outbound]
    }))
}

#[test]
fn peer_name_is_independent_of_sni() {
    for key in ["verifyPeerCertByName", "vcn"] {
        let link = format!(
            "hy2://pw@test?sni=front.test&{key}=peer.test,other.test&obfs=salamander&obfs-password=abc"
        );
        let parsed = crate::profiles::parse(&link).unwrap();
        let settings = config(&parsed.outbound, "Sec", "8.8.8.8", 45001).unwrap();
        let out = &settings["outbounds"][0];
        assert_eq!(out["tls"]["server_name"], "front.test");
        assert_eq!(
            out["verify_peer_cert_by_name"],
            json!(["peer.test", "other.test"])
        );
        assert!(out["tls"].get("insecure").is_none());
        assert_eq!(out["obfs"]["password"], "abc");
        assert_eq!(out["bind_interface"], "Sec");
    }
}
