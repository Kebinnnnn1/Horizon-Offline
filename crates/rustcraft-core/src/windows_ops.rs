use crate::paths::{InstallManifest, RustCraftPaths};
use crate::{APP_NAME, APP_VERSION};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallOptions {
    pub remove_app_core: bool,       // bin, config, logs, player, shortcuts, registry, temp webview
    pub remove_engine: bool,         // engine, resources
    pub remove_tools: bool,          // tools (java-25, playit)
    pub remove_piston: bool,         // piston (Minecraft 26.4 files)
    pub remove_worlds: bool,         // game/saves, backups
    pub remove_mods_packs: bool,     // game/mods, resourcepacks, shaderpacks
    pub remove_servers: bool,        // servers
    pub remove_firewall: bool,       // Windows Firewall rules
}

impl UninstallOptions {
    pub fn full_clean(remove_firewall: bool) -> Self {
        Self {
            remove_app_core: true,
            remove_engine: true,
            remove_tools: true,
            remove_piston: true,
            remove_worlds: true,
            remove_mods_packs: true,
            remove_servers: true,
            remove_firewall,
        }
    }

    pub fn is_complete_wipe(&self) -> bool {
        self.remove_app_core
            && self.remove_engine
            && self.remove_tools
            && self.remove_piston
            && self.remove_worlds
            && self.remove_mods_packs
            && self.remove_servers
    }
}

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const FIREWALL_RULE_NAMES: &[&str] = &[
    "RustCraft - Horizon Client (TCP/UDP)",
    "RustCraft - Horizon Server (TCP 25565)",
    "RustCraft - Horizon Server (UDP 25565)",
    "RustCraft - Playit Tunnel",
];

pub const UNINSTALL_REG_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustCraft";

/// Terminates any running RustCraft/Horizon/Playit processes so Clean Install/Uninstall can succeed.
pub fn stop_related_processes(include_launcher: bool) {
    let mut targets = vec!["horizon-client.exe", "horizon-server.exe", "playit.exe"];
    if include_launcher {
        targets.push("rustcraft.exe");
    }
    for proc_name in targets {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/F", "/IM", proc_name])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status();
    }
}

