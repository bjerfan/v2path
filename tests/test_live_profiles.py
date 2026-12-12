import json
import socket
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from live_profiles import LiveProfiles


XRAY = Path(__file__).resolve().parents[1] / "tools" / "xray.exe"


@unittest.skipUnless(XRAY.exists(), "bundled Windows Xray required")
class LiveTest(unittest.TestCase):
    def test_running_core_switches_and_keeps_existing_connection(self):
        with socket.socket() as reserve:
            reserve.bind(("127.0.0.1", 0))
            port = reserve.getsockname()[1]
        live = LiveProfiles(XRAY, "Loopback Pseudo-Interface 1", "original", "first", (port,))
        config = {"inbounds": [{"listen": "127.0.0.1", "port": port, "protocol": "socks", "tag": "local"}],
                  "outbounds": [{"protocol": "freedom", "tag": "first"}],
                  "routing": {"rules": [{"type": "field", "inboundTag": ["local"], "outboundTag": "first"}]}}
        live.configure(config, "first")
        with tempfile.TemporaryDirectory() as folder, socket.socket() as target:
            path = Path(folder) / "config.json"
            path.write_text(json.dumps(config))
            target.bind(("127.0.0.1", 0))
            target.listen()
            target.settimeout(4)
            endpoint = target.getsockname()[1]
            process = subprocess.Popen([str(XRAY), "run", "-config", str(path)], stdout=subprocess.DEVNULL)
            try:
                for _ in range(60):
                    try:
                        client = socket.create_connection(("127.0.0.1", port), timeout=1)
                        break
                    except OSError:
                        time.sleep(.05)
                else:
                    self.fail("SOCKS listener not ready")
                with client:
                    client.sendall(bytes.fromhex("050100"))
                    self.assertEqual(client.recv(2), bytes.fromhex("0500"))
                    client.sendall(bytes.fromhex("050100017f000001") + endpoint.to_bytes(2, "big"))
                    self.assertEqual(client.recv(10)[1], 0)
                    client.sendall(b"a")
                    peer, _ = target.accept()
                    with peer:
                        peer.settimeout(3)
                        self.assertEqual(peer.recv(1), b"a")
                        live.switch("next", f"trojan://pw@127.0.0.1:{endpoint}?security=none")
                        self.assertIn(live.tags["next"], live.call("bi", live.balancer))
                        client.sendall(b"b")
                        self.assertEqual(peer.recv(1), b"b")
                        live.switch("original", "")
                        self.assertIsNone(process.poll())
            finally:
                process.terminate()
                process.wait(timeout=5)
