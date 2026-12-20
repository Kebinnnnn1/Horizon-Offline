#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rustcraft_core::config::{
    load_saved_servers, save_saved_servers, LauncherConfig, SavedServer,
};
use rustcraft_core::content::{
    backup_world, delete_content, delete_world, import_content_file, list_content, list_worlds,
    toggle_content,
};
use rustcraft_core::engine::{
    check_engine_status, download_and_install_engine, launch_client, run_prepare_resources,
    LaunchRequest,
};
use rustcraft_core::local_http::start_local_ui_server;
use rustcraft_core::paths::RustCraftPaths;
use rustcraft_core::piston::{download_piston_26_4, fetch_piston_26_4_info};
use rustcraft_core::playit::PlayitManager;
use rustcraft_core::server::{
    create_hosted_server, delete_hosted_server, delete_server_content, detect_lan_ip,
    import_server_content, list_hosted_servers, list_server_content, ping_server,
    read_server_settings, revive_hardcore_player, server_action, server_cmd, server_logs,
    toggle_server_content, write_server_settings, CreateServerRequest, ServerSettings,
};
use rustcraft_core::updater::{check_for_updates, download_and_apply_update};
use rustcraft_core::windows_ops::{
    add_firewall_rules, check_firewall_rules_exist, remove_firewall_rules,
};
use rustcraft_core::{APP_NAME, APP_VERSION, HORIZON_VERSION};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

const LAUNCHER_HTML: &str = include_str!("../ui/index.html");
const ICON_RGBA: &[u8] = include_bytes!("../../../assets/icon_32x32.rgba");

#[derive(Debug, Clone)]
enum UserEvent {
    WinMinimize,
    WinToggleMaximize,
    WinDrag,
    WinClose,
}

