use crate::paths::RustCraftPaths;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherConfig {
    pub player_name: String,
    pub render_distance: u32,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub creative_default: bool,
    pub minecraft_dir: Option<String>,
    pub java_home: Option<String>,
    pub server_jar_path: Option<String>,
    pub close_on_launch: bool,
    pub firewall_allowed: bool,
    #[serde(default)]
    pub skin_path: Option<String>,
    #[serde(default)]
    pub playit_address: Option<String>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            player_name: "RustPlayer".to_string(),
            render_distance: 12,
            width: 1280,
            height: 720,
            fullscreen: false,
            creative_default: false,
            minecraft_dir: detect_default_minecraft_dir(),
            java_home: None,
            server_jar_path: None,
            close_on_launch: false,
            firewall_allowed: false,
            skin_path: None,
            playit_address: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedServer {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub description: String,
    pub tag: String,
    pub last_played: Option<String>,
}

impl LauncherConfig {
    pub fn load(paths: &RustCraftPaths) -> Self {
        let file = paths.launcher_config_file();
        if let Ok(data) = fs::read_to_string(&file) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&data) {
                return cfg;
            }
        }
        let cfg = Self::default();
        let _ = cfg.save(paths);
        cfg
    }

    pub fn save(&self, paths: &RustCraftPaths) -> Result<(), String> {
        paths.ensure_scaffold().map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(paths.launcher_config_file(), json).map_err(|e| e.to_string())
    }
}

pub fn load_saved_servers(paths: &RustCraftPaths) -> Vec<SavedServer> {
    let file = paths.servers_list_file();
    if let Ok(data) = fs::read_to_string(&file) {
        if let Ok(list) = serde_json::from_str::<Vec<SavedServer>>(&data) {
            return list;
        }
    }
    vec![SavedServer {
        id: "local-lan".to_string(),
        name: "Local RustCraft Server".to_string(),
        address: "127.0.0.1".to_string(),
        port: 25565,
        description: "Connect to your locally hosted Horizon Rust server".to_string(),
        tag: "LAN".to_string(),
        last_played: None,
    }]
}

pub fn save_saved_servers(paths: &RustCraftPaths, servers: &[SavedServer]) -> Result<(), String> {
    paths.ensure_scaffold().map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(servers).map_err(|e| e.to_string())?;
    fs::write(paths.servers_list_file(), json).map_err(|e| e.to_string())
}

pub fn detect_default_minecraft_dir() -> Option<String> {
    if let Some(roaming) = dirs::data_dir() {
        let mc = roaming.join(".minecraft");
        if mc.exists() {
            return Some(mc.to_string_lossy().to_string());
        }
    }
    None
}
