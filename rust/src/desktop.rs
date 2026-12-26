#![windows_subsystem = "windows"]
slint::include_modules!();
use serde_json::{Value as V, json};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
    time::Duration,
};
use v2path_engine::{
    feeds, profiles,
    runtime::{Active, Options, Result},
};
mod system;
fn windows_dir() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("SystemRoot").ok_or("Missing SystemRoot")?,
    ))
}
fn ps(cmd: &str) -> Result<String> {
    let o = Command::new(windows_dir()?.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        .creation_flags(0x08000000)
        .args(["-NoProfile","-NonInteractive","-Command",&format!("$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.Encoding]::UTF8;{cmd}")]).output()?;
    if !o.status.success() {
        return Err("Windows action failed. Check permissions and installation.".into());
    }
    Ok(String::from_utf8(o.stdout)?.trim().to_owned())
}
fn log(ui: &Desktop, msg: &str) {
    let old = ui.get_logs();
    let lines = old.lines().chain(msg.lines()).collect::<Vec<_>>();
    ui.set_logs(lines[lines.len().saturating_sub(300)..].join("\n").into());
}
fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}
fn save(path: &Path, v: &V) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
fn load(path: &Path) -> Result<V> {
    if !path.exists() {
        return Ok(json!({}));
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
struct Request {
    action: String,
    index: i32,
    adapter: i32,
    vpn: String,
    direct: String,
    apps: String,
    restart: bool,
    separate_udp: bool,
}
struct State {
    dir: PathBuf,
    records: Vec<V>,
    adapters: Vec<V>,
    active: Option<Active>,
    selected: i32,
    settings: V,
}
impl State {
    fn handle(&mut self, req: Request) -> Result<String> {
        let library = self.dir.join("configs/library.json");
        let settings = self.dir.join("runtime/gui-settings.json");
        let mut message = String::new();
        match req.action.as_str() {
            "refresh" => {
                self.adapters = system::adapters()?;
                message = format!("{} network interfaces available", self.adapters.len());
            }
            "choose" => {
                let r = self
                    .records
                    .get(req.index as usize)
                    .ok_or("Select a profile")?;
                if let Some(active) = &mut self.active {
                    active.switch(r["value"].as_str().ok_or("Invalid profile")?)?;
                }
                self.selected = req.index;
                message = format!("Selected {}", r["name"].as_str().unwrap_or("profile"));
            }
            "import" => {
                let text = arboard::Clipboard::new()?.get_text()?;
                let text = text.trim();
                let text = text
                    .strip_prefix('[')
                    .and_then(|s| s.split_once("]("))
                    .and_then(|(_, s)| s.strip_suffix(')'))
                    .filter(|s| s.starts_with("https://"))
                    .unwrap_or(text);
                let links = if text.starts_with("https://") {
                    feeds::decode(&system::download(text, None)?)?
                } else {
                    v2path_links::clipboard_links(text.to_owned())?
                };
                let mut records = self.records.clone();
                let mut seen: std::collections::HashSet<String> = records
                    .iter()
                    .filter_map(|r| r["value"].as_str().map(str::to_owned))
                    .collect();
                let first = records.len();
                for link in links {
                    if !seen.insert(link.clone()) {
                        continue;
                    }
                    if let Ok(p) = profiles::parse(&link) {
                        let id = format!(
                            "rust-{}-{}",
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)?
                                .as_nanos(),
                            records.len()
                        );
                        records.push(json!({"id":id,"name":p.name,"type":"link","value":link}));
                    }
                }
                if first == records.len() {
                    return Ok("No new supported profiles found".into());
                }
                save(&library, &json!({"configs":records}))?;
                self.records = records;
                self.selected = first as i32;
                message = format!("Imported {} profiles", self.records.len() - first);
            }
            "remove" if self.selected >= 0 => {
                let mut records = self.records.clone();
                records.remove(self.selected as usize);
                save(&library, &json!({"configs":records}))?;
                self.records = records;
                self.selected = if self.records.is_empty() { -1 } else { 0 };
                message = "Profile removed".into();
            }
            "toggle" if self.active.is_some() => {
                self.active = None;
                return Ok("Disconnected".into());
            }
            "toggle" => {
                let r = self
                    .records
                    .get(self.selected as usize)
                    .ok_or("Import and select a profile first")?;
                let a = self
                    .adapters
                    .get(req.adapter as usize)
                    .ok_or("Choose a network interface")?;
                let vpn = req.vpn.parse::<u16>()?;
                let direct = req.direct.parse::<u16>()?;
                self.active = Some(Active::start(Options {
                    dir: self.dir.clone(),
                    link: r["value"].as_str().ok_or("Missing link")?.to_owned(),
                    interface: a["name"].as_str().ok_or("Missing adapter")?.to_owned(),
                    ip: a["ip"].as_str().ok_or("Missing IPv4")?.to_owned(),
                    dns: a["dns"].as_str().unwrap_or("").into(),
                    vpn,
                    direct,
                    apps: req.apps.clone(),
                    separate_udp: req.separate_udp,
                })?);
                message = format!("SOCKS5 ready · VPN {vpn}  /  Direct {direct}");
                if !req.restart && v2path_engine::runtime::routes_discord(&req.apps) {
                    message.push_str("\nRestart Discord once to move existing voice and stream sockets to this route.");
                }
                if req.restart
                    && req
                        .apps
                        .split(',')
                        .any(|n| n.trim().eq_ignore_ascii_case("discord.exe"))
                    && system::restart().is_err()
                {
                    message.push_str("\nDiscord restart failed")
                }
            }
            "restart" => {
                system::restart()?;
                message = "Discord restarted".into()
            }
            "update" => return system::update(),
            "backup" | "restore" | "dns" => return system::hosts(&req.action, req.vpn.parse()?),
            _ => (),
        }
        if req.action != "refresh" {
            if let Some(a) = self.adapters.get(req.adapter as usize) {
                self.settings["adapter"] = a["name"].clone()
            }
            self.settings["config_id"] = self
                .records
                .get(self.selected as usize)
                .map(|r| r["id"].clone())
                .unwrap_or(V::Null);
            self.settings["routing_processes"] = json!(req.apps);
            self.settings["socks_port"] = json!(req.vpn.parse::<u16>().ok());
            self.settings["direct_socks_port"] = json!(req.direct.parse::<u16>().ok());
            self.settings["discord_auto_restart"] = json!(req.restart);
            self.settings["separate_udp"] = json!(req.separate_udp);
            save(&settings, &self.settings)?;
        }
        Ok(message)
    }
}
fn request(ui: &Desktop, action: &str, index: i32) -> Request {
    Request {
        action: action.into(),
        index,
        adapter: ui.get_adapter(),
        vpn: ui.get_vpn().to_string(),
        direct: ui.get_direct().to_string(),
        apps: ui.get_apps().to_string(),
        restart: ui.get_restart(),
        separate_udp: ui.get_separate_udp(),
    }
}
fn main() -> Result<()> {
    let dir = std::env::current_exe()?
        .parent()
        .ok_or("No installation folder")?
        .to_owned();
    fs::create_dir_all(dir.join("configs"))?;
    fs::create_dir_all(dir.join("runtime"))?;
    let settings = load(&dir.join("runtime/gui-settings.json"))?;
    let records = load(&dir.join("configs/library.json"))?["configs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let selected = records
        .iter()
        .position(|r| r["id"] == settings["config_id"])
        .map_or(if records.is_empty() { -1 } else { 0 }, |i| i as i32);
    let ui = Desktop::new()?;
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    #[cfg(feature = "image")]
    if std::env::args().any(|a| a == "--snapshot" || a == "--preview") {
        ui.set_adapters(model(vec![
            "Wi-Fi  ·  192.168.70.173".into(),
            "Ethernet  ·  192.168.1.102".into(),
        ]));
        ui.set_adapter(0);
        ui.set_profiles(model(vec![
            Row {
                name: "Frankfurt".into(),
                detail: "edge.example:443 · VLESS · REALITY".into(),
            },
            Row {
                name: "Stockholm".into(),
                detail: "relay.example:443 · Hysteria 2".into(),
            },
        ]));
        ui.set_selected(0);
        ui.set_logs("Ready to connect".into());
        if std::env::args().any(|a| a == "--preview") {
            ui.set_window_title("V2Path — Obsidian preview (offline)".into());
            let weak = ui.as_weak();
            ui.on_choose(move |i| {
                if let Some(ui) = weak.upgrade() {
                    ui.set_selected(i);
                }
            });
            let weak = ui.as_weak();
            ui.on_action(move |action| {
                if let Some(ui) = weak.upgrade() {
                    if action == "toggle" {
                        ui.set_connected(!ui.get_connected());
                    }
                    ui.set_logs("Theme preview only. Your VPN connection is unchanged.".into());
                }
            });
            ui.set_logs("Theme preview only. Your VPN connection is unchanged.".into());
            ui.run()?;
            return Ok(());
        }
        let w = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(650), move || {
            if let Some(ui) = w.upgrade() {
                if let Ok(buf) = ui.window().take_snapshot() {
                    let _ = image::save_buffer(
                        "target/preview.png",
                        buf.as_bytes(),
                        buf.width(),
                        buf.height(),
                        image::ColorType::Rgba8,
                    );
                }
                let _ = ui.hide();
            }
        });
        ui.run()?;
        return Ok(());
    }
    if let Some(s) = settings["routing_processes"].as_str() {
        ui.set_apps(s.into())
    }
    if let Some(s) = settings["socks_port"].as_u64() {
        ui.set_vpn(s.to_string().into())
    }
    if let Some(s) = settings["direct_socks_port"].as_u64() {
        ui.set_direct(s.to_string().into())
    }
    ui.set_restart(settings["discord_auto_restart"].as_bool().unwrap_or(true));
    if let Some(enabled) = settings["separate_udp"].as_bool() {
        ui.set_separate_udp(enabled);
    }
    let mut state = State {
        dir,
        settings,
        records,
        adapters: vec![],
        selected,
        active: None,
    };
    let Some(_instance) = system::instance(&ui)? else {
        return Ok(());
    };
    let (tx, rx) = mpsc::channel::<Request>();
    let shutdown = tx.clone();
    let weak = ui.as_weak();
    let worker = thread::spawn(move || {
        let mut first_render = true;
        loop {
            let req = match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(r) => r,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => {
                    if let Some(active) = state.active.as_ref() {
                        let lines = active.logs();
                        if !lines.is_empty() {
                            let _ = weak.upgrade_in_event_loop(move |ui| log(&ui, &lines));
                        }
                    }
                    if state.active.as_mut().is_some_and(|s| !s.healthy()) {
                        state.active = None;
                        let _ = weak.upgrade_in_event_loop(|ui| {
                            ui.set_connected(false);
                            log(&ui, "Routing stopped unexpectedly")
                        });
                    }
                    continue;
                }
            };
            if req.action == "exit" {
                break;
            }
            let refresh = req.action == "refresh";
            let refresh_rows = first_render || matches!(req.action.as_str(), "remove" | "import");
            let refresh_hosts = first_render
                || matches!(
                    req.action.as_str(),
                    "backup" | "restore" | "dns" | "refresh"
                );
            first_render = false;
            let browse = req.action == "browse";
            let result = if browse {
                ps(
                    "Add-Type -AssemblyName System.Windows.Forms;$f=New-Object Windows.Forms.OpenFileDialog;$f.Filter='Programs|*.exe';if($f.ShowDialog() -eq 'OK'){[IO.Path]::GetFileName($f.FileName)}",
                )
            } else {
                state.handle(req)
            };
            let selected = state.selected;
            let connected = state.active.is_some();
            let adapter = state
                .adapters
                .iter()
                .position(|a| a["name"] == state.settings["adapter"])
                .map_or(-1, |i| i as i32);
            let adapters = refresh.then(|| {
                state
                    .adapters
                    .iter()
                    .map(|a| {
                        format!(
                            "{}  ·  {}",
                            a["name"].as_str().unwrap_or(""),
                            a["ip"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
            });
            let rows = refresh_rows.then(|| {
                state
                    .records
                    .iter()
                    .map(|r| {
                        (
                            r["name"].as_str().unwrap_or("Profile").to_owned(),
                            profiles::parse(r["value"].as_str().unwrap_or(""))
                                .map_or("Unsupported profile".into(), |p| p.endpoint),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            let hosts = refresh_hosts.then(system::status);
            if weak
                .upgrade_in_event_loop(move |ui| {
                    if let Some(adapters) = adapters {
                        ui.set_adapters(model(
                            adapters.into_iter().map(SharedString::from).collect(),
                        ));
                        ui.set_adapter(adapter);
                    }
                    if let Some(rows) = rows {
                        ui.set_profiles(model(
                            rows.into_iter()
                                .map(|(n, d)| Row {
                                    name: n.into(),
                                    detail: d.into(),
                                })
                                .collect(),
                        ));
                    }
                    ui.set_selected(selected);
                    ui.set_connected(connected);
                    if let Some((backup, fixed)) = hosts {
                        ui.set_backup(backup);
                        ui.set_fixed(fixed);
                    }
                    ui.set_busy(false);
                    match result {
                        Ok(s) if browse => {
                            if !s.is_empty() {
                                ui.set_apps(
                                    format!("{}, {}", ui.get_apps(), s)
                                        .trim_start_matches(", ")
                                        .into(),
                                )
                            }
                        }
                        Ok(s) => log(&ui, &s),
                        Err(e) => log(&ui, &format!("Error: {e}")),
                    }
                })
                .is_err()
            {
                break;
            }
        }
    });
    let weak = ui.as_weak();
    let sender = tx.clone();
    ui.on_action(move |action| {
        if let Some(ui) = weak.upgrade() {
            if action == "copy" {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(ui.get_logs().to_string());
                }
                return;
            }
            if !ui.get_busy() {
                ui.set_busy(true);
                let _ = sender.send(request(&ui, &action, -1));
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_choose(move |i| {
        if let Some(ui) = weak.upgrade()
            && !ui.get_busy()
            && i != ui.get_selected()
        {
            ui.set_busy(true);
            let _ = tx.send(request(&ui, "choose", i));
        }
    });
    ui.invoke_action("refresh".into());
    let _tray = system::tray(&ui)?;
    ui.show()?;
    slint::run_event_loop_until_quit()?;
    let _ = shutdown.send(request(&ui, "exit", -1));
    ui.hide()?;
    drop(ui);
    let _ = worker.join();
    Ok(())
}
