# V2Path 4.5.0 for Windows x64

Extract separately. Do not overwrite your working installation. Keep tools beside
V2Path.exe. Different versions can open side by side in separate folders.
Launching the same version again restores its window. Use distinct SOCKS5
ports for simultaneous connections. Only one version can run per-app filtering;
clear the app list on the second version for proxy-only testing.
The release executable requests administrator rights. Discord also runs elevated
when restarted by V2Path. Disable automatic restart to launch Discord yourself.
Per-app routing requires Windows Packet Filter. If missing, install the MSI in tools.
Clear the app list for local proxy listeners only. Closing hides the window;
right-click the tray icon and choose Disconnect and exit to stop the session.

Import HTTPS subscriptions or raw links from the clipboard. Profiles contain
credentials and are stored locally in configs/library.json. Do not share that file.
Use individual ports for Hysteria 2. Live profile changes affect new sessions only.
Start on Hysteria 2 for the shortest path: sing-box serves the VPN port itself
and reuses its process for Hysteria 2 profile changes. Xray serves the direct
port and handles other protocols. Starting on an Xray profile keeps Xray on
the VPN port. Cross-core switches use a private loopback bridge so existing
listeners stay open. The sni field sets the TLS server name; verifyPeerCertByName
(or vcn) selects the certificate name independently. Without an override, normal
TLS verification applies. Do not combine a peer name with insecure=1.
Loaded profiles stay available until disconnect.
Separate Hysteria 2 UDP defaults to on unless you have a saved preference.
It uses separate QUIC connections for UDP and TCP on the same interface. This applies to
all traffic on the selected VPN profile and requires the provider to allow
two simultaneous sessions. Restart Discord after connecting if auto-restart
is off. Rejoin voice and reopen the stream after switching profiles.
The DNS fix makes system-wide changes and requires a manual backup first.

Windows PowerShell and curl.exe are required. Xray and ProxiFyre are bundled.
No Python, Qt, Node or Rust installation is needed to run it.

To rebuild with Rust MSVC and the Windows SDK, populate the repository's tools
directory with the corresponding release dependencies, run cargo fetch --locked
in rust, then run singbox/build.ps1 with Go 1.26 and Git available, followed by
package.ps1. The core build downloads through SOCKS5 127.0.0.1:10807.
Upstream sing-box source: https://github.com/SagerNet/sing-box/tree/b5576563db0e9cd475f2140d40c269e99dab0085
V2Path modifications: singbox/peer.patch, singbox/media.patch and the Go files under singbox/. See
tools/SING-BOX-LICENSE.txt for the license. The pinned source archive, changes
and build script are in tools/singbox-source. To rebuild separately, copy that
directory to a new workspace, put sb.tar.gz in a sibling target directory and
run build.ps1. Peer-name overrides use standard QUIC instead of ChromeParrot.