#[derive(Debug, Clone, Serialize, Default)]
struct TaskProgress {
    task: String,
    active: bool,
    fraction: f32,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
struct LogEntry {
    ts: String,
    level: String,  // "info" | "ok" | "warn" | "error"
    source: String, // "system" | "engine" | "prepare" | "client" | "server" | "playit"
    message: String,
}

struct AppState {
    paths: RustCraftPaths,
    config: Mutex<LauncherConfig>,
    playit: PlayitManager,
    progress: Mutex<TaskProgress>,
    logs: Mutex<Vec<LogEntry>>,
}

fn now_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

fn push_log(state: &AppState, level: &str, source: &str, message: impl Into<String>) {
    if let Ok(mut logs) = state.logs.lock() {
        if logs.len() >= 300 {
            logs.remove(0);
        }
        logs.push(LogEntry {
            ts: now_hms(),
            level: level.to_string(),
            source: source.to_string(),
            message: message.into(),
        });
    }
}

fn set_progress(state: &AppState, task: &str, active: bool, fraction: f32, message: &str) {
    if let Ok(mut p) = state.progress.lock() {
        p.task = task.to_string();
        p.active = active;
        if fraction >= 0.0 {
            p.fraction = fraction;
        }
        p.message = message.to_string();
    }
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn load_skin_data_url(paths: &RustCraftPaths) -> Option<String> {
    let skin_file = paths.player_dir().join("skin.png");
    let bytes = std::fs::read(&skin_file).ok()?;
    Some(format!("data:image/png;base64,{}", encode_base64(&bytes)))
}

fn main() -> wry::Result<()> {
    let paths = RustCraftPaths::new(RustCraftPaths::default_root());
    let _ = paths.ensure_scaffold();
    let cfg = LauncherConfig::load(&paths);
    let playit = PlayitManager::new(&paths);

    let state = Arc::new(AppState {
        paths,
        config: Mutex::new(cfg),
        playit,
        progress: Mutex::new(TaskProgress::default()),
        logs: Mutex::new(Vec::new()),
    });

    push_log(
        &state,
        "info",
        "system",
        format!(
            "RustCraft v{} initialized (root: {})",
            APP_VERSION,
            state.paths.root.to_string_lossy()
        ),
    );

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let icon = Icon::from_rgba(ICON_RGBA.to_vec(), 32, 32).ok();
    let window = WindowBuilder::new()
        .with_title(format!("{} — Horizon Rust Engine {}", APP_NAME, HORIZON_VERSION))
        .with_decorations(false)
        .with_window_icon(icon)
        .with_inner_size(LogicalSize::new(1240.0, 780.0))
        .with_min_inner_size(LogicalSize::new(960.0, 620.0))
        .build(&event_loop)
        .expect("Failed to create launcher window");

    let webview_data = state.paths.root.join("config").join("webview");
    let _ = std::fs::create_dir_all(&webview_data);
    let mut web_context = WebContext::new(Some(webview_data));

    let state_api = Arc::clone(&state);
    let proxy_api = proxy.clone();
    let url = start_local_ui_server(LAUNCHER_HTML, move |cmd, payload| {
        match cmd {
            "win_min" => {
                let _ = proxy_api.send_event(UserEvent::WinMinimize);
                return Ok(json!({ "ok": true }));
            }
            "win_max" => {
                let _ = proxy_api.send_event(UserEvent::WinToggleMaximize);
                return Ok(json!({ "ok": true }));
            }
            "win_drag" => {
                let _ = proxy_api.send_event(UserEvent::WinDrag);
                return Ok(json!({ "ok": true }));
            }
            "win_close" => {
                let _ = proxy_api.send_event(UserEvent::WinClose);
                return Ok(json!({ "ok": true }));
            }
            "apply_update" => {
                let launcher_url = payload["launcher_url"]
                    .as_str()
                    .ok_or_else(|| "Missing launcher download URL".to_string())?;
                let installer_url = payload["installer_url"].as_str();
                let st = Arc::clone(&state_api);
                push_log(&st, "info", "updater", "Downloading RustCraft app update...");
                set_progress(&st, "update", true, 0.02, "Starting app update...");
                let res = download_and_apply_update(&state_api.paths, launcher_url, installer_url, move |frac, text| {
                    set_progress(&st, "update", true, frac, &text);
                });
                match res {
                    Ok(_) => {
                        push_log(&state_api, "ok", "updater", "Update staged — restarting RustCraft...");
                        let _ = proxy_api.send_event(UserEvent::WinClose);
                        return Ok(json!({ "restarting": true }));
                    }
                    Err(e) => {
                        set_progress(&state_api, "update", false, 0.0, "Update failed — see Console Log");
                        push_log(&state_api, "error", "updater", e.clone());
                        return Err(e);
                    }
                }
            }
            _ => {}
        }
        let res = handle_api(&state_api, cmd, payload);
        if let Err(ref e) = res {
            push_log(&state_api, "error", cmd, e.clone());
        }
        res
    })
    .expect("Failed to start local UI server");

    let _webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_url(&url)
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::WinMinimize) => {
                window.set_minimized(true);
            }
            Event::UserEvent(UserEvent::WinToggleMaximize) => {
                window.set_maximized(!window.is_maximized());
            }
            Event::UserEvent(UserEvent::WinDrag) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(UserEvent::WinClose) => {
                let _ = state.playit.stop(&state.paths);
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let _ = state.playit.stop(&state.paths);
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

fn handle_api(state: &Arc<AppState>, cmd: &str, payload: &Value) -> Result<Value, String> {
    match cmd {
        "progress" => Ok(json!(state.progress.lock().unwrap().clone())),
        "check_update" => {
            let info = check_for_updates()?;
            push_log(
                state,
                if info.update_available { "ok" } else { "info" },
                "updater",
                format!(
                    "Update check ({}): current v{}, latest v{}",
                    info.source, info.current_version, info.latest_version
                ),
            );
            Ok(json!(info))
        }
        "logs" => Ok(json!(state.logs.lock().unwrap().clone())),
        "clear_logs" => {
            if let Ok(mut l) = state.logs.lock() {
                l.clear();
            }
            push_log(state, "info", "system", "Console log cleared.");
            Ok(json!(state.logs.lock().unwrap().clone()))
        }
        "get_skin" => Ok(json!({ "data_url": load_skin_data_url(&state.paths) })),
        "pick_skin" => {
            let picked = rfd::FileDialog::new()
                .set_title("Select Minecraft Skin (.png)")
                .add_filter("PNG Skin", &["png"])
                .pick_file();
            if let Some(src) = picked {
                let dest = state.paths.player_dir().join("skin.png");
                std::fs::create_dir_all(state.paths.player_dir()).map_err(|e| e.to_string())?;
                std::fs::copy(&src, &dest).map_err(|e| format!("Failed to save skin: {}", e))?;
                if let Ok(mut cfg) = state.config.lock() {
                    cfg.skin_path = Some(dest.to_string_lossy().to_string());
                    let _ = cfg.save(&state.paths);
                }
                push_log(
                    state,
                    "ok",
                    "profile",
                    format!("Updated skin from {}", src.file_name().unwrap_or_default().to_string_lossy()),
                );
                Ok(json!({ "data_url": load_skin_data_url(&state.paths) }))
            } else {
                Ok(json!({ "data_url": load_skin_data_url(&state.paths) }))
            }
        }
        "reset_skin" => {
            let skin_file = state.paths.player_dir().join("skin.png");
            let _ = std::fs::remove_file(&skin_file);
            if let Ok(mut cfg) = state.config.lock() {
                cfg.skin_path = None;
                let _ = cfg.save(&state.paths);
            }
            push_log(state, "info", "profile", "Skin reset to default.");
            Ok(json!({ "data_url": Value::Null }))
        }
        "get_overview" => {
            let cfg = state.config.lock().unwrap().clone();
            let engine = check_engine_status(&state.paths);
            let worlds = list_worlds(&state.paths);
            let servers = load_saved_servers(&state.paths);
            let hosted = list_hosted_servers(&state.paths);
            let playit = state.playit.snapshot(&state.paths);
            let lan_ip = detect_lan_ip();
            let firewall_active = check_firewall_rules_exist();
            let skin_data_url = load_skin_data_url(&state.paths);
            Ok(json!({
                "app_name": APP_NAME,
                "app_version": APP_VERSION,
                "horizon_version": HORIZON_VERSION,
                "config": cfg,
                "engine": engine,
                "worlds": worlds,
                "saved_servers": servers,
                "hosted_servers": hosted,
                "playit": playit,
                "lan_ip": lan_ip,
                "firewall_active": firewall_active,
                "skin_data_url": skin_data_url,
                "root": state.paths.root.to_string_lossy().to_string(),
            }))
        }
        "save_config" => {
            let new_cfg: LauncherConfig = serde_json::from_value(payload.clone())
                .map_err(|e| format!("Invalid config: {}", e))?;
            new_cfg.save(&state.paths)?;
            *state.config.lock().unwrap() = new_cfg.clone();
            Ok(json!(new_cfg))
        }
        "piston_info" => {
            let info = fetch_piston_26_4_info(&state.paths)?;
            Ok(json!(info))
        }
        "piston_download" => {
            let include_sounds = payload["include_sounds"].as_bool().unwrap_or(false);
            let st = Arc::clone(state);
            push_log(
                state,
                "info",
                "piston",
                format!(
                    "Downloading Minecraft 26.4 from Mojang Piston API (sounds: {})...",
                    if include_sounds { "on" } else { "off" }
                ),
            );
            set_progress(&st, "piston", true, 0.01, "Connecting to Piston Meta API...");
            let res = download_piston_26_4(&state.paths, include_sounds, move |frac, text| {
                set_progress(&st, "piston", true, frac, &text);
                if text.starts_with("Fetching")
                    || text.starts_with("Collecting")
                    || text.starts_with("Downloading asset index")
                    || text.starts_with("Minecraft 26.4")
                {
                    push_log(&st, "info", "piston", text);
                }
            });
            match res {
                Ok(dir) => {
                    set_progress(state, "piston", false, 1.0, "Minecraft 26.4 Piston files ready!");
                    push_log(
                        state,
                        "ok",
                        "piston",
                        format!("Minecraft 26.4 downloaded to {}", dir.to_string_lossy()),
                    );
                    let info = fetch_piston_26_4_info(&state.paths).ok();
                    Ok(json!({ "piston": info, "engine": check_engine_status(&state.paths) }))
                }
                Err(e) => {
                    set_progress(state, "piston", false, 0.0, "Piston download failed — see Console Log");
                    Err(e)
                }
            }
        }
        "download_engine" => {
            let st = Arc::clone(state);
            push_log(state, "info", "engine", "Starting Horizon Engine 26.4 download...");
            set_progress(&st, "engine", true, 0.01, "Starting download...");
            let res = download_and_install_engine(&state.paths, move |frac, text| {
                set_progress(&st, "engine", true, frac, &text);
                if frac >= 0.72 || frac <= 0.05 {
                    push_log(&st, "info", "engine", text);
                }
            });
            match res {
                Ok(_) => {
                    set_progress(state, "engine", false, 1.0, "Horizon Engine 26.4 ready!");
                    push_log(state, "ok", "engine", "Horizon Engine 26.4 downloaded and extracted.");
                    Ok(json!(check_engine_status(&state.paths)))
                }
                Err(e) => {
                    set_progress(state, "engine", false, 0.0, "Download failed — see Console Log");
                    Err(e)
                }
            }
        }
        "prepare_resources" => {
            let cfg = state.config.lock().unwrap().clone();
            let st = Arc::clone(state);
            push_log(state, "info", "prepare", "Running horizon-prepare --prepare --complete...");
            set_progress(&st, "prepare", true, 0.02, "Starting horizon-prepare...");
            let res = run_prepare_resources(&state.paths, &cfg, move |frac, text| {
                set_progress(&st, "prepare", true, frac, &text);
                if !text.starts_with("Downloading Java 25 (") {
                    push_log(&st, "info", "prepare", text);
                }
            });
            match res {
                Ok(_) => {
                    set_progress(state, "prepare", false, 1.0, "Resources prepared!");
                    push_log(state, "ok", "prepare", "Resources prepared and verified.");
                    Ok(json!(check_engine_status(&state.paths)))
                }
                Err(e) => {
                    set_progress(state, "prepare", false, 0.0, "Prepare failed — see Console Log");
                    Err(e)
                }
            }
        }
        "launch_game" => {
            let req: LaunchRequest = serde_json::from_value(payload.clone()).unwrap_or(
                LaunchRequest {
                    world: None,
                    server_address: None,
                    creative: None,
                    seed: None,
                },
            );
            let cfg = state.config.lock().unwrap().clone();
            push_log(
                state,
                "info",
                "client",
                format!("Launching horizon-client.exe as '{}'...", cfg.player_name),
            );
            let mut child = launch_client(&state.paths, &cfg, &req)?;
            let pid = child.id();
            push_log(
                state,
                "ok",
                "client",
                format!("Horizon Client started (PID {}).", pid),
            );

            // Stream game stdout/stderr directly into the in-app Console Log sidebar
            if let Some(stdout) = child.stdout.take() {
                let st = Arc::clone(state);
                std::thread::spawn(move || {
                    use std::io::{BufRead, BufReader};
                    for line in BufReader::new(stdout).lines().flatten() {
                        let t = line.trim();
                        if !t.is_empty() {
                            push_log(&st, "info", "game", t.to_string());
                        }
                    }
                });
            }
            if let Some(stderr) = child.stderr.take() {
                let st = Arc::clone(state);
                std::thread::spawn(move || {
                    use std::io::{BufRead, BufReader};
                    for line in BufReader::new(stderr).lines().flatten() {
                        let t = line.trim();
                        if !t.is_empty() {
                            push_log(&st, "warn", "game", t.to_string());
                        }
                    }
                });
            }
            let st_wait = Arc::clone(state);
            std::thread::spawn(move || {
                if let Ok(status) = child.wait() {
                    push_log(
                        &st_wait,
                        if status.success() { "info" } else { "warn" },
                        "client",
                        format!("Horizon Client exited ({}).", status),
                    );
                }
            });

            Ok(json!({ "pid": pid }))
        }
        "list_content" => {
            let worlds = list_worlds(&state.paths);
            let resourcepacks = list_content(&state.paths, "resourcepack");
            let mods = list_content(&state.paths, "mod");
            Ok(json!({
                "worlds": worlds,
                "resourcepacks": resourcepacks,
                "mods": mods,
            }))
        }
        "delete_world" => {
            let name = payload["name"].as_str().unwrap_or("");
            delete_world(&state.paths, name)?;
            push_log(state, "warn", "content", format!("Deleted world '{}'.", name));
            Ok(json!(list_worlds(&state.paths)))
        }
        "backup_world" => {
            let name = payload["name"].as_str().unwrap_or("");
            let path = backup_world(&state.paths, name)?;
            push_log(state, "ok", "content", format!("Backed up world '{}' to {}", name, path));
            Ok(json!({ "backup_path": path }))
        }
        "toggle_content" => {
            let kind = payload["kind"].as_str().unwrap_or("");
            let file_name = payload["file_name"].as_str().unwrap_or("");
            let enabled = toggle_content(&state.paths, kind, file_name)?;
            push_log(
                state,
                "info",
                "content",
                format!("{} {} '{}'", if enabled { "Enabled" } else { "Disabled" }, kind, file_name),
            );
            Ok(json!({ "enabled": enabled }))
        }
        "delete_content" => {
            let kind = payload["kind"].as_str().unwrap_or("");
            let file_name = payload["file_name"].as_str().unwrap_or("");
            delete_content(&state.paths, kind, file_name)?;
            push_log(state, "warn", "content", format!("Removed {} '{}'", kind, file_name));
            Ok(json!({ "deleted": true }))
        }
        "import_content" => {
            let kind = payload["kind"].as_str().unwrap_or("");
            let title = if kind == "mod" {
                "Import Horizon Mod (.hmod / .wasm / .zip)"
            } else {
                "Import Resource Pack (.zip)"
            };
            let dialog = rfd::FileDialog::new().set_title(title);
            let picked = if kind == "mod" {
                dialog
                    .add_filter("Horizon Mods", &["hmod", "wasm", "zip"])
                    .pick_file()
            } else {
                dialog.add_filter("Resource Packs", &["zip"]).pick_file()
            };
            if let Some(file) = picked {
                let imported = import_content_file(&state.paths, kind, &file)?;
                push_log(state, "ok", "content", format!("Imported {} '{}'", kind, imported));
                Ok(json!({ "imported": imported }))
            } else {
                Ok(json!({ "imported": Value::Null }))
            }
        }
        "pick_folder" => {
            let title = payload["title"].as_str().unwrap_or("Select Folder");
            let picked = rfd::FileDialog::new().set_title(title).pick_folder();
            Ok(json!({
                "path": picked.map(|p| p.to_string_lossy().to_string())
            }))
        }
        "pick_file" => {
            let title = payload["title"].as_str().unwrap_or("Select File");
            let picked = rfd::FileDialog::new().set_title(title).pick_file();
            Ok(json!({
                "path": picked.map(|p| p.to_string_lossy().to_string())
            }))
        }
        "open_folder" => {
            let target = payload["target"].as_str().unwrap_or("root");
            let path = match target {
                "engine" => state.paths.engine_dir(),
                "resources" => state.paths.resources_dir(),
                "saves" => state.paths.saves_dir(),
                "resourcepacks" => state.paths.resourcepacks_dir(),
                "mods" => state.paths.mods_dir(),
                "servers" => state.paths.servers_dir(),
                "playit" => state.paths.playit_dir(),
                "java25" => state.paths.java25_dir(),
                "piston" => state.paths.piston_mc_dir(),
                "player" => state.paths.player_dir(),
                "logs" => state.paths.logs_dir(),
                "config" => state.paths.config_dir(),
                custom => {
                    let p = PathBuf::from(custom);
                    if p.exists() { p } else { state.paths.root.clone() }
                }
            };
            let _ = std::fs::create_dir_all(&path);
            open::that(&path).map_err(|e| e.to_string())?;
            Ok(json!({ "opened": path.to_string_lossy().to_string() }))
        }
        "open_url" => {
            let url = payload["url"].as_str().unwrap_or("");
            if url.starts_with("http://") || url.starts_with("https://") {
                open::that(url).map_err(|e| e.to_string())?;
            }
            Ok(json!({ "opened": true }))
        }
        "get_scaffold" => Ok(json!(state.paths.scaffold_summary())),
        "save_server_entry" => {
            let entry: SavedServer =
                serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
            let mut list = load_saved_servers(&state.paths);
            if let Some(existing) = list.iter_mut().find(|s| s.id == entry.id) {
                *existing = entry;
            } else {
                list.push(entry);
            }
            save_saved_servers(&state.paths, &list)?;
            Ok(json!(list))
        }
        "delete_server_entry" => {
            let id = payload["id"].as_str().unwrap_or("");
            let mut list = load_saved_servers(&state.paths);
            list.retain(|s| s.id != id);
            save_saved_servers(&state.paths, &list)?;
            Ok(json!(list))
        }
        "ping_servers" => {
            let list = load_saved_servers(&state.paths);
            let results: Vec<_> = list
                .iter()
                .map(|s| ping_server(&s.id, &s.address, s.port))
                .collect();
            Ok(json!(results))
        }
        "list_hosted_servers" => Ok(json!({
            "servers": list_hosted_servers(&state.paths),
            "lan_ip": detect_lan_ip(),
            "playit": state.playit.snapshot(&state.paths),
        })),
        "create_hosted_server" => {
            let req: CreateServerRequest =
                serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
            push_log(state, "info", "server", format!("Initializing server '{}'...", req.id));
            let id = create_hosted_server(&state.paths, &req)?;
            push_log(state, "ok", "server", format!("Created hosted server '{}'.", id));
            Ok(json!({
                "id": id,
                "servers": list_hosted_servers(&state.paths),
            }))
        }
        "hosted_server_action" => {
            let id = payload["id"].as_str().unwrap_or("");
            let action = payload["action"].as_str().unwrap_or("");
            push_log(state, "info", "server", format!("Server '{}' -> {}", id, action));
            let out = server_action(&state.paths, id, action)?;
            push_log(state, "ok", "server", out.clone());
            Ok(json!({
                "message": out,
                "servers": list_hosted_servers(&state.paths),
            }))
        }
        "hosted_server_cmd" => {
            let id = payload["id"].as_str().unwrap_or("");
            let command = payload["command"].as_str().unwrap_or("");
            let out = server_cmd(&state.paths, id, command)?;
            push_log(state, "info", "server", format!("[{}] > {} => {}", id, command, out));
            Ok(json!({ "output": out }))
        }
        "hosted_server_logs" => {
            let id = payload["id"].as_str().unwrap_or("");
            let logs = server_logs(&state.paths, id, 60)?;
            Ok(json!({ "logs": logs }))
        }
        "delete_hosted_server" => {
            let id = payload["id"].as_str().unwrap_or("");
            delete_hosted_server(&state.paths, id)?;
            push_log(state, "warn", "server", format!("Deleted hosted server '{}'.", id));
            Ok(json!({ "servers": list_hosted_servers(&state.paths) }))
        }
        "get_server_settings" => {
            let id = payload["id"].as_str().unwrap_or("");
            let settings = read_server_settings(&state.paths, id)?;
            let mods = list_server_content(&state.paths, id, "mod")?;
            let packs = list_server_content(&state.paths, id, "resourcepack")?;
            let datapacks = list_server_content(&state.paths, id, "datapack")?;
            Ok(json!({
                "settings": settings,
                "mods": mods,
                "resourcepacks": packs,
                "datapacks": datapacks,
            }))
        }
        "save_server_settings" => {
            let id = payload["id"].as_str().unwrap_or("");
            let settings: ServerSettings =
                serde_json::from_value(payload["settings"].clone()).map_err(|e| e.to_string())?;
            write_server_settings(&state.paths, id, &settings)?;
            push_log(state, "ok", "server", format!("Saved server.toml settings for '{}'.", id));
            Ok(json!({ "saved": true, "servers": list_hosted_servers(&state.paths) }))
        }
        "server_revive" => {
            let id = payload["id"].as_str().unwrap_or("");
            let player = payload["player"].as_str().unwrap_or("");
            let out = revive_hardcore_player(&state.paths, id, player)?;
            push_log(state, "ok", "server", format!("[{}] Revived '{}'", id, player));
            Ok(json!({ "message": out }))
        }
        "import_server_content" => {
            let id = payload["id"].as_str().unwrap_or("");
            let kind = payload["kind"].as_str().unwrap_or("mod");
            let title = match kind {
                "mod" => "Import Server Mod (.hmod / .wasm / .zip)",
                "datapack" => "Import Server Datapack (.zip)",
                _ => "Import Server Resource Pack (.zip)",
            };
            let picked = rfd::FileDialog::new().set_title(title).pick_file();
            if let Some(src) = picked {
                let imported = import_server_content(&state.paths, id, kind, &src)?;
                push_log(state, "ok", "server", format!("[{}] Imported {} '{}'", id, kind, imported));
                Ok(json!({
                    "imported": imported,
                    "mods": list_server_content(&state.paths, id, "mod")?,
                    "resourcepacks": list_server_content(&state.paths, id, "resourcepack")?,
                    "datapacks": list_server_content(&state.paths, id, "datapack")?,
                }))
            } else {
                Ok(json!({ "imported": Value::Null }))
            }
        }
        "toggle_server_content" => {
            let id = payload["id"].as_str().unwrap_or("");
            let kind = payload["kind"].as_str().unwrap_or("mod");
            let file_name = payload["file_name"].as_str().unwrap_or("");
            toggle_server_content(&state.paths, id, kind, file_name)?;
            Ok(json!({
                "mods": list_server_content(&state.paths, id, "mod")?,
                "resourcepacks": list_server_content(&state.paths, id, "resourcepack")?,
                "datapacks": list_server_content(&state.paths, id, "datapack")?,
            }))
        }
        "delete_server_content" => {
            let id = payload["id"].as_str().unwrap_or("");
            let kind = payload["kind"].as_str().unwrap_or("mod");
            let file_name = payload["file_name"].as_str().unwrap_or("");
            delete_server_content(&state.paths, id, kind, file_name)?;
            Ok(json!({
                "mods": list_server_content(&state.paths, id, "mod")?,
                "resourcepacks": list_server_content(&state.paths, id, "resourcepack")?,
                "datapacks": list_server_content(&state.paths, id, "datapack")?,
            }))
        }
        "playit_install" => {
            let st = Arc::clone(state);
            push_log(state, "info", "playit", "Downloading Playit.gg Windows agent...");
            set_progress(&st, "playit", true, 0.02, "Downloading Playit.gg...");
            let res = state.playit.download_playit(&state.paths, move |frac, text| {
                set_progress(&st, "playit", true, frac, &text);
            });
            match res {
                Ok(_) => {
                    set_progress(state, "playit", false, 1.0, "Playit.gg agent ready!");
                    push_log(state, "ok", "playit", "Playit.gg agent installed.");
                    Ok(json!(state.playit.snapshot(&state.paths)))
                }
                Err(e) => {
                    set_progress(state, "playit", false, 0.0, "Download failed");
                    Err(e)
                }
            }
        }
        "playit_start" => {
            state.playit.start(&state.paths)?;
            push_log(state, "ok", "playit", "Playit.gg tunnel agent started.");
            Ok(json!(state.playit.snapshot(&state.paths)))
        }
        "playit_stop" => {
            state.playit.stop(&state.paths)?;
            push_log(state, "info", "playit", "Playit.gg tunnel stopped.");
            Ok(json!(state.playit.snapshot(&state.paths)))
        }
        "playit_claim" => {
            let url = state.playit.generate_claim_url(&state.paths)?;
            let _ = open::that(&url);
            push_log(state, "ok", "playit", format!("Opened Playit.gg claim link: {}", url));
            Ok(json!({ "url": url, "state": state.playit.snapshot(&state.paths) }))
        }
        "playit_status" => Ok(json!(state.playit.snapshot(&state.paths))),
        "allow_firewall" => {
            add_firewall_rules(&state.paths)?;
            push_log(state, "ok", "firewall", "Added Windows Firewall allow rules.");
            Ok(json!({ "firewall_active": check_firewall_rules_exist() }))
        }
        "remove_firewall" => {
            remove_firewall_rules()?;
            push_log(state, "info", "firewall", "Removed Windows Firewall rules.");
            Ok(json!({ "firewall_active": check_firewall_rules_exist() }))
        }
        "launch_installer" => {
            let installer = state.paths.bin_dir().join("rustcraft-installer.exe");
            if installer.exists() {
                std::process::Command::new(&installer)
                    .arg("--uninstall")
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "launched": true }))
            } else {
                Err("rustcraft-installer.exe not found in bin/. Run the installer executable directly.".to_string())
            }
        }
        other => Err(format!("Unknown command: {}", other)),
    }
}
