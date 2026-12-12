"""Parse Hysteria share links and build a Hysteria 2 Xray outbound."""

from __future__ import annotations

from urllib.parse import parse_qs, unquote, urlsplit

import secondnet


SCHEMES = ( "hysteria2://", "hy2://")


def is_hysteria_link(source: str) -> bool:
    return source.strip().lower().startswith(SCHEMES)


def _flag(value: str) -> bool:
    if value.lower() in ("1", "true", "yes"):
        return True
    if value.lower() in ("0", "false", "no", ""):
        return False
    raise secondnet.V2PathError("Hysteria insecure must be true or false.")


def _positive_number(value: str, field: str) -> int:
    try:
        number = int(value)
    except ValueError as exc:
        raise secondnet.V2PathError(f"Hysteria {field} must be a positive integer.") from exc
    if not 0 < number <= 100000:
        raise secondnet.V2PathError(f"Hysteria {field} must be a positive integer.")
    return number


def parse_link(link: str) -> dict[str, object]:
    """Return credential-bearing profile data; never include it in UI/log labels."""
    try:
        uri = urlsplit(link.strip())
        version = "hysteria" if uri.scheme.lower() == "hysteria" else "hysteria2"
        if uri.scheme.lower() not in ("hysteria", "hysteria2", "hy2") or not uri.hostname:
            raise ValueError("missing host or scheme")
        if version == "hysteria":
            raise secondnet.V2PathError("Hysteria 1 is not supported by Xray. Import a Hysteria 2 profile.")
        host = uri.hostname
        authority = uri.netloc.rsplit("@", 1)[-1]
        port_text = authority.rsplit("]", 1)[-1].lstrip(":") if authority.startswith("[") else authority.rsplit(":", 1)[-1]
        if port_text == authority:
            port_text = ""
        ports: list[str] = []
        if version == "hysteria2" and ("," in port_text or "-" in port_text):
            for part in port_text.split(","):
                bounds = part.split("-", 1)
                if not 1 <= len(bounds) <= 2 or any(not item.isdecimal() or not 1 <= int(item) <= 65535 for item in bounds):
                    raise ValueError("invalid port range")
                if len(bounds) == 2 and int(bounds[0]) > int(bounds[1]):
                    raise ValueError("invalid port range")
                ports.append(f"{bounds[0]}:{bounds[-1]}")
            port = int(ports[0].split(":", 1)[0])
        else:
            port = int(port_text or (443 if version == "hysteria2" else 0))
            if not 1 <= port <= 65535:
                raise ValueError("invalid port")
        query = {k.lower(): v[-1] for k, v in parse_qs(uri.query, keep_blank_values=True).items()}
        insecure = _flag(query.get("insecure", "0"))
        sni = query.get("sni") or query.get("peer") or host
        alpn = [item.strip() for item in query.get("alpn", "").split(",") if item.strip()]
        unsupported = ("pinsha256", "ech", "mport")
        if any(query.get(key) for key in unsupported):
            raise secondnet.V2PathError("This Hysteria link uses a security or port option not supported by V2Path.")
        up = _positive_number(query["upmbps"], "upmbps") if query.get("upmbps") else None
        down = _positive_number(query["downmbps"], "downmbps") if query.get("downmbps") else None
        obfs = query.get("obfs", "").lower()
        if obfs not in ("", "salamander"):
            raise secondnet.V2PathError("Unsupported Hysteria 2 obfuscation type.")
        obfs_password = query.get("obfs-password", "")
        if obfs and not obfs_password:
            raise secondnet.V2PathError("Hysteria 2 obfuscation requires obfs-password.")
        auth = unquote(uri.netloc.rsplit("@", 1)[0]) if "@" in uri.netloc else ""
        return {
            "version": version, "host": host, "port": port, "ports": ports,
            "auth": auth, "sni": sni, "insecure": insecure, "alpn": alpn,
            "obfs": obfs, "obfs_password": obfs_password,
            "names": query.get("verifypeercertbyname") or query.get("vcn"), "up_mbps": up, "down_mbps": down,
        }
    except (ValueError, TypeError) as exc:
        raise secondnet.V2PathError("Invalid Hysteria share link: check the host, port and required parameters.") from exc


def profile_details(profile: dict[str, object]) -> tuple[str, str]:
    host = str(profile["host"])
    if ":" in host:
        host = f"[{host}]"
    port = str(profile["port"])
    label = "HYSTERIA 1" if profile["version"] == "hysteria" else "HYSTERIA 2"
    return f"{host}:{port}", f"{label} · UDP"


def source_config(p: dict) -> dict:
    tls = {"serverName": p["sni"]}
    if p["insecure"]:
        tls["allowInsecure"] = True
    if p["names"]:
        secondnet.apply_peer_names(tls, p["names"])
    if p["alpn"]:
        tls["alpn"] = p["alpn"]
    stream = {"network": "hysteria", "security": "tls", "tlsSettings": tls,
              "hysteriaSettings": {"version": 2, "auth": p["auth"]}}
    mask = {}
    if p["obfs"]:
        mask["udp"] = [{"type": "salamander", "settings": {"password": p["obfs_password"]}}]
    quic = {}
    if p["ports"]:
        quic["udpHop"] = {"ports": ",".join(v.replace(":", "-") for v in p["ports"])}
    for key, target in (("up_mbps", "brutalUp"), ("down_mbps", "brutalDown")):
        if p[key]:
            quic[target] = str(p[key]) + "mbps"
            quic["congestion"] = "brutal"
    if quic:
        mask["quicParams"] = quic
    if mask:
        stream["finalmask"] = mask
    return {"outbounds": [{"tag": "secondnet-vpn", "protocol": "hysteria",
            "settings": {"version": 2, "address": p["host"], "port": p["port"]},
            "streamSettings": stream}]}
