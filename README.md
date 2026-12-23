# V2Path

V2Path lets you choose which network interface your applications use for TCP and UDP traffic, including voice calls, screen sharing, and streaming. Select an internet interface and a VPN configuration, then route selected applications through that VPN using the chosen connection.

Import a raw VLESS, VMess, Trojan, or Hysteria 2 share link from the clipboard. Hysteria 2 uses the bundled V2Path build of sing-box. VLESS, VMess and Trojan use Xray-core. TLS links accept `vcn` or `verifyPeerCertByName` (comma-separated certificate names), independently of SNI. Local VPN and direct SOCKS5 proxies remain available on ports 10807 and 10809 by default. While disconnected, paste an HTTPS subscription URL to import its plain-text or Base64 list of supported share links. Paste again to add new links; existing profiles are not removed.

While connected, click another imported profile to route new VPN connections through it. Existing connections stay on the original profile until they reconnect. The selected interface and both local SOCKS5 ports remain unchanged.

See the [Windows setup and build notes](rust/WINDOWS.md) for the Rust desktop app, driver requirements, and custom sing-box source.

Made with ❤️ by ZzeK.
