//! Peer-to-peer LAN Mod Sync for Horizon `.hmod` packages.
//!
//! - Host PC toggles "Share Mods on LAN": binds a lightweight HTTP server on TCP port 4446
//!   serving `/manifest.json` and `/mod/<file>.hmod` (only enabled `.hmod` files inside
//!   `<game_dir>/horizon-mods/`) and broadcasts a tiny UDP beacon on port 4446 every 2 seconds.
//! - Joining PC passively listens for UDP beacons (or checks a host IP directly), compares the
//!   host's enabled `.hmod` set against local mods, and prompts the player to download & sync
//!   missing mods with SHA-1 verification before joining the LAN world.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::horizon::{
    decode_valid_skin_png, detect_lan_ipv4, inspect_hmod, read_mods_txt, sanitize_username,
    write_mods_txt,
};

pub const LAN_SYNC_PORT: u16 = 4446;
const LAN_BEACON_MAGIC: &str = "horizon-lan-sync-v1";
const LAN_MULTICAST_IP: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
const MAX_MOD_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SKIN_UPLOAD_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedModEntry {
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub sha1: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanModManifest {
    pub host_name: String,
    pub port: u16,
    pub fingerprint: String,
    pub mods: Vec<SharedModEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LanBeacon {
    magic: String,
    host_name: String,
    port: u16,
    mods_count: usize,
    fingerprint: String,
}

#[derive(Clone, Debug)]
pub struct DiscoveredHost {
    pub ip: String,
    pub host_name: String,
    pub port: u16,
    pub mods_count: usize,
    pub fingerprint: String,
    pub last_seen: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct ModSyncDiff {
    pub to_download: Vec<SharedModEntry>,
    pub to_enable: Vec<String>,
    pub to_disable: Vec<String>,
}

impl ModSyncDiff {
    pub fn is_in_sync(&self) -> bool {
        self.to_download.is_empty() && self.to_enable.is_empty() && self.to_disable.is_empty()
    }

    pub fn download_bytes(&self) -> u64 {
        self.to_download.iter().map(|m| m.size_bytes).sum()
    }
}

pub fn is_safe_hmod_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.starts_with('.')
        && name.to_ascii_lowercase().ends_with(".hmod")
}

pub fn sha1_file_hex(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn fingerprint_mods(mods: &[SharedModEntry]) -> String {
    let mut hasher = Sha1::new();
    for m in mods {
        hasher.update(m.mod_id.as_bytes());
        hasher.update(b":");
        hasher.update(m.file_name.as_bytes());
        hasher.update(b":");
        hasher.update(m.sha1.as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

/// Scans `<game_dir>/horizon-mods/*.hmod` and returns the manifest of currently enabled
/// sandboxed `.hmod` packages (never native binaries).
pub fn compute_enabled_hmod_manifest(
    game_dir: &Path,
    host_name: &str,
    port: u16,
) -> LanModManifest {
    let (states, _) = read_mods_txt(game_dir);
    let mods_dir = game_dir.join("horizon-mods");
    let mut mods = Vec::new();

    if let Ok(rd) = fs::read_dir(&mods_dir) {
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_safe_hmod_filename(file_name) {
                continue;
            }
            let Some((mod_id, name, version, kind)) = inspect_hmod(&path) else {
                continue;
            };
            if kind == "native" {
                continue;
            }
            let enabled = states.get(&mod_id).copied().unwrap_or(true);
            if !enabled {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if meta.len() > MAX_MOD_FILE_BYTES {
                continue;
            }
            let Ok(sha1) = sha1_file_hex(&path) else {
                continue;
            };
            mods.push(SharedModEntry {
                mod_id,
                name,
                version,
                kind,
                file_name: file_name.to_owned(),
                size_bytes: meta.len(),
                sha1,
            });
        }
    }

    mods.sort_by(|a, b| a.mod_id.cmp(&b.mod_id).then(a.file_name.cmp(&b.file_name)));
    let fingerprint = fingerprint_mods(&mods);
    LanModManifest {
        host_name: host_name.trim().to_owned(),
        port,
        fingerprint,
        mods,
    }
}

/// Computes the exact diff required for `<game_dir>` to match `host`'s enabled `.hmod` set.
pub fn compute_sync_diff(game_dir: &Path, host: &LanModManifest) -> ModSyncDiff {
    let (states, _) = read_mods_txt(game_dir);
    let mods_dir = game_dir.join("horizon-mods");

    // Index all local `.hmod` files by file_name and mod_id -> (sha1, enabled)
    let mut local_by_file: BTreeMap<String, (String, String, bool)> = BTreeMap::new();
    let mut local_enabled_ids: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(&mods_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_safe_hmod_filename(file_name) {
                continue;
            }
            let Some((mod_id, _, _, kind)) = inspect_hmod(&path) else {
                continue;
            };
            if kind == "native" {
                continue;
            }
            let enabled = states.get(&mod_id).copied().unwrap_or(true);
            if enabled {
                local_enabled_ids.push(mod_id.clone());
            }
            if let Ok(sha) = sha1_file_hex(&path) {
                local_by_file.insert(file_name.to_ascii_lowercase(), (mod_id, sha, enabled));
            }
        }
    }

    let mut diff = ModSyncDiff::default();
    let mut host_ids = HashSet::new();

    for hm in &host.mods {
        host_ids.insert(hm.mod_id.clone());
        let key = hm.file_name.to_ascii_lowercase();
        let exact_present = local_by_file
            .get(&key)
            .is_some_and(|(_, sha, _)| sha.eq_ignore_ascii_case(&hm.sha1));
        if exact_present {
            let enabled = states.get(&hm.mod_id).copied().unwrap_or(true);
            if !enabled {
                diff.to_enable.push(hm.mod_id.clone());
            }
        } else {
            diff.to_download.push(hm.clone());
        }
    }

    for id in local_enabled_ids {
        if !host_ids.contains(&id) && !diff.to_disable.contains(&id) {
            diff.to_disable.push(id);
        }
    }
    diff.to_enable.sort();
    diff.to_disable.sort();
    diff
}

/// Fetches the LAN host's enabled `.hmod` manifest over HTTP (`http://<host_ip>:<port>/manifest.json`).
pub fn fetch_host_manifest(host_ip: &str, port: u16) -> Result<LanModManifest, String> {
    let clean_ip = host_ip
        .trim()
        .split(':')
        .next()
        .unwrap_or("")
        .trim();
    if clean_ip.is_empty() {
        return Err("Enter a LAN host IP address (e.g. 192.168.100.49).".to_owned());
    }
    let url = format!("http://{clean_ip}:{port}/manifest.json");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(5))
        .build();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Could not reach LAN host {clean_ip}:{port} ({e})"))?;
    let manifest: LanModManifest = resp
        .into_json()
        .map_err(|e| format!("Invalid LAN mod manifest from {clean_ip}: {e}"))?;
    for m in &manifest.mods {
        if !is_safe_hmod_filename(&m.file_name) {
            return Err(format!("Rejected unsafe mod filename: {}", m.file_name));
        }
        if m.size_bytes > MAX_MOD_FILE_BYTES {
            return Err(format!("Mod {} exceeds 64 MB LAN sync limit.", m.file_name));
        }
    }
    Ok(manifest)
}

/// Downloads missing `.hmod` files from `host_ip:manifest.port` with SHA-1 verification and
/// updates `<game_dir>/horizon-mods.txt` to match the host's enabled mods.
pub fn apply_mod_sync(
    game_dir: &Path,
    host_ip: &str,
    manifest: &LanModManifest,
    diff: &ModSyncDiff,
    on_progress: &(dyn Fn(&str, f32) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<(), String> {
    let clean_ip = host_ip.trim().split(':').next().unwrap_or("").trim();
    let mods_dir = game_dir.join("horizon-mods");
    fs::create_dir_all(&mods_dir)
        .map_err(|e| format!("mkdir {}: {e}", mods_dir.display()))?;

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(30))
        .build();

    let total = diff.to_download.len().max(1);
    for (idx, m) in diff.to_download.iter().enumerate() {
        if !is_safe_hmod_filename(&m.file_name) {
            return Err(format!("Unsafe filename rejected: {}", m.file_name));
        }
        let frac = (idx as f32) / (total as f32);
        on_progress(&format!("Downloading {}...", m.name), frac * 0.85);
        on_log(&format!("Syncing LAN mod {} ({})...", m.name, m.file_name));

        let url = format!("http://{clean_ip}:{}/mod/{}", manifest.port, m.file_name);
        let resp = agent
            .get(&url)
            .call()
            .map_err(|e| format!("Download {} failed: {e}", m.file_name))?;

        let tmp = mods_dir.join(format!("{}.part", m.file_name));
        let mut reader = resp.into_reader().take(MAX_MOD_FILE_BYTES + 1);
        let mut out = File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        let mut hasher = Sha1::new();
        let mut buf = [0u8; 64 * 1024];
        let mut written = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("read stream: {e}"))?;
            if n == 0 {
                break;
            }
            written += n as u64;
            if written > MAX_MOD_FILE_BYTES {
                drop(out);
                let _ = fs::remove_file(&tmp);
                return Err(format!("Mod {} exceeded 64 MB limit.", m.file_name));
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        }
        drop(out);

        let actual_sha = format!("{:x}", hasher.finalize());
        if !actual_sha.eq_ignore_ascii_case(&m.sha1) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("SHA-1 mismatch for {} (transfer corrupted).", m.file_name));
        }

        let dst = mods_dir.join(&m.file_name);
        if dst.exists() {
            let _ = fs::remove_file(&dst);
        }
        fs::rename(&tmp, &dst).map_err(|e| format!("install {}: {e}", dst.display()))?;
        on_log(&format!("[OK] Installed {}", m.file_name));
    }

    // Update horizon-mods.txt to match host's exact enabled set
    on_progress("Updating horizon-mods.txt...", 0.92);
    let (mut states, others) = read_mods_txt(game_dir);
    for m in &manifest.mods {
        states.insert(m.mod_id.clone(), true);
    }
    for id in &diff.to_enable {
        states.insert(id.clone(), true);
    }
    for id in &diff.to_disable {
        states.insert(id.clone(), false);
        on_log(&format!("[INFO] Disabled extra mod for LAN parity: {id}"));
    }
    write_mods_txt(game_dir, &states, &others)?;
    on_progress("LAN mods synced!", 1.0);
    on_log(&format!(
        "[DONE] Synced {} LAN mod(s) from {}.",
        manifest.mods.len(),
        manifest.host_name
    ));
    Ok(())
}

// ── LAN Multiplayer Skin Sync (`/discovery.json`, `POST/GET /skins/...`) ───

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn is_safe_skin_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.starts_with('.')
        && name.to_ascii_lowercase().ends_with(".png")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Validates and stores a player's custom PNG skin on the LAN host (`<game_dir>/lan-skins/`)
/// and updates `<game_dir>/config/lan_skins.txt` (`<username_lower>|<base64_textures_json>`)
/// so the `lan_skins.hmod` server mod injects it into every player's `GameProfile`.
pub fn register_lan_skin(
    game_dir: &Path,
    host_authority: &str,
    username: &str,
    skin_png: &[u8],
    slim: bool,
) -> Result<String, String> {
    if skin_png.len() > MAX_SKIN_UPLOAD_BYTES {
        return Err("Skin PNG exceeds 512 KB limit.".to_owned());
    }
    decode_valid_skin_png(skin_png)?;
    let clean_user = sanitize_username(username);
    let user_key = clean_user.to_ascii_lowercase();

    let mut hasher = Sha1::new();
    hasher.update(skin_png);
    let hash_hex = format!("{:x}", hasher.finalize());
    let short_hash = &hash_hex[..10.min(hash_hex.len())];
    let file_name = format!("{user_key}_{short_hash}.png");

    let skins_dir = game_dir.join("lan-skins");
    fs::create_dir_all(&skins_dir).map_err(|e| format!("mkdir {}: {e}", skins_dir.display()))?;
    // Remove previous skin files for this user to keep folder tidy
    if let Ok(rd) = fs::read_dir(&skins_dir) {
        let prefix = format!("{user_key}_");
        for e in rd.flatten() {
            if let Some(n) = e.file_name().to_str()
                && n.starts_with(&prefix)
                && n != file_name
            {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    fs::write(skins_dir.join(&file_name), skin_png)
        .map_err(|e| format!("write lan skin: {e}"))?;

    let skin_url = format!("http://{host_authority}/skins/{file_name}");
    let payload_json = if slim {
        serde_json::json!({
            "textures": {
                "SKIN": {
                    "url": skin_url,
                    "metadata": { "model": "slim" }
                }
            }
        })
    } else {
        serde_json::json!({
            "textures": {
                "SKIN": {
                    "url": skin_url
                }
            }
        })
    };
    let b64 = base64_encode(payload_json.to_string().as_bytes());

    let cfg_dir = game_dir.join("config");
    fs::create_dir_all(&cfg_dir).map_err(|e| format!("mkdir {}: {e}", cfg_dir.display()))?;
    let index_path = cfg_dir.join("lan_skins.txt");
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(raw) = fs::read_to_string(&index_path) {
        for line in raw.lines() {
            if let Some((k, v)) = line.trim().split_once('|')
                && !k.is_empty()
                && !v.is_empty()
            {
                map.insert(k.to_ascii_lowercase(), v.to_owned());
            }
        }
    }
    map.insert(user_key, b64);
    let mut out = String::new();
    for (k, v) in map {
        out.push_str(&k);
        out.push('|');
        out.push_str(&v);
        out.push('\n');
    }
    fs::write(&index_path, out).map_err(|e| format!("write lan-skins.txt: {e}"))?;
    Ok(file_name)
}

/// Uploads the local player's custom skin PNG to a LAN host so all players on the LAN see it.
pub fn upload_skin_to_lan_host(
    host_ip: &str,
    port: u16,
    username: &str,
    skin_path: &Path,
    slim: bool,
) -> Result<(), String> {
    let clean_ip = host_ip.trim().split(':').next().unwrap_or("").trim();
    if clean_ip.is_empty() {
        return Err("Empty LAN host IP.".to_owned());
    }
    let bytes = fs::read(skin_path).map_err(|e| format!("read skin: {e}"))?;
    let clean_user = sanitize_username(username);
    let model = if slim { "slim" } else { "classic" };
    let url = format!("http://{clean_ip}:{port}/skins/{clean_user}?model={model}");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(4))
        .build();
    agent
        .post(&url)
        .set("Content-Type", "image/png")
        .send_bytes(&bytes)
        .map_err(|e| format!("Skin upload failed: {e}"))?;
    Ok(())
}

// ── Host Server (HTTP on TCP 4446 + UDP Beacon) ─────────────────────────────

fn send_http(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.0 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, String, Vec<u8>)> {
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;

    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
        if header_end.is_none()
            && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let he = pos + 4;
            header_end = Some(he);
            let hdr_str = String::from_utf8_lossy(&raw[..pos]);
            for line in hdr_str.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse::<usize>().unwrap_or(0).min(MAX_SKIN_UPLOAD_BYTES + 1024);
                }
            }
        }
        if let Some(he) = header_end
            && raw.len() >= he + content_len
        {
            break;
        }
        if raw.len() > MAX_SKIN_UPLOAD_BYTES + 16 * 1024 {
            return None;
        }
    }

    let he = header_end?;
    let hdr_str = String::from_utf8_lossy(&raw[..he - 4]);
    let first_line = hdr_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let raw_path = parts.next()?.to_owned();

    let mut host_hdr = String::new();
    for line in hdr_str.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("host")
        {
            host_hdr = v.trim().to_owned();
            break;
        }
    }
    let body_end = (he + content_len).min(raw.len());
    let body = raw[he..body_end].to_vec();
    Some((method, raw_path, host_hdr, body))
}

