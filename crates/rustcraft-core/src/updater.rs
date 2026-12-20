use crate::paths::RustCraftPaths;
use crate::{APP_VERSION, HORIZON_VERSION};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const GITHUB_REPO: &str = "Kebinnnnn1/Horizon-Offline";
pub const GITHUB_LATEST_API: &str =
    "https://api.github.com/repos/Kebinnnnn1/Horizon-Offline/releases/latest";
pub const AZURE_UPDATE_MANIFEST_URL: &str =
    "https://horizonofflinefiles.blob.core.windows.net/releases/latest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub source: String, // "GitHub Releases" | "Azure Blob" | "Up to date"
    pub release_notes: String,
    pub published_at: String,
    pub launcher_download_url: Option<String>,
    pub installer_download_url: Option<String>,
    pub release_page_url: String,
    pub engine_version: String,
}

#[derive(Debug, Deserialize)]
struct AzureManifest {
    version: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    published_at: String,
    launcher_url: Option<String>,
    installer_url: Option<String>,
    #[serde(default)]
    engine_version: Option<String>,
}

/// Compares two semver strings like `"0.1.0"` and `"v0.2.0"`. Returns `true` if `latest > current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> (u32, u32, u32) {
        let clean = s.trim().trim_start_matches('v').trim_start_matches('V');
        let mut parts = clean.split('.').map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .unwrap_or(0)
        });
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    parse(latest) > parse(current)
}

/// Checks both GitHub Releases (`Kebinnnnn1/Horizon-Offline`) and Azure Blob (`latest.json`)
/// for a newer version of RustCraft.
pub fn check_for_updates() -> Result<UpdateInfo, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(format!("RustCraft/{}", APP_VERSION))
        .build()
        .map_err(|e| e.to_string())?;

    // 1. Try GitHub Releases API
    if let Ok(resp) = client.get(GITHUB_LATEST_API).send() {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>() {
                let tag = val["tag_name"].as_str().unwrap_or(APP_VERSION);
                let clean_ver = tag.trim_start_matches('v').to_string();
                let notes = val["body"]
                    .as_str()
                    .unwrap_or("No release notes provided.")
                    .to_string();
                let published_at = val["published_at"].as_str().unwrap_or("").to_string();
                let html_url = val["html_url"]
                    .as_str()
                    .unwrap_or("https://github.com/Kebinnnnn1/Horizon-Offline/releases")
                    .to_string();

                let mut launcher_url = None;
                let mut installer_url = None;
                if let Some(assets) = val["assets"].as_array() {
                    for a in assets {
                        let name = a["name"].as_str().unwrap_or("").to_lowercase();
                        let dl = a["browser_download_url"].as_str().map(String::from);
                        if name == "rustcraft.exe" {
                            launcher_url = dl;
                        } else if name == "rustcraft-installer.exe" {
                            installer_url = dl;
                        }
                    }
                }

                return Ok(UpdateInfo {
                    current_version: APP_VERSION.to_string(),
                    latest_version: clean_ver.clone(),
                    update_available: is_newer_version(APP_VERSION, &clean_ver),
                    source: "GitHub Releases".to_string(),
                    release_notes: notes,
                    published_at,
                    launcher_download_url: launcher_url,
                    installer_download_url: installer_url,
                    release_page_url: html_url,
                    engine_version: HORIZON_VERSION.to_string(),
                });
            }
        }
    }

    // 2. Fallback to Azure Blob Storage latest.json manifest
    if let Ok(resp) = client.get(AZURE_UPDATE_MANIFEST_URL).send() {
        if resp.status().is_success() {
            if let Ok(m) = resp.json::<AzureManifest>() {
                let clean_ver = m.version.trim_start_matches('v').to_string();
                return Ok(UpdateInfo {
                    current_version: APP_VERSION.to_string(),
                    latest_version: clean_ver.clone(),
                    update_available: is_newer_version(APP_VERSION, &clean_ver),
                    source: "Azure Blob Storage".to_string(),
                    release_notes: if m.notes.is_empty() {
                        "Update hosted on Azure Blob Storage.".to_string()
                    } else {
                        m.notes
                    },
                    published_at: m.published_at,
                    launcher_download_url: m.launcher_url,
                    installer_download_url: m.installer_url,
                    release_page_url: format!("https://github.com/{}/releases", GITHUB_REPO),
                    engine_version: m.engine_version.unwrap_or_else(|| HORIZON_VERSION.to_string()),
                });
            }
        }
    }

    // 3. No releases published yet — return current version cleanly
    Ok(UpdateInfo {
        current_version: APP_VERSION.to_string(),
        latest_version: APP_VERSION.to_string(),
        update_available: false,
        source: "Up to date (no remote release published yet)".to_string(),
        release_notes: "Push a GitHub release tag (e.g. v0.2.0) or upload latest.json to Azure Blob Storage to deliver updates.".to_string(),
        published_at: String::new(),
        launcher_download_url: None,
        installer_download_url: None,
        release_page_url: format!("https://github.com/{}/releases", GITHUB_REPO),
        engine_version: HORIZON_VERSION.to_string(),
    })
}

