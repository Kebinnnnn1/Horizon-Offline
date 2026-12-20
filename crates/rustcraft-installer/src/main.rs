#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rustcraft_core::config::LauncherConfig;
use rustcraft_core::engine::download_and_install_engine;
use rustcraft_core::local_http::start_local_ui_server;
use rustcraft_core::paths::RustCraftPaths;
use rustcraft_core::updater::download_latest_launcher_binary;
use rustcraft_core::windows_ops::{
    add_firewall_rules, check_firewall_rules_exist, create_shortcut, desktop_shortcut_path,
    perform_clean_uninstall, perform_custom_uninstall, register_uninstall_entry,
    start_menu_shortcut_path, stop_related_processes, write_install_manifest, UninstallOptions,
};
use rustcraft_core::{APP_NAME, APP_VERSION, HORIZON_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

const INSTALLER_HTML: &str = include_str!("../ui/installer.html");
const ICON_RGBA: &[u8] = include_bytes!("../../../assets/icon_32x32.rgba");

#[derive(Debug, Clone)]
enum UserEvent {
    WinMinimize,
    WinToggleMaximize,
    WinDrag,
    ExitApp,
}

#[derive(Debug, Clone, Serialize, Default)]
struct ProgressState {
    active: bool,
    fraction: f32,
    message: String,
}

#[derive(Debug, Deserialize)]
struct InstallOptions {
    install_dir: String,
    clean_install: bool,
    allow_firewall: bool,
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    download_engine: bool,
}

fn main() -> wry::Result<()> {
    let initial_uninstall = std::env::args().any(|a| a == "--uninstall");
    let progress = Arc::new(Mutex::new(ProgressState::default()));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let icon = Icon::from_rgba(ICON_RGBA.to_vec(), 32, 32).ok();
    let window = WindowBuilder::new()
        .with_title(format!("{} Setup — v{}", APP_NAME, APP_VERSION))
        .with_decorations(false)
        .with_window_icon(icon)
        .with_inner_size(LogicalSize::new(760.0, 670.0))
        .with_min_inner_size(LogicalSize::new(680.0, 580.0))
        .build(&event_loop)
        .expect("Failed to create installer window");

    let webview_data = std::env::temp_dir().join("rustcraft-setup-webview");
    let _ = fs::create_dir_all(&webview_data);
    let mut web_context = WebContext::new(Some(webview_data));

    let proxy_api = proxy.clone();
    let progress_api = Arc::clone(&progress);
    let url = start_local_ui_server(INSTALLER_HTML, move |cmd, payload| {
        handle_api(&proxy_api, &progress_api, cmd, payload, initial_uninstall)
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
            Event::UserEvent(UserEvent::ExitApp) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

fn set_progress(progress: &Arc<Mutex<ProgressState>>, active: bool, fraction: f32, message: &str) {
    if let Ok(mut p) = progress.lock() {
        p.active = active;
        p.fraction = fraction;
        p.message = message.to_string();
    }
}

fn handle_api(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    progress: &Arc<Mutex<ProgressState>>,
    cmd: &str,
    payload: &Value,
    initial_uninstall: bool,
) -> Result<Value, String> {
    match cmd {
        "init" => {
            let default_root = RustCraftPaths::default_root();
            let already_installed = default_root.join("config").join("manifest.json").exists()
                || default_root.join("bin").join("rustcraft.exe").exists();
            let firewall_active = check_firewall_rules_exist();
            Ok(json!({
                "app_name": APP_NAME,
                "app_version": APP_VERSION,
                "horizon_version": HORIZON_VERSION,
                "default_dir": default_root.to_string_lossy().to_string(),
                "already_installed": already_installed,
                "firewall_active": firewall_active,
                "initial_mode": if initial_uninstall { "uninstall" } else { "install" },
            }))
        }
        "progress" => {
            let snap = progress.lock().unwrap().clone();
            Ok(json!(snap))
        }
        "pick_dir" => {
            let picked = rfd::FileDialog::new()
                .set_title("Choose RustCraft Install Directory")
                .pick_folder();
            Ok(json!({ "path": picked.map(|p| p.to_string_lossy().to_string()) }))
        }
        "run_install" => {
            let opts: InstallOptions =
                serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
            let res = run_install_flow(progress, &opts);
            if let Err(ref e) = res {
                set_progress(progress, false, 0.0, e);
            }
            res
        }
        "run_uninstall" => {
            let install_dir = payload["install_dir"]
                .as_str()
                .map(PathBuf::from)
                .unwrap_or_else(RustCraftPaths::default_root);
            let opts: UninstallOptions = serde_json::from_value(payload["options"].clone())
                .unwrap_or_else(|_| {
                    let remove_fw = payload["remove_firewall"].as_bool().unwrap_or(true);
                    UninstallOptions::full_clean(remove_fw)
                });
            let paths = RustCraftPaths::new(install_dir);

            set_progress(progress, true, 0.25, "Stopping processes and cleaning selected items...");
            let report = perform_custom_uninstall(&paths, &opts)?;
            let done_msg = if opts.is_complete_wipe() {
                "Full Clean Uninstall complete — zero traces left."
            } else {
                "Custom Uninstall complete — selected data preserved."
            };
            set_progress(progress, false, 1.0, done_msg);
            Ok(json!({ "report": report, "full_wipe": opts.is_complete_wipe() }))
        }
        "launch_installed" => {
            let install_dir = payload["install_dir"]
                .as_str()
                .map(PathBuf::from)
                .unwrap_or_else(RustCraftPaths::default_root);
            let exe = RustCraftPaths::new(install_dir).bin_dir().join("rustcraft.exe");
            if exe.exists() {
                Command::new(&exe).spawn().map_err(|e| e.to_string())?;
                let _ = proxy.send_event(UserEvent::ExitApp);
                Ok(json!({ "launched": true }))
            } else {
                Err("rustcraft.exe was not found in bin/. Keep rustcraft.exe beside the installer.".to_string())
            }
        }
        "win_min" => {
            let _ = proxy.send_event(UserEvent::WinMinimize);
            Ok(json!({ "ok": true }))
        }
        "win_max" => {
            let _ = proxy.send_event(UserEvent::WinToggleMaximize);
            Ok(json!({ "ok": true }))
        }
        "win_drag" => {
            let _ = proxy.send_event(UserEvent::WinDrag);
            Ok(json!({ "ok": true }))
        }
        "close" | "win_close" => {
            let _ = proxy.send_event(UserEvent::ExitApp);
            Ok(json!({ "closing": true }))
        }
        other => Err(format!("Unknown installer command: {}", other)),
    }
}

fn run_install_flow(
    progress: &Arc<Mutex<ProgressState>>,
    opts: &InstallOptions,
) -> Result<Value, String> {
    let root = PathBuf::from(opts.install_dir.trim());
    if root.as_os_str().is_empty() {
        return Err("Install directory cannot be empty.".to_string());
    }
    let paths = RustCraftPaths::new(root);
    let mut steps_done = Vec::new();

    if opts.clean_install {
        set_progress(progress, true, 0.08, "Clean Install: wiping previous installation...");
        let _ = perform_clean_uninstall(&paths, true);
        steps_done.push("Cleaned previous installation, cache, shortcuts, and rules.".to_string());
    } else {
        stop_related_processes(true);
    }

    set_progress(progress, true, 0.16, "Creating clean RustCraft directory scaffolding...");
    paths.ensure_scaffold().map_err(|e| e.to_string())?;
    steps_done.push(format!(
        "Created scaffolded directories in {}.",
        paths.root.to_string_lossy()
    ));

    set_progress(progress, true, 0.28, "Installing RustCraft binaries...");
    let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_dir = current_exe.parent().unwrap_or_else(|| std::path::Path::new("."));

    let target_installer = paths.bin_dir().join("rustcraft-installer.exe");
    if current_exe != target_installer {
        let _ = fs::copy(&current_exe, &target_installer);
    }

    let source_launcher = exe_dir.join("rustcraft.exe");
    let target_launcher = paths.bin_dir().join("rustcraft.exe");
    if source_launcher.exists() && source_launcher != target_launcher {
        fs::copy(&source_launcher, &target_launcher)
            .map_err(|e| format!("Failed to copy rustcraft.exe: {}", e))?;
        steps_done.push("Installed rustcraft.exe and rustcraft-installer.exe into bin/.".to_string());
    } else if !target_launcher.exists() || opts.clean_install {
        let p = Arc::clone(progress);
        let ver = download_latest_launcher_binary(&target_launcher, move |frac, text| {
            set_progress(&p, true, 0.22 + frac * 0.14, &text);
        })?;
        steps_done.push(format!(
            "Downloaded rustcraft.exe v{} from GitHub Releases into bin/.",
            ver
        ));
    } else {
        steps_done.push("Verified rustcraft.exe in bin/.".to_string());
    }

    let mut cfg = LauncherConfig::load(&paths);
    cfg.firewall_allowed = opts.allow_firewall;
    let _ = cfg.save(&paths);

    if opts.download_engine {
        let p = Arc::clone(progress);
        download_and_install_engine(&paths, move |frac, text| {
            let scaled = 0.30 + frac * 0.50;
            set_progress(&p, true, scaled, &text);
        })?;
        steps_done.push("Downloaded and extracted Horizon Engine 26.4.".to_string());
    }

    set_progress(progress, true, 0.85, "Creating Windows shortcuts...");
    let mut shortcuts = Vec::new();
    if opts.desktop_shortcut {
        if let Some(desk) = desktop_shortcut_path() {
            if create_shortcut(&target_launcher, &desk, "RustCraft Offline Launcher").is_ok() {
                shortcuts.push(desk.to_string_lossy().to_string());
                steps_done.push("Created Desktop shortcut.".to_string());
            }
        }
    }
    if opts.start_menu_shortcut {
        if let Some(sm) = start_menu_shortcut_path() {
            if create_shortcut(&target_launcher, &sm, "RustCraft Offline Launcher").is_ok() {
                shortcuts.push(sm.to_string_lossy().to_string());
                steps_done.push("Created Start Menu shortcut.".to_string());
            }
        }
    }

    let mut fw_added = false;
    if opts.allow_firewall {
        set_progress(progress, true, 0.92, "Configuring Windows Firewall allow rules...");
        match add_firewall_rules(&paths) {
            Ok(_) => {
                fw_added = true;
                steps_done.push("Added Windows Firewall allow rules (Client, Server 25565, Playit.gg).".to_string());
            }
            Err(e) => {
                steps_done.push(format!("Firewall skipped: {}", e));
            }
        }
    }

    set_progress(progress, true, 0.97, "Registering uninstall manifest...");
    let _ = register_uninstall_entry(&paths);
    let _ = write_install_manifest(&paths, fw_added, shortcuts);

    set_progress(progress, false, 1.0, "RustCraft installation complete!");
    Ok(json!({
        "report": steps_done,
        "install_dir": paths.root.to_string_lossy().to_string(),
    }))
}
