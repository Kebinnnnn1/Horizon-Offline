//! Horizon Rust engine discovery, offline settings, `horizon-prepare` runner, and `.hmod` manager.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PINNED_MC_VERSION: &str = "26.3";
pub const DEFAULT_ENGINE_URL: &str = match option_env!("HORIZON_ENGINE_URL") {
    Some(v) => v,
    None => "",
};
pub const DEFAULT_JAVA_RUNTIME_URL: &str = crate::mojang::JAVA_RUNTIMES_URL;

#[derive(Clone, Debug)]
pub struct ResearchLockPin {
    pub version: String,
    pub manifest_sha1: String,
    pub accepted_manifest_sha1: Vec<String>,
}

/// Reads Horizon's `research-lock.json` beside the selected Horizon build to learn the exact
/// pinned Mojang `manifest_sha1` (and accepted republished SHA-1s).
pub fn read_research_lock_pin(build_root: &Path) -> Option<ResearchLockPin> {
    let raw = fs::read_to_string(build_root.join("research-lock.json")).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let mc = val.get("minecraft")?.as_object()?;
    let version = mc.get("version")?.as_str()?.to_owned();
    let manifest_sha1 = mc.get("manifest_sha1")?.as_str()?.to_ascii_lowercase();
    let mut accepted = vec![manifest_sha1.clone()];
    if let Some(arr) = mc.get("accepted_manifest_sha1").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                accepted.push(s.to_ascii_lowercase());
            }
        }
    }
    Some(ResearchLockPin {
        version,
        manifest_sha1,
        accepted_manifest_sha1: accepted,
    })
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
#[cfg(windows)]
const ALLOW_LAN_SCRIPT: &str = include_str!("../scripts/allow-lan-firewall.ps1");

/// Best-effort detection of this PC's primary LAN IPv4 address (no packets are sent;
/// UDP `connect` queries the OS routing table so it works even offline on a local router).
pub fn detect_lan_ipv4() -> Option<String> {
    use std::net::{IpAddr, UdpSocket};
    for probe in ["8.8.8.8:80", "192.168.0.1:80", "10.0.0.1:80", "172.16.0.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect(probe).is_ok()
            && let Ok(addr) = sock.local_addr()
            && let IpAddr::V4(v4) = addr.ip()
            && !v4.is_loopback()
            && !v4.is_unspecified()
        {
            return Some(v4.to_string());
        }
    }
    None
}

/// Checks whether the Windows Defender Firewall rule for Horizon LAN discovery is present.
pub fn check_lan_firewall_ready() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("netsh");
        cmd.args([
            "advfirewall",
            "firewall",
            "show",
            "rule",
            "name=Horizon Offline LAN Discovery (UDP 4445)",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
        cmd.status().map(|s| s.success()).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Adds Windows Defender Firewall inbound allow rules for `horizon-client.exe` (bundled,
/// downloaded engine, and optional custom build) and UDP port 4445 (LAN discovery) across all
/// network profiles. Self-elevates via UAC only when not already running as Administrator.
pub fn configure_lan_firewall(
    app_dir: &Path,
    extra_client_exe: Option<&Path>,
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (app_dir, extra_client_exe);
        on_log("[OK] Windows Firewall configuration is only needed on Windows.");
        return Ok(());
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        let bundled_script = app_dir.join("scripts").join("allow-lan-firewall.ps1");
        let script_path = if bundled_script.is_file() {
            bundled_script
        } else {
            let fallback = app_data_dir().join("allow-lan-firewall.ps1");
            if let Some(parent) = fallback.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
            }
            fs::write(&fallback, ALLOW_LAN_SCRIPT)
                .map_err(|e| format!("write {}: {e}", fallback.display()))?;
            fallback
        };

        on_log("Configuring Windows Defender Firewall rules for Horizon LAN multiplayer (TCP + UDP 4445)...");
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path)
        .arg("-AppDir")
        .arg(app_dir);
        if let Some(exe) = extra_client_exe {
            cmd.arg("-ExtraClientExe").arg(exe);
        }
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);

        let output = cmd
            .output()
            .map_err(|e| format!("Failed to run firewall helper: {e}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        for line in stdout.lines().chain(stderr.lines()) {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                on_log(trimmed);
            }
        }
        if !output.status.success() {
            return Err(format!(
                "Firewall setup exited with {} (did you cancel the UAC prompt?).",
                output.status
            ));
        }
        on_log("[OK] Windows Firewall now allows Horizon LAN hosting & discovery (UDP 4445).");
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HorizonBuild {
    pub label: String,
    pub root: PathBuf,
    pub client_exe: PathBuf,
    pub prepare_exe: Option<PathBuf>,
    pub resources_dir: Option<PathBuf>,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModInfo {
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub path: PathBuf,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinEntry {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderPackInfo {
    pub file: String,
    pub kind: String,
    pub size_bytes: u64,
    pub path: PathBuf,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourcePackInfo {
    pub file: String,
    pub kind: String,
    pub size_bytes: u64,
    pub path: PathBuf,
    pub enabled: bool,
}

fn is_default_engine_url(v: &str) -> bool {
    v.trim().is_empty() || v == DEFAULT_ENGINE_URL
}

fn is_default_java_url(v: &str) -> bool {
    v.trim().is_empty() || v == DEFAULT_JAVA_RUNTIME_URL
}

fn default_true() -> bool {
    true
}

fn default_preset() -> String {
    "default".to_owned()
}

fn default_auto() -> String {
    "auto".to_owned()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub username: String,
    pub mc_version: String,
    pub game_dir: String,
    pub minecraft_dir: String,
    pub horizon_dir: String,
    pub resources_dir: String,
    pub java_home: String,
    #[serde(skip_serializing_if = "is_default_engine_url")]
    pub engine_url: String,
    #[serde(skip_serializing_if = "is_default_java_url")]
    pub java_runtime_url: String,
    pub server_address: String,
    pub fullscreen: bool,
    pub extra_args: String,
    pub include_server: bool,
    pub include_assets: bool,
    pub download_jobs: usize,
    pub skin_path: String,
    pub skin_slim: bool,
    #[serde(default = "default_preset")]
    pub performance_preset: String,
    #[serde(default = "default_auto")]
    pub graphics_api: String,
    #[serde(default = "default_auto")]
    pub gpu_adapter: String,
    #[serde(default = "default_true")]
    pub disable_hdr: bool,
    #[serde(default = "default_true")]
    pub minimize_on_launch: bool,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            username: "Player".to_owned(),
            mc_version: PINNED_MC_VERSION.to_owned(),
            game_dir: default_game_dir().to_string_lossy().into_owned(),
            minecraft_dir: default_minecraft_dir().to_string_lossy().into_owned(),
            horizon_dir: String::new(),
            resources_dir: String::new(),
            java_home: String::new(),
            engine_url: DEFAULT_ENGINE_URL.to_owned(),
            java_runtime_url: DEFAULT_JAVA_RUNTIME_URL.to_owned(),
            server_address: String::new(),
            fullscreen: false,
            extra_args: String::new(),
            include_server: true,
            include_assets: true,
            download_jobs: 12,
            skin_path: String::new(),
            skin_slim: false,
            performance_preset: default_preset(),
            graphics_api: default_auto(),
            gpu_adapter: default_auto(),
            disable_hdr: true,
            minimize_on_launch: true,
        }
    }
}

fn user_data_root() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    }
    #[cfg(windows)]
    {
        std::env::var("APPDATA").ok().map(PathBuf::from)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::env::var("XDG_DATA_HOME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".local").join("share"))
            })
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Some(root) = user_data_root() {
        return root.join("horizon-offline");
    }
    PathBuf::from(".").join(".horizon-offline")
}

pub fn default_game_dir() -> PathBuf {
    if let Some(root) = user_data_root() {
        let std_dir = root.join("horizon");
        if std_dir.is_dir() || cfg!(target_os = "macos") {
            return std_dir;
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let legacy = PathBuf::from(profile).join("horizon-game");
        if legacy.is_dir() {
            return legacy;
        }
    }
    app_data_dir().join("game")
}

pub fn default_minecraft_dir() -> PathBuf {
    app_data_dir().join("minecraft")
}

pub fn default_resources_dir(version: &str) -> PathBuf {
    app_data_dir().join("resources").join(version)
}

pub fn default_engine_dir() -> PathBuf {
    app_data_dir().join("engine")
}

pub fn default_java_runtime_dir() -> PathBuf {
    app_data_dir().join("runtime").join("java-runtime-epsilon")
}

pub fn default_skins_dir() -> PathBuf {
    app_data_dir().join("skins")
}

/// Validates a Minecraft skin PNG (`64×64`, `64×32`, or HD `128×128` / `256×256` / `512×512` /
/// `128×64` multiples of 64) and returns `(width, height, rgba)`.
pub fn decode_valid_skin_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let icon = eframe::icon_data::from_png_bytes(bytes)
        .map_err(|e| format!("Not a valid PNG image: {e}"))?;
    let valid_square = matches!(icon.width, 64 | 128 | 256 | 512 | 1024) && icon.height == icon.width;
    let valid_legacy = matches!(icon.width, 64 | 128 | 256 | 512 | 1024) && icon.height * 2 == icon.width;
    if !valid_square && !valid_legacy {
        return Err(format!(
            "Skin PNG must be 64×64, 64×32, or HD 128×128 (got {}×{}).",
            icon.width, icon.height
        ));
    }
    Ok((icon.width, icon.height, icon.rgba))
}

fn downsample_skin_rgba(rgba: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let scale_x = (src_w / dst_w).max(1) as usize;
    let scale_y = (src_h / dst_h).max(1) as usize;
    let sw = src_w as usize;
    let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
    for dy in 0..dst_h as usize {
        for dx in 0..dst_w as usize {
            let mut r_sum = 0u64;
            let mut g_sum = 0u64;
            let mut b_sum = 0u64;
            let mut a_sum = 0u64;
            let mut count = 0u64;
            for oy in 0..scale_y {
                for ox in 0..scale_x {
                    let sx = dx * scale_x + ox;
                    let sy = dy * scale_y + oy;
                    let si = (sy * sw + sx) * 4;
                    let a = rgba[si + 3] as u64;
                    r_sum += rgba[si] as u64 * a;
                    g_sum += rgba[si + 1] as u64 * a;
                    b_sum += rgba[si + 2] as u64 * a;
                    a_sum += a;
                    count += 1;
                }
            }
            let di = (dy * dst_w as usize + dx) * 4;
            if a_sum > 0 {
                out[di] = (r_sum / a_sum).min(255) as u8;
                out[di + 1] = (g_sum / a_sum).min(255) as u8;
                out[di + 2] = (b_sum / a_sum).min(255) as u8;
                out[di + 3] = (a_sum / count.max(1)).min(255) as u8;
            }
        }
    }
    out
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header encode failed: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG data encode failed: {e}"))?;
    }
    Ok(buf)
}

