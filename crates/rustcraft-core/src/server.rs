use crate::paths::RustCraftPaths;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static WATCHED_SERVERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostedServerInfo {
    pub id: String,
    pub path: String,
    pub running: bool,
    pub port: u16,
    pub world: String,
    pub status_summary: String,
    pub tps: Option<f64>,
    pub players: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateServerRequest {
    pub id: String,
    pub world: String,
    pub seed: Option<String>,
    pub port: u16,
    pub offline: bool,
    pub whitelist: bool,
    pub op_name: Option<String>,
    #[serde(default)]
    pub motd: Option<String>,
    #[serde(default)]
    pub max_players: Option<u32>,
    #[serde(default)]
    pub game_mode: Option<String>,
    #[serde(default)]
    pub difficulty: Option<String>,
    #[serde(default)]
    pub hardcore: Option<bool>,
    #[serde(default)]
    pub level_type: Option<String>,
    #[serde(default)]
    pub view_distance: Option<u32>,
    #[serde(default)]
    pub low_memory: Option<bool>,
    #[serde(default)]
    pub parallel_tick: Option<bool>,
    #[serde(default)]
    pub legacy_combat: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerSettings {
    pub motd: String,
    pub port: u16,
    pub max_players: u32,
    pub online_mode: bool,
    pub whitelist: bool,
    pub view_distance: u32,
    pub simulation_distance: u32,
    pub accept_older_clients: bool,
    pub world_name: String,
    pub game_mode: String,
    pub difficulty: String,
    pub hardcore: bool,
    pub generate_structures: bool,
    pub low_memory: bool,
    pub parallel_tick: bool,
    pub legacy_combat: bool,
    #[serde(default)]
    pub villager_lobotomize: bool,
    #[serde(default = "default_max_collisions")]
    pub max_collisions: u32,
    #[serde(default = "default_max_ticking")]
    pub max_viewed_ticking_chunks: u32,
}

fn default_max_collisions() -> u32 { 8 }
fn default_max_ticking() -> u32 { 441 }

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            motd: "A RustCraft Horizon Server".to_string(),
            port: 25565,
            max_players: 20,
            online_mode: false,
            whitelist: false,
            view_distance: 10,
            simulation_distance: 10,
            accept_older_clients: false,
            world_name: "world".to_string(),
            game_mode: "survival".to_string(),
            difficulty: "normal".to_string(),
            hardcore: false,
            generate_structures: true,
            low_memory: false,
            parallel_tick: true,
            legacy_combat: false,
            villager_lobotomize: false,
            max_collisions: 8,
            max_viewed_ticking_chunks: 441,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerContentItem {
    pub name: String,
    pub file_name: String,
    pub enabled: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerPingResult {
    pub id: String,
    pub online: bool,
    pub latency_ms: Option<u64>,
}

/// Detects the machine's primary local LAN IPv4 address without external traffic.
pub fn detect_lan_ip() -> String {
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = socket.local_addr() {
                return addr.ip().to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

/// Checks whether a remote/local Minecraft/Horizon server TCP port is reachable and measures latency.
pub fn ping_server(id: &str, address: &str, port: u16) -> ServerPingResult {
    let target = format!("{}:{}", address, port);
    let start = Instant::now();
    let online = target
        .to_socket_addrs()
        .ok()
        .and_then(|mut addrs| addrs.next())
        .map(|sock| TcpStream::connect_timeout(&sock, Duration::from_millis(1200)).is_ok())
        .unwrap_or(false);

    ServerPingResult {
        id: id.to_string(),
        online,
        latency_ms: if online {
            Some(start.elapsed().as_millis() as u64)
        } else {
            None
        },
    }
}

pub fn list_hosted_servers(paths: &RustCraftPaths) -> Vec<HostedServerInfo> {
    let servers_root = paths.servers_dir();
    let mut list = Vec::new();
    let Ok(entries) = fs::read_dir(&servers_root) else {
        return list;
    };

    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        let (port, world) = parse_server_toml(&dir.join("server.toml"));
        let (running, status_summary, tps, players) = query_server_status(paths, &dir);
        if running {
            ensure_chat_command_watcher(paths.clone(), id.clone());
        }

        list.push(HostedServerInfo {
            id,
            path: dir.to_string_lossy().to_string(),
            running,
            port,
            world,
            status_summary,
            tps,
            players,
        });
    }

    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

fn parse_server_toml(path: &std::path::Path) -> (u16, String) {
    let mut port = 25565u16;
    let mut world = "world".to_string();
    if let Ok(content) = fs::read_to_string(path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("port") {
                if let Some(val) = rest.split('=').nth(1) {
                    if let Ok(p) = val.trim().parse::<u16>() {
                        port = p;
                    }
                }
            } else if let Some(rest) = trimmed.strip_prefix("world") {
                if let Some(val) = rest.split('=').nth(1) {
                    let clean = val.trim().trim_matches('"').trim_matches('\'');
                    if !clean.is_empty() {
                        world = clean.to_string();
                    }
                }
            }
        }
    }
    (port, world)
}

fn query_server_status(
    paths: &RustCraftPaths,
    dir: &std::path::Path,
) -> (bool, String, Option<f64>, Option<u32>) {
    let exe = paths.horizon_server_exe();
    if !exe.exists() {
        return (false, "Engine not installed".to_string(), None, None);
    }

    let mut cmd = Command::new(&exe);
    cmd.arg("--dir")
        .arg(dir)
        .arg("status")
        .arg("--json")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match cmd.output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                let running = if let Some(phase) = v.get("phase").and_then(|s| s.as_str()) {
                    matches!(phase, "running" | "starting" | "online" | "ready")
                } else {
                    v.get("running")
                        .or_else(|| v.get("up"))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false)
                };
                let tps = v.get("tps").and_then(|n| n.as_f64());
                let players = v
                    .get("players")
                    .and_then(|n| n.as_u64())
                    .map(|n| n as u32);
                let summary = if running {
                    format!(
                        "Online{}",
                        tps.map(|t| format!(" • {:.1} TPS", t)).unwrap_or_default()
                    )
                } else {
                    "Stopped".to_string()
                };
                return (running, summary, tps, players);
            }
            if out.status.success() {
                (true, "Online".to_string(), None, None)
            } else {
                (false, "Stopped".to_string(), None, None)
            }
        }
        Err(_) => (false, "Stopped".to_string(), None, None),
    }
}

