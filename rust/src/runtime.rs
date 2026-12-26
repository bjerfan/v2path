use crate::{core, profiles, validate};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

// ProxiFyre uses a machine-wide packet filter. Keep proxy-only sessions
// independent, and detect older V2Path builds that lack the shared guard.
fn filter_guard() -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE,
        },
        System::{Diagnostics::ToolHelp::*, Threading::CreateEventW},
    };
    let busy = "Per-app routing is already running. Disconnect the other instance, or clear this app list and choose unused proxy ports.";
    let name = "Local\\V2PathPerAppActive\0"
        .encode_utf16()
        .collect::<Vec<_>>();
    // SAFETY: handles are checked before ownership transfer, and the snapshot
    // and process entry remain valid throughout enumeration.
    unsafe {
        let raw = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let guard = OwnedHandle::from_raw_handle(raw);
        if existing {
            return Err(busy.into());
        }
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().into());
        }
        let _owned = OwnedHandle::from_raw_handle(snap);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snap, &mut entry);
        while found != 0 {
            let len = entry
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len])
                .eq_ignore_ascii_case("ProxiFyre.exe")
            {
                return Err(busy.into());
            }
            found = Process32NextW(snap, &mut entry);
        }
        if GetLastError() != ERROR_NO_MORE_FILES {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(guard)
    }
}

// Windows maintains independent TCP and UDP port exclusions. A port chosen
// by bind(:0) for TCP alone is not necessarily available for Xray's UDP relay.
fn bridge_port(vpn: u16, direct: u16) -> Result<(TcpListener, UdpSocket)> {
    let start = std::process::id() % 24000;
    for offset in 0..2048 {
        let p = 24000 + ((start + offset) % 24000) as u16;
        if p != vpn
            && p != direct
            && let Ok(tcp) = TcpListener::bind(("127.0.0.1", p))
            && let Ok(udp) = UdpSocket::bind(("127.0.0.1", p))
        {
            return Ok((tcp, udp));
        }
    }
    Err("No private port available for both TCP and UDP".into())
}

pub struct Active {
    _filter_guard: Option<std::os::windows::io::OwnedHandle>,
    discord_media: bool,
    front: Option<(std::process::ChildStdin, std::sync::mpsc::Receiver<bool>)>,
    sender: std::sync::mpsc::SyncSender<String>,
    dns: String,
    logs: std::sync::mpsc::Receiver<String>,
    job: std::os::windows::io::OwnedHandle,
    loaded: std::collections::HashMap<String, String>,
    children: Vec<Child>,
    dir: PathBuf,
    api: String,
    interface: String,
    seq: u32,
}
impl Drop for Active {
    fn drop(&mut self) {
        for c in self.children.iter_mut().rev() {
            let _ = c.kill();
            let _ = c.wait();
        }
        for name in ["xray.json", "next.json"] {
            let _ = fs::remove_file(self.dir.join("runtime").join(name));
        }
    }
}
fn config(
    primary: Value,
    interface: &str,
    ip: &str,
    dns: &str,
    vpn: u16,
    direct: u16,
    api: &str,
) -> Result<Value> {
    if vpn == direct || vpn == 0 || direct == 0 || interface.trim().is_empty() {
        return Err("Select an adapter and two different nonzero ports".into());
    }
    let ip = ip.parse::<std::net::Ipv4Addr>()?;
    let dns = dns
        .parse::<std::net::Ipv4Addr>()
        .unwrap_or(std::net::Ipv4Addr::new(8, 8, 8, 8));
    let inbound = |tag: &str, port: u16| json!({"tag":tag,"protocol":"socks","listen":"127.0.0.1","port":port,"settings":{"udp":true,"ip":"127.0.0.1","auth":"noauth"}});
    Ok(
        json!({"log":{"loglevel":"warning"},"api":{"listen":api,"tag":"control","services":["RoutingService","HandlerService"]},
        "dns":{"servers":[dns.to_string()],"tag":"direct-dns","queryStrategy":"UseIPv4"},
        "inbounds":[inbound("vpn",vpn),inbound("direct",direct)],
        "outbounds":[primary,{"protocol":"freedom","tag":"native","sendThrough":ip.to_string(),"settings":{"domainStrategy":"ForceIPv4"},"streamSettings":{"sockopt":{"interface":interface}}}],
        "routing":{"balancers":[{"tag":"selected","selector":["primary"]}],"rules":[
            {"type":"field","inboundTag":["direct","direct-dns"],"outboundTag":"native"},
            {"type":"field","inboundTag":["vpn"],"balancerTag":"selected"}]}}),
    )
}
pub struct Options {
    pub dir: PathBuf,
    pub link: String,
    pub interface: String,
    pub ip: String,
    pub dns: String,
    pub vpn: u16,
    pub direct: u16,
    pub apps: String,
    pub separate_udp: bool,
}