#[derive(Clone, Debug)]
pub struct ImportedSkin {
    pub path: PathBuf,
    pub original_size: (u32, u32),
    pub converted_size: Option<(u32, u32)>,
}

/// Imports and validates a `.png` skin file into `%APPDATA%\horizon-offline\skins\`.
/// HD skins (`128×128`, `256×256`, etc.) are automatically converted cleanly to `64×64` (or `64×32`)
/// because Horizon / Minecraft Java Edition natively loads 64×64 / 64×32 skin textures.
pub fn import_skin_png(src: &Path) -> Result<ImportedSkin, String> {
    let bytes = fs::read(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    let (w, h, rgba) = decode_valid_skin_png(&bytes)?;
    let (out_bytes, converted_size) = if w == 64 && (h == 64 || h == 32) {
        (bytes, None)
    } else {
        let dst_w = 64u32;
        let dst_h = if h * 2 == w { 32u32 } else { 64u32 };
        let down = downsample_skin_rgba(&rgba, w, h, dst_w, dst_h);
        (encode_rgba_png(dst_w, dst_h, &down)?, Some((dst_w, dst_h)))
    };

    let dir = default_skins_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let file_name = src
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| s.to_ascii_lowercase().ends_with(".png"))
        .unwrap_or("custom_skin.png");
    let dst = dir.join(file_name);
    fs::write(&dst, &out_bytes).map_err(|e| format!("write {}: {e}", dst.display()))?;
    Ok(ImportedSkin {
        path: dst,
        original_size: (w, h),
        converted_size,
    })
}

/// Scrubs any `http://` / `https://` endpoint URLs or known storage hostnames from log & status
/// strings so internal CDN/Azure endpoints are never exposed in the Console or UI.
pub fn redact_endpoints(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let next_http = lower.find("http://");
        let next_https = lower.find("https://");
        let next_url = match (next_http, next_https) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(idx) = next_url {
            out.push_str(&rest[..idx]);
            let after = &rest[idx..];
            let end = after
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, ')' | ']' | '}' | '"' | '\'' | ',' | ';' | '<' | '>')
                })
                .unwrap_or(after.len());
            let url_tok = &after[..end];
            let url_lower = url_tok.to_ascii_lowercase();
            let replacement = if url_lower.contains("blob.core.windows.net")
                || url_lower.contains("horizon-engine")
            {
                "[engine-host]"
            } else if url_lower.contains("mojang.com") || url_lower.contains("minecraft.net") {
                "[mojang-cdn]"
            } else {
                "[endpoint]"
            };
            out.push_str(replacement);
            rest = &after[end..];
        } else {
            out.push_str(rest);
            break;
        }
    }

    // Also scrub bare hostnames if a DNS/TLS error omits the scheme
    let mut dynamic_hosts: Vec<(&str, &str)> = vec![
        ("piston-meta.mojang.com", "[mojang-cdn]"),
        ("piston-data.mojang.com", "[mojang-cdn]"),
        ("libraries.minecraft.net", "[mojang-cdn]"),
        ("resources.download.minecraft.net", "[mojang-cdn]"),
    ];
    let compiled_host = DEFAULT_ENGINE_URL
        .split_once("://")
        .map(|(_, r)| r.split('/').next().unwrap_or(""))
        .filter(|h| !h.is_empty());
    if let Some(host) = compiled_host {
        dynamic_hosts.push((host, "[engine-host]"));
    }
    for (needle, repl) in dynamic_hosts {
        let needle_lower = needle.to_ascii_lowercase();
        if out.to_ascii_lowercase().contains(&needle_lower) {
            let mut scrubbed = String::with_capacity(out.len());
            let mut rem = out.as_str();
            while let Some(pos) = rem.to_ascii_lowercase().find(&needle_lower) {
                scrubbed.push_str(&rem[..pos]);
                scrubbed.push_str(repl);
                rem = &rem[pos + needle.len()..];
            }
            scrubbed.push_str(rem);
            out = scrubbed;
        }
    }
    // Scrub any remaining *.blob.core.windows.net bare hostnames
    while let Some(suffix_pos) = out.to_ascii_lowercase().find(".blob.core.windows.net") {
        let start = out[..suffix_pos]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
            .map(|i| i + 1)
            .unwrap_or(0);
        let end = suffix_pos + ".blob.core.windows.net".len();
        out.replace_range(start..end, "[engine-host]");
    }
    out
}

pub fn scan_saved_skins() -> Vec<SkinEntry> {
    let dir = default_skins_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        })
        .collect();
    entries.sort();
    entries
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("skin")
                .to_owned();
            SkinEntry { name, path }
        })
        .collect()
}

// ── Shader Packs (`shaderpacks/` + `horizon-graphics.txt`) ──────────────────

pub fn read_picked_shader_pack(game_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(game_dir.join("horizon-graphics.txt")).ok()?;
    for line in raw.lines() {
        if let Some(val) = line.trim().strip_prefix("pickedShaderPack:") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Updates `pickedShaderPack:<file>` in `<game_dir>/horizon-graphics.txt` (passing `None` disables
/// shaders) while preserving every other graphics setting untouched.
pub fn set_picked_shader_pack(game_dir: &Path, pack_file: Option<&str>) -> Result<(), String> {
    fs::create_dir_all(game_dir).map_err(|e| format!("mkdir {}: {e}", game_dir.display()))?;
    let path = game_dir.join("horizon-graphics.txt");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let new_line = format!("pickedShaderPack:{}", pack_file.unwrap_or(""));
    let mut found = false;
    let mut out: Vec<String> = existing
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("pickedShaderPack:") {
                found = true;
                new_line.clone()
            } else {
                line.to_owned()
            }
        })
        .collect();
    if !found {
        out.push(new_line);
    }
    fs::write(&path, format!("{}\n", out.join("\n")))
        .map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn scan_shader_packs(game_dir: &Path) -> Vec<ShaderPackInfo> {
    let dir = game_dir.join("shaderpacks");
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let picked = read_picked_shader_pack(game_dir);
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();

    let mut out = Vec::new();
    for path in entries {
        let Some(file) = path.file_name().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        if file.starts_with('.') {
            continue;
        }
        let kind = if path.is_file() {
            match path.extension().and_then(|s| s.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("hshader") => "horizon",
                Some("zip") => "classic",
                _ => continue,
            }
        } else if path.is_dir() {
            if path.join("horizon-shaders.toml").is_file() {
                "horizon"
            } else if path.join("shaders").is_dir() {
                "classic"
            } else {
                continue;
            }
        } else {
            continue;
        };
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let enabled = picked.as_deref() == Some(file.as_str());
        out.push(ShaderPackInfo {
            file,
            kind: kind.to_owned(),
            size_bytes,
            path,
            enabled,
        });
    }
    out
}

pub fn import_shader_pack(game_dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let dir = game_dir.join("shaderpacks");
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let name = src
        .file_name()
        .ok_or_else(|| "Selected shader file has no name.".to_owned())?;
    let dst = dir.join(name);
    fs::copy(src, &dst).map_err(|e| format!("copy shader: {e}"))?;
    Ok(dst)
}

// ── Resource Packs (`resourcepacks/` + `options.txt`) ───────────────────────

pub fn read_enabled_resource_packs(game_dir: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(game_dir.join("options.txt")) else {
        return Vec::new();
    };
    for line in raw.lines() {
        if let Some(val) = line.trim().strip_prefix("resourcePacks:")
            && let Ok(list) = serde_json::from_str::<Vec<String>>(val.trim())
        {
            return list;
        }
    }
    Vec::new()
}

/// Toggles `"file/<pack_file>"` in `<game_dir>/options.txt`'s `resourcePacks:[...]` JSON array
/// (keeping `"vanilla"` and preserving every other option line untouched).
pub fn set_resource_pack_enabled(
    game_dir: &Path,
    pack_file: &str,
    enabled: bool,
) -> Result<(), String> {
    fs::create_dir_all(game_dir).map_err(|e| format!("mkdir {}: {e}", game_dir.display()))?;
    let path = game_dir.join("options.txt");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut packs = read_enabled_resource_packs(game_dir);
    let token = format!("file/{pack_file}");
    if enabled {
        if packs.is_empty() {
            packs.push("vanilla".to_owned());
        }
        if !packs.iter().any(|p| p == &token) {
            packs.push(token);
        }
    } else {
        packs.retain(|p| p != &token);
    }
    let encoded = serde_json::to_string(&packs).map_err(|e| e.to_string())?;
    let new_line = format!("resourcePacks:{encoded}");

    let mut found = false;
    let mut out: Vec<String> = existing
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("resourcePacks:") {
                found = true;
                new_line.clone()
            } else {
                line.to_owned()
            }
        })
        .collect();
    if !found {
        out.push(new_line);
    }
    fs::write(&path, format!("{}\n", out.join("\n")))
        .map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn scan_resource_packs(game_dir: &Path) -> Vec<ResourcePackInfo> {
    let dir = game_dir.join("resourcepacks");
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let enabled_list = read_enabled_resource_packs(game_dir);
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();

    let mut out = Vec::new();
    for path in entries {
        let Some(file) = path.file_name().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        if file.starts_with('.') {
            continue;
        }
        let kind = if path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            "zip"
        } else if path.is_dir() && path.join("pack.mcmeta").is_file() {
            "folder"
        } else {
            continue;
        };
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let token = format!("file/{file}");
        let enabled = enabled_list.iter().any(|p| p == &token);
        out.push(ResourcePackInfo {
            file,
            kind: kind.to_owned(),
            size_bytes,
            path,
            enabled,
        });
    }
    out
}