pub fn create_hosted_server(
    paths: &RustCraftPaths,
    req: &CreateServerRequest,
) -> Result<String, String> {
    let exe = paths.horizon_server_exe();
    if !exe.exists() {
        return Err("Horizon Engine is not installed. Download it first.".to_string());
    }
    let clean_id: String = req
        .id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if clean_id.is_empty() {
        return Err("Server name cannot be empty".to_string());
    }

    let dir = paths.servers_dir().join(&clean_id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let mut cmd = Command::new(&exe);
    cmd.current_dir(paths.engine_dir())
        .arg("--dir")
        .arg(&dir)
        .arg("init")
        .arg("--eula")
        .arg("--yes")
        .arg("--world")
        .arg(if req.world.trim().is_empty() {
            "world"
        } else {
            req.world.trim()
        })
        .arg("--port")
        .arg(req.port.to_string());

    if req.offline {
        cmd.arg("--offline");
    }
    if req.whitelist {
        cmd.arg("--whitelist");
    } else {
        cmd.arg("--no-whitelist");
    }
    if let Some(ref seed) = req.seed {
        if !seed.trim().is_empty() {
            cmd.arg("--seed").arg(seed.trim());
        }
    }
    if let Some(ref op) = req.op_name {
        if !op.trim().is_empty() {
            cmd.arg("--op").arg(op.trim());
        }
    }

    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to initialize server: {}", e))?;

    if out.status.success() {
        ensure_server_toml_engine_paths(paths, &dir);
        // Apply any custom wizard settings into server.toml right away
        if let Ok(mut settings) = read_server_settings(paths, &clean_id) {
            if let Some(ref motd) = req.motd {
                if !motd.trim().is_empty() {
                    settings.motd = motd.trim().to_string();
                }
            }
            if let Some(mp) = req.max_players {
                settings.max_players = mp.clamp(1, 500);
            }
            if let Some(ref gm) = req.game_mode {
                settings.game_mode = gm.clone();
            }
            if let Some(ref diff) = req.difficulty {
                settings.difficulty = diff.clone();
            }
            if let Some(hc) = req.hardcore {
                settings.hardcore = hc;
            }
            if let Some(vd) = req.view_distance {
                settings.view_distance = vd.clamp(2, 32);
            }
            if let Some(lm) = req.low_memory {
                settings.low_memory = lm;
            }
            if let Some(pt) = req.parallel_tick {
                settings.parallel_tick = pt;
            }
            if let Some(lc) = req.legacy_combat {
                settings.legacy_combat = lc;
            }
            let _ = write_server_settings(paths, &clean_id, &settings);
        }
        let _ = fs::create_dir_all(dir.join("mods"));
        let _ = fs::create_dir_all(dir.join("resourcepacks"));
        Ok(clean_id)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("horizon-server init failed ({})", out.status)
        })
    }
}

