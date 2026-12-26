use super::*;

pub fn adapters() -> Result<Vec<V>> {
    use windows_sys::Win32::{
        Foundation::ERROR_BUFFER_OVERFLOW,
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKET_ADDRESS},
    };
    let mut bytes = 16 * 1024u32;
    for _ in 0..3 {
        // GetAdaptersAddresses returns a linked list with all pointers backed
        // by the caller's aligned allocation. Copy values before it is freed.
        let mut storage = vec![0u64; (bytes as usize).div_ceil(8)];
        let mut current = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let status = unsafe {
            GetAdaptersAddresses(
                AF_INET.into(),
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                std::ptr::null(),
                current,
                &mut bytes,
            )
        };
        if status == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status as i32).into());
        }
        let mut rows = Vec::new();
        // SAFETY: successful enumeration, and the backing buffer remains live.
        unsafe {
            let ipv4 = |addr: SOCKET_ADDRESS| {
                if addr.lpSockaddr.is_null()
                    || addr.iSockaddrLength < size_of::<SOCKADDR_IN>() as i32
                    || (*addr.lpSockaddr).sa_family != AF_INET
                {
                    return None;
                }
                let raw = (*addr.lpSockaddr.cast::<SOCKADDR_IN>())
                    .sin_addr
                    .S_un
                    .S_addr;
                Some(std::net::Ipv4Addr::from(raw.to_ne_bytes()).to_string())
            };
            while let Some(a) = current.as_ref() {
                current = a.Next;
                if a.OperStatus != IfOperStatusUp
                    || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK
                    || a.FriendlyName.is_null()
                {
                    continue;
                }
                let Some(ip) = a.FirstUnicastAddress.as_ref().and_then(|u| ipv4(u.Address)) else {
                    continue;
                };
                let mut len = 0;
                while *a.FriendlyName.add(len) != 0 {
                    len += 1;
                }
                let name =
                    String::from_utf16_lossy(std::slice::from_raw_parts(a.FriendlyName, len));
                let mut server = a.FirstDnsServerAddress;
                let mut dns = None;
                while let Some(s) = server.as_ref() {
                    dns = ipv4(s.Address);
                    if dns.is_some() {
                        break;
                    }
                    server = s.Next;
                }
                rows.push(json!({"name":name,"ip":ip,"dns":dns}));
            }
        }
        return Ok(rows);
    }
    Err("Adapter list changed repeatedly. Refresh to retry.".into())
}

#[test]
fn read_live_adapters() {
    let start = std::time::Instant::now();
    let rows = adapters().unwrap();
    eprintln!("{} adapters in {:?}", rows.len(), start.elapsed());
    for row in rows {
        assert!(
            row["ip"]
                .as_str()
                .unwrap()
                .parse::<std::net::Ipv4Addr>()
                .is_ok()
        );
        assert!(!row["name"].as_str().unwrap().is_empty());
    }
}
fn open_or_notify(version: &str) -> Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateEventW, SetEvent},
    };
    // Per-session, per-version, independent of the extraction directory.
    let name = format!("Local\\V2PathRustOpen-{version}\0")
        .encode_utf16()
        .collect::<Vec<_>>();
    // SAFETY: null-terminated name and default security. Own the returned handle once.
    let event = unsafe {
        let h = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        if h.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let owned = OwnedHandle::from_raw_handle(h);
        if existing {
            if SetEvent(h) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            return Ok(None);
        }
        owned
    };
    Ok(Some(event))
}

#[test]
fn same_version_signals_only_its_own_window() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let version = format!("test-{}", std::process::id());
    let first = open_or_notify(&version).unwrap().unwrap();
    let other = open_or_notify(&format!("{version}-media.1"))
        .unwrap()
        .unwrap();
    assert!(open_or_notify(&version).unwrap().is_none());
    // SAFETY: both owned event handles are still live.
    unsafe {
        assert_eq!(WaitForSingleObject(first.as_raw_handle(), 0), 0);
        assert_eq!(WaitForSingleObject(other.as_raw_handle(), 0), 258);
    }
    drop(first);
    assert!(open_or_notify(&version).unwrap().is_some());
}

