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
fn bound(link: &str, interface: &str, tag: &str) -> Result<Value> {
    let mut outbound = profiles::parse(link)?.outbound;
    outbound["tag"] = json!(tag);
    outbound["streamSettings"]["sockopt"] = json!({"interface":interface});
    Ok(outbound)
}
pub fn config(
    link: &str,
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
        "outbounds":[bound(link,interface,"primary")?,{"protocol":"freedom","tag":"native","sendThrough":ip.to_string(),"settings":{"domainStrategy":"ForceIPv4"},"streamSettings":{"sockopt":{"interface":interface}}}],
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
    pub fn logs(&self) -> String {
        self.logs
            .try_iter()
            .take(300)
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn spawn(
        &mut self,
        cmd: &mut std::process::Command,
        sender: std::sync::mpsc::SyncSender<String>,
    ) -> Result<()> {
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
            let tx = sender.clone();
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
        let cfg = config(&link, &interface, &ip, &dns, vpn, direct, &api)?;
        let (sender, logs) = std::sync::mpsc::sync_channel(300);
        let mut active = Self {
            logs,
            job: job()?,
            loaded: std::collections::HashMap::from([(link, "primary".into())]),
            dir,
            interface,
            api,
            children: vec![],
            seq: 0,
        };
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
        active.spawn(
            core(&exe).args(["run", "-config"]).arg(&path),
            sender.clone(),
        )?;
        for p in [vpn, direct] {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if !active.healthy() || Instant::now() > deadline {
                    return Err("SOCKS startup failed".into());
                }
                if let Ok(mut s) = TcpStream::connect_timeout(
                    &([127, 0, 0, 1], p).into(),
                    Duration::from_millis(150),
                ) {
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
            let filter = json!({"logLevel":"Info","bypassLan":false,"proxies":[{"appNames":names,"socks5ProxyEndpoint":format!("127.0.0.1:{vpn}"),"supportedProtocols":["TCP","UDP"],"supportedAddressFamilies":["IPv4"]}],"excludes":["V2Path.exe","xray.exe","ProxiFyre.exe"]});
            fs::write(folder.join("app-config.json"), serde_json::to_vec(&filter)?)?;
            active.spawn(
                core(&folder.join("ProxiFyre.exe")).current_dir(folder),
                sender,
            )?;
            thread::sleep(Duration::from_secs(1));
            if !active.healthy() {
                return Err("Per-app routing failed. Check administrator rights and the packet filter driver.".into());
            }
        }
        Ok(active)
    }
    pub fn switch(&mut self, link: &str) -> Result<()> {
        self.seq += 1;
        let tag = self
            .loaded
            .get(link)
            .cloned()
            .unwrap_or_else(|| format!("alternate-{}", self.seq));
        let next = bound(link, &self.interface, &tag)?;
        let file = self.dir.join("runtime/next.json");
        let api = |op: &str| {
            let mut cmd = core(&self.dir.join("tools/xray.exe"));
            cmd.args(["api", op, &format!("--server={}", self.api)])
                .stdout(Stdio::null());
            cmd
        };
        if !self.loaded.contains_key(link) {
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