pub fn server_action(paths: &RustCraftPaths, id: &str, action: &str) -> Result<String, String> {
    let exe = paths.horizon_server_exe();
    if !exe.exists() {
        return Err("Horizon Engine is not installed.".to_string());
    }
    let dir = paths.servers_dir().join(id);
    if !dir.exists() {
        return Err("Server directory not found.".to_string());
    }

    let allowed = ["start", "stop", "restart", "backup"];
    if !allowed.contains(&action) {
        return Err(format!("Unsupported server action: {}", action));
    }

    if action == "start" || action == "restart" {
        ensure_server_toml_engine_paths(paths, &dir);
    }

    let mut cmd = Command::new(&exe);
    cmd.current_dir(paths.engine_dir())
        .arg("--dir")
        .arg(&dir)
        .arg(action)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        if action == "start" || action == "restart" {
            ensure_chat_command_watcher(paths.clone(), id.to_string());
        }
        Ok(if !stdout.is_empty() {
            stdout
        } else {
            format!("Server '{}' {} succeeded.", id, action)
        })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

/// Starts a lightweight background log watcher for a running server so OPs can type
/// `!revive <name>` or `!revice <name>` directly in **in-game Minecraft chat** to revive
/// dead Hardcore players (vanilla/Horizon blocks unregistered `/slash` commands in chat).
pub fn ensure_chat_command_watcher(paths: RustCraftPaths, id: String) {
    let set = WATCHED_SERVERS.get_or_init(|| Mutex::new(HashSet::new()));
    {
        let mut guard = set.lock().unwrap();
        if !guard.insert(id.clone()) {
            return;
        }
    }

    std::thread::spawn(move || {
        let log_file = paths.servers_dir().join(&id).join("logs").join("supervisor.log");
        let latest_log = paths.servers_dir().join(&id).join("logs").join("latest.log");
        let mut last_sup_len = fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
        let mut last_lat_len = fs::metadata(&latest_log).map(|m| m.len()).unwrap_or(0);

        loop {
            std::thread::sleep(Duration::from_millis(700));
            let dir = paths.servers_dir().join(&id);
            if !dir.exists() {
                break;
            }

            for (path, offset) in [(&log_file, &mut last_sup_len), (&latest_log, &mut last_lat_len)] {
                let Ok(meta) = fs::metadata(path) else { continue };
                let len = meta.len();
                if len < *offset {
                    *offset = 0;
                }
                if len > *offset {
                    if let Ok(mut f) = fs::File::open(path) {
                        use std::io::{Read, Seek, SeekFrom};
                        if f.seek(SeekFrom::Start(*offset)).is_ok() {
                            let mut buf = String::new();
                            if f.read_to_string(&mut buf).is_ok() {
                                *offset = len;
                                for line in buf.lines() {
                                    handle_chat_line(&paths, &id, line);
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(set) = WATCHED_SERVERS.get() {
            set.lock().unwrap().remove(&id);
        }
    });
}

fn is_server_op(paths: &RustCraftPaths, id: &str, player: &str) -> bool {
    let ops_path = paths.servers_dir().join(id).join("ops.json");
    let Ok(txt) = fs::read_to_string(ops_path) else {
        return true; // If ops.json doesn't exist yet, allow
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) else {
        return false;
    };
    val.as_array()
        .map(|arr| {
            arr.iter().any(|entry| {
                entry["name"]
                    .as_str()
                    .map(|n| n.eq_ignore_ascii_case(player))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn handle_chat_line(paths: &RustCraftPaths, id: &str, line: &str) {
    // Match standard Minecraft chat format: `<PlayerName> !revive Target` or `<PlayerName> !revice Target`
    let Some(lt) = line.find('<') else { return };
    let rest = &line[lt + 1..];
    let Some(gt) = rest.find('>') else { return };
    let sender = rest[..gt].trim();
    let msg = rest[gt + 1..].trim();
    let lower = msg.to_lowercase();

    for prefix in ["!revive ", "!revice "] {
        if lower.starts_with(prefix) {
            let target = msg[prefix.len()..].split_whitespace().next().unwrap_or("");
            if !target.is_empty() && is_server_op(paths, id, sender) {
                let _ = revive_hardcore_player(paths, id, target);
            }
            break;
        }
    }
}

pub fn server_cmd(paths: &RustCraftPaths, id: &str, command_str: &str) -> Result<String, String> {
    let trimmed = command_str.trim();
    let lower = trimmed.to_lowercase();
    // Support custom `/revive <name>` and `/revice <name>` Hardcore revive commands directly from console
    for prefix in ["/revive ", "revive ", "/revice ", "revice "] {
        if lower.starts_with(prefix) {
            let player = trimmed[prefix.len()..].trim();
            return revive_hardcore_player(paths, id, player);
        }
    }

    let exe = paths.horizon_server_exe();
    let dir = paths.servers_dir().join(id);
    let mut cmd = Command::new(&exe);
    cmd.arg("--dir").arg(&dir).arg("cmd");
    let clean_cmd = trimmed.trim_start_matches('/');
    for part in clean_cmd.split_whitespace() {
        cmd.arg(part);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

pub fn server_logs(paths: &RustCraftPaths, id: &str, lines: usize) -> Result<String, String> {
    let exe = paths.horizon_server_exe();
    let dir = paths.servers_dir().join(id);
    let mut cmd = Command::new(&exe);
    cmd.arg("--dir")
        .arg(&dir)
        .arg("logs")
        .arg("-n")
        .arg(lines.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if !stdout.trim().is_empty() {
        Ok(stdout)
    } else {
        let log_file = dir.join("logs").join("supervisor.log");
        Ok(fs::read_to_string(log_file).unwrap_or_else(|_| "No server logs yet.".to_string()))
    }
}

pub fn delete_hosted_server(paths: &RustCraftPaths, id: &str) -> Result<(), String> {
    let _ = server_action(paths, id, "stop");
    let dir = paths.servers_dir().join(id);
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Ensures `[engine]` in `server.toml` points to RustCraft's managed `horizon-client.exe`
/// and prepared `resources/26.4` directory so `horizon-server start` works on the first click.
fn ensure_server_toml_engine_paths(paths: &RustCraftPaths, server_dir: &std::path::Path) {
    let toml_path = server_dir.join("server.toml");
    let Ok(content) = fs::read_to_string(&toml_path) else {
        return;
    };
    let res_str = paths
        .resources_dir()
        .to_string_lossy()
        .replace('\\', "/");
    let cli_str = paths
        .horizon_client_exe()
        .to_string_lossy()
        .replace('\\', "/");

    let mut out = Vec::new();
    let mut in_engine = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_engine = trimmed == "[engine]";
        }
        if in_engine && trimmed.starts_with("resources = \"\"") {
            out.push(format!("resources = \"{}\"", res_str));
        } else if in_engine && trimmed.starts_with("path = \"\"") {
            out.push(format!("path = \"{}\"", cli_str));
        } else {
            out.push(line.to_string());
        }
    }
    let _ = fs::write(&toml_path, out.join("\n"));
}

pub fn read_server_settings(paths: &RustCraftPaths, id: &str) -> Result<ServerSettings, String> {
    let toml_path = paths.servers_dir().join(id).join("server.toml");
    let content = fs::read_to_string(&toml_path)
        .map_err(|e| format!("Cannot read server.toml: {}", e))?;

    let mut s = ServerSettings::default();
    let mut section = String::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_string();
            continue;
        }
        let Some((k, raw_v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = raw_v
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim_matches('\'');

        match (section.as_str(), key) {
            ("[server]", "motd") => s.motd = val.to_string(),
            ("[server]", "port") => {
                if let Ok(n) = val.parse() { s.port = n; }
            }
            ("[server]", "max_players") => {
                if let Ok(n) = val.parse() { s.max_players = n; }
            }
            ("[server]", "online_mode") => s.online_mode = val == "true",
            ("[server]", "whitelist") => s.whitelist = val == "true",
            ("[server]", "view_distance") => {
                if let Ok(n) = val.parse() { s.view_distance = n; }
            }
            ("[server]", "simulation_distance") => {
                if let Ok(n) = val.parse() { s.simulation_distance = n; }
            }
            ("[server]", "accept_older_clients") => s.accept_older_clients = val == "true",
            ("[server]", "max_viewed_ticking_chunks") => {
                if let Ok(n) = val.parse() { s.max_viewed_ticking_chunks = n; }
            }
            ("[world]", "name") => s.world_name = val.to_string(),
            ("[world]", "game_mode") => s.game_mode = val.to_string(),
            ("[world]", "difficulty") => s.difficulty = val.to_string(),
            ("[world]", "hardcore") => s.hardcore = val == "true",
            ("[world]", "generate_structures") => s.generate_structures = val == "true",
            ("[engine]", "low_memory") => s.low_memory = val == "true",
            ("[engine]", "parallel_tick") => s.parallel_tick = val == "true",
            ("[combat]", "legacy") => s.legacy_combat = val == "true",
            ("[entities]", "villager_lobotomize") => s.villager_lobotomize = val == "true",
            ("[entities]", "max_collisions") => {
                if let Ok(n) = val.parse() { s.max_collisions = n; }
            }
            _ => {}
        }
    }
    Ok(s)
}

pub fn write_server_settings(
    paths: &RustCraftPaths,
    id: &str,
    s: &ServerSettings,
) -> Result<(), String> {
    let toml_path = paths.servers_dir().join(id).join("server.toml");
    let content = fs::read_to_string(&toml_path)
        .map_err(|e| format!("Cannot read server.toml: {}", e))?;

    let mut out = Vec::new();
    let mut section = String::new();
    let mut saw_combat_section = false;
    let mut wrote_legacy = false;
    let mut saw_entities_section = false;
    let mut wrote_villager = false;
    let mut wrote_collisions = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_string();
            if section == "[combat]" {
                saw_combat_section = true;
            } else if section == "[entities]" {
                saw_entities_section = true;
            }
            out.push(line.to_string());
            continue;
        }
        if !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once('=') {
                let key = k.trim();
                let replacement: Option<String> = match (section.as_str(), key) {
                    ("[server]", "motd") => Some(format!("motd = \"{}\"", s.motd.replace('"', "\\\""))),
                    ("[server]", "port") => Some(format!("port = {}", s.port)),
                    ("[server]", "max_players") => Some(format!("max_players = {}", s.max_players)),
                    ("[server]", "online_mode") => Some(format!("online_mode = {}", s.online_mode)),
                    ("[server]", "whitelist") => Some(format!("whitelist = {}", s.whitelist)),
                    ("[server]", "view_distance") => Some(format!("view_distance = {}", s.view_distance)),
                    ("[server]", "simulation_distance") => Some(format!("simulation_distance = {}", s.simulation_distance)),
                    ("[server]", "accept_older_clients") => Some(format!("accept_older_clients = {}", s.accept_older_clients)),
                    ("[server]", "max_viewed_ticking_chunks") => Some(format!("max_viewed_ticking_chunks = {}", s.max_viewed_ticking_chunks)),
                    ("[world]", "game_mode") => Some(format!("game_mode = \"{}\"", s.game_mode)),
                    ("[world]", "difficulty") => Some(format!("difficulty = \"{}\"", s.difficulty)),
                    ("[world]", "hardcore") => Some(format!("hardcore = {}", s.hardcore)),
                    ("[world]", "generate_structures") => Some(format!("generate_structures = {}", s.generate_structures)),
                    ("[engine]", "low_memory") => Some(format!("low_memory = {}", s.low_memory)),
                    ("[engine]", "parallel_tick") => Some(format!("parallel_tick = {}", s.parallel_tick)),
                    ("[combat]", "legacy") => {
                        wrote_legacy = true;
                        Some(format!("legacy = {}", s.legacy_combat))
                    }
                    ("[entities]", "villager_lobotomize") => {
                        wrote_villager = true;
                        Some(format!("villager_lobotomize = {}", s.villager_lobotomize))
                    }
                    ("[entities]", "max_collisions") => {
                        wrote_collisions = true;
                        Some(format!("max_collisions = {}", s.max_collisions))
                    }
                    _ => None,
                };
                if let Some(rep) = replacement {
                    out.push(rep);
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }

    if s.legacy_combat && !saw_combat_section && !wrote_legacy {
        out.push(String::new());
        out.push("[combat]".to_string());
        out.push("legacy = true".to_string());
    }
    if (s.villager_lobotomize || s.max_collisions != 0) && !saw_entities_section && !wrote_villager && !wrote_collisions {
        out.push(String::new());
        out.push("[entities]".to_string());
        out.push(format!("villager_lobotomize = {}", s.villager_lobotomize));
        out.push(format!("max_collisions = {}", s.max_collisions));
    }

    fs::write(&toml_path, out.join("\n")).map_err(|e| e.to_string())
}

/// Revives a player on a Hardcore server by switching them from Spectator back to Survival
/// and granting brief regeneration via `horizon-server cmd`.
pub fn revive_hardcore_player(
    paths: &RustCraftPaths,
    id: &str,
    player_name: &str,
) -> Result<String, String> {
    let player = player_name.trim();
    if player.is_empty() || player.contains(char::is_whitespace) {
        return Err("Enter a valid player username (no spaces).".to_string());
    }
    let r1 = server_cmd(paths, id, &format!("gamemode survival {}", player))?;
    let _ = server_cmd(
        paths,
        id,
        &format!("effect give {} minecraft:regeneration 5 2", player),
    );
    let _ = server_cmd(
        paths,
        id,
        &format!("say {} has been revived!", player),
    );
    Ok(if r1.is_empty() {
        format!("Revived '{}' back into Survival mode!", player)
    } else {
        r1
    })
}

fn server_content_dir(paths: &RustCraftPaths, id: &str, kind: &str) -> Result<std::path::PathBuf, String> {
    let dir = match kind {
        "mod" => paths.servers_dir().join(id).join("horizon-mods"),
        "resourcepack" => paths.servers_dir().join(id).join("resourcepacks"),
        "datapack" => {
            let world_name = read_server_settings(paths, id)
                .map(|s| s.world_name)
                .unwrap_or_else(|_| "world".to_string());
            let clean_world = if world_name.trim().is_empty() {
                "world".to_string()
            } else {
                world_name.trim().to_string()
            };
            paths.servers_dir().join(id).join(clean_world).join("datapacks")
        }
        _ => return Err("Invalid server content kind".to_string()),
    };
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn list_server_content(
    paths: &RustCraftPaths,
    id: &str,
    kind: &str,
) -> Result<Vec<ServerContentItem>, String> {
    let dir = server_content_dir(paths, id, kind)?;
    let mut items = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let _p = entry.path();
            let file_name = entry.file_name().to_string_lossy().to_string();
            if file_name.starts_with('.') {
                continue;
            }
            let enabled = !file_name.ends_with(".disabled");
            let name = file_name
                .trim_end_matches(".disabled")
                .trim_end_matches(".hmod")
                .trim_end_matches(".wasm")
                .trim_end_matches(".zip")
                .to_string();
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            items.push(ServerContentItem {
                name,
                file_name,
                enabled,
                size_bytes,
            });
        }
    }
    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(items)
}

pub fn toggle_server_content(
    paths: &RustCraftPaths,
    id: &str,
    kind: &str,
    file_name: &str,
) -> Result<bool, String> {
    if file_name.contains("..") || file_name.contains('/') || file_name.contains('\\') {
        return Err("Invalid filename".to_string());
    }
    let dir = server_content_dir(paths, id, kind)?;
    let cur = dir.join(file_name);
    let (next_name, enabled) = if file_name.ends_with(".disabled") {
        (file_name.trim_end_matches(".disabled").to_string(), true)
    } else {
        (format!("{}.disabled", file_name), false)
    };
    fs::rename(cur, dir.join(next_name)).map_err(|e| e.to_string())?;
    if kind == "mod" {
        crate::content::sync_horizon_mods_txt(&paths.servers_dir().join(id), &dir);
    }
    Ok(enabled)
}

pub fn delete_server_content(
    paths: &RustCraftPaths,
    id: &str,
    kind: &str,
    file_name: &str,
) -> Result<(), String> {
    if file_name.contains("..") || file_name.contains('/') || file_name.contains('\\') {
        return Err("Invalid filename".to_string());
    }
    let dir = server_content_dir(paths, id, kind)?;
    let target = dir.join(file_name);
    let res = if target.is_dir() {
        fs::remove_dir_all(target).map_err(|e| e.to_string())
    } else {
        fs::remove_file(target).map_err(|e| e.to_string())
    };
    if res.is_ok() && kind == "mod" {
        crate::content::sync_horizon_mods_txt(&paths.servers_dir().join(id), &dir);
    }
    res
}

pub fn import_server_content(
    paths: &RustCraftPaths,
    id: &str,
    kind: &str,
    src: &std::path::Path,
) -> Result<String, String> {
    let dir = server_content_dir(paths, id, kind)?;
    let fname = src
        .file_name()
        .ok_or("Invalid file")?
        .to_string_lossy()
        .to_string();
    fs::copy(src, dir.join(&fname)).map_err(|e| e.to_string())?;
    if kind == "mod" {
        crate::content::sync_horizon_mods_txt(&paths.servers_dir().join(id), &dir);
    }
    Ok(fname)
}
