use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value as V, json};
use std::collections::HashMap;
use url::Url;

pub struct Profile {
    pub name: String,
    pub endpoint: String,
    pub outbound: V,
}
fn decoded(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

pub fn parse(link: &str) -> Result<Profile, String> {
    let (kind, payload) = link.split_once("://").ok_or("Missing scheme")?;
    let kind = kind.to_ascii_lowercase();
    let mut q = HashMap::<String, String>::new();
    let (host, port, credential, name) = if kind == "vmess" {
        let mut b = payload.replace('-', "+").replace('_', "/");
        b.push_str(&"=".repeat((4 - b.len() % 4) % 4));
        let data: V =
            serde_json::from_slice(&STANDARD.decode(b).map_err(|_| "Invalid VMess encoding")?)
                .map_err(|_| "Invalid VMess JSON")?;
        for (k, v) in data.as_object().ok_or("Invalid VMess data")? {
            q.insert(
                k.clone(),
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string()),
            );
        }
        let field = |k: &str| q.get(k).cloned().ok_or("Missing VMess field");
        let fields = (
            field("add")?,
            field("port")?.parse::<u16>().map_err(|_| "Invalid port")?,
            field("id")?,
            q.get("ps").cloned().unwrap_or_default(),
        );
        for (from, to) in [("type", "headerType"), ("net", "type"), ("tls", "security")] {
            q.insert(to.into(), q.get(from).cloned().unwrap_or_default());
        }
        fields
    } else {
        let uri = Url::parse(link).map_err(|_| "Invalid profile URL")?;
        q.extend(uri.query_pairs().into_owned());
        let host = uri
            .host_str()
            .ok_or("Missing host")?
            .trim_matches(['[', ']'])
            .to_owned();
        let auth = payload
            .split(['?', '#', '/'])
            .next()
            .and_then(|a| a.rsplit_once('@'))
            .map(|(a, _)| decoded(a))
            .unwrap_or_default();
        (
            host,
            uri.port()
                .unwrap_or(if matches!(kind.as_str(), "hy2" | "hysteria2") {
                    443
                } else {
                    0
                }),
            auth,
            decoded(uri.fragment().unwrap_or("")),
        )
    };
    let get = |key: &str| q.get(key).map(String::as_str).unwrap_or("");
    let hy = matches!(kind.as_str(), "hy2" | "hysteria2");
    if port == 0 || host.is_empty() || (!hy && credential.is_empty()) {
        return Err("Missing server, port or credentials".into());
    }
    let security = match get("security") {
        _ if hy => "tls",
        "" if kind == "trojan" => "tls",
        "" => "none",
        v => v,
    };
    let network = match get("type") {
        _ if hy => "hysteria",
        "" | "tcp" => "raw",
        "kcp" => "mkcp",
        v => v,
    };
    let mut stream = json!({"network":network,"security":security});
    let names = if get("verifyPeerCertByName").is_empty() {
        get("vcn")
    } else {
        get("verifyPeerCertByName")
    };
    if !names.is_empty() && security != "tls" {
        return Err("Certificate names require TLS".into());
    }
    if security == "tls" {
        let mut tls = json!({});
        let sni = match get("sni") {
            "" if hy && get("peer").is_empty() => &host,
            "" if hy => get("peer"),
            v => v,
        };
        if !sni.is_empty() {
            tls["serverName"] = json!(sni)
        }
        if !get("fp").is_empty() {
            tls["fingerprint"] = json!(get("fp"))
        }
        if !get("alpn").is_empty() {
            tls["alpn"] = json!(get("alpn").split(',').map(str::trim).collect::<Vec<_>>())
        }
        let insecure = matches!(
            get(if hy { "insecure" } else { "allowInsecure" }),
            "1" | "true" | "yes"
        );
        if insecure {
            tls["allowInsecure"] = json!(true)
        }
        if !names.is_empty() {
            let list = names.split(',').map(str::trim).collect::<Vec<_>>();
            if insecure || list.contains(&"") {
                return Err("Invalid peer certificate settings".into());
            }
            tls["verifyPeerCertByName"] = json!(list.join(","));
        }
        stream["tlsSettings"] = tls;
    } else if security == "reality" {
        let mut r = json!({});
        for (k, v) in [
            ("sni", "serverName"),
            ("pbk", "publicKey"),
            ("fp", "fingerprint"),
            ("sid", "shortId"),
            ("spx", "spiderX"),
        ] {
            if !get(k).is_empty() {
                r[v] = json!(get(k))
            }
        }
        stream["realitySettings"] = r;
    } else if security != "none" {
        return Err("Unsupported security".into());
    }
    let path = if get("path").is_empty() {
        "/"
    } else {
        get("path")
    };
    match network {
        "hysteria" if hy => {
            if ["pinSHA256", "pinsha256", "ech", "mport"]
                .iter()
                .any(|k| !get(k).is_empty())
            {
                return Err("Unsupported Hysteria security or port option".into());
            }
            stream["hysteriaSettings"] = json!({"version":2,"auth":credential});
            match get("obfs") {
                "" => (),
                "salamander" if !get("obfs-password").is_empty() => {
                    stream["finalmask"] = json!({"udp":[{"type":"salamander","settings":{"password":get("obfs-password")}}]})
                }
                _ => return Err("Invalid Hysteria obfuscation".into()),
            }
            for (key, field) in [("upmbps", "brutalUp"), ("downmbps", "brutalDown")] {
                if !get(key).is_empty() {
                    let value = get(key)
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (1..=100000).contains(n))
                        .ok_or("Invalid bandwidth")?;
                    stream["finalmask"]["quicParams"]["congestion"] = json!("brutal");
                    stream["finalmask"]["quicParams"][field] = json!(format!("{value}mbps"));
                }
            }
        }
        "raw" if get("headerType") == "http" => {
            let mut request = json!({"path":[path]});
            if !get("host").is_empty() {
                request["headers"] = json!({"Host":[get("host")]})
            }
            stream["rawSettings"] = json!({"header":{"type":"http","request":request}});
        }
        "raw" => (),
        "ws" => stream["wsSettings"] = json!({"path":path,"headers":{"Host":get("host")}}),
        "grpc" => {
            stream["grpcSettings"] = json!({"serviceName":get("serviceName"),"authority":get("authority"),"multiMode":get("mode")=="multi"})
        }
        "xhttp" | "httpupgrade" => {
            let mut settings = json!({"path":path,"host":get("host")});
            if network == "xhttp" && !get("mode").is_empty() {
                settings["mode"] = json!(get("mode"))
            }
            stream[format!("{network}Settings")] = settings
        }
        "mkcp" => {
            stream["kcpSettings"] = json!({"seed":get("seed"),"header":{"type":get("headerType")}})
        }
        _ => return Err("Unsupported transport".into()),
    }
    let settings = match kind.as_str() {
        "hy2" | "hysteria2" => json!({"version":2,"address":host,"port":port}),
        "trojan" => json!({"servers":[{"address":host,"port":port,"password":credential}]}),
        "vmess" | "vless" => {
            let mut user = json!({"id":credential});
            if kind == "vmess" {
                user["alterId"] = json!(if get("aid").is_empty() {
                    0
                } else {
                    get("aid").parse::<u32>().map_err(|_| "Invalid alterId")?
                });
                user["security"] = json!(if get("scy").is_empty() {
                    "auto"
                } else {
                    get("scy")
                });
            } else {
                user["encryption"] = json!(if get("encryption").is_empty() {
                    "none"
                } else {
                    get("encryption")
                });
                if !get("flow").is_empty() {
                    user["flow"] = json!(get("flow"))
                }
            }
            json!({"vnext":[{"address":host,"port":port,"users":[user]}]})
        }
        _ => return Err("Unsupported protocol".into()),
    };
    Ok(Profile {
        name: if name.is_empty() { host.clone() } else { name },
        endpoint: format!("{host}:{port} · {kind} · {network} · {security}"),
        outbound: json!({"protocol":if hy{"hysteria"}else{&kind},"settings":settings,"streamSettings":stream,"tag":"secondnet-vpn"}),
    })
}