/// Downloads `rustcraft.exe` from the latest GitHub Release (or Azure Blob fallback) directly
/// into `dest_path` so `rustcraft-installer.exe` works as a standalone single-file installer.
pub fn download_latest_launcher_binary<F>(
    dest_path: &std::path::Path,
    mut on_progress: F,
) -> Result<String, String>
where
    F: FnMut(f32, String),
{
    on_progress(0.02, "Finding latest RustCraft launcher release...".to_string());
    let info = check_for_updates()?;
    let url = info.launcher_download_url.ok_or_else(|| {
        "No rustcraft.exe asset found in the latest GitHub Release or Azure manifest.".to_string()
    })?;

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent(format!("RustCraft-Installer/{}", APP_VERSION))
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("Failed to download rustcraft.exe: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Release server returned HTTP {}", resp.status()));
    }

    let total = resp.content_length().unwrap_or(6_400_000) as f64;
    let tmp = dest_path.with_extension("exe.tmp");
    let mut file = File::create(&tmp).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 65536];
    let mut downloaded = 0u64;
    let mut last_pct = 0u32;

    loop {
        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        downloaded += n as u64;
        let pct = ((downloaded as f64 / total) * 100.0) as u32;
        if pct > last_pct {
            last_pct = pct;
            on_progress(
                (downloaded as f64 / total) as f32,
                format!(
                    "Downloading rustcraft.exe v{} ({:.1} / {:.1} MB)...",
                    info.latest_version,
                    downloaded as f64 / 1_048_576.0,
                    total / 1_048_576.0
                ),
            );
        }
    }
    drop(file);
    fs::rename(&tmp, dest_path).map_err(|e| e.to_string())?;
    Ok(info.latest_version)
}

/// Downloads the updated `rustcraft.exe` (and optional `rustcraft-installer.exe`) and spawns
/// a detached Windows swapper that replaces the running binary and relaunches automatically.
pub fn download_and_apply_update<F>(
    paths: &RustCraftPaths,
    launcher_url: &str,
    installer_url: Option<&str>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f32, String),
{
    let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Cannot determine executable directory".to_string())?;
    let staged_exe = exe_dir.join("rustcraft.exe.new");

    on_progress(0.05, "Downloading updated RustCraft launcher...".to_string());
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent(format!("RustCraft/{}", APP_VERSION))
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .get(launcher_url)
        .send()
        .map_err(|e| format!("Update download failed: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Update server returned HTTP {}", resp.status()));
    }

    let total = resp.content_length().unwrap_or(6_500_000) as f64;
    let mut file = File::create(&staged_exe).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 65536];
    let mut downloaded = 0u64;
    let mut last_pct = 0u32;

    loop {
        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        downloaded += n as u64;
        let pct = ((downloaded as f64 / total) * 80.0) as u32;
        if pct > last_pct {
            last_pct = pct;
            on_progress(
                (pct as f32) / 100.0,
                format!(
                    "Downloading update ({:.1} / {:.1} MB)...",
                    downloaded as f64 / 1_048_576.0,
                    total / 1_048_576.0
                ),
            );
        }
    }
    drop(file);

    // Optionally update rustcraft-installer.exe in bin/
    if let Some(inst_url) = installer_url {
        on_progress(0.85, "Updating RustCraft installer...".to_string());
        if let Ok(r) = client.get(inst_url).send() {
            if r.status().is_success() {
                if let Ok(bytes) = r.bytes() {
                    let target_inst = paths.bin_dir().join("rustcraft-installer.exe");
                    let _ = fs::create_dir_all(paths.bin_dir());
                    let _ = fs::write(target_inst, &bytes);
                }
            }
        }
    }

    on_progress(0.96, "Applying update and restarting RustCraft...".to_string());
    let cur_str = current_exe.to_string_lossy().to_string();
    let new_str = staged_exe.to_string_lossy().to_string();

    // Write a clean temporary .bat script to avoid Rust/Windows cmd.exe quote-escaping issues
    let bat_path = std::env::temp_dir().join(format!("rustcraft-update-{}.bat", std::process::id()));
    let bat_content = format!(
        "@echo off\r\nping 127.0.0.1 -n 3 > nul\r\nmove /Y \"{}\" \"{}\" > nul\r\nstart \"\" \"{}\"\r\ndel \"%~f0\"\r\n",
        new_str, cur_str, cur_str
    );
    fs::write(&bat_path, bat_content).map_err(|e| format!("Failed to write updater script: {}", e))?;

    let mut cmd = Command::new("cmd");
    cmd.args(["/C", &bat_path.to_string_lossy()])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn()
        .map_err(|e| format!("Failed to spawn updater script: {}", e))?;

    Ok(())
}