pub fn instance(ui: &Desktop) -> Result<Option<slint::Timer>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let Some(event) = open_or_notify(env!("CARGO_PKG_VERSION"))? else {
        return Ok(None);
    };
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(500),
        move || {
            // SAFETY: the timer closure owns this event and never blocks the UI.
            if unsafe { WaitForSingleObject(event.as_raw_handle(), 0) } == 0
                && let Some(ui) = weak.upgrade()
            {
                let _ = ui.show();
                ui.window().set_minimized(false);
            }
        },
    );
    Ok(Some(timer))
}
pub fn tray(ui: &Desktop) -> Result<tray_icon::TrayIcon> {
    use tray_icon::{
        TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };
    let menu = Menu::new();
    let show = MenuItem::new("Open V2Path", true, None);
    let exit = MenuItem::new("Disconnect and exit", true, None);
    menu.append_items(&[&show, &exit])?;
    let icon = tray_icon::Icon::from_path(
        std::env::current_exe()?
            .with_file_name("tools")
            .join("secondnet.ico"),
        Some((32, 32)),
    )?;
    let tray = TrayIconBuilder::new()
        .with_tooltip(concat!("V2Path ", env!("CARGO_PKG_VERSION")))
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .build()?;
    let weak = ui.as_weak();
    let quit = exit.id().clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == quit {
            let _ = slint::quit_event_loop();
        } else {
            let _ = weak.upgrade_in_event_loop(|ui| {
                let _ = ui.show();
                ui.window().set_minimized(false);
            });
        }
    }));
    let weak = ui.as_weak();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(event, TrayIconEvent::DoubleClick { .. }) {
            let _ = weak.upgrade_in_event_loop(|ui| {
                let _ = ui.show();
                ui.window().set_minimized(false);
            });
        }
    }));
    ui.window()
        .on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    Ok(tray)
}
use std::io::{Read, Write};
fn path() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32/drivers/etc/hosts")
}
fn latest() -> Option<PathBuf> {
    fs::read_dir(path().parent()?)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|v| v.to_str())
                .is_some_and(|s| s.starts_with("hosts.v2path.manual.") && s.ends_with(".bak"))
        })
        .max()
}
const BEGIN: &str = "# V2Path Discord DNS BEGIN";
const END: &str = "# V2Path Discord DNS END";
pub fn status() -> (bool, bool) {
    (
        latest().is_some(),
        fs::read_to_string(path()).is_ok_and(|s| s.contains(BEGIN)),
    )
}
pub fn download(url: &str, port: Option<u16>) -> Result<Vec<u8>> {
    let parsed = url::Url::parse(url).map_err(|_| "Invalid HTTPS URL")?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || url.chars().any(|c| c.is_control() || c == '"')
    {
        return Err("Expected an HTTPS URL".into());
    }
    let mut cmd = Command::new(windows_dir()?.join("System32/curl.exe"));
    cmd.creation_flags(0x08000000).args([
        "-q",
        "--fail",
        "--silent",
        "--location",
        "--proto",
        "=https",
        "--max-time",
        "18",
        "--max-filesize",
        "2097152",
        "--user-agent",
        "V2Path/4.0",
        "--config",
        "-",
    ]);
    if let Some(p) = port {
        cmd.args([
            "--noproxy",
            "",
            "--proxy",
            &format!("socks5h://127.0.0.1:{p}"),
            "-H",
            "Accept: application/dns-json",
        ]);
    }
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("Download input unavailable")?
        .write_all(format!("url = \"{}\"\n", parsed.as_str()).as_bytes())?;
    let mut data = vec![];
    child
        .stdout
        .take()
        .ok_or("Download unavailable")?
        .take(2097153)
        .read_to_end(&mut data)?;
    if !child.wait()?.success() || data.len() > 2097152 {
        return Err("HTTPS download failed or exceeded 2 MiB".into());
    }
    Ok(data)
}
pub fn update() -> Result<String> {
    let data: V = serde_json::from_slice(&download(
        "https://api.github.com/repos/bjerfan/v2path/releases/latest",
        None,
    )?)?;
    let tag = data["tag_name"].as_str().ok_or("No published release")?;
    Ok(format!(
        "Latest published version: {tag} · https://github.com/bjerfan/v2path/releases/latest"
    ))
}
pub fn restart() -> Result<()> {
    ps(r#"$root=Join-Path $env:LOCALAPPDATA Discord
        $exe=Get-ChildItem "$root\app-*\Discord.exe" -File | Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if(!$exe){throw 'Missing Discord'}
        Get-Process Discord -ErrorAction SilentlyContinue | Where-Object {$_.Path -like "$root\app-*\Discord.exe"} | Stop-Process
        Start-Process $exe.FullName -WorkingDirectory $exe.DirectoryName"#)?;
    Ok(())
}
pub fn hosts(action: &str, port: u16) -> Result<String> {
    let file = path();
    let raw = fs::read(&file)?;
    if action == "backup" {
        let stamp = ps("Get-Date -Format yyyyMMdd-HHmmss-fffffff")?;
        let backup = file.with_file_name(format!("hosts.v2path.manual.{stamp}.bak"));
        fs::File::create_new(&backup)?.write_all(&raw)?;
        return Ok(format!("Backup saved: {stamp}"));
    }
    let backup = latest().ok_or("Make a backup first")?;
    if ps(
        "Add-Type -AssemblyName System.Windows.Forms;[Windows.Forms.MessageBox]::Show('This changes the system-wide hosts file. Restore replaces the entire file. Continue?','V2Path','YesNo','Warning')",
    )? != "Yes"
    {
        return Ok("Cancelled".into());
    }
    let updated = if action == "restore" {
        fs::read(backup)?
    } else {
        let mut text = String::from_utf8(raw.clone())?;
        if let Some(start) = text.find(BEGIN) {
            let end = text[start..].find(END).ok_or("Incomplete DNS block")? + start + END.len();
            text.replace_range(start..end, "");
        } else {
            let mut block = format!("\r\n{BEGIN}\r\n");
            for name in [
                "updates.discord.com",
                "discord.com",
                "cdn.discordapp.com",
                "gateway.discord.gg",
            ] {
                if text.lines().any(|line| {
                    line.split('#').next().is_some_and(|l| {
                        l.split_whitespace()
                            .skip(1)
                            .any(|s| s.eq_ignore_ascii_case(name))
                    })
                }) {
                    return Err("Existing manual Discord entries found; no changes made".into());
                }
                let result: V = serde_json::from_slice(&download(
                    &format!("https://cloudflare-dns.com/dns-query?name={name}&type=A"),
                    Some(port),
                )?)?;
                let ip = result["Answer"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|a| a["type"] == 1)
                    .filter_map(|a| a["data"].as_str()?.parse::<std::net::Ipv4Addr>().ok())
                    .find(|ip| {
                        !ip.is_private()
                            && !ip.is_loopback()
                            && !ip.is_link_local()
                            && !ip.is_multicast()
                            && !ip.is_unspecified()
                            && !ip.is_broadcast()
                    })
                    .ok_or("DNS lookup failed")?;
                block.push_str(&format!("{ip} {name}\r\n"));
            }
            text.push_str(&format!("{block}{END}\r\n"));
        }
        text.into_bytes()
    };
    if fs::read(&file)? != raw {
        return Err("Hosts file changed while working".into());
    }
    let auto = file.with_file_name("hosts.v2path.backup");
    if !auto.exists() {
        fs::File::create_new(auto)?.write_all(&raw)?;
    }
    if let Err(e) = fs::write(&file, updated) {
        let _ = fs::write(&file, raw);
        return Err(e.into());
    }
    let _ = ps("Clear-DnsClientCache");
    Ok("Hosts file updated".into())
}
