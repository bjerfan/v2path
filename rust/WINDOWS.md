# V2Path 4.0.1 for Windows x64

Extract separately. Do not overwrite your working installation. Keep tools beside
V2Path.exe. Exit other VPN clients using the same ports before connecting.
The release executable requests administrator rights. Discord also runs elevated
when restarted by V2Path. Disable automatic restart to launch Discord yourself.
Per-app routing requires Windows Packet Filter. If missing, install the MSI in tools.
Clear the app list for local proxy listeners only. Closing hides the window;
right-click the tray icon and choose Disconnect and exit to stop the session.

Import HTTPS subscriptions or raw links from the clipboard. Profiles contain
credentials and are stored locally in configs/library.json. Do not share that file.
Use individual ports for Hysteria 2. Live profile changes affect new sessions only.
Xray provides both proxies; the direct route uses Xray freedom, not Node.
Hysteria 2 uses a private loopback SOCKS relay to the bundled V2Path build of
sing-box 1.14.8. The sni field sets the TLS server name; verifyPeerCertByName
(or vcn) selects the certificate name independently. Without an override, normal
TLS verification applies. Do not combine a peer name with insecure=1.
Loaded profiles stay available until disconnect, including their relay processes.
The DNS fix makes system-wide changes and requires a manual backup first.

Windows PowerShell and curl.exe are required. Xray and ProxiFyre are bundled.
No Python, Qt, Node or Rust installation is needed to run it.

To rebuild with Rust MSVC and the Windows SDK, populate the repository's tools
directory with the corresponding release dependencies, run cargo fetch --locked
in rust, then run singbox/build.ps1 with Go 1.26 and Git available, followed by
package.ps1. The core build downloads through SOCKS5 127.0.0.1:10807.
Upstream sing-box source: https://github.com/SagerNet/sing-box/tree/b5576563db0e9cd475f2140d40c269e99dab0085
V2Path modifications: singbox/peer.patch and singbox/v2path.go. See
tools/SING-BOX-LICENSE.txt for the license. The pinned source archive, changes
and build script are in tools/singbox-source. To rebuild separately, copy that
directory to a new workspace, put sb.tar.gz in a sibling target directory and
run build.ps1. Peer-name overrides use standard QUIC instead of ChromeParrot.
