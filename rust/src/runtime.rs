use crate::{core, profiles, validate};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Active {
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
}
impl Active {
    fn wait_socks(&mut self, p: u16) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if !self.healthy() || Instant::now() > deadline {
                return Err("SOCKS startup failed".into());
            }
            if let Ok(mut s) =
                TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_millis(150))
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
            thread::sleep(Duration::from_millis(80));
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
        let cfg = crate::hysteria::config(&out, &self.interface, &self.dns, port)?;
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
        use std::{
            io::{BufRead, BufReader},
            os::windows::io::AsRawHandle,
        };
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
        for stream in streams {
            let tx = self.sender.clone();
            thread::spawn(move || {
                for line in BufReader::new(stream)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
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
        } = opts;
        let reserved = TcpListener::bind("127.0.0.1:0")?;
        let api = reserved.local_addr()?.to_string();
        let (sender, logs) = std::sync::mpsc::sync_channel(300);
        let mut active = Self {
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
        let primary = active.outbound(&link, "primary")?;
        active.loaded.insert(link.clone(), "primary".into());
        let cfg = config(
            primary,
            &active.interface,
            &ip,
            &active.dns,
            vpn,
            direct,
            &active.api,
        )?;
        let runtime = active.dir.join("runtime");
        fs::create_dir_all(&runtime)?;
        let path = runtime.join("xray.json");
        let exe = active.dir.join("tools/xray.exe");
        fs::write(&path, serde_json::to_vec(&cfg)?)?;
        validate(&exe, &path).map_err(|_| "Xray rejected this profile")?;
        for p in [vpn, direct] {
            TcpListener::bind(("127.0.0.1", p)).map_err(|_| format!("TCP port {p} unavailable"))?;
            std::net::UdpSocket::bind(("127.0.0.1", p))
                .map_err(|_| format!("UDP port {p} unavailable"))?;
        }
        drop(reserved);
        active.spawn(core(&exe).args(["run", "-config"]).arg(&path))?;
        for p in [vpn, direct] {
            active.wait_socks(p)?;
        }
        let names = apps
            .split([',', ';'])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>();
        if !names.is_empty() {
            if names
                .iter()
                .any(|n| !n.to_lowercase().ends_with(".exe") || n.contains(['*', '?']))
            {
                return Err("Enter executable names ending in .exe".into());
            }
            let folder = active.dir.join("tools/proxifyre");
            let filter = json!({"logLevel":"Info","bypassLan":false,"proxies":[{"appNames":names,"socks5ProxyEndpoint":format!("127.0.0.1:{vpn}"),"supportedProtocols":["TCP","UDP"],"supportedAddressFamilies":["IPv4"]}],"excludes":["V2Path.exe","xray.exe","sing-box.exe","ProxiFyre.exe"]});
            fs::write(folder.join("app-config.json"), serde_json::to_vec(&filter)?)?;
            active.spawn(core(&folder.join("ProxiFyre.exe")).current_dir(folder))?;
            thread::sleep(Duration::from_secs(1));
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
    }
    pub fn switch(&mut self, link: &str) -> Result<()> {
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