pub fn import_resource_pack(game_dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let dir = game_dir.join("resourcepacks");
    fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let name = src
        .file_name()
        .ok_or_else(|| "Selected resource pack has no name.".to_owned())?;
    let dst = dir.join(name);
    fs::copy(src, &dst).map_err(|e| format!("copy resource pack: {e}"))?;
    Ok(dst)
}

pub fn format_size_short(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else if bytes > 0 {
        format!("{bytes} B")
    } else {
        "Folder".to_owned()
    }
}

fn resolve_java_candidate(dir: &Path) -> Option<PathBuf> {
    let bin = if cfg!(windows) { "java.exe" } else { "java" };
    for cand in [
        dir.to_path_buf(),
        dir.join("jre.bundle").join("Contents").join("Home"),
        dir.join("Contents").join("Home"),
    ] {
        if cand.join("bin").join(bin).is_file() {
            return Some(cand);
        }
    }
    None
}

fn has_java_exe(dir: &Path) -> bool {
    resolve_java_candidate(dir).is_some()
}

/// Resolves an installed Java 25 runtime directory (custom setting -> downloaded runtime ->
/// Horizon Launcher runtime -> macOS JVM store -> JAVA_HOME).
pub fn detect_java_home(custom_java_home: &str) -> Option<PathBuf> {
    if !custom_java_home.trim().is_empty() {
        let p = PathBuf::from(custom_java_home.trim());
        if let Some(found) = resolve_java_candidate(&p) {
            return Some(found);
        }
    }

    let managed = default_java_runtime_dir();
    if let Some(found) = resolve_java_candidate(&managed) {
        return Some(found);
    }
    if let Ok(rd) = fs::read_dir(&managed) {
        for entry in rd.flatten().map(|e| e.path()) {
            if entry.is_dir()
                && let Some(found) = resolve_java_candidate(&entry)
            {
                return Some(found);
            }
        }
    }

    if let Some(root) = user_data_root() {
        let launcher_rt = root
            .join("horizon-launcher")
            .join("minecraft")
            .join("runtime")
            .join("java-runtime-epsilon");
        if let Some(found) = resolve_java_candidate(&launcher_rt) {
            return Some(found);
        }
    }

    #[cfg(target_os = "macos")]
    {
        let jvms = Path::new("/Library/Java/JavaVirtualMachines");
        if let Ok(rd) = fs::read_dir(jvms) {
            let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            dirs.reverse();
            for entry in dirs {
                if let Some(found) = resolve_java_candidate(&entry) {
                    return Some(found);
                }
            }
        }
    }

    if let Ok(jh) = std::env::var("JAVA_HOME") {
        let p = PathBuf::from(jh);
        if let Some(found) = resolve_java_candidate(&p) {
            return Some(found);
        }
    }

    None
}

/// Normalizes a directory path for Windows Explorer / native folder dialogs:
/// replaces `/` with `\` and strips any `\\?\` UNC prefix (which causes `explorer.exe`
/// to fall back to Documents!).
pub fn normalize_explorer_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    if cfg!(windows) {
        PathBuf::from(stripped.replace('/', "\\"))
    } else {
        PathBuf::from(stripped)
    }
}

/// Finds the closest existing directory for `path` (used to seed native folder picker dialogs).
pub fn closest_existing_dir(path: &Path) -> Option<PathBuf> {
    let mut cur = Some(normalize_explorer_path(path));
    while let Some(p) = cur {
        if p.is_dir() {
            return Some(p);
        }
        cur = p.parent().map(Path::to_path_buf);
    }
    None
}

/// Opens the exact target directory in the OS file manager (creating it first if needed so
/// Windows Explorer never falls back to Documents).
pub fn open_folder_in_explorer(path: &Path) -> Result<(), String> {
    let target = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    fs::create_dir_all(target).map_err(|e| format!("mkdir {}: {e}", target.display()))?;
    let clean = normalize_explorer_path(
        &target
            .canonicalize()
            .unwrap_or_else(|_| target.to_path_buf()),
    );
    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .arg(&clean)
            .spawn()
            .map_err(|e| format!("Failed to open {}: {e}", clean.display()))?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&clean)
            .spawn()
            .map_err(|e| format!("Failed to open {}: {e}", clean.display()))?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(&clean).spawn();
    }
    Ok(())
}

/// Downloads and extracts `horizon-engine-windows-x64.zip` into `dest_dir` with live progress.
pub fn download_horizon_engine(
    url: &str,
    dest_dir: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &(dyn Fn(&str, f32) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    let url = url.trim();
    if url.is_empty() {
        return Err("Engine URL is empty. Set it in Settings.".to_owned());
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir {}: {e}", dest_dir.display()))?;
    let zip_path = dest_dir.join("horizon-engine.zip.tmp");

    on_log("Downloading Horizon Rust engine...");
    on_progress("Connecting to engine host...", 0.02);

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(120))
        .user_agent("Horizon-Offline/0.1")
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("Engine download failed ({url}): {e}"))?;
    let total_bytes: Option<u64> = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());

    let mut reader = resp.into_reader();
    let raw_out = File::create(&zip_path).map_err(|e| format!("create zip: {e}"))?;
    let mut out = BufWriter::with_capacity(256 * 1024, raw_out);
    let mut buf = [0u8; 65_536];
    let mut downloaded: u64 = 0;
    let mut last_pct_step: u64 = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = fs::remove_file(&zip_path);
            return Err("Cancelled".to_owned());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("read stream: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| format!("write zip: {e}"))?;
        downloaded += n as u64;
        if downloaded.saturating_sub(last_pct_step) >= 512 * 1024 {
            last_pct_step = downloaded;
            if let Some(total) = total_bytes
                && total > 0
            {
                let frac = (downloaded as f32 / total as f32) * 0.75;
                on_progress(
                    &format!(
                        "Downloading Horizon Engine: {:.1} / {:.1} MB",
                        downloaded as f64 / 1_048_576.0,
                        total as f64 / 1_048_576.0
                    ),
                    frac,
                );
            } else {
                on_progress(
                    &format!(
                        "Downloading Horizon Engine: {:.1} MB",
                        downloaded as f64 / 1_048_576.0
                    ),
                    0.35,
                );
            }
        }
    }
    out.flush().map_err(|e| format!("flush zip: {e}"))?;
    drop(out);

    on_log("Extracting Horizon engine archive...");
    on_progress("Extracting Horizon Engine...", 0.80);

    let file = File::open(&zip_path).map_err(|e| format!("open zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("invalid zip: {e}"))?;
    let total_entries = archive.len().max(1);
    for i in 0..archive.len() {
        if cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&zip_path);
            return Err("Cancelled".to_owned());
        }
        let mut entry = archive.by_index(i).map_err(|e| format!("zip entry: {e}"))?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let target = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("mkdir {}: {e}", target.display()))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
            }
            let raw_dst =
                File::create(&target).map_err(|e| format!("create {}: {e}", target.display()))?;
            let mut dst = BufWriter::with_capacity(256 * 1024, raw_dst);
            std::io::copy(&mut entry, &mut dst)
                .map_err(|e| format!("extract {}: {e}", target.display()))?;
            dst.flush()
                .map_err(|e| format!("flush {}: {e}", target.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = entry.unix_mode() {
                    let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode));
                }
                let fname = target.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if matches!(
                    fname,
                    "horizon-client" | "horizon-prepare" | "horizon-server" | "horizon-ctl"
                ) || fname.ends_with(".dylib")
                    || fname.ends_with(".so")
                {
                    let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
                }
            }
        }
        let frac = 0.80 + (i as f32 / total_entries as f32) * 0.20;
        on_progress("Extracting Horizon Engine...", frac);
    }
    let _ = fs::remove_file(&zip_path);

    let exe_name = if cfg!(windows) {
        "horizon-client.exe"
    } else {
        "horizon-client"
    };
    let exe = dest_dir.join(exe_name);
    if !exe.is_file() {
        return Err(format!(
            "Extracted archive did not contain {exe_name} in {}",
            dest_dir.display()
        ));
    }
    on_log(&format!("[OK] Horizon Rust engine installed to {}", dest_dir.display()));
    Ok(dest_dir.to_path_buf())
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn load_settings() -> LauncherSettings {
    let path = app_data_dir().join("launcher-settings.json");
    if let Ok(raw) = fs::read_to_string(&path)
        && let Ok(parsed) = serde_json::from_str::<LauncherSettings>(&raw)
    {
        return parsed;
    }
    LauncherSettings::default()
}