fn handle_http_client(mut stream: TcpStream, game_dir: &Path, host_name: &str, port: u16) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(20)));

    let Some((method, raw_path, host_hdr, body)) = read_http_request(&mut stream) else {
        return;
    };

    let host_authority = if !host_hdr.is_empty() {
        host_hdr
    } else {
        let ip = detect_lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_owned());
        format!("{ip}:{port}")
    };

    let (path, query) = match raw_path.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_path.as_str(), ""),
    };

    // POST /skins/<username>?model=slim|classic -> register player's custom skin on LAN host
    if method == "POST"
        && let Some(user_seg) = path.strip_prefix("/skins/")
    {
        let slim = query.contains("model=slim");
        match register_lan_skin(game_dir, &host_authority, user_seg, &body, slim) {
            Ok(fname) => send_http(&mut stream, "200 OK", "text/plain", fname.as_bytes()),
            Err(err) => send_http(&mut stream, "400 Bad Request", "text/plain", err.as_bytes()),
        }
        return;
    }

    if method != "GET" {
        send_http(&mut stream, "405 Method Not Allowed", "text/plain", b"GET/POST only");
        return;
    }

    if path == "/discovery.json" {
        let doc = serde_json::json!({
            "discovery": {
                "profiles": {
                    "endpoints": {
                        "getTexture": {
                            "validUris": [
                                format!("http://{host_authority}/skins/{{textureId}}"),
                                "https://textures.minecraft.net/texture/{textureId}",
                                "http://textures.minecraft.net/texture/{textureId}"
                            ]
                        }
                    }
                }
            }
        });
        if let Ok(json) = serde_json::to_vec(&doc) {
            send_http(&mut stream, "200 OK", "application/json", &json);
        }
        return;
    }

    if let Some(skin_file) = path.strip_prefix("/skins/") {
        if !is_safe_skin_filename(skin_file) {
            send_http(&mut stream, "400 Bad Request", "text/plain", b"invalid skin name");
            return;
        }
        let p = game_dir.join("lan-skins").join(skin_file);
        if let Ok(bytes) = fs::read(&p) {
            send_http(&mut stream, "200 OK", "image/png", &bytes);
        } else {
            send_http(&mut stream, "404 Not Found", "text/plain", b"skin not found");
        }
        return;
    }

    if path == "/manifest.json" {
        let manifest = compute_enabled_hmod_manifest(game_dir, host_name, port);
        if let Ok(json) = serde_json::to_vec(&manifest) {
            send_http(&mut stream, "200 OK", "application/json", &json);
        } else {
            send_http(&mut stream, "500 Internal Server Error", "text/plain", b"encode error");
        }
        return;
    }

    if let Some(encoded_name) = path.strip_prefix("/mod/") {
        let file_name = encoded_name.replace("%20", " ");
        if !is_safe_hmod_filename(&file_name) {
            send_http(&mut stream, "400 Bad Request", "text/plain", b"invalid mod name");
            return;
        }
        let manifest = compute_enabled_hmod_manifest(game_dir, host_name, port);
        let allowed = manifest.mods.iter().any(|m| m.file_name == file_name);
        if !allowed {
            send_http(&mut stream, "404 Not Found", "text/plain", b"mod not shared");
            return;
        }
        let mod_path = game_dir.join("horizon-mods").join(&file_name);
        if let Ok(bytes) = fs::read(&mod_path) {
            send_http(&mut stream, "200 OK", "application/octet-stream", &bytes);
        } else {
            send_http(&mut stream, "404 Not Found", "text/plain", b"file missing");
        }
        return;
    }

    send_http(&mut stream, "404 Not Found", "text/plain", b"not found");
}