pub fn routes_discord(apps: &str) -> bool {
    apps.split([',', ';']).any(|app| {
        let exe = app
            .trim()
            .trim_matches('"')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("");
        ["discord.exe", "discordptb.exe", "discordcanary.exe"]
            .iter()
            .any(|name| exe.eq_ignore_ascii_case(name))
    })
}

impl Active {
    fn start_front(&mut self, profile: &Value, vpn: u16, bridge: u16) -> Result<()> {
        let mut cfg = crate::hysteria::config(profile, &self.interface, &self.dns, vpn)?;
        let mut first = cfg["outbounds"][0].take();
        first["separate_udp"] = json!(self.discord_media);
        first["tag"] = json!("primary");
        cfg["outbounds"] = json!([
            {"type":"selector","tag":"vpn-selector","outbounds":["primary","bridge"]},
            first,
            {"type":"socks","tag":"bridge","server":"127.0.0.1","server_port":bridge,"version":"5"}
        ]);
        let exe = self.dir.join("tools/sing-box.exe");
        let (tx, rx) = std::sync::mpsc::channel();
        self.spawn_inner(
            core(&exe)
                .args(["v2path", "--disable-color"])
                .stdin(Stdio::piped()),
            Some(tx),
        )?;
        let mut pipe = self
            .children
            .last_mut()
            .unwrap()
            .stdin
            .take()
            .ok_or("Missing core input")?;
        serde_json::to_writer(&mut pipe, &cfg)?;
        pipe.write_all(b"\n")?;
        self.front = Some((pipe, rx));
        Ok(())
    }

