"""Parse Hysteria share links and build a selected-interface sing-box client."""

from __future__ import annotations

import ipaddress
from pathlib import Path
import shutil
from urllib.parse import parse_qs, unquote, urlsplit

import secondnet


SCHEMES = ("hysteria://", "hysteria2://", "hy2://")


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
        if version == "hysteria":
            if query.get("protocol", "udp").lower() != "udp":
                raise secondnet.V2PathError("Only Hysteria 1 UDP share links are supported.")
            up = _positive_number(query.get("upmbps", ""), "upmbps")
            down = _positive_number(query.get("downmbps", ""), "downmbps")
            obfs = query.get("obfs", "").lower()
            if obfs not in ("", "xplus"):
                raise secondnet.V2PathError("Unsupported Hysteria 1 obfuscation type.")
            auth = query.get("auth", "") or unquote(uri.netloc.rsplit("@", 1)[0] if "@" in uri.netloc else "")
            obfs_password = query.get("obfsparam", "") if obfs else ""
        else:
            up = _positive_number(query["upmbps"], "upmbps") if query.get("upmbps") else None
            down = _positive_number(query["downmbps"], "downmbps") if query.get("downmbps") else None
            obfs = query.get("obfs", "").lower()
            if obfs not in ("", "salamander", "gecko"):
                raise secondnet.V2PathError("Unsupported Hysteria 2 obfuscation type.")
            obfs_password = query.get("obfs-password", "")
            if obfs and not obfs_password:
                raise secondnet.V2PathError("Hysteria 2 obfuscation requires obfs-password.")
            auth = unquote(uri.netloc.rsplit("@", 1)[0]) if "@" in uri.netloc else ""
        return {
            "version": version, "host": host, "port": port, "ports": ports,
            "auth": auth, "sni": sni, "insecure": insecure, "alpn": alpn,
            "obfs": obfs, "obfs_password": obfs_password,
            "up_mbps": up, "down_mbps": down,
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


def find_sing_box() -> Path | None:
    for path in (secondnet.TOOLS_DIR / "sing-box.exe", secondnet.BUNDLE_DIR / "tools" / "sing-box.exe"):
        if path.is_file():
            return path
    found = shutil.which("sing-box") or shutil.which("sing-box.exe")
    return Path(found) if found else None


def build_config(profile: dict[str, object], adapter: dict[str, object], socks_port: int) -> dict[str, object]:
    interface = str(adapter["name"])
    bind_address = secondnet.adapter_ipv4_address(adapter)
    dns_servers = adapter.get("dnsServers", [])
    if not isinstance(dns_servers, list):
        dns_servers = [dns_servers]
    dns = next((str(item) for item in dns_servers if item and _is_ipv4(str(item))), "8.8.8.8")
    outbound: dict[str, object] = {
        "type": profile["version"], "tag": "secondnet-vpn", "server": profile["host"],
        "server_port": profile["port"], "bind_interface": interface,
        "inet4_bind_address": bind_address, "domain_resolver": "secondnet-dns",
        "tls": {"enabled": True, "server_name": profile["sni"], "insecure": profile["insecure"]},
    }
    if profile["alpn"]:
        outbound["tls"]["alpn"] = profile["alpn"]
    if profile["ports"]:
        outbound["server_ports"] = profile["ports"]
    if profile["version"] == "hysteria":
        outbound.update(up_mbps=profile["up_mbps"], down_mbps=profile["down_mbps"], auth_str=profile["auth"])
        if profile["obfs"]:
            outbound["obfs"] = profile["obfs_password"]
    else:
        outbound["password"] = profile["auth"]
        if profile["up_mbps"] is not None:
            outbound["up_mbps"] = profile["up_mbps"]
        if profile["down_mbps"] is not None:
            outbound["down_mbps"] = profile["down_mbps"]
        if profile["obfs"]:
            outbound["obfs"] = {"type": profile["obfs"], "password": profile["obfs_password"]}
    return {
        "log": {"level": "warn", "timestamp": True},
        "dns": {"servers": [{"type": "udp", "tag": "secondnet-dns", "server": dns,
                              "bind_interface": interface, "inet4_bind_address": bind_address}]},
        "inbounds": [{"type": "socks", "tag": "secondnet-socks", "listen": "127.0.0.1", "listen_port": socks_port}],
        "outbounds": [outbound],
        "route": {"final": "secondnet-vpn", "default_domain_resolver": "secondnet-dns"},
    }


def _is_ipv4(value: str) -> bool:
    try:
        return ipaddress.ip_address(value).version == 4
    except ValueError:
        return False
