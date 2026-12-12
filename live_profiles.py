"""Change the outbound for future VPN connections without restarting any listener."""
import json
import socket
import subprocess
import tempfile
import uuid
from pathlib import Path

import secondnet


class LiveProfiles:
    def __init__(self, engine, interface, initial_id, initial_tag, occupied=()):
        self.engine = engine
        self.interface = interface
        self.tags = {initial_id: initial_tag}
        self.balancer = "v2path-" + uuid.uuid4().hex
        while True:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                port = sock.getsockname()[1]
            if port not in occupied:
                break
        self.address = f"127.0.0.1:{port}"

    def configure(self, config, initial_tag):
        config["api"] = {"tag": "v2path-api", "listen": self.address,
                         "services": ["RoutingService", "HandlerService"]}
        config["routing"]["balancers"] = [{"tag": self.balancer, "selector": [initial_tag]}]
        for rule in config["routing"]["rules"]:
            if rule.get("outboundTag") == initial_tag:
                del rule["outboundTag"]
                rule["balancerTag"] = self.balancer

    def call(self, operation, *args):
        result = subprocess.run([str(self.engine), "api", operation, "--server=" + self.address, *args],
                                capture_output=True, timeout=8, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        if result.returncode:
            raise RuntimeError(f"Xray rejected the profile switch ({operation}).")
        return result.stdout.decode(errors="replace")

    def switch(self, profile_id, source):
        tag = self.tags.get(profile_id)
        if tag is None:
            config, old = secondnet.build_config(secondnet.load_source(source), self.interface, 10807, 0)
            outbound = next(o for o in config["outbounds"] if o["tag"] == old)
            tag = "v2path-live-" + uuid.uuid4().hex
            outbound["tag"] = tag
            with tempfile.TemporaryDirectory() as directory:
                path = Path(directory) / "outbound.json"
                path.write_text(json.dumps({"outbounds": [outbound]}), encoding="utf-8")
                self.call("ado", str(path))
                if tag not in self.call("lso"):
                    raise RuntimeError("Xray did not confirm the new outbound.")
            self.tags[profile_id] = tag
        self.call("bo", "-b", self.balancer, tag)