    fn select_front(&mut self, request: Value) -> Result<()> {
        let (pipe, rx) = self.front.as_mut().ok_or("No session controller")?;
        serde_json::to_writer(&mut *pipe, &request)?;
        pipe.write_all(b"\n")?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(true) => Ok(()),
            Ok(false) => Err("sing-box rejected this profile".into()),
            Err(_) => {
                // A late reply must not be mistaken for the next command's reply.
                self.front.take();
                for child in &mut self.children {
                    let _ = child.kill();
                }
                Err("Lost contact with sing-box. Reconnect to continue.".into())
            }
        }
    }
    fn wait_socks(&mut self, p: u16) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if !self.healthy() || Instant::now() > deadline {
                return Err("SOCKS startup failed".into());
            }
            if let Ok(mut s) =
                TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_millis(40))
            {
                s.set_read_timeout(Some(Duration::from_secs(1)))?;
                s.write_all(&[5, 1, 0])?;
                let mut reply = [0; 2];
                s.read_exact(&mut reply)?;
                if reply != [5, 0] {
                    return Err("SOCKS handshake failed".into());
                }
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }

    fn outbound(&mut self, link: &str, tag: &str) -> Result<Value> {
        let mut out = profiles::parse(link)?.outbound;
        if out["protocol"] != "hysteria" {
            out["tag"] = json!(tag);
            out["streamSettings"]["sockopt"] = json!({"interface":self.interface});
            return Ok(out);
        }
        let reserved = TcpListener::bind("127.0.0.1:0")?;
        let port = reserved.local_addr()?.port();
        let mut cfg = crate::hysteria::config(&out, &self.interface, &self.dns, port)?;
        cfg["outbounds"][0]["separate_udp"] = json!(self.discord_media);
        let exe = self.dir.join("tools/sing-box.exe");
        if !exe.is_file() {
            return Err("Missing tools/sing-box.exe for Hysteria 2".into());
        }
        drop(reserved);
        self.spawn(
            core(&exe)
                .args(["run", "--disable-color", "-c", "stdin"])
                .stdin(Stdio::piped()),
        )?;
        let mut pipe = self
            .children
            .last_mut()
            .unwrap()
            .stdin
            .take()
            .ok_or("Missing sing-box input")?;
        serde_json::to_writer(&mut pipe, &cfg)?;
        drop(pipe);
        self.wait_socks(port)
            .map_err(|_| "sing-box failed to start. Check the adapter and Hysteria 2 settings.")?;
        Ok(
            json!({"protocol":"socks","tag":tag,"settings":{"servers":[{"address":"127.0.0.1","port":port}]}}),
        )
    }
    pub fn logs(&self) -> String {
        self.logs
            .try_iter()
            .take(300)
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn spawn(&mut self, cmd: &mut std::process::Command) -> Result<()> {
        self.spawn_inner(cmd, None)
    }
    fn spawn_inner(
        &mut self,
        cmd: &mut std::process::Command,
        ack: Option<std::sync::mpsc::Sender<bool>>,
    ) -> Result<()> {
        use std::{
            io::{BufRead, BufReader},
            os::windows::io::AsRawHandle,
        };
        let helper = cmd
            .get_program()
            .to_string_lossy()
            .ends_with("ProxiFyre.exe");
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        // SAFETY: both owned handles are live for this call and belong to this session.
        if unsafe {
            windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(
                self.job.as_raw_handle(),
                child.as_raw_handle(),
            )
        } == 0
        {
            let err = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err.into());
        }
        let streams: [Box<dyn Read + Send>; 2] = [
            Box::new(child.stdout.take().ok_or("Missing stdout")?),
            Box::new(child.stderr.take().ok_or("Missing stderr")?),
        ];
        self.children.push(child);
        for (i, stream) in streams.into_iter().enumerate() {
            let ack = ack.clone().filter(|_| i == 0);
            let tx = self.sender.clone();
            thread::spawn(move || {
                for line in BufReader::new(stream)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    if helper {
                        if let Some(ready) = &ack
                            && line.contains("ProxiFyreService service is now running")
                        {
                            let _ = ready.send(true);
                        }
                    } else if let Some(reply) = &ack
                        && matches!(line.as_str(), "V2PATH-OK" | "V2PATH-ERROR")
                    {
                        let _ = reply.send(line == "V2PATH-OK");
                        continue;
                    }
                    if !line.contains("failed to read request > EOF") {
                        let _ = tx.try_send(line);
                    }
                }
            });
        }
        Ok(())
    }
    pub fn healthy(&mut self) -> bool {
        self.children
            .iter_mut()
            .all(|c| matches!(c.try_wait(), Ok(None)))
    }
    pub fn start(opts: Options) -> Result<Self> {
        let Options {
            dir,
            link,
            interface,
            ip,
            dns,
            vpn,
            direct,
            apps,
            separate_udp,
        } = opts;
        let names = apps
            .split([',', ';'])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>();
        let guard = (!names.is_empty()).then(filter_guard).transpose()?;
        let reserved = TcpListener::bind("127.0.0.1:0")?;
        let api = reserved.local_addr()?.to_string();
        let (sender, logs) = std::sync::mpsc::sync_channel(300);
        let mut active = Self {
            _filter_guard: guard,
            discord_media: separate_udp,
            front: None,
            sender,
            dns: dns
                .parse::<std::net::Ipv4Addr>()
                .unwrap_or(std::net::Ipv4Addr::new(8, 8, 8, 8))
                .to_string(),
            logs,
            job: job()?,
            loaded: std::collections::HashMap::new(),
            dir,
            interface,
            api,
            children: vec![],
            seq: 0,
        };
        if vpn == direct || vpn == 0 || direct == 0 {
            return Err("Select two different nonzero ports".into());
        }
        for p in [vpn, direct] {
            TcpListener::bind(("127.0.0.1", p)).map_err(|_| {
                format!("TCP port {p} in use. Choose different ports in this window.")
            })?;
            std::net::UdpSocket::bind(("127.0.0.1", p))
                .map_err(|_| format!("UDP port {p} unavailable"))?;
        }
        let mut parsed = profiles::parse(&link)?.outbound;
        let bridge = if parsed["protocol"] == "hysteria" {
            Some(bridge_port(vpn, direct)?)
        } else {
            None
        };
        let mut xray_port = vpn;
        let primary = if let Some((listener, _)) = &bridge {
            xray_port = listener.local_addr()?.port();
            active.start_front(&parsed, vpn, xray_port)?;
            json!({"tag":"primary","protocol":"blackhole"})
        } else {
            parsed["tag"] = json!("primary");
            parsed["streamSettings"]["sockopt"] = json!({"interface":active.interface});
            parsed
        };
        active.loaded.insert(link.clone(), "primary".into());
        let cfg = config(
            primary,
            &active.interface,
            &ip,
            &active.dns,
            xray_port,
            direct,
            &active.api,
        )?;
        let runtime = active.dir.join("runtime");
        fs::create_dir_all(&runtime)?;
        let path = runtime.join("xray.json");
        let exe = active.dir.join("tools/xray.exe");
        fs::write(&path, serde_json::to_vec(&cfg)?)?;
        validate(&exe, &path).map_err(|_| "Xray rejected this profile")?;
        drop(reserved);
        drop(bridge);
        active.spawn(core(&exe).args(["run", "-config"]).arg(&path))?;
        if active.front.is_some() {
            active
                .wait_socks(vpn)
                .map_err(|e| format!("Proxy cores failed to start: {e}"))?;
        }
        for p in [xray_port, direct] {
            active.wait_socks(p)?;
        }
        if !names.is_empty() {
            if names
                .iter()
                .any(|n| !n.to_lowercase().ends_with(".exe") || n.contains(['*', '?']))
            {
                return Err("Enter executable names ending in .exe".into());
            }
            let folder = active.dir.join("tools/proxifyre");
            let filter = json!({"logLevel":"Error","bypassLan":false,"proxies":[{"appNames":names,"socks5ProxyEndpoint":format!("127.0.0.1:{vpn}"),"supportedProtocols":["TCP","UDP"],"supportedAddressFamilies":["IPv4"]}],"excludes":["V2Path.exe","xray.exe","sing-box.exe","ProxiFyre.exe"]});
            fs::write(folder.join("app-config.json"), serde_json::to_vec(&filter)?)?;
            let (ready, wait) = std::sync::mpsc::channel();
            active.spawn_inner(
                core(&folder.join("ProxiFyre.exe")).current_dir(folder),
                Some(ready),
            )?;
            // Older helper builds don't emit the Topshelf readiness line.
            let _ = wait.recv_timeout(Duration::from_secs(1));
            if !active.healthy() {
                return Err("Per-app routing failed. Check administrator rights and the packet filter driver.".into());
            }
        }
        active.log_core(&link);
        Ok(active)
    }
    fn log_core(&self, link: &str) {
        let name = match link
            .split_once("://")
            .map(|(s, _)| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("hy2" | "hysteria2") => "sing-box (Hysteria 2)",
            _ => "Xray",
        };
        let _ = self.sender.try_send(format!("VPN core: {name}"));
        if name.starts_with("sing-box") {
            let mode = if self.discord_media {
                "dedicated"
            } else {
                "shared"
            };
            let _=self.sender.try_send(format!("Hysteria 2: {mode} UDP session via {}. Rejoin voice and reopen the stream after switching profiles.",self.interface));
        }
    }
    pub fn switch(&mut self, link: &str) -> Result<()> {
        if self.front.is_some() {
            let parsed = profiles::parse(link)?.outbound;
            if parsed["protocol"] == "hysteria" {
                if let Some(tag) = self.loaded.get(link) {
                    self.select_front(json!({"tag":tag}))?;
                } else {
                    self.seq += 1;
                    let tag = format!("hy-{}", self.seq);
                    let mut out = crate::hysteria::options(&parsed, &self.interface)?;
                    out["separate_udp"] = json!(self.discord_media);
                    self.select_front(json!({"tag":tag,"profile":out}))?;
                    self.loaded.insert(link.into(), tag);
                }
            } else {
                self.load(link)?;
                self.select_front(json!({"tag":"bridge"}))?;
            }
            self.log_core(link);
            return Ok(());
        }
        let count = self.children.len();
        if let Err(e) = self.load(link) {
            if !self.loaded.contains_key(link) {
                for mut c in self.children.drain(count..) {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            return Err(e);
        }
        self.log_core(link);
        Ok(())
    }
    fn load(&mut self, link: &str) -> Result<()> {
        self.seq += 1;
        let tag = self
            .loaded
            .get(link)
            .cloned()
            .unwrap_or_else(|| format!("alternate-{}", self.seq));
        let next = if self.loaded.contains_key(link) {
            None
        } else {
            Some(self.outbound(link, &tag)?)
        };
        let file = self.dir.join("runtime/next.json");
        let api = |op: &str| {
            let mut cmd = core(&self.dir.join("tools/xray.exe"));
            cmd.args(["api", op, &format!("--server={}", self.api)])
                .stdout(Stdio::null());
            cmd
        };
        if let Some(next) = next {
            fs::write(&file, serde_json::to_vec(&json!({"outbounds":[next]}))?)?;
            let status = api("ado").arg(&file).status();
            let _ = fs::remove_file(file);
            if !status?.success()
                || !String::from_utf8_lossy(&api("lso").stdout(Stdio::piped()).output()?.stdout)
                    .contains(&tag)
            {
                return Err("Failed to load profile".into());
            }
            self.loaded.insert(link.into(), tag.clone());
        }
        if !api("bo").args(["-b", "selected", &tag]).status()?.success() {
            return Err("Profile switch rejected".into());
        }
        Ok(())
    }
}

#[test]
fn discord_media_targets_only_discord_client_names() {
    assert!(routes_discord("Telegram.exe; Discord.exe"));
    assert!(routes_discord(r"C:\Apps\DiscordPTB.exe"));
    assert!(!routes_discord("Update.exe,NotDiscord.exe"));
}

#[test]
fn bridge_skips_busy_udp_and_public_ports() {
    let (a, b) = bridge_port(10807, 10809).unwrap();
    let busy = a.local_addr().unwrap().port();
    drop(a);
    let (next, _) = bridge_port(busy + 1, busy + 2).unwrap();
    assert!(![busy, busy + 1, busy + 2].contains(&next.local_addr().unwrap().port()));
    drop(b);
}

fn job() -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: no security attributes or name. Transfer the fresh handle exactly once.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let owned = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(owned)
    }
}
