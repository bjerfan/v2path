# V2Path 4.0.0 for Windows x64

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
The DNS fix makes system-wide changes and requires a manual backup first.

Windows PowerShell and curl.exe are required. Xray and ProxiFyre are bundled.
No Python, Qt, Node or Rust installation is needed to run it.

To rebuild with Rust MSVC and the Windows SDK, populate the repository's tools
directory with the corresponding release dependencies, run cargo fetch --locked
in rust, then run package.ps1. The packaging step builds offline.