pub fn save_settings(settings: &LauncherSettings) -> Result<(), String> {
    let path = app_data_dir().join("launcher-settings.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(&path, format!("{body}\n")).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Scans `<minecraft_dir>/versions/` once and returns the set of version IDs whose `<id>.jar`
/// exists on disk (used to avoid per-frame `is_file()` syscalls in the Versions tab).
pub fn scan_installed_mc_versions(minecraft_dir: &Path) -> HashSet<String> {
    let mut installed = HashSet::new();
    let Ok(rd) = fs::read_dir(minecraft_dir.join("versions")) else {
        return installed;
    };
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        if let Some(id) = dir.file_name().and_then(|s| s.to_str())
            && dir.join(format!("{id}.jar")).is_file()
        {
            installed.insert(id.to_owned());
        }
    }
    installed
}

/// Returns true only when `horizon-prepare` has actually completed and written
/// `horizon-resources.json` (an empty folder from an aborted run does NOT count).
pub fn has_prepared_resources(dir: &Path) -> bool {
    dir.join("horizon-resources.json").is_file()
}

fn resolve_build_resources(build_root: &Path, versions_parent: Option<&Path>) -> Option<PathBuf> {
    let direct = build_root
        .join(".local")
        .join("horizon-client")
        .join(PINNED_MC_VERSION);
    if has_prepared_resources(&direct) {
        return Some(direct);
    }
    let native_meta = build_root.join("native-mods.json");
    if let (Ok(raw), Some(vp)) = (fs::read_to_string(&native_meta), versions_parent)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let Some(base_tag) = val.get("base").and_then(Value::as_str)
    {
        let base_res = vp
            .join(base_tag)
            .join(".local")
            .join("horizon-client")
            .join(PINNED_MC_VERSION);
        if has_prepared_resources(&base_res) {
            return Some(base_res);
        }
    }
    let fallback = default_resources_dir(PINNED_MC_VERSION);
    has_prepared_resources(&fallback).then_some(fallback)
}

fn inspect_build_folder(
    folder: &Path,
    kind: &str,
    versions_parent: Option<&Path>,
    label_prefix: &str,
) -> Option<HorizonBuild> {
    let exe_name = if cfg!(windows) {
        "horizon-client.exe"
    } else {
        "horizon-client"
    };
    let prep_name = if cfg!(windows) {
        "horizon-prepare.exe"
    } else {
        "horizon-prepare"
    };

    let mut client = folder.join(exe_name);
    if !client.is_file() {
        let mut found = None;
        for prof in ["target/fast", "target/release", "target/debug"] {
            let cand = folder.join(prof).join(exe_name);
            if cand.is_file() {
                found = Some(cand);
                break;
            }
        }
        client = found?;
    }

    let prepare = client
        .parent()
        .map(|p| p.join(prep_name))
        .filter(|p| p.is_file())
        .or_else(|| {
            let alt = folder.join(prep_name);
            alt.is_file().then_some(alt)
        });

    let resources_dir = resolve_build_resources(folder, versions_parent);
    let base_name = folder
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Horizon");
    let mut label = if label_prefix.is_empty() {
        base_name.to_owned()
    } else {
        format!("{label_prefix}: {base_name}")
    };

    if let Ok(raw) = fs::read_to_string(folder.join("native-mods.json"))
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let Some(mods) = val.get("mods").and_then(Value::as_array)
        && !mods.is_empty()
    {
        let names: Vec<&str> = mods
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str))
            .collect();
        if !names.is_empty() {
            label = format!("{base_name} [{}]", names.join(", "));
        }
    }

    Some(HorizonBuild {
        label,
        root: folder.to_path_buf(),
        client_exe: client,
        prepare_exe: prepare,
        resources_dir,
        kind: kind.to_owned(),
    })
}

/// Discovers usable Horizon client binaries: custom folder, bundled `{app}/horizon`,
/// official Horizon Launcher version store, and local Desktop checkout.
pub fn discover_horizon_builds(custom_dir: &str, app_dir: &Path) -> Vec<HorizonBuild> {
    let mut builds = Vec::new();
    let mut seen = HashSet::new();

    let mut push = |b: Option<HorizonBuild>| {
        if let Some(build) = b {
            let key = build
                .client_exe
                .canonicalize()
                .unwrap_or_else(|_| build.client_exe.clone())
                .to_string_lossy()
                .to_ascii_lowercase();
            if seen.insert(key) {
                builds.push(build);
            }
        }
    };

    if !custom_dir.trim().is_empty() {
        let mut p = PathBuf::from(custom_dir.trim());
        if p.is_file() {
            if let Some(parent) = p.parent() {
                p = parent.to_path_buf();
            }
        }
        if p.is_dir() {
            push(inspect_build_folder(&p, "custom", None, "Custom"));
        }
    }

    // Bundled runtime shipped inside the installer ({app}/horizon or macOS .app/Contents/Resources/horizon)
    let bundled = app_dir.join("horizon");
    if bundled.is_dir() {
        push(inspect_build_folder(&bundled, "bundled", None, "Bundled"));
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(contents_dir) = app_dir.parent() {
            let mac_res = contents_dir.join("Resources").join("horizon");
            if mac_res.is_dir() {
                push(inspect_build_folder(&mac_res, "bundled", None, "Bundled"));
            }
        }
    }
    push(inspect_build_folder(app_dir, "bundled", None, "Bundled"));

    // Downloaded engine inside app_data_dir()/engine
    let downloaded_engine = default_engine_dir();
    if downloaded_engine.is_dir() {
        push(inspect_build_folder(&downloaded_engine, "downloaded", None, "Installed"));
    }

    // Official Horizon Launcher versions (%APPDATA% or ~/Library/Application Support)
    if let Some(root) = user_data_root() {
        let versions_dir = root.join("horizon-launcher").join("versions");
        if let Ok(rd) = fs::read_dir(&versions_dir) {
            let mut dirs: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|n| !n.starts_with('.'))
                })
                .collect();
            dirs.sort_by_key(|p| {
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let rank = if name.starts_with("native-") {
                    0
                } else if name.starts_with("developer-") {
                    1
                } else {
                    2
                };
                (rank, name.to_owned())
            });
            for entry in dirs {
                let name = entry.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let kind = if name.starts_with("native-") {
                    "native"
                } else if name.starts_with("developer-") {
                    "developer"
                } else {
                    "release"
                };
                push(inspect_build_folder(&entry, kind, Some(&versions_dir), ""));
            }
        }
    }

    if let Ok(profile) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let checkout = PathBuf::from(profile).join("Desktop").join("Horizon");
        if checkout.is_dir() {
            push(inspect_build_folder(&checkout, "checkout", None, "Checkout"));
        }
    }

    builds
}

pub fn read_mods_txt(game_dir: &Path) -> (BTreeMap<String, bool>, Vec<String>) {
    let mut states = BTreeMap::new();
    let mut others = Vec::new();
    let Ok(raw) = fs::read_to_string(game_dir.join("horizon-mods.txt")) else {
        return (states, others);
    };
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("mod.")
            && let Some((id, val)) = rest.split_once(':')
        {
            states.insert(id.trim().to_owned(), val.trim().eq_ignore_ascii_case("true"));
        } else if !trimmed.is_empty() {
            others.push(line.to_owned());
        }
    }
    (states, others)
}