pub struct LanModHost {
    stop: Arc<AtomicBool>,
    pub port: u16,
}

impl LanModHost {
    pub fn start(game_dir: PathBuf, host_name: String, port: u16) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", port))
            .map_err(|e| format!("Could not bind LAN Mod Sync port {port}: {e}"))?;
        let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("set_nonblocking: {e}"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_http = Arc::clone(&stop);
        let dir_http = game_dir.clone();
        let name_http = host_name.clone();

        thread::spawn(move || {
            while !stop_http.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let d = dir_http.clone();
                        let n = name_http.clone();
                        thread::spawn(move || handle_http_client(stream, &d, &n, actual_port));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(80));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(150));
                    }
                }
            }
        });

        // UDP LAN beacon broadcaster (only when running on the standard port)
        if actual_port == LAN_SYNC_PORT {
            let stop_udp = Arc::clone(&stop);
            thread::spawn(move || {
                let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
                    return;
                };
                let _ = sock.set_broadcast(true);
                let bcast = SocketAddr::from((Ipv4Addr::BROADCAST, LAN_SYNC_PORT));
                let mcast = SocketAddr::from((LAN_MULTICAST_IP, LAN_SYNC_PORT));
                while !stop_udp.load(Ordering::Relaxed) {
                    let manifest = compute_enabled_hmod_manifest(&game_dir, &host_name, actual_port);
                    let beacon = LanBeacon {
                        magic: LAN_BEACON_MAGIC.to_owned(),
                        host_name: manifest.host_name,
                        port: actual_port,
                        mods_count: manifest.mods.len(),
                        fingerprint: manifest.fingerprint,
                    };
                    if let Ok(payload) = serde_json::to_vec(&beacon) {
                        let _ = sock.send_to(&payload, bcast);
                        let _ = sock.send_to(&payload, mcast);
                    }
                    for _ in 0..20 {
                        if stop_udp.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        }

        Ok(Self {
            stop,
            port: actual_port,
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for LanModHost {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawns a passive background UDP listener on port 4446 that discovers other PCs sharing
/// Horizon LAN mods on the local network.
pub fn spawn_lan_discovery_listener(
    hosts: Arc<Mutex<Vec<DiscoveredHost>>>,
    is_hosting: Arc<AtomicBool>,
    local_ip: Option<String>,
    on_update: impl Fn() + Send + 'static,
) {
    thread::spawn(move || {
        let Ok(sock) = UdpSocket::bind(("0.0.0.0", LAN_SYNC_PORT)) else {
            return;
        };
        let _ = sock.join_multicast_v4(&LAN_MULTICAST_IP, &Ipv4Addr::UNSPECIFIED);
        let _ = sock.set_read_timeout(Some(Duration::from_secs(2)));

        let mut buf = [0u8; 2048];
        loop {
            match sock.recv_from(&mut buf) {
                Ok((n, addr)) => {
                    if is_hosting.load(Ordering::Relaxed) {
                        continue;
                    }
                    let sender_ip = addr.ip().to_string();
                    if local_ip.as_deref() == Some(sender_ip.as_str()) || addr.ip().is_loopback() {
                        continue;
                    }
                    if let Ok(beacon) = serde_json::from_slice::<LanBeacon>(&buf[..n])
                        && beacon.magic == LAN_BEACON_MAGIC
                    {
                        let mut changed = false;
                        if let Ok(mut list) = hosts.lock() {
                            if let Some(existing) = list.iter_mut().find(|h| h.ip == sender_ip) {
                                if existing.fingerprint != beacon.fingerprint
                                    || existing.host_name != beacon.host_name
                                    || existing.mods_count != beacon.mods_count
                                {
                                    changed = true;
                                }
                                existing.host_name = beacon.host_name;
                                existing.port = beacon.port;
                                existing.mods_count = beacon.mods_count;
                                existing.fingerprint = beacon.fingerprint;
                                existing.last_seen = Instant::now();
                            } else {
                                list.push(DiscoveredHost {
                                    ip: sender_ip,
                                    host_name: beacon.host_name,
                                    port: beacon.port,
                                    mods_count: beacon.mods_count,
                                    fingerprint: beacon.fingerprint,
                                    last_seen: Instant::now(),
                                });
                                changed = true;
                            }
                        }
                        if changed {
                            on_update();
                        }
                    }
                }
                Err(_) => {
                    // Prune stale LAN hosts unseen for > 9 seconds
                    if let Ok(mut list) = hosts.lock() {
                        let before = list.len();
                        list.retain(|h| h.last_seen.elapsed() < Duration::from_secs(9));
                        if list.len() != before {
                            on_update();
                        }
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn make_test_hmod(path: &Path, id: &str, name: &str, version: &str) {
        let f = File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        z.start_file("horizon-mod.toml", opts).unwrap();
        z.write_all(format!("id = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\n").as_bytes())
            .unwrap();
        z.start_file("mod.wasm", opts).unwrap();
        z.write_all(b"\0asm\x01\0\0\0").unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn safe_hmod_filename_rejects_traversal() {
        assert!(is_safe_hmod_filename("zoomify.hmod"));
        assert!(!is_safe_hmod_filename("../evil.hmod"));
        assert!(!is_safe_hmod_filename("sub/mod.hmod"));
        assert!(!is_safe_hmod_filename("payload.dll"));
        assert!(!is_safe_hmod_filename(".hidden.hmod"));
    }

    #[test]
    fn live_loopback_manifest_and_hmod_download_roundtrip() {
        let base = std::env::temp_dir().join(format!("horizon_lan_sync_test_{}", std::process::id()));
        let host_dir = base.join("host");
        let client_dir = base.join("client");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(host_dir.join("horizon-mods")).unwrap();
        fs::create_dir_all(client_dir.join("horizon-mods")).unwrap();

        make_test_hmod(&host_dir.join("horizon-mods").join("zoomify.hmod"), "zoomify", "Zoomify", "1.0.0");
        make_test_hmod(&client_dir.join("horizon-mods").join("extra.hmod"), "extra_mod", "Extra", "1.0.0");

        let host = LanModHost::start(host_dir.clone(), "HostPlayer".to_owned(), 0).unwrap();
        let manifest = fetch_host_manifest("127.0.0.1", host.port).unwrap();
        assert_eq!(manifest.host_name, "HostPlayer");
        assert_eq!(manifest.mods.len(), 1);
        assert_eq!(manifest.mods[0].mod_id, "zoomify");

        let diff = compute_sync_diff(&client_dir, &manifest);
        assert!(!diff.is_in_sync());
        assert_eq!(diff.to_download.len(), 1);
        assert_eq!(diff.to_disable, vec!["extra_mod".to_owned()]);

        apply_mod_sync(&client_dir, "127.0.0.1", &manifest, &diff, &|_, _| {}, &|_| {}).unwrap();
        let after = compute_sync_diff(&client_dir, &manifest);
        assert!(after.is_in_sync());
        assert!(client_dir.join("horizon-mods").join("zoomify.hmod").is_file());

        host.stop();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn base64_encode_matches_standard_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn lan_skin_upload_discovery_and_index_roundtrip() {
        let base = std::env::temp_dir().join(format!("horizon_lan_skin_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        // Generate a valid 64x64 RGBA PNG skin
        let mut skin_png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut skin_png, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![180u8; 64 * 64 * 4]).unwrap();
        }
        let skin_file = base.join("kebin.png");
        fs::write(&skin_file, &skin_png).unwrap();

        let host = LanModHost::start(base.clone(), "HostKebin".to_owned(), 0).unwrap();

        // 1. Check /discovery.json includes host's /skins/{textureId}
        let disc_url = format!("http://127.0.0.1:{}/discovery.json", host.port);
        let disc: serde_json::Value = ureq::get(&disc_url).call().unwrap().into_json().unwrap();
        let uris = disc
            .pointer("/discovery/profiles/endpoints/getTexture/validUris")
            .unwrap()
            .as_array()
            .unwrap();
        assert!(uris.iter().any(|u| u.as_str().unwrap_or("").contains("/skins/{textureId}")));

        // 2. Upload skin via POST /skins/Kebin?model=slim
        upload_skin_to_lan_host("127.0.0.1", host.port, "Kebin", &skin_file, true).unwrap();

        // 3. Verify config/lan_skins.txt was written and PNG is downloadable
        let index = fs::read_to_string(base.join("config/lan_skins.txt")).unwrap();
        assert!(index.starts_with("kebin|"));
        let skin_files: Vec<_> = fs::read_dir(base.join("lan-skins"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(skin_files.len(), 1);
        let fname = skin_files[0].file_name().to_string_lossy().into_owned();
        let fetched = ureq::get(&format!("http://127.0.0.1:{}/skins/{fname}", host.port))
            .call()
            .unwrap();
        assert_eq!(fetched.status(), 200);

        host.stop();
        let _ = fs::remove_dir_all(&base);
    }
}