/// Checks if any RustCraft Windows Firewall rule is currently registered.
pub fn check_firewall_rules_exist() -> bool {
    let mut cmd = Command::new("netsh");
    cmd.args([
        "advfirewall",
        "firewall",
        "show",
        "rule",
        "name=RustCraft - Horizon Server (TCP 25565)",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

/// Adds Windows Firewall allow rules for Horizon Client, Horizon Server (25565 TCP/UDP), and Playit.gg.
/// Uses an elevated PowerShell invocation so Windows UAC prompts cleanly if not already Administrator.
pub fn add_firewall_rules(paths: &RustCraftPaths) -> Result<(), String> {
    let client = paths.horizon_client_exe().to_string_lossy().to_string();
    let server = paths.horizon_server_exe().to_string_lossy().to_string();
    let playit = paths.playit_exe().to_string_lossy().to_string();

    let script = format!(
        r#"
netsh advfirewall firewall delete rule name="RustCraft - Horizon Client (TCP/UDP)" 2>$null
netsh advfirewall firewall delete rule name="RustCraft - Horizon Server (TCP 25565)" 2>$null
netsh advfirewall firewall delete rule name="RustCraft - Horizon Server (UDP 25565)" 2>$null
netsh advfirewall firewall delete rule name="RustCraft - Playit Tunnel" 2>$null
netsh advfirewall firewall add rule name="RustCraft - Horizon Client (TCP/UDP)" dir=in action=allow program="{client}" enable=yes profile=private,public
netsh advfirewall firewall add rule name="RustCraft - Horizon Server (TCP 25565)" dir=in action=allow protocol=TCP localport=25565 program="{server}" enable=yes profile=private,public
netsh advfirewall firewall add rule name="RustCraft - Horizon Server (UDP 25565)" dir=in action=allow protocol=UDP localport=25565 program="{server}" enable=yes profile=private,public
netsh advfirewall firewall add rule name="RustCraft - Playit Tunnel" dir=in action=allow program="{playit}" enable=yes profile=private,public
"#,
        client = client.replace('"', ""),
        server = server.replace('"', ""),
        playit = playit.replace('"', ""),
    );

    run_elevated_powershell(&script)
}

/// Removes all RustCraft Windows Firewall rules cleanly.
pub fn remove_firewall_rules() -> Result<(), String> {
    if !check_firewall_rules_exist() {
        return Ok(());
    }
    let script = FIREWALL_RULE_NAMES
        .iter()
        .map(|name| format!(r#"netsh advfirewall firewall delete rule name="{}" 2>$null"#, name))
        .collect::<Vec<_>>()
        .join("\n");

    run_elevated_powershell(&script)
}

fn run_elevated_powershell(script: &str) -> Result<(), String> {
    let temp_script = std::env::temp_dir().join(format!(
        "rustcraft-fw-{}.ps1",
        std::process::id()
    ));
    fs::write(&temp_script, script).map_err(|e| e.to_string())?;

    // Try running directly first (if already admin), otherwise request UAC via Start-Process -Verb RunAs
    let ps_cmd = format!(
        r#"
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($isAdmin) {{
    & "{path}"
}} else {{
    $p = Start-Process powershell.exe -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','"{path}"' -Verb RunAs -PassThru -Wait
    exit $p.ExitCode
}}
"#,
        path = temp_script.to_string_lossy()
    );

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cmd])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| e.to_string());
    let _ = fs::remove_file(&temp_script);

    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Err(if err.is_empty() {
                "Firewall update cancelled or failed (UAC required).".to_string()
            } else {
                err
            })
        }
        Err(e) => Err(e),
    }
}

/// Creates a Windows `.lnk` shortcut via WScript.Shell.
pub fn create_shortcut(target: &Path, shortcut_path: &Path, description: &str) -> Result<(), String> {
    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let work_dir = target
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let script = format!(
        r#"$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut('{lnk}'); $s.TargetPath = '{target}'; $s.WorkingDirectory = '{wd}'; $s.Description = '{desc}'; $s.Save()"#,
        lnk = shortcut_path.to_string_lossy().replace('\'', "''"),
        target = target.to_string_lossy().replace('\'', "''"),
        wd = work_dir.replace('\'', "''"),
        desc = description.replace('\'', "''"),
    );

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn desktop_shortcut_path() -> Option<std::path::PathBuf> {
    dirs::desktop_dir().map(|d| d.join("RustCraft.lnk"))
}

pub fn start_menu_shortcut_path() -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|d| {
        d.join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("RustCraft")
            .join("RustCraft.lnk")
    })
}