pub fn write_mods_txt(
    game_dir: &Path,
    states: &BTreeMap<String, bool>,
    others: &[String],
) -> Result<(), String> {
    fs::create_dir_all(game_dir).map_err(|e| format!("mkdir {}: {e}", game_dir.display()))?;
    let mut lines: Vec<String> = states
        .iter()
        .map(|(id, on)| format!("mod.{id}:{}", if *on { "true" } else { "false" }))
        .collect();
    lines.extend(others.iter().cloned());
    fs::write(
        game_dir.join("horizon-mods.txt"),
        format!("{}\n", lines.join("\n")),
    )
    .map_err(|e| format!("write horizon-mods.txt: {e}"))
}

pub fn inspect_hmod(path: &Path) -> Option<(String, String, String, String)> {
    let (raw_toml, has_wasm) = if path.is_file()
        && path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("hmod"))
    {
        let file = File::open(path).ok()?;
        let mut archive = zip::ZipArchive::new(file).ok()?;
        let has_wasm = archive.by_name("mod.wasm").is_ok();
        let mut entry = archive.by_name("horizon-mod.toml").ok()?;
        let mut buf = String::new();
        entry.read_to_string(&mut buf).ok()?;
        (buf, has_wasm)
    } else if path.is_dir() && path.join("horizon-mod.toml").is_file() {
        let buf = fs::read_to_string(path.join("horizon-mod.toml")).ok()?;
        let has_wasm = path.join("mod.wasm").is_file();
        (buf, has_wasm)
    } else {
        return None;
    };

    let parsed: toml::Value = toml::from_str(&raw_toml).ok()?;
    let id = parsed
        .get("id")
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_owned()
        });
    let name = parsed
        .get("name")
        .and_then(toml::Value::as_str)
        .unwrap_or(&id)
        .to_owned();
    let version = parsed
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("0.0.0")
        .to_owned();
    let kind = if parsed.get("native").is_some() {
        "native"
    } else if has_wasm {
        "wasm"
    } else {
        "content"
    };
    Some((id, name, version, kind.to_owned()))
}

pub fn scan_installed_mods(game_dir: &Path) -> Vec<ModInfo> {
    let (states, _) = read_mods_txt(game_dir);
    let mut mods = Vec::new();
    for sub in ["horizon-mods", "horizon-native-mods"] {
        let dir = game_dir.join(sub);
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for entry in entries {
            if entry
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with('.'))
            {
                continue;
            }
            if let Some((mod_id, name, version, kind)) = inspect_hmod(&entry) {
                let enabled = states.get(&mod_id).copied().unwrap_or(false);
                mods.push(ModInfo {
                    mod_id,
                    name,
                    version,
                    kind,
                    path: entry,
                    enabled,
                });
            }
        }
    }
    mods
}

pub fn set_mod_enabled(game_dir: &Path, mod_id: &str, enabled: bool) -> Result<(), String> {
    let (mut states, others) = read_mods_txt(game_dir);
    states.insert(mod_id.to_owned(), enabled);
    write_mods_txt(game_dir, &states, &others)
}

pub fn sanitize_username(username: &str) -> String {
    let clean: String = username
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(16)
        .collect();
    if clean.len() < 3 {
        "Player".to_owned()
    } else {
        clean
    }
}

pub fn ensure_offline_player_name(game_dir: &Path, username: &str) -> Result<String, String> {
    let clean = sanitize_username(username);
    fs::create_dir_all(game_dir).map_err(|e| format!("mkdir {}: {e}", game_dir.display()))?;
    fs::write(game_dir.join("horizon-player.txt"), format!("name:{clean}\n"))
        .map_err(|e| format!("write horizon-player.txt: {e}"))?;
    Ok(clean)
}

pub fn build_launch_args(
    build: &HorizonBuild,
    game_dir: &Path,
    resources_dir: Option<&Path>,
    username: &str,
    fullscreen: bool,
    server_address: &str,
    extra_args: &str,
) -> Vec<String> {
    let clean = sanitize_username(username);
    let mut args = vec![
        "--game-dir".to_owned(),
        game_dir.to_string_lossy().into_owned(),
        "--name".to_owned(),
        clean,
    ];
    if let Some(res) = resources_dir.or(build.resources_dir.as_deref()) {
        args.push("--resources".to_owned());
        args.push(res.to_string_lossy().into_owned());
    }
    if fullscreen {
        args.push("--fullscreen".to_owned());
    }
    if !server_address.trim().is_empty() {
        args.push("--server".to_owned());
        args.push(server_address.trim().to_owned());
    }
    for token in extra_args.split_whitespace() {
        args.push(token.to_owned());
    }
    args
}

fn upsert_kv_file(path: &Path, updates: &[(&str, &str)]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let existing = fs::read_to_string(path).unwrap_or_default();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for line in existing.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if let Some((k, _)) = trimmed.split_once(':')
            && let Some((_, new_val)) = updates.iter().find(|(uk, _)| *uk == k.trim())
        {
            if seen.insert(k.trim()) {
                out.push(format!("{}:{new_val}", k.trim()));
            }
            continue;
        }
        out.push(line.to_owned());
    }
    for (uk, uv) in updates {
        if !seen.contains(uk) {
            out.push(format!("{uk}:{uv}"));
        }
    }
    let body = if out.is_empty() {
        String::new()
    } else {
        format!("{}\n", out.join("\n"))
    };
    fs::write(path, body).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Applies a hardware-tuned graphics + vanilla options preset (`"laptop"`, `"ultra_low"`,
/// `"balanced"`, or `"default"` which leaves existing files untouched) to `horizon-graphics.txt`
/// and `options.txt` while preserving all unrelated keys (keybinds, resource packs, etc.).
pub fn apply_performance_preset(
    game_dir: &Path,
    preset: &str,
    graphics_api: &str,
) -> Result<String, String> {
    fs::create_dir_all(game_dir).map_err(|e| format!("mkdir {}: {e}", game_dir.display()))?;
    let api_val = match graphics_api.trim().to_ascii_lowercase().as_str() {
        "metal" => Some("metal"),
        "dx12" => Some("dx12"),
        "vulkan" => Some("vulkan"),
        "opengl" => Some("opengl"),
        _ => None,
    };

    let gfx_path = game_dir.join("horizon-graphics.txt");
    let opts_path = game_dir.join("options.txt");

    match preset.trim().to_ascii_lowercase().as_str() {
        "laptop" => {
            let mut gfx = vec![
                ("preset", "custom"),
                ("batteryMode", "true"),
                ("hdr", "false"),
                ("rayTracing", "off"),
                ("textureBudgetMiB", "96"),
                ("pbrBudgetMiB", "32"),
                ("uploadBudgetKiB", "2048"),
                ("chunkUpdates", "2"),
                ("resolutionScale", "85"),
                ("dynamicResolution", "true"),
                ("targetFps", "60"),
                ("gpuCulling", "false"),
                ("fxaa", "false"),
                ("taa", "false"),
                ("msaa4x", "false"),
                ("opaqueIce", "true"),
                ("caveCulling", "true"),
                ("leafCulling", "hidden"),
                ("entityCulling", "sync"),
                ("particleCulling", "sync"),
                ("batchTranslucent", "true"),
                ("presentMode", "auto"),
                ("framePacing", "efficient"),
                ("shadowCache", "true"),
                ("pickedShaderPack", ""),
            ];
            if let Some(api) = api_val {
                gfx.push(("graphicsApi", api));
            }
            upsert_kv_file(&gfx_path, &gfx)?;
            upsert_kv_file(
                &opts_path,
                &[
                    ("renderDistance", "8"),
                    ("simulationDistance", "6"),
                    ("mipmapLevels", "2"),
                    ("biomeBlendRadius", "0"),
                    ("entityDistanceScaling", "0.75"),
                    ("entityShadows", "false"),
                    ("renderClouds", "\"fast\""),
                    ("particles", "1"),
                    ("maxFps", "60"),
                    ("enableVsync", "false"),
                ],
            )?;
            Ok("Applied Laptop / 2 GB VRAM preset (8 chunks, 96 MiB texture budget, dynamic res 85% -> 60 FPS, shaders off).".to_owned())
        }
        "ultra_low" => {
            let mut gfx = vec![
                ("preset", "custom"),
                ("batteryMode", "true"),
                ("hdr", "false"),
                ("rayTracing", "off"),
                ("textureBudgetMiB", "64"),
                ("pbrBudgetMiB", "0"),
                ("uploadBudgetKiB", "1024"),
                ("chunkUpdates", "1"),
                ("resolutionScale", "70"),
                ("dynamicResolution", "true"),
                ("targetFps", "60"),
                ("gpuCulling", "false"),
                ("fxaa", "false"),
                ("taa", "false"),
                ("msaa4x", "false"),
                ("opaqueIce", "true"),
                ("animatedTextures", "false"),
                ("caveCulling", "true"),
                ("leafCulling", "hidden"),
                ("entityCulling", "sync"),
                ("particleCulling", "sync"),
                ("batchTranslucent", "true"),
                ("presentMode", "auto"),
                ("framePacing", "efficient"),
                ("pickedShaderPack", ""),
            ];
            if let Some(api) = api_val {
                gfx.push(("graphicsApi", api));
            }
            upsert_kv_file(&gfx_path, &gfx)?;
            upsert_kv_file(
                &opts_path,
                &[
                    ("renderDistance", "6"),
                    ("simulationDistance", "5"),
                    ("mipmapLevels", "0"),
                    ("biomeBlendRadius", "0"),
                    ("entityDistanceScaling", "0.5"),
                    ("entityShadows", "false"),
                    ("renderClouds", "\"false\""),
                    ("particles", "2"),
                    ("maxFps", "60"),
                    ("enableVsync", "false"),
                ],
            )?;
            Ok("Applied Ultra-Low Potato preset (6 chunks, 64 MiB texture budget, dynamic res 70%, minimal particles).".to_owned())
        }
        "balanced" => {
            let mut gfx = vec![
                ("preset", "custom"),
                ("batteryMode", "false"),
                ("hdr", "false"),
                ("rayTracing", "off"),
                ("textureBudgetMiB", "0"),
                ("uploadBudgetKiB", "0"),
                ("chunkUpdates", "0"),
                ("resolutionScale", "100"),
                ("dynamicResolution", "false"),
                ("targetFps", "145"),
                ("gpuCulling", "true"),
                ("fxaa", "true"),
                ("msaa4x", "false"),
                ("opaqueIce", "false"),
                ("animatedTextures", "true"),
                ("caveCulling", "true"),
                ("leafCulling", "hidden"),
                ("batchTranslucent", "true"),
            ];
            if let Some(api) = api_val {
                gfx.push(("graphicsApi", api));
            }
            upsert_kv_file(&gfx_path, &gfx)?;
            upsert_kv_file(
                &opts_path,
                &[
                    ("renderDistance", "12"),
                    ("simulationDistance", "8"),
                    ("mipmapLevels", "4"),
                    ("biomeBlendRadius", "2"),
                    ("entityDistanceScaling", "1.0"),
                    ("entityShadows", "true"),
                    ("renderClouds", "\"true\""),
                    ("particles", "0"),
                    ("maxFps", "145"),
                    ("enableVsync", "false"),
                ],
            )?;
            Ok("Applied Balanced Desktop preset (12 chunks, 100% scale, FXAA on).".to_owned())
        }
        _ => {
            if let Some(api) = api_val
                && gfx_path.is_file()
            {
                upsert_kv_file(&gfx_path, &[("graphicsApi", api)])?;
            }
            Ok("Kept your existing in-game graphics settings.".to_owned())
        }
    }
}

/// Ensures required subdirectories exist before first launch and seeds a safe minimal
/// `horizon-graphics.txt` on a brand-new `game_dir` so cold-start HDR/RT initialization does not
/// crash on Optimus or older laptop GPUs.
pub fn ensure_first_launch_ready(
    game_dir: &Path,
    graphics_api: &str,
    disable_hdr: bool,
) -> Result<(), String> {
    for sub in ["", "saves", "logs", "horizon-mods", "resourcepacks", "shaderpacks"] {
        let dir = if sub.is_empty() {
            game_dir.to_path_buf()
        } else {
            game_dir.join(sub)
        };
        fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    }
    let gfx_path = game_dir.join("horizon-graphics.txt");
    if !gfx_path.is_file() {
        let mut init = vec![
            ("preset", "custom"),
            ("hdr", if disable_hdr { "false" } else { "true" }),
            ("rayTracing", "off"),
            ("presentMode", "auto"),
            ("framePacing", "efficient"),
            ("msaa4x", "false"),
        ];
        match graphics_api.trim().to_ascii_lowercase().as_str() {
            "metal" => init.push(("graphicsApi", "metal")),
            "dx12" => init.push(("graphicsApi", "dx12")),
            "vulkan" => init.push(("graphicsApi", "vulkan")),
            "opengl" => init.push(("graphicsApi", "opengl")),
            _ => {}
        }
        upsert_kv_file(&gfx_path, &init)?;
    }
    Ok(())
}

pub fn gpu_adapter_env_value(gpu_adapter: &str) -> Option<&'static str> {
    match gpu_adapter.trim().to_ascii_lowercase().as_str() {
        "intel" => Some("Intel"),
        "nvidia" => Some("NVIDIA"),
        "amd" => Some("AMD"),
        _ => None,
    }
}

