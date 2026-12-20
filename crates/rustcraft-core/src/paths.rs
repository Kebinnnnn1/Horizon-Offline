use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RustCraftPaths {
    pub root: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryInfo {
    pub name: String,
    pub label: String,
    pub path: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub item_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallManifest {
    pub app_name: String,
    pub version: String,
    pub install_root: String,
    pub installed_at: String,
    pub firewall_rules: Vec<String>,
    pub shortcuts: Vec<String>,
    pub registry_key: String,
}

impl RustCraftPaths {
    pub fn default_root() -> PathBuf {
        // Check if running from an installed <root>/bin/rustcraft.exe
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                if parent.file_name().and_then(|n| n.to_str()) == Some("bin") {
                    if let Some(root) = parent.parent() {
                        if root.join("config").exists() || root.join("game").exists() {
                            return root.to_path_buf();
                        }
                    }
                }
            }
        }
        // Check custom pointer file in LocalAppData if user installed elsewhere
        if let Some(local) = dirs::data_local_dir() {
            let pointer = local.join("RustCraft").join("install_root.txt");
            if let Ok(custom) = fs::read_to_string(&pointer) {
                let trimmed = custom.trim();
                if !trimmed.is_empty() {
                    let p = PathBuf::from(trimmed);
                    if p.exists() {
                        return p;
                    }
                }
            }
            return local.join("RustCraft");
        }
        PathBuf::from("RustCraft")
    }

    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn engine_dir(&self) -> PathBuf {
        self.root.join("engine").join("horizon-26.4")
    }

    pub fn resources_dir(&self) -> PathBuf {
        self.root.join("resources").join("26.4")
    }

    pub fn game_dir(&self) -> PathBuf {
        self.root.join("game")
    }

    pub fn saves_dir(&self) -> PathBuf {
        self.game_dir().join("saves")
    }

    pub fn resourcepacks_dir(&self) -> PathBuf {
        self.game_dir().join("resourcepacks")
    }

    pub fn mods_dir(&self) -> PathBuf {
        self.game_dir().join("mods")
    }

    pub fn shaderpacks_dir(&self) -> PathBuf {
        self.game_dir().join("shaderpacks")
    }

    pub fn player_dir(&self) -> PathBuf {
        self.root.join("player")
    }

    pub fn servers_dir(&self) -> PathBuf {
        self.root.join("servers")
    }

    pub fn playit_dir(&self) -> PathBuf {
        self.root.join("tools").join("playit")
    }

    pub fn java25_dir(&self) -> PathBuf {
        self.root.join("tools").join("java-25")
    }

    pub fn piston_mc_dir(&self) -> PathBuf {
        self.root.join("piston").join("minecraft-26.4")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn config_dir(&self) -> PathBuf {
        self.root.join("config")
    }

    pub fn launcher_config_file(&self) -> PathBuf {
        self.config_dir().join("launcher.json")
    }

    pub fn servers_list_file(&self) -> PathBuf {
        self.config_dir().join("servers.json")
    }

    pub fn manifest_file(&self) -> PathBuf {
        self.config_dir().join("manifest.json")
    }

    pub fn horizon_client_exe(&self) -> PathBuf {
        self.engine_dir().join("horizon-client.exe")
    }

    pub fn horizon_server_exe(&self) -> PathBuf {
        self.engine_dir().join("horizon-server.exe")
    }

    pub fn horizon_prepare_exe(&self) -> PathBuf {
        self.engine_dir().join("horizon-prepare.exe")
    }

    pub fn horizon_ctl_exe(&self) -> PathBuf {
        self.engine_dir().join("horizon-ctl.exe")
    }

    pub fn playit_exe(&self) -> PathBuf {
        self.playit_dir().join("playit.exe")
    }

    /// Creates the complete, clean RustCraft directory scaffolding.
    pub fn ensure_scaffold(&self) -> std::io::Result<()> {
        let dirs_to_create = [
            self.root.clone(),
            self.bin_dir(),
            self.engine_dir(),
            self.resources_dir(),
            self.game_dir(),
            self.saves_dir(),
            self.resourcepacks_dir(),
            self.mods_dir(),
            self.shaderpacks_dir(),
            self.player_dir(),
            self.servers_dir(),
            self.playit_dir(),
            self.logs_dir(),
            self.config_dir(),
        ];
        for dir in dirs_to_create {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn scaffold_summary(&self) -> Vec<DirectoryInfo> {
        let entries = [
            ("root", "Install Root", self.root.clone()),
            ("engine", "Horizon Engine (26.4)", self.engine_dir()),
            ("resources", "Prepared Resources", self.resources_dir()),
            ("saves", "Worlds (Saves)", self.saves_dir()),
            ("resourcepacks", "Resource Packs", self.resourcepacks_dir()),
            ("mods", "Mods (.hmod / WASM)", self.mods_dir()),
            ("servers", "Hosted Servers", self.servers_dir()),
            ("playit", "Playit.gg Agent", self.playit_dir()),
            ("java25", "Managed Java 25 Runtime", self.java25_dir()),
            ("piston", "Piston 26.4 Game Files", self.piston_mc_dir()),
            ("player", "Player Profile & Screenshots", self.player_dir()),
            ("logs", "Logs & Crash Reports", self.logs_dir()),
            ("config", "Launcher Config", self.config_dir()),
        ];

        entries
            .into_iter()
            .map(|(name, label, path)| {
                let exists = path.exists();
                let (size_bytes, item_count) = if exists && name != "root" {
                    dir_stats(&path)
                } else {
                    (0, 0)
                };
                DirectoryInfo {
                    name: name.to_string(),
                    label: label.to_string(),
                    path: path.to_string_lossy().to_string(),
                    exists,
                    size_bytes,
                    item_count,
                }
            })
            .collect()
    }
}

pub fn dir_stats(path: &Path) -> (u64, usize) {
    let mut size = 0u64;
    let mut count = 0usize;
    for entry in WalkDir::new(path).max_depth(4).into_iter().flatten() {
        if entry.file_type().is_file() {
            count += 1;
            if let Ok(meta) = entry.metadata() {
                size += meta.len();
            }
        }
    }
    (size, count)
}