/// Registers RustCraft in Windows Add/Remove Programs (HKCU — no admin required).
pub fn register_uninstall_entry(paths: &RustCraftPaths) -> Result<(), String> {
    let uninstaller = paths.bin_dir().join("rustcraft-installer.exe");
    let display_icon = paths.bin_dir().join("rustcraft.exe");
    let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller.to_string_lossy());

    let pairs = [
        ("DisplayName", APP_NAME.to_string()),
        ("DisplayVersion", APP_VERSION.to_string()),
        ("Publisher", "RustCraft (Horizon Rust Engine)".to_string()),
        ("InstallLocation", paths.root.to_string_lossy().to_string()),
        ("DisplayIcon", display_icon.to_string_lossy().to_string()),
        ("UninstallString", uninstall_cmd),
    ];

    for (key, val) in pairs {
        let mut cmd = Command::new("reg");
        cmd.args(["add", UNINSTALL_REG_KEY, "/v", key, "/t", "REG_SZ", "/d", &val, "/f"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status();
    }
    Ok(())
}

pub fn remove_uninstall_entry() {
    let mut cmd = Command::new("reg");
    cmd.args(["delete", UNINSTALL_REG_KEY, "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.status();
}

pub fn write_install_manifest(
    paths: &RustCraftPaths,
    firewall_added: bool,
    shortcuts: Vec<String>,
) -> Result<(), String> {
    let manifest = InstallManifest {
        app_name: APP_NAME.to_string(),
        version: APP_VERSION.to_string(),
        install_root: paths.root.to_string_lossy().to_string(),
        installed_at: Local::now().to_rfc3339(),
        firewall_rules: if firewall_added {
            FIREWALL_RULE_NAMES.iter().map(|s| s.to_string()).collect()
        } else {
            Vec::new()
        },
        shortcuts,
        registry_key: UNINSTALL_REG_KEY.to_string(),
    };
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(paths.manifest_file(), json).map_err(|e| e.to_string())?;

    // If installed outside default %LOCALAPPDATA%\RustCraft, store pointer so launcher finds it
    if let Some(local) = dirs::data_local_dir() {
        let default_dir = local.join("RustCraft");
        if paths.root != default_dir {
            let _ = fs::create_dir_all(&default_dir);
            let _ = fs::write(
                default_dir.join("install_root.txt"),
                paths.root.to_string_lossy().to_string(),
            );
        }
    }
    Ok(())
}

/// Completely removes all RustCraft files, shortcuts, registry keys, pointer files, temp caches, and firewall rules.
pub fn perform_clean_uninstall(paths: &RustCraftPaths, remove_firewall: bool) -> Result<Vec<String>, String> {
    perform_custom_uninstall(paths, &UninstallOptions::full_clean(remove_firewall))
}

/// Performs either a zero-trace Full Clean Uninstall or a selective Custom Uninstall based on `opts`.
pub fn perform_custom_uninstall(
    paths: &RustCraftPaths,
    opts: &UninstallOptions,
) -> Result<Vec<String>, String> {
    let mut report = Vec::new();
    let full_wipe = opts.is_complete_wipe();

    stop_related_processes(true);
    report.push("Stopped running RustCraft, Horizon, and Playit processes.".to_string());

    if opts.remove_firewall {
        match remove_firewall_rules() {
            Ok(_) => report.push("Removed RustCraft Windows Firewall rules.".to_string()),
            Err(e) => report.push(format!("Firewall cleanup note: {}", e)),
        }
    }

    if opts.remove_app_core {
        if let Some(desk) = desktop_shortcut_path() {
            if desk.exists() {
                let _ = fs::remove_file(&desk);
                report.push("Removed Desktop shortcut.".to_string());
            }
        }
        if let Some(sm) = start_menu_shortcut_path() {
            if let Some(parent) = sm.parent() {
                if parent.exists() {
                    let _ = fs::remove_dir_all(parent);
                    report.push("Removed Start Menu shortcuts.".to_string());
                }
            }
        }
        remove_uninstall_entry();
        report.push("Removed Windows Add/Remove Programs registry entry.".to_string());

        if let Some(local) = dirs::data_local_dir() {
            let default_dir = local.join("RustCraft");
            let pointer = default_dir.join("install_root.txt");
            if pointer.exists() {
                let _ = fs::remove_file(&pointer);
                let _ = fs::remove_dir(&default_dir);
            }
        }
    }

    let remove_dir_if_exists = |dir: &std::path::Path, label: &str, rep: &mut Vec<String>| {
        if dir.exists() {
            if fs::remove_dir_all(dir).is_ok() {
                rep.push(format!("Removed {}.", label));
            }
        }
    };

    if opts.remove_engine {
        remove_dir_if_exists(&paths.root.join("engine"), "Horizon Engine 26.4", &mut report);
        remove_dir_if_exists(&paths.root.join("resources"), "Prepared Resources", &mut report);
    }
    if opts.remove_tools {
        remove_dir_if_exists(&paths.root.join("tools"), "Managed Tools (Java 25 & Playit.gg)", &mut report);
    }
    if opts.remove_piston {
        remove_dir_if_exists(&paths.root.join("piston"), "Minecraft 26.4 Piston Files", &mut report);
    }
    if opts.remove_worlds {
        remove_dir_if_exists(&paths.saves_dir(), "Worlds (game/saves)", &mut report);
        remove_dir_if_exists(&paths.root.join("backups"), "World Backups", &mut report);
    }
    if opts.remove_mods_packs {
        remove_dir_if_exists(&paths.mods_dir(), "Mods (game/mods)", &mut report);
        remove_dir_if_exists(&paths.resourcepacks_dir(), "Resource Packs", &mut report);
        remove_dir_if_exists(&paths.shaderpacks_dir(), "Shader Packs", &mut report);
    }
    if opts.remove_worlds && opts.remove_mods_packs {
        remove_dir_if_exists(&paths.game_dir(), "Game folder", &mut report);
    }
    if opts.remove_servers {
        remove_dir_if_exists(&paths.servers_dir(), "Hosted Servers", &mut report);
    }
    if opts.remove_app_core {
        remove_dir_if_exists(&paths.player_dir(), "Player Profile & Skin", &mut report);
        remove_dir_if_exists(&paths.logs_dir(), "Logs & Crash Reports", &mut report);
        remove_dir_if_exists(&paths.config_dir(), "Launcher Config & WebView Cache", &mut report);
    }

    let current_exe = std::env::current_exe().ok();
    let self_inside_root = current_exe
        .as_ref()
        .map(|p| p.starts_with(&paths.root))
        .unwrap_or(false);

    // Schedule detached cleanup for temp WebView2 folder + bin/ + root (if full wipe)
    let temp_wv = std::env::temp_dir().join("rustcraft-setup-webview");
    let mut deferred_cmds: Vec<String> = Vec::new();
    if opts.remove_app_core {
        deferred_cmds.push(format!(
            "rmdir /S /Q \"{}\"",
            temp_wv.to_string_lossy()
        ));
    }

    if opts.remove_app_core && paths.bin_dir().exists() {
        if self_inside_root {
            if let Ok(bin_entries) = fs::read_dir(paths.bin_dir()) {
                for be in bin_entries.flatten() {
                    let bp = be.path();
                    if Some(&bp) != current_exe.as_ref() {
                        let _ = fs::remove_file(&bp);
                    }
                }
            }
            deferred_cmds.push(format!(
                "rmdir /S /Q \"{}\"",
                paths.bin_dir().to_string_lossy()
            ));
        } else {
            let _ = fs::remove_dir_all(paths.bin_dir());
            report.push("Removed RustCraft binaries (bin/).".to_string());
        }
    }

    if full_wipe && paths.root.exists() {
        if self_inside_root {
            deferred_cmds.push(format!(
                "rmdir /S /Q \"{}\"",
                paths.root.to_string_lossy()
            ));
            report.push(format!(
                "Scheduled complete zero-trace removal of {} and temp caches upon exit.",
                paths.root.to_string_lossy()
            ));
        } else {
            let _ = fs::remove_dir_all(&paths.root);
            report.push(format!(
                "Deleted entire {} directory with zero traces left.",
                paths.root.to_string_lossy()
            ));
        }
    } else if !full_wipe {
        report.push("Kept your selected user data intact.".to_string());
    }

    if !deferred_cmds.is_empty() {
        let bat_path = std::env::temp_dir().join(format!("rustcraft-cleanup-{}.bat", std::process::id()));
        let mut bat_content = String::from("@echo off\r\nping 127.0.0.1 -n 3 > nul\r\n");
        for c in &deferred_cmds {
            bat_content.push_str(c);
            bat_content.push_str("\r\n");
        }
        bat_content.push_str("del \"%~f0\"\r\n");
        if fs::write(&bat_path, bat_content).is_ok() {
            let mut cmd = Command::new("cmd");
            cmd.args(["/C", &bat_path.to_string_lossy()])
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.spawn();
        }
    }

    Ok(report)
}