pub fn graphics_api_env_value(graphics_api: &str) -> Option<&'static str> {
    match graphics_api.trim().to_ascii_lowercase().as_str() {
        "metal" => Some("metal"),
        "dx12" => Some("dx12"),
        "vulkan" => Some("vulkan"),
        "opengl" => Some("opengl"),
        _ => None,
    }
}

/// Reads the most recent crash summary or error line from `crash-reports/` or `logs/latest.log`.
pub fn read_latest_crash_summary(game_dir: &Path) -> Option<String> {
    let crash_dir = game_dir.join("crash-reports");
    if let Ok(rd) = fs::read_dir(&crash_dir) {
        let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file()
                && let Ok(meta) = entry.metadata()
                && let Ok(mod_t) = meta.modified()
                && newest.as_ref().is_none_or(|(t, _)| mod_t > *t)
            {
                newest = Some((mod_t, p));
            }
        }
        if let Some((mod_t, path)) = newest
            && mod_t
                .elapsed()
                .map(|d| d.as_secs() <= 15)
                .unwrap_or(false)
            && let Ok(raw) = fs::read_to_string(&path)
        {
            for line in raw.lines() {
                let t = line.trim();
                if !t.is_empty()
                    && !t.starts_with("----")
                    && !t.starts_with("//")
                    && !t.starts_with("Time:")
                    && !t.starts_with("Description:")
                {
                    return Some(t.to_owned());
                }
            }
        }
    }
    if let Ok(raw) = fs::read_to_string(game_dir.join("logs").join("latest.log")) {
        for line in raw.lines().rev().take(25) {
            if line.contains("/ERROR]") || line.contains("panic") || line.contains("fatal") {
                return Some(line.trim().to_owned());
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct LaunchOptions {
    pub build: HorizonBuild,
    pub game_dir: PathBuf,
    pub resources_dir: Option<PathBuf>,
    pub username: String,
    pub fullscreen: bool,
    pub server_address: String,
    pub extra_args: String,
    pub skin_path: Option<PathBuf>,
    pub skin_slim: bool,
    pub api_discovery_url: Option<String>,
    pub graphics_api: String,
    pub gpu_adapter: String,
    pub disable_hdr: bool,
}

/// Returns `true` on Windows when the current process has `ProcessRedirectionTrustPolicy`
/// (`RedirectionGuard`) enforced — e.g. when launched from an installer (`*Setup*.exe`) or
/// elevated token on Windows 11 24H2+/26300 — which causes `os error 448` when Horizon traverses
/// NTFS junctions inside `.horizon-cache/mod-content/`.
pub fn is_redirection_trust_enforced() -> bool {
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn GetProcessMitigationPolicy(
                h_process: *mut std::ffi::c_void,
                mitigation_policy: i32,
                lp_buffer: *mut u32,
                dw_length: usize,
            ) -> i32;
        }
        const PROCESS_REDIRECTION_TRUST_POLICY: i32 = 16;
        let mut flags: u32 = 0;
        let ok = unsafe {
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                PROCESS_REDIRECTION_TRUST_POLICY,
                &mut flags,
                std::mem::size_of::<u32>(),
            )
        };
        ok != 0 && (flags & 0x1) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn is_reparse_point(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        fs::symlink_metadata(path)
            .map(|m| (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    }
}

fn hardlink_mirror_dir(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    let rd = fs::read_dir(src).map_err(|e| format!("read_dir {}: {e}", src.display()))?;
    for entry in rd.flatten() {
        let name = entry.file_name();
        let sp = entry.path();
        let dp = dst.join(&name);
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            hardlink_mirror_dir(&sp, &dp)?;
        } else if ft.is_file() {
            if dp.exists() {
                continue;
            }
            if fs::hard_link(&sp, &dp).is_err() {
                fs::copy(&sp, &dp)
                    .map_err(|e| format!("copy {} -> {}: {e}", sp.display(), dp.display()))?;
            }
        }
    }
    Ok(())
}

/// Replaces NTFS junctions inside `<game_dir>/.horizon-cache/mod-content/*` with real directories
/// backed by zero-copy NTFS hardlinks from `resources_dir` so Windows 11 `RedirectionGuard` never
/// rejects them with `ERROR_UNTRUSTED_MOUNT_POINT` (`os error 448`).
pub fn materialize_mod_content_junctions(
    game_dir: &Path,
    resources_dir: &Path,
) -> Result<usize, String> {
    let mod_cache = game_dir.join(".horizon-cache").join("mod-content");
    let Ok(hashes) = fs::read_dir(&mod_cache) else {
        return Ok(0);
    };
    let mut fixed = 0usize;
    let rel_candidates = [
        "assets",
        "biome-parameters",
        "classes",
        "client-classes",
        "data",
        "worldgen/biome_parameters",
        "worldgen/structure",
    ];

    for hash_entry in hashes.flatten() {
        let hash_dir = hash_entry.path();
        if !hash_dir.is_dir() {
            continue;
        }
        for rel in rel_candidates {
            let link_path = hash_dir.join(rel);
            if !is_reparse_point(&link_path) {
                continue;
            }
            let src_path = resources_dir.join(rel);
            if !src_path.is_dir() {
                continue;
            }
            // Removing a junction removes ONLY the reparse point itself, never target files.
            fs::remove_dir(&link_path)
                .map_err(|e| format!("remove junction {}: {e}", link_path.display()))?;
            hardlink_mirror_dir(&src_path, &link_path)?;
            fixed += 1;
        }
    }
    Ok(fixed)
}

pub fn launch_horizon_client(opts: &LaunchOptions) -> Result<std::process::Child, String> {
    ensure_first_launch_ready(&opts.game_dir, &opts.graphics_api, opts.disable_hdr)?;
    if is_redirection_trust_enforced()
        && let Some(res_dir) = opts.resources_dir.as_deref().or(opts.build.resources_dir.as_deref())
    {
        let _ = materialize_mod_content_junctions(&opts.game_dir, res_dir);
    }
    let clean = ensure_offline_player_name(&opts.game_dir, &opts.username)?;
    let args = build_launch_args(
        &opts.build,
        &opts.game_dir,
        opts.resources_dir.as_deref(),
        &clean,
        opts.fullscreen,
        &opts.server_address,
        &opts.extra_args,
    );
    let mut cmd = Command::new(&opts.build.client_exe);
    cmd.args(&args);
    if let Some(skin) = opts.skin_path.as_deref()
        && skin.is_file()
    {
        cmd.env("HORIZON_OFFLINE_SKIN", skin);
        cmd.env(
            "HORIZON_OFFLINE_SKIN_MODEL",
            if opts.skin_slim { "slim" } else { "classic" },
        );
    }
    if let Some(disc) = opts.api_discovery_url.as_deref()
        && !disc.trim().is_empty()
    {
        cmd.env("HORIZON_API_DISCOVERY", disc.trim());
    }
    if let Some(api) = graphics_api_env_value(&opts.graphics_api) {
        cmd.env("HORIZON_GRAPHICS_API", api);
    }
    if let Some(adapter) = gpu_adapter_env_value(&opts.gpu_adapter) {
        cmd.env("WGPU_ADAPTER_NAME", adapter);
    }
    if opts.disable_hdr {
        cmd.env("HORIZON_HDR_OUTPUT", "0");
    }
    if let Some(parent) = opts.build.client_exe.parent() {
        cmd.current_dir(parent);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to start {}: {e}", opts.build.client_exe.display()))
}

/// Removes all locally installed Horizon engine folders (`%APPDATA%\horizon-offline\engine`,
/// bundled `{app}\horizon` if writable, and `%APPDATA%\horizon-launcher\versions\*`) so the user
/// can start fresh or reclaim disk space. Never touches world saves, mods, or skins.
pub fn delete_all_engines(app_dir: &Path) -> Result<usize, String> {
    let mut removed = 0usize;
    let mut errors = Vec::new();

    let exe_name = if cfg!(windows) {
        "horizon-client.exe"
    } else {
        "horizon-client"
    };
    let mut targets: Vec<PathBuf> = vec![default_engine_dir()];
    let bundled = app_dir.join("horizon");
    if bundled.is_dir() && bundled.join(exe_name).is_file() {
        targets.push(bundled);
    }
    if let Some(root) = user_data_root() {
        let versions_dir = root.join("horizon-launcher").join("versions");
        if let Ok(rd) = fs::read_dir(&versions_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    targets.push(p);
                }
            }
        }
    }

    for dir in targets {
        if !dir.is_dir() {
            continue;
        }
        match fs::remove_dir_all(&dir) {
            Ok(()) => removed += 1,
            Err(err) => errors.push(format!("{}: {err}", dir.display())),
        }
    }
    if removed == 0 && !errors.is_empty() {
        return Err(format!(
            "Could not delete engines (close Horizon first): {}",
            errors.join("; ")
        ));
    }
    Ok(removed)
}

#[allow(clippy::too_many_arguments)]
pub fn run_horizon_prepare(
    build: &HorizonBuild,
    minecraft_dir: &Path,
    output_dir: &Path,
    server_jar: Option<&Path>,
    java_home: Option<&Path>,
    java_runtime_url: &str,
    jobs: usize,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &(dyn Fn(&str, f32) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<Option<PathBuf>, String> {
    let prep = build
        .prepare_exe
        .as_ref()
        .filter(|p| p.is_file())
        .ok_or_else(|| "horizon-prepare was not found next to the selected Horizon build.".to_owned())?;
    fs::create_dir_all(output_dir).map_err(|e| format!("mkdir {}: {e}", output_dir.display()))?;

    // Always verify (and self-heal if anything is missing or mismatched) every file required by
    // Horizon's `research-lock.json`: pinned `<ver>.json`, `client.jar`, `server.jar`, all Windows
    // x64 libraries (e.g. `lwjgl-freetype-3.4.3.jar`), and all assets. Already-verified files are
    // skipped with zero network calls so offline machines remain 100% offline.
    let mut effective_server_jar = server_jar
        .filter(|p| p.is_file())
        .map(Path::to_path_buf);
    if let Some(pin) = read_research_lock_pin(&build.root) {
        on_progress(&format!("Verifying pinned Mojang {} files...", pin.version), 0.05);
        let mojang_progress = |stage: &str, done: usize, total: usize| {
            let sub = if total > 0 {
                done as f32 / total as f32
            } else {
                0.0
            };
            on_progress(&format!("Verifying Mojang {} — {stage}", pin.version), 0.05 + sub * 0.50);
        };
        let verified = crate::mojang::ensure_pinned_vanilla_files(
            &pin.version,
            &pin.manifest_sha1,
            &pin.accepted_manifest_sha1,
            minecraft_dir,
            jobs,
            cancel,
            &mojang_progress,
            on_log,
        )?;
        if let Some(sjar) = verified.server_jar
            && sjar.is_file()
        {
            effective_server_jar = Some(sjar);
        }
        // Keep `.local/minecraft/<ver>/manifest.json` aligned with the verified pinned manifest.
        let cached_manifest = build
            .root
            .join(".local")
            .join("minecraft")
            .join(&pin.version)
            .join("manifest.json");
        let cached_matches = crate::mojang::sha1_hex(&cached_manifest)
            .ok()
            .zip(crate::mojang::sha1_hex(&verified.version_json).ok())
            .is_some_and(|(a, b)| a == b);
        if !cached_matches {
            if let Some(parent) = cached_manifest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::copy(&verified.version_json, &cached_manifest);
        }
    }

    // Auto-install Mojang's official Java 25 runtime if none is detected on this PC.
    let mut downloaded_java_home = None;
    let effective_java_home: Option<PathBuf> = if let Some(jh) = java_home.filter(|p| has_java_exe(p)) {
        Some(jh.to_path_buf())
    } else {
        on_log("[INFO] Java 25 runtime not found locally; downloading official Mojang java-runtime-epsilon...");
        on_progress("Downloading official Java 25 runtime...", 0.56);
        let java_progress = |stage: &str, done: usize, total: usize| {
            let sub = if total > 0 {
                done as f32 / total as f32
            } else {
                0.0
            };
            on_progress(&format!("Java 25 — {stage}"), 0.56 + sub * 0.14);
        };
        let dest = default_java_runtime_dir();
        let installed = crate::mojang::download_java_runtime(
            java_runtime_url,
            crate::mojang::DEFAULT_JAVA_COMPONENT,
            &dest,
            jobs,
            cancel,
            &java_progress,
            on_log,
        )?;
        downloaded_java_home = Some(installed.clone());
        Some(installed)
    };

    on_progress("Running horizon-prepare (exporting vanilla data & assets)...", 0.72);
    let mut cmd = Command::new(prep);
    cmd.arg("--prepare")
        .arg("--root")
        .arg(&build.root)
        .arg("--minecraft-dir")
        .arg(minecraft_dir)
        .arg("--output")
        .arg(output_dir);
    if let Some(sjar) = effective_server_jar.as_deref()
        && sjar.is_file()
    {
        cmd.arg("--server-jar").arg(sjar);
    }
    if let Some(jh) = effective_java_home.as_deref()
        && has_java_exe(jh)
    {
        cmd.arg("--java-home").arg(jh);
    }
    cmd.current_dir(&build.root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS);
    }

    on_log(&format!("Running horizon-prepare ({})...", prep.display()));
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start horizon-prepare: {e}"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    std::thread::scope(|s| {
        if let Some(out) = stdout {
            s.spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    on_log(&line);
                }
            });
        }
        if let Some(err) = stderr {
            s.spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    on_log(&line);
                }
            });
        }
    });

    let status = child
        .wait()
        .map_err(|e| format!("horizon-prepare wait failed: {e}"))?;
    if !status.success() {
        return Err(format!("horizon-prepare exited with status {status}"));
    }
    if !has_prepared_resources(output_dir) {
        return Err(format!(
            "horizon-prepare finished, but {} was not written.",
            output_dir.join("horizon-resources.json").display()
        ));
    }
    Ok(downloaded_java_home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn offline_username_and_launch_args_work() {
        assert_eq!(sanitize_username("  Kebin!!_99 "), "Kebin_99");
        assert_eq!(sanitize_username("a"), "Player");

        let dir = std::env::temp_dir().join(format!("horizon_offline_args_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let build = HorizonBuild {
            label: "Bundled".to_owned(),
            root: dir.clone(),
            client_exe: dir.join("horizon-client.exe"),
            prepare_exe: None,
            resources_dir: Some(dir.join("res")),
            kind: "bundled".to_owned(),
        };
        let args = build_launch_args(&build, &dir, None, "Kebin", true, "", "--render-distance 16");
        assert!(args.contains(&"--name".to_owned()));
        assert!(args.contains(&"Kebin".to_owned()));
        assert!(args.contains(&"--fullscreen".to_owned()));
        assert!(args.contains(&"--render-distance".to_owned()));
    }

    #[test]
    fn mod_scan_and_toggle_roundtrips() {
        let dir = std::env::temp_dir().join(format!("horizon_offline_mods_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mods_dir = dir.join("horizon-mods");
        fs::create_dir_all(&mods_dir).unwrap();
        let hmod = mods_dir.join("demo.hmod");
        {
            let file = File::create(&hmod).unwrap();
            let mut z = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("horizon-mod.toml", opts).unwrap();
            z.write_all(b"id = \"demo\"\nname = \"Demo Mod\"\nversion = \"1.0.0\"\n")
                .unwrap();
            z.start_file("mod.wasm", opts).unwrap();
            z.write_all(b"\0asm").unwrap();
            z.finish().unwrap();
        }

        let mods = scan_installed_mods(&dir);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].mod_id, "demo");
        assert_eq!(mods[0].kind, "wasm");
        assert!(!mods[0].enabled);

        set_mod_enabled(&dir, "demo", true).unwrap();
        let (states, _) = read_mods_txt(&dir);
        assert_eq!(states.get("demo"), Some(&true));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discover_bundled_horizon_engine() {
        let dir = std::env::temp_dir().join(format!("horizon_offline_disc_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bundled = dir.join("horizon");
        fs::create_dir_all(&bundled).unwrap();
        let exe_name = if cfg!(windows) {
            "horizon-client.exe"
        } else {
            "horizon-client"
        };
        fs::write(bundled.join(exe_name), b"").unwrap();
        let builds = discover_horizon_builds("", &dir);
        assert!(builds.iter().any(|b| b.kind == "bundled" && b.root == bundled));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_explorer_path_strips_unc_and_slashes() {
        let p = normalize_explorer_path(Path::new(r"\\?\C:\Users\Test/horizon-game"));
        if cfg!(windows) {
            assert_eq!(p, PathBuf::from(r"C:\Users\Test\horizon-game"));
        }
    }

    #[test]
    fn has_prepared_resources_requires_manifest_marker() {
        let dir = std::env::temp_dir().join(format!("horizon_offline_res_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(!has_prepared_resources(&dir));
        fs::write(dir.join("horizon-resources.json"), b"{}").unwrap();
        assert!(has_prepared_resources(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_lan_ipv4_never_returns_loopback() {
        if let Some(ip) = detect_lan_ipv4() {
            assert!(!ip.starts_with("127."));
            assert_ne!(ip, "0.0.0.0");
        }
    }

    #[test]
    fn shader_pack_and_resource_pack_config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("horizon_offline_packs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("shaderpacks")).unwrap();
        fs::create_dir_all(dir.join("resourcepacks")).unwrap();
        fs::write(dir.join("shaderpacks").join("photon.zip"), b"zip").unwrap();
        fs::write(dir.join("resourcepacks").join("faithful.zip"), b"zip").unwrap();
        fs::write(dir.join("horizon-graphics.txt"), "fxaa:true\npickedShaderPack:\n").unwrap();
        fs::write(dir.join("options.txt"), "fov:0.0\nresourcePacks:[]\n").unwrap();

        set_picked_shader_pack(&dir, Some("photon.zip")).unwrap();
        assert_eq!(read_picked_shader_pack(&dir).as_deref(), Some("photon.zip"));
        let shaders = scan_shader_packs(&dir);
        assert_eq!(shaders.len(), 1);
        assert!(shaders[0].enabled);

        set_picked_shader_pack(&dir, None).unwrap();
        assert_eq!(read_picked_shader_pack(&dir), None);
        assert!(fs::read_to_string(dir.join("horizon-graphics.txt")).unwrap().contains("fxaa:true"));

        set_resource_pack_enabled(&dir, "faithful.zip", true).unwrap();
        let rpacks = scan_resource_packs(&dir);
        assert_eq!(rpacks.len(), 1);
        assert!(rpacks[0].enabled);
        assert!(fs::read_to_string(dir.join("options.txt")).unwrap().contains("fov:0.0"));

        set_resource_pack_enabled(&dir, "faithful.zip", false).unwrap();
        assert!(!scan_resource_packs(&dir)[0].enabled);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skin_png_validator_rejects_bad_bytes() {
        assert!(decode_valid_skin_png(b"not a png").is_err());
        // Valid 128x128 HD skin encodes, decodes, and downsamples cleanly to 64x64
        let rgba128 = vec![200u8; 128 * 128 * 4];
        let png128 = encode_rgba_png(128, 128, &rgba128).unwrap();
        let (w, h, dec) = decode_valid_skin_png(&png128).unwrap();
        assert_eq!((w, h), (128, 128));
        let down = downsample_skin_rgba(&dec, w, h, 64, 64);
        assert_eq!(down.len(), 64 * 64 * 4);
        assert_eq!(down[0], 200);
        assert_eq!(down[3], 200);
    }

    #[test]
    fn redact_endpoints_hides_urls_and_hosts() {
        let azure = "GET https://storageacct.blob.core.windows.net/releases/horizon-engine-windows-x64.zip failed";
        assert_eq!(redact_endpoints(azure), "GET [engine-host] failed");

        let bare = "dns lookup failed for storageacct.blob.core.windows.net:443";
        assert_eq!(redact_endpoints(bare), "dns lookup failed for [engine-host]:443");

        let mojang = "Fetching (https://piston-meta.mojang.com/mc/game/version_manifest_v2.json)";
        assert_eq!(redact_endpoints(mojang), "Fetching ([mojang-cdn])");

        let normal = "[OK] Minecraft 26.3 verified locally.";
        assert_eq!(redact_endpoints(normal), normal);
    }

    #[test]
    fn performance_preset_and_first_launch_preserve_existing_options() {
        let dir = std::env::temp_dir().join(format!("horizon_offline_perf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        ensure_first_launch_ready(&dir, "dx12", true).unwrap();
        assert!(dir.join("saves").is_dir());
        assert!(dir.join("logs").is_dir());
        let init_gfx = fs::read_to_string(dir.join("horizon-graphics.txt")).unwrap();
        assert!(init_gfx.contains("hdr:false"));
        assert!(init_gfx.contains("graphicsApi:dx12"));

        fs::write(
            dir.join("options.txt"),
            "fov:0.0\nresourcePacks:[\"vanilla\",\"file/ConnectedGlass.zip\"]\nrenderDistance:24\n",
        )
        .unwrap();

        let msg = apply_performance_preset(&dir, "laptop", "dx12").unwrap();
        assert!(msg.contains("Laptop"));
        let gfx = fs::read_to_string(dir.join("horizon-graphics.txt")).unwrap();
        assert!(gfx.contains("textureBudgetMiB:96"));
        assert!(gfx.contains("dynamicResolution:true"));
        assert!(gfx.contains("batteryMode:true"));
        assert!(gfx.contains("gpuCulling:false"));

        let opts = fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(opts.contains("renderDistance:8"));
        assert!(opts.contains("simulationDistance:6"));
        assert!(opts.contains("fov:0.0"));
        assert!(opts.contains("ConnectedGlass.zip"));

        assert_eq!(gpu_adapter_env_value("intel"), Some("Intel"));
        assert_eq!(gpu_adapter_env_value("auto"), None);
        assert_eq!(graphics_api_env_value("dx12"), Some("dx12"));
        assert_eq!(graphics_api_env_value("auto"), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hardlink_mirror_copies_tree_without_reparse_points() {
        let base = std::env::temp_dir().join(format!("horizon_offline_mirror_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("src");
        let dst = base.join("dst");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("root.txt"), b"hello").unwrap();
        fs::write(src.join("nested").join("leaf.json"), b"{}").unwrap();

        hardlink_mirror_dir(&src, &dst).unwrap();
        assert!(!is_reparse_point(&dst));
        assert_eq!(fs::read(dst.join("root.txt")).unwrap(), b"hello");
        assert_eq!(fs::read(dst.join("nested").join("leaf.json")).unwrap(), b"{}");

        let _ = fs::remove_dir_all(&base);
    }
}
