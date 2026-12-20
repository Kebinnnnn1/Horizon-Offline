use crate::paths::RustCraftPaths;
use serde::{Deserialize, Serialize};
use std::fs;
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
        Ok(if !stdout.is_empty() {
            stdout
        } else {
            format!("Server '{}' {} succeeded.", id, action)
        })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

pub fn server_cmd(paths: &RustCraftPaths, id: &str, command_str: &str) -> Result<String, String> {
    let exe = paths.horizon_server_exe();
    let dir = paths.servers_dir().join(id);
    let mut cmd = Command::new(&exe);
    cmd.arg("--dir").arg(&dir).arg("cmd");
    for part in command_str.split_whitespace() {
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
