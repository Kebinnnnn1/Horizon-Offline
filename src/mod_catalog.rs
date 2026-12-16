//! Horizon official mod/pack catalog (`index.json`) fetcher, cache, SHA-256 verifier, and installer.
//! Supports Mods, Native Mods, Resource Packs, Shader Packs (`.hshader` & `.zip`), and Data Packs.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::horizon::{inspect_hmod_details, set_mod_enabled, set_resource_pack_enabled};

const DIST_REGISTRY_URL: &str = "https://dl.playhorizon.dev/dist/registry.json";
const DIRECT_INDEX_URLS: &[&str] = &[
    "https://horizon-rust.github.io/horizon-mods/index.json",
    "https://playhorizon.dev/mods/index.json",
];
const USER_AGENT: &str = "Horizon-Offline/0.1 (mod-catalog)";
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogKind {
    Mod,
    NativeMod,
    ResourcePack,
    Shader,
    ShaderPack,
    DataPack,
    Modpack,
    Other,
}

impl CatalogKind {
    pub fn from_str(s: &str) -> Self {
        match s {
            "mod" => Self::Mod,
            "native-mod" => Self::NativeMod,
            "resourcepack" => Self::ResourcePack,
            "shader" => Self::Shader,
            "shaderpack" => Self::ShaderPack,
            "datapack" => Self::DataPack,
            "modpack" => Self::Modpack,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mod => "MOD",
            Self::NativeMod => "NATIVE",
            Self::ResourcePack => "PACK",
            Self::Shader => "HORIZON",
            Self::ShaderPack => "CLASSIC",
            Self::DataPack => "DATA",
            Self::Modpack => "MODPACK",
            Self::Other => "OTHER",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogRevoked {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogCompatibility {
    Compatible,
    NeedsNativeBuild,
    EarlierModSystem,
    Revoked(String),
    UnsupportedKind,
}

impl CatalogCompatibility {
    pub fn is_installable(&self) -> bool {
        matches!(self, Self::Compatible)
    }

    pub fn reason(&self) -> Option<String> {
        match self {
            Self::Compatible => None,
            Self::NeedsNativeBuild => Some(
                "Native mod — requires compiling a custom Horizon client with the Rust SDK; cannot run as a drop-in .hmod."
                    .to_owned(),
            ),
            Self::EarlierModSystem => Some(
                "Built for an earlier Horizon mod system / API — Horizon 26.4 refuses this mod at startup."
                    .to_owned(),
            ),
            Self::Revoked(r) => Some(if r.is_empty() {
                "Taken down from the Horizon mod registry.".to_owned()
            } else {
                format!("Taken down: {r}")
            }),
            Self::UnsupportedKind => {
                Some("This project type is not supported for direct install.".to_owned())
            }
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogIndex {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub generated: String,
    #[serde(default)]
    pub projects: Vec<CatalogProject>,
    #[serde(default)]
    pub revoked: Vec<CatalogRevoked>,
}

impl CatalogIndex {
    pub fn revoked_reason(&self, project_id: &str, sha256: &str) -> Option<&str> {
        self.revoked
            .iter()
            .find(|r| {
                r.id == project_id
                    && r.sha256
                        .as_deref()
                        .is_none_or(|h| h.eq_ignore_ascii_case(sha256))
            })
            .map(|r| r.reason.as_str())
    }

    /// Evaluates whether `project` has a version that actually works in Horizon `mc_version`
    /// (filtering out uncompilable `native-mod` source bundles, revoked entries, and mods
    /// targeting Horizon's earlier mod system / unknown capabilities).
    pub fn compatibility<'a>(
        &'a self,
        project: &'a CatalogProject,
        mc_version: &str,
    ) -> (CatalogCompatibility, Option<&'a CatalogVersion>) {
        let valid = |v: &&CatalogVersion| {
            !v.file.url.trim().is_empty() && !v.file.name.trim().is_empty()
        };
        match project.parsed_kind() {
            CatalogKind::NativeMod => (
                CatalogCompatibility::NeedsNativeBuild,
                project.best_version(mc_version),
            ),
            CatalogKind::Modpack | CatalogKind::Other => (
                CatalogCompatibility::UnsupportedKind,
                project.best_version(mc_version),
            ),
            CatalogKind::Mod => {
                // Find the newest version compatible with Horizon 26.4 (API 0.2, known capabilities only).
                let compatible = project.versions.iter().find(|v| {
                    valid(v)
                        && (mc_version.is_empty() || v.game.is_empty() || v.game == mc_version)
                        && (v.api.is_empty() || v.api == "0.2")
                        && v.capabilities
                            .iter()
                            .all(|c| c.eq_ignore_ascii_case("registries"))
                        && self.revoked_reason(&project.id, &v.file.sha256).is_none()
                });
                if let Some(v) = compatible {
                    return (CatalogCompatibility::Compatible, Some(v));
                }
                if let Some(v) = project.best_version(mc_version)
                    && let Some(reason) = self.revoked_reason(&project.id, &v.file.sha256)
                {
                    return (CatalogCompatibility::Revoked(reason.to_owned()), Some(v));
                }
                (
                    CatalogCompatibility::EarlierModSystem,
                    project.best_version(mc_version),
                )
            }
            CatalogKind::ResourcePack
            | CatalogKind::Shader
            | CatalogKind::ShaderPack
            | CatalogKind::DataPack => {
                if let Some(v) = project.best_version(mc_version) {
                    if let Some(reason) = self.revoked_reason(&project.id, &v.file.sha256) {
                        (CatalogCompatibility::Revoked(reason.to_owned()), Some(v))
                    } else {
                        (CatalogCompatibility::Compatible, Some(v))
                    }
                } else {
                    (CatalogCompatibility::UnsupportedKind, None)
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogProject {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub versions: Vec<CatalogVersion>,
    #[serde(default)]
    pub downloads: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogVersion {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub changelog: String,
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub file: CatalogFile,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
}

impl CatalogProject {
    pub fn parsed_kind(&self) -> CatalogKind {
        CatalogKind::from_str(&self.kind)
    }

    /// Picks the newest version matching `mc_version`, or the newest version with a valid download URL.
    pub fn best_version(&self, mc_version: &str) -> Option<&CatalogVersion> {
        let valid = |v: &&CatalogVersion| !v.file.url.trim().is_empty() && !v.file.name.trim().is_empty();
        if !mc_version.is_empty()
            && let Some(exact) = self
                .versions
                .iter()
                .find(|v| valid(v) && (v.game == mc_version || v.game.is_empty()))
        {
            return Some(exact);
        }
        self.versions.iter().find(|v| valid(v))
    }

    pub fn matches_query(&self, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        self.name.to_ascii_lowercase().contains(query_lower)
            || self.id.to_ascii_lowercase().contains(query_lower)
            || self.summary.to_ascii_lowercase().contains(query_lower)
            || self
                .authors
                .iter()
                .any(|a| a.to_ascii_lowercase().contains(query_lower))
            || self
                .categories
                .iter()
                .any(|c| c.to_ascii_lowercase().contains(query_lower))
            || self
                .tags
                .iter()
                .any(|t| t.to_ascii_lowercase().contains(query_lower))
    }
}

pub fn format_downloads(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn cache_path(game_dir: &Path) -> PathBuf {
    game_dir.join("mod-browser").join("horizon-index.json")
}

pub fn icon_cache_path(game_dir: &Path, project_id: &str) -> PathBuf {
    let safe: String = project_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    game_dir
        .join("mod-browser")
        .join("icons")
        .join(format!("{safe}.png"))
}

/// Decodes any PNG (RGBA, RGB, Grayscale, or Indexed Palette) into 8-bit unmultiplied RGBA.
pub fn decode_png_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.width == 0 || info.height == 0 || info.width > 1024 || info.height > 1024 {
        return None;
    }
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// Loads a catalog project's icon from disk cache or fetches it from `url` and caches it locally.
pub fn fetch_or_load_icon_rgba(
    game_dir: &Path,
    project_id: &str,
    url: &str,
) -> Option<(u32, u32, Vec<u8>)> {
    let path = icon_cache_path(game_dir, project_id);
    if let Ok(bytes) = fs::read(&path)
        && let Some(decoded) = decode_png_rgba(&bytes)
    {
        return Some(decoded);
    }
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return None;
    }
    let bytes = fetch_bytes(trimmed, 2 * 1024 * 1024).ok()?;
    let decoded = decode_png_rgba(&bytes)?;
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&path, &bytes);
    Some(decoded)
}

pub fn load_cached_catalog(game_dir: &Path) -> Option<CatalogIndex> {
    let raw = fs::read_to_string(cache_path(game_dir)).ok()?;
    serde_json::from_str::<CatalogIndex>(&raw).ok()
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .user_agent(USER_AGENT)
        .build()
}

fn fetch_bytes(url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let resp = http_agent()
        .get(url)
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read {url}: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("Response from {url} exceeded {max_bytes} bytes"));
    }
    Ok(buf)
}

#[derive(Deserialize)]
struct SignedEnvelope {
    payload: String,
}

#[derive(Deserialize)]
struct RegistryListPayload {
    index: RegistryPin,
    #[serde(default)]
    bases: Vec<String>,
}

#[derive(Deserialize)]
struct RegistryPin {
    sha256: String,
}

fn fetch_via_signed_dist() -> Result<String, String> {
    let env_bytes = fetch_bytes(DIST_REGISTRY_URL, 1024 * 1024)?;
    let env: SignedEnvelope =
        serde_json::from_slice(&env_bytes).map_err(|e| format!("parse registry envelope: {e}"))?;
    let payload_bytes = base64_decode(&env.payload)?;
    let list: RegistryListPayload = serde_json::from_slice(&payload_bytes)
        .map_err(|e| format!("parse registry list payload: {e}"))?;
    let sha = list.index.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 {
        return Err("registry list has invalid index sha256".to_owned());
    }
    let bases = if list.bases.is_empty() {
        vec!["https://dl.playhorizon.dev/{tag}/{file}".to_owned()]
    } else {
        list.bases
    };
    let mut last_err = "no registry base succeeded".to_owned();
    for base in bases {
        let url = base
            .replace("{tag}", "objects")
            .replace("{file}", &sha);
        match fetch_bytes(&url, MAX_INDEX_BYTES) {
            Ok(bytes) => {
                let got = sha256_hex(&bytes);
                if got != sha {
                    last_err = format!("index SHA-256 mismatch from {url}");
                    continue;
                }
                return String::from_utf8(bytes)
                    .map_err(|e| format!("index UTF-8 error: {e}"));
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Fetches the latest Horizon catalog online (trying the official `dl.playhorizon.dev` dist list
/// first, then direct `index.json` mirrors), caches it to `mod-browser/horizon-index.json`, and
/// falls back to the cached copy if offline.
pub fn fetch_catalog_index(game_dir: &Path) -> Result<(CatalogIndex, bool), String> {
    let online_raw = fetch_via_signed_dist().or_else(|e1| {
        let mut last = e1;
        for url in DIRECT_INDEX_URLS {
            match fetch_bytes(url, MAX_INDEX_BYTES) {
                Ok(bytes) => {
                    if let Ok(s) = String::from_utf8(bytes) {
                        return Ok(s);
                    }
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    });

    match online_raw {
        Ok(raw) => {
            let parsed: CatalogIndex = serde_json::from_str(&raw)
                .map_err(|e| format!("parse Horizon mod catalog: {e}"))?;
            let path = cache_path(game_dir);
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&path, &raw);
            Ok((parsed, true))
        }
        Err(err) => {
            if let Some(cached) = load_cached_catalog(game_dir) {
                Ok((cached, false))
            } else {
                Err(format!("Could not reach Horizon mod catalog ({err})"))
            }
        }
    }
}

fn sanitize_filename(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(format!("Unsafe catalog filename: {name:?}"));
    }
    Ok(trimmed.to_owned())
}

/// Downloads a catalog project version, verifies its SHA-256 hash, installs it into the
/// appropriate Horizon directory, and enables it automatically where applicable.
pub fn install_catalog_project(
    game_dir: &Path,
    project: &CatalogProject,
    version: &CatalogVersion,
    selected_world: Option<&str>,
) -> Result<PathBuf, String> {
    let url = version.file.url.trim();
    if !url.starts_with("https://") {
        return Err(format!("Refusing non-HTTPS download URL: {url}"));
    }
    let file_name = sanitize_filename(&version.file.name)?;
    let kind = project.parsed_kind();

    let (dest_dir, install_name) = match kind {
        CatalogKind::Mod => {
            if !version.api.is_empty() && version.api != "0.2" {
                return Err(format!(
                    "{} targets Horizon mod API {} (this build requires API 0.2).",
                    project.name, version.api
                ));
            }
            if !version
                .capabilities
                .iter()
                .all(|c| c.eq_ignore_ascii_case("registries"))
            {
                return Err(format!(
                    "{} uses capabilities from an earlier Horizon mod system and cannot run on 26.4.",
                    project.name
                ));
            }
            // Match Horizon's canonical filename `<id>.hmod` so updates replace cleanly.
            let canonical = if project.id.trim().is_empty() {
                file_name.clone()
            } else {
                format!("{}.hmod", sanitize_filename(&project.id)?)
            };
            (game_dir.join("horizon-mods"), canonical)
        }
        CatalogKind::NativeMod => {
            return Err(format!(
                "{} is a Native Mod (Rust source). Native mods require compiling a custom Horizon client and cannot run as drop-in .hmod files.",
                project.name
            ));
        }
        CatalogKind::ResourcePack => (game_dir.join("resourcepacks"), file_name.clone()),
        CatalogKind::Shader | CatalogKind::ShaderPack => {
            (game_dir.join("shaderpacks"), file_name.clone())
        }
        CatalogKind::DataPack => {
            let world = selected_world
                .map(str::trim)
                .filter(|w| !w.is_empty())
                .ok_or_else(|| {
                    "Select a world in Data Packs first before installing a data pack.".to_owned()
                })?;
            (
                game_dir.join("saves").join(world).join("datapacks"),
                file_name.clone(),
            )
        }
        CatalogKind::Modpack | CatalogKind::Other => {
            return Err(format!(
                "Project type '{}' is not supported for direct install.",
                project.kind
            ));
        }
    };

    let limit = version.file.size.max(MAX_DOWNLOAD_BYTES).min(128 * 1024 * 1024);
    let bytes = fetch_bytes(url, limit)?;
    let expected_sha = version.file.sha256.trim().to_ascii_lowercase();
    if !expected_sha.is_empty() {
        let actual_sha = sha256_hex(&bytes);
        if actual_sha != expected_sha {
            return Err(format!(
                "SHA-256 mismatch for {file_name} (expected {expected_sha}, got {actual_sha})"
            ));
        }
    }

    fs::create_dir_all(&dest_dir).map_err(|e| format!("mkdir {}: {e}", dest_dir.display()))?;
    let tmp = dest_dir.join(format!(".{install_name}.part"));
    let dst = dest_dir.join(&install_name);
    fs::write(&tmp, &bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    if dst.exists() {
        let _ = fs::remove_file(&dst);
    }
    fs::rename(&tmp, &dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("install {}: {e}", dst.display())
    })?;

    match kind {
        CatalogKind::Mod => {
            // Read the real manifest ID from horizon-mod.toml inside the downloaded .hmod so
            // horizon-mods.txt always enables the exact ID Horizon checks at startup.
            let real_id = inspect_hmod_details(&dst)
                .map(|(id, _, _, _, _, _)| id)
                .unwrap_or_else(|| project.id.clone());
            let _ = set_mod_enabled(game_dir, &real_id, true);
        }
        CatalogKind::ResourcePack => {
            let _ = set_resource_pack_enabled(game_dir, &install_name, true);
        }
        _ => {}
    }

    Ok(dst)
}

// ── Compact Pure-Rust SHA-256 & Base64 Decoder (Zero Extra Dependencies) ────

pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Err("invalid base64 byte in registry envelope".to_owned()),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_and_base64_match_standard_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(base64_decode("SG9yaXpvbg==").unwrap(), b"Horizon");
    }

    #[test]
    fn catalog_parsing_and_download_formatting() {
        let json = r#"{
            "schema": 1,
            "projects": [{
                "id": "zoom",
                "kind": "mod",
                "name": "Zoom",
                "summary": "Hold a key to zoom in.",
                "authors": ["Horizon"],
                "downloads": 61120,
                "versions": [{
                    "version": "3.0.3",
                    "game": "26.4",
                    "file": {
                        "name": "zoom-3.0.3.hmod",
                        "url": "https://github.com/horizon-rust/horizon-mods/releases/download/zoom-3.0.3/zoom-3.0.3.hmod",
                        "size": 1234,
                        "sha256": "00"
                    }
                }]
            }]
        }"#;
        let idx: CatalogIndex = serde_json::from_str(json).unwrap();
        assert_eq!(idx.projects.len(), 1);
        let p = &idx.projects[0];
        assert_eq!(p.parsed_kind(), CatalogKind::Mod);
        assert_eq!(p.best_version("26.4").unwrap().version, "3.0.3");
        assert!(p.matches_query("zoom"));
        assert_eq!(format_downloads(61_120), "61.1k");
        assert_eq!(format_downloads(420), "420");
    }

    #[test]
    fn compatibility_filters_native_and_earlier_system_mods() {
        let json = r#"{
            "schema": 1,
            "projects": [
                {
                    "id": "good_content",
                    "kind": "mod",
                    "name": "Good Content",
                    "versions": [{
                        "version": "1.0.0",
                        "api": "0.2",
                        "game": "26.4",
                        "capabilities": ["registries"],
                        "file": {"name": "good.hmod", "url": "https://dl.playhorizon.dev/good.hmod", "size": 100, "sha256": "aa"}
                    }]
                },
                {
                    "id": "old_hud",
                    "kind": "mod",
                    "name": "Old HUD",
                    "versions": [{
                        "version": "1.0.0",
                        "api": "0.1",
                        "game": "26.3",
                        "capabilities": ["hud"],
                        "file": {"name": "old.hmod", "url": "https://dl.playhorizon.dev/old.hmod", "size": 100, "sha256": "bb"}
                    }]
                },
                {
                    "id": "native_foo",
                    "kind": "native-mod",
                    "name": "Native Foo",
                    "versions": [{
                        "version": "1.0.0",
                        "game": "26.4",
                        "file": {"name": "native.hmod", "url": "https://dl.playhorizon.dev/native.hmod", "size": 100, "sha256": "cc"}
                    }]
                }
            ]
        }"#;
        let idx: CatalogIndex = serde_json::from_str(json).unwrap();
        assert_eq!(idx.compatibility(&idx.projects[0], "26.4").0, CatalogCompatibility::Compatible);
        assert_eq!(idx.compatibility(&idx.projects[1], "26.4").0, CatalogCompatibility::EarlierModSystem);
        assert_eq!(idx.compatibility(&idx.projects[2], "26.4").0, CatalogCompatibility::NeedsNativeBuild);
    }
}
