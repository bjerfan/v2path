import base64
import json
import unittest
from pathlib import Path
from unittest.mock import patch

import hysteria_support as hysteria
import secondnet
from legacy_engine import ConfigLibrary
from profile_import import clipboard_links, profile_details


H1 = "hysteria://h1.example.com:443?protocol=udp&auth=secret&peer=cdn.example.com&upmbps=25&downmbps=50&obfs=xplus&obfsParam=mask#H1"
H2 = "hy2://secret@h2.example.com:8443/?sni=cdn.example.com&obfs=salamander&obfs-password=mask#H2"
ADAPTER = {"name": "Wi-Fi", "ipv4": "192.168.70.173", "dnsServers": ["192.168.70.1"]}


class HysteriaTests(unittest.TestCase):
    def test_import_and_credential_free_labels(self):
        self.assertEqual(clipboard_links(f"{H1}\n{H2}\nhttps://example.com/sub"), [H2])
        self.assertEqual(profile_details(H2), ("h2.example.com:8443", "HYSTERIA 2 · UDP"))
        self.assertNotIn("secret", str(profile_details(H2)))

    def test_hysteria_one_config(self):
        with self.assertRaisesRegex(secondnet.V2PathError, "Hysteria 1"):
            secondnet.load_source(H1)

    def test_hysteria_two_config(self):
        outbound = secondnet.load_source(H2)["outbounds"][0]
        self.assertEqual(outbound["protocol"], "hysteria")
        stream = outbound["streamSettings"]
        self.assertEqual(stream["hysteriaSettings"]["auth"], "secret")
        self.assertEqual(stream["finalmask"]["udp"][0]["settings"]["password"], "mask")

    def test_peer_names(self):
        for link in ("hy2://pw@test", "trojan://pw@test:443", "vless://id@test:443?security=tls"):
            link += ("&" if "?" in link else "?") + "sni=sni.test&vcn=peer.test,other.test"
            tls = secondnet.load_source(link)["outbounds"][0]["streamSettings"]["tlsSettings"]
            self.assertEqual(tls["serverName"], "sni.test")
            self.assertEqual(tls["verifyPeerCertByName"], "peer.test,other.test")

    def test_hysteria_two_multi_port(self):
        profile = hysteria.parse_link("hysteria2://pw@server.example:443,5000-5002/?sni=cdn.example")
        self.assertEqual(profile["ports"], ["443:443", "5000:5002"])

    def test_vmess_certificate_name(self):
        payload = {"add": "host.example", "port": "443", "id": "test", "tls": "tls",
                   "verifyPeerCertByName": "cert.example"}
        link = "vmess://" + base64.b64encode(json.dumps(payload).encode()).decode()
        tls = secondnet.load_source(link)["outbounds"][0]["streamSettings"]["tlsSettings"]
        self.assertEqual(tls["verifyPeerCertByName"], "cert.example")

    def test_conflicting_tls_settings_fail_closed(self):
        for link in ("trojan://pw@test:443?allowInsecure=true&vcn=peer.test",
                     "vless://id@test:443?security=reality&vcn=peer.test"):
            with self.assertRaises(secondnet.V2PathError):
                secondnet.load_source(link)

    def test_invalid_links_rejected(self):
        for link in (
            "hysteria://host:443?auth=pw",  # H1 bandwidth required
            "hysteria://host:443?upmbps=10.5&downmbps=50",  # bandwidth must be integer
            "hysteria2://host:99999",  # invalid port
            "hy2://pw@host:443?pinSHA256=abc",  # no silent pin bypass
            "hy2://pw@host:443?obfs=salamander",  # no empty obfuscation password
        ):
            with self.subTest(link=link), self.assertRaises(secondnet.V2PathError):
                hysteria.parse_link(link)

    def test_optional_auth_and_hysteria_two_default_port(self):
        self.assertEqual(hysteria.parse_link("hy2://host")["port"], 443)

    def test_library_accepts_hysteria_without_xray_parser(self):
        library = ConfigLibrary.__new__(ConfigLibrary)
        library.records = []
        library.save = lambda: None
        with patch("secondnet.load_source") as loader:
            record = library.add_link(H2)
            loader.assert_not_called()
        self.assertEqual(record["type"], "link")


if __name__ == "__main__":
    unittest.main()
