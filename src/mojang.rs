//! Official Mojang Piston Meta & Resources CDN client with SHA-1 verification.
//!
//! Uses only Mojang's official vanilla endpoints:
//! - Master manifest : `https://piston-meta.mojang.com/mc/game/version_manifest_v2.json`
//! - Version JSON    : `<entry.url>` (SHA-1 verified)
//! - Client/Server   : `downloads.client` / `downloads.server` (SHA-1 verified)
//! - Libraries       : OS-filtered Windows x64 libraries & natives (SHA-1 verified)
//! - Assets          : `https://resources.download.minecraft.net/<first2>/<sha1>` (SHA-1 verified)

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use sha1::{Digest, Sha1};

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const RESOURCES_BASE_URL: &str = "https://resources.download.minecraft.net";
pub const JAVA_RUNTIMES_URL: &str =
    "https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
pub const DEFAULT_JAVA_COMPONENT: &str = "java-runtime-epsilon";
const USER_AGENT: &str = "Horizon-Offline/0.1";

#[derive(Clone, Debug, Deserialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<ManifestVersion>,
}

#[derive(Clone, Debug, Deserialize)]
#[allow(dead_code)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ManifestVersion {
    pub id: String,
    #[allow(dead_code)]
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
    #[serde(default)]
    pub sha1: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadItem {
    pub url: String,
    pub dest: PathBuf,
    pub sha1: String,
    pub size: Option<u64>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct DownloadedVersion {
    pub version_json: PathBuf,
    pub client_jar: PathBuf,
    pub server_jar: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug)]
pub struct DownloadOptions<'a> {
    pub include_server: bool,
    pub include_assets: bool,
    pub jobs: usize,
    /// Optional Mojang `manifest_sha1` pinned by Horizon's `research-lock.json`
    /// (fetches `https://piston-meta.mojang.com/v1/packages/<sha1>/<version>.json` instead of
    /// a republished manifest whose SHA-1 Horizon doesn't list yet).
    pub pinned_manifest_sha1: Option<&'a str>,
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(45))
        .user_agent(USER_AGENT)
        .build()
}

pub fn fetch_manifest() -> Result<VersionManifest, String> {
    let agent = http_agent();
    let resp = agent
        .get(MANIFEST_URL)
        .call()
        .map_err(|e| format!("Failed to fetch Mojang manifest: {e}"))?;
    resp.into_json::<VersionManifest>()
        .map_err(|e| format!("Invalid Mojang manifest JSON: {e}"))
}

pub fn sha1_hex(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(bytes_to_hex(&digest))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn is_file_verified(path: &Path, expected_sha1: &str, expected_size: Option<u64>) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if let Some(sz) = expected_size
        && meta.len() != sz
    {
        return false;
    }
    if expected_sha1.is_empty() {
        return true;
    }
    sha1_hex(path)
        .map(|actual| actual.eq_ignore_ascii_case(expected_sha1))
        .unwrap_or(false)
}

pub fn download_verified_file(
    agent: &ureq::Agent,
    item: &DownloadItem,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".to_owned());
    }
    if is_file_verified(&item.dest, &item.sha1, item.size) {
        return Ok(false);
    }
    if let Some(parent) = item.dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }

    let expected = item.sha1.to_ascii_lowercase();
    let tmp_name = format!(
        "{}.tmp.{:?}",
        item.dest
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("dl"),
        std::thread::current().id()
    );
    let tmp = item.dest.with_file_name(tmp_name);

    for attempt in 1..=3 {
        if cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&tmp);
            return Err("Cancelled".to_owned());
        }
        let result: Result<(), String> = (|| {
            let resp = agent
                .get(&item.url)
                .call()
                .map_err(|e| format!("GET {}: {e}", item.url))?;
            let mut reader = resp.into_reader();
            let raw_file =
                File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
            let mut file = BufWriter::with_capacity(256 * 1024, raw_file);
            let mut hasher = Sha1::new();
            let mut buf = [0u8; 65_536];
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".to_owned());
                }
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("read {}: {e}", item.url))?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n])
                    .map_err(|e| format!("write {}: {e}", tmp.display()))?;
                if !expected.is_empty() {
                    hasher.update(&buf[..n]);
                }
            }
            file.flush()
                .map_err(|e| format!("flush {}: {e}", tmp.display()))?;
            drop(file);

            if !expected.is_empty() {
                let actual = bytes_to_hex(&hasher.finalize());
                if actual != expected {
                    return Err(format!(
                        "SHA-1 mismatch for {}: expected {expected}, got {actual}",
                        item.url
                    ));
                }
            }
            let _ = fs::remove_file(&item.dest);
            fs::rename(&tmp, &item.dest)
                .map_err(|e| format!("rename {} -> {}: {e}", tmp.display(), item.dest.display()))?;
            Ok(())
        })();

        match result {
            Ok(()) => return Ok(true),
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                if err == "Cancelled" || attempt == 3 {
                    return Err(err);
                }
                std::thread::sleep(Duration::from_millis(350 * attempt as u64));
            }
        }
    }
    Ok(false)
}

/// Returns the Mojang `version.json` OS identifier for the current compile target.
pub fn current_mojang_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "windows"
    }
}

/// Returns the Mojang architecture identifier for the current compile target.
pub fn current_mojang_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// Returns Mojang's `java-runtime/all.json` platform keys in preference order.
pub fn java_runtime_platform_keys() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            &["mac-os-arm64", "mac-os"]
        } else {
            &["mac-os"]
        }
    } else if cfg!(target_os = "linux") {
        &["linux"]
    } else {
        &["windows-x64"]
    }
}

/// Evaluates Mojang `version.json` library `rules` for the target OS and architecture.
pub fn library_allowed_for_os(library: &Value, os_name: &str, arch: &str) -> bool {
    let Some(rules) = library.get("rules").and_then(Value::as_array) else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let arch_l = arch.to_ascii_lowercase();
    let is_x64 = matches!(arch_l.as_str(), "x64" | "x86_64" | "amd64");
    let is_arm64 = matches!(arch_l.as_str(), "arm64" | "aarch64");
    let mut allowed = false;

    for rule in rules {
        if rule.get("features").is_some_and(|v| !v.is_null()) {
            continue;
        }
        let mut matches_os = true;
        if let Some(os_obj) = rule.get("os").and_then(Value::as_object) {
            if let Some(name) = os_obj.get("name").and_then(Value::as_str)
                && !name.eq_ignore_ascii_case(os_name)
            {
                matches_os = false;
            }
            if let Some(rule_arch) = os_obj.get("arch").and_then(Value::as_str) {
                let ra = rule_arch.to_ascii_lowercase();
                let arch_ok = if is_x64 {
                    matches!(ra.as_str(), "x64" | "x86_64" | "amd64")
                } else if is_arm64 {
                    matches!(ra.as_str(), "arm64" | "aarch64")
                } else {
                    ra == arch_l
                };
                if !arch_ok {
                    matches_os = false;
                }
            }
        }
        if matches_os {
            allowed = rule.get("action").and_then(Value::as_str) == Some("allow");
        }
    }
    allowed
}

fn classifier_ends_with(classifier: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|suffix| {
        classifier == *suffix
            || classifier
                .strip_suffix(suffix)
                .is_some_and(|rest| rest.ends_with('-'))
    })
}

/// Mirrors `horizon-prepare`'s `native_library_matches`: Mojang's modern manifests attach
/// `os.name == "windows"` to both x64 and ARM64 native jars without an `os.arch` rule, so we
/// filter by classifier suffix to download the exact native jars for the target architecture.
pub fn native_library_matches_arch(library: &Value, arch: &str) -> bool {
    let arch_l = arch.to_ascii_lowercase();
    let is_arm = matches!(arch_l.as_str(), "arm64" | "aarch64");
    let name = library.get("name").and_then(Value::as_str).unwrap_or("");
    let classifier = match name.split(':').collect::<Vec<_>>().as_slice() {
        [_, artifact, _] if artifact.contains("-natives-") => *artifact,
        [_, _, _, cls, ..] => *cls,
        _ => "",
    };
    if classifier_ends_with(classifier, &["arm64", "aarch64", "aarch_64"]) {
        return is_arm;
    }
    if classifier_ends_with(classifier, &["x86_64", "x64"]) {
        return !is_arm;
    }
    true
}

pub fn collect_library_downloads(
    version_meta: &Value,
    out_dir: &Path,
    os_name: &str,
    arch: &str,
) -> Vec<DownloadItem> {
    let libs_root = out_dir.join("libraries");
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let is_arm = matches!(arch.to_ascii_lowercase().as_str(), "arm64" | "aarch64");
    let classifier_keys: &[&str] = if os_name.eq_ignore_ascii_case("windows") {
        if is_arm {
            &["natives-windows-arm64", "natives-windows"]
        } else {
            &["natives-windows", "natives-windows-64"]
        }
    } else if os_name.eq_ignore_ascii_case("osx") {
        if is_arm {
            &["natives-macos-arm64", "natives-macos", "natives-osx"]
        } else {
            &["natives-macos", "natives-osx"]
        }
    } else if os_name.eq_ignore_ascii_case("linux") {
        &["natives-linux"]
    } else {
        &[]
    };

    let Some(libs) = version_meta.get("libraries").and_then(Value::as_array) else {
        return items;
    };

    for lib in libs {
        if !library_allowed_for_os(lib, os_name, arch) || !native_library_matches_arch(lib, arch) {
            continue;
        }
        let Some(downloads) = lib.get("downloads").and_then(Value::as_object) else {
            continue;
        };
        if let Some(art) = downloads.get("artifact").and_then(Value::as_object) {
            push_lib_entry(art, &libs_root, &mut seen, &mut items);
        }
        if let Some(classifiers) = downloads.get("classifiers").and_then(Value::as_object) {
            for &cls in classifier_keys {
                if let Some(nat) = classifiers.get(cls).and_then(Value::as_object) {
                    push_lib_entry(nat, &libs_root, &mut seen, &mut items);
                }
            }
        }
    }
    items
}

fn push_lib_entry(
    obj: &serde_json::Map<String, Value>,
    libs_root: &Path,
    seen: &mut HashSet<String>,
    items: &mut Vec<DownloadItem>,
) {
    let Some(url) = obj.get("url").and_then(Value::as_str) else {
        return;
    };
    let Some(rel) = obj.get("path").and_then(Value::as_str) else {
        return;
    };
    let dest = libs_root.join(rel);
    let key = dest.to_string_lossy().to_ascii_lowercase();
    if seen.insert(key) {
        items.push(DownloadItem {
            url: url.to_owned(),
            dest,
            sha1: obj
                .get("sha1")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase(),
            size: obj.get("size").and_then(Value::as_u64),
        });
    }
}

pub fn collect_asset_downloads(asset_index: &Value, out_dir: &Path) -> Vec<DownloadItem> {
    let objects_root = out_dir.join("assets").join("objects");
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let Some(objects) = asset_index.get("objects").and_then(Value::as_object) else {
        return items;
    };

    for obj in objects.values() {
        let Some(hash) = obj.get("hash").and_then(Value::as_str) else {
            continue;
        };
        let sha = hash.to_ascii_lowercase();
        if sha.len() < 2 || !seen.insert(sha.clone()) {
            continue;
        }
        let prefix = &sha[..2];
        items.push(DownloadItem {
            url: format!("{RESOURCES_BASE_URL}/{prefix}/{sha}"),
            dest: objects_root.join(prefix).join(&sha),
            sha1: sha,
            size: obj.get("size").and_then(Value::as_u64),
        });
    }
    items
}

fn run_batch(
    items: &[DownloadItem],
    label: &str,
    jobs: usize,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(&str, usize, usize) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }

    let total = items.len();
    on_progress(&format!("{label}: 0/{total}"), 0, total);

    let next_idx = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let downloaded = AtomicUsize::new(0);
    let cached = AtomicUsize::new(0);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let worker_count = jobs.clamp(1, 24).min(total);
    let progress_stride = (total / 80).clamp(1, 32);

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| {
                let mut agent: Option<ureq::Agent> = None;
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(idx) else {
                        break;
                    };
                    if is_file_verified(&item.dest, &item.sha1, item.size) {
                        cached.fetch_add(1, Ordering::Relaxed);
                    } else {
                        let ag = agent.get_or_insert_with(http_agent);
                        match download_verified_file(ag, item, cancel) {
                            Ok(true) => {
                                downloaded.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(false) => {
                                cached.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(err) if err == "Cancelled" => break,
                            Err(err) => {
                                if let Ok(mut guard) = errors.lock() {
                                    guard.push(err);
                                }
                            }
                        }
                    }
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    if done == total || done.is_multiple_of(progress_stride) {
                        on_progress(&format!("{label}: {done}/{total}"), done, total);
                    }
                }
            });
        }
    });

    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".to_owned());
    }
    let errs = errors.into_inner().unwrap_or_default();
    if !errs.is_empty() {
        let preview = errs.iter().take(5).cloned().collect::<Vec<_>>().join("\n  ");
        return Err(format!("{} {label} download(s) failed:\n  {preview}", errs.len()));
    }

    let dl_n = downloaded.load(Ordering::Relaxed);
    let cache_n = cached.load(Ordering::Relaxed);
    if dl_n == 0 {
        on_log(&format!("[OK] {label}: all {total} files already verified."));
    } else {
        on_log(&format!("[OK] {label}: downloaded {dl_n}, cached {cache_n}."));
    }
    Ok(())
}

/// Builds Mojang's official Piston Meta package URL for a pinned version JSON SHA-1.
pub fn pinned_version_json_url(version_id: &str, manifest_sha1: &str) -> String {
    format!("https://piston-meta.mojang.com/v1/packages/{manifest_sha1}/{version_id}.json")
}

/// Ensures every official Mojang file required by `horizon-prepare` for Horizon's pinned release
/// is present and SHA-1 verified under `out_dir`:
/// 1. Pinned `<version_id>.json` (kept as-is if its SHA-1 is already in `accepted_manifest_sha1`)
/// 2. `versions/<version_id>/<version_id>.jar` (`downloads.client`)
/// 3. `versions/<version_id>/server.jar` (`downloads.server`)
/// 4. All Windows x64 client libraries & natives listed by that manifest (e.g. `lwjgl-freetype-3.4.3.jar`)
/// 5. Matching `assets/indexes/<id>.json` and all asset objects
///
/// Any file already verified on disk is skipped with zero HTTP requests, so this stays 100%
/// offline-friendly once downloaded while self-healing any missing or republished files.
#[allow(clippy::too_many_arguments)]
pub fn ensure_pinned_vanilla_files(
    version_id: &str,
    manifest_sha1: &str,
    accepted_manifest_sha1: &[String],
    out_dir: &Path,
    jobs: usize,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(&str, usize, usize) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<DownloadedVersion, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;
    let agent = http_agent();
    let version_dir = out_dir.join("versions").join(version_id);
    let version_json = version_dir.join(format!("{version_id}.json"));

    let local_accepted = sha1_hex(&version_json)
        .map(|sha| accepted_manifest_sha1.iter().any(|a| a.eq_ignore_ascii_case(&sha)))
        .unwrap_or(false);
    if !local_accepted {
        let url = pinned_version_json_url(version_id, manifest_sha1);
        on_log(&format!(
            "[INFO] {} does not match Horizon's pinned manifest SHA-1; syncing Mojang's pinned {manifest_sha1}...",
            version_json.display()
        ));
        on_progress(&format!("Syncing pinned {version_id}.json"), 0, 1);
        download_verified_file(
            &agent,
            &DownloadItem {
                url,
                dest: version_json.clone(),
                sha1: manifest_sha1.to_owned(),
                size: None,
            },
            cancel,
        )?;
        on_log(&format!("[OK] Pinned {version_id}.json ready: {}", version_json.display()));
    }

    let meta_bytes =
        fs::read(&version_json).map_err(|e| format!("read {}: {e}", version_json.display()))?;
    let meta: Value =
        serde_json::from_slice(&meta_bytes).map_err(|e| format!("parse {version_id}.json: {e}"))?;

    // Client JAR
    let client_obj = meta
        .pointer("/downloads/client")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("Version {version_id} has no downloads.client entry."))?;
    let client_jar = version_dir.join(format!("{version_id}.jar"));
    on_progress(&format!("Verifying {version_id}.jar"), 0, 1);
    let dl_c = download_verified_file(
        &agent,
        &DownloadItem {
            url: client_obj["url"]
                .as_str()
                .ok_or("missing client url")?
                .to_owned(),
            dest: client_jar.clone(),
            sha1: client_obj
                .get("sha1")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            size: client_obj.get("size").and_then(Value::as_u64),
        },
        cancel,
    )?;
    if dl_c {
        on_log(&format!("[OK] Client JAR downloaded: {}", client_jar.display()));
    }

    // Server JAR (required by horizon-prepare)
    let mut server_jar = None;
    if let Some(server_obj) = meta.pointer("/downloads/server").and_then(Value::as_object)
        && let Some(url) = server_obj.get("url").and_then(Value::as_str)
    {
        let path = version_dir.join("server.jar");
        on_progress(&format!("Verifying {version_id} server.jar"), 0, 1);
        let dl_s = download_verified_file(
            &agent,
            &DownloadItem {
                url: url.to_owned(),
                dest: path.clone(),
                sha1: server_obj
                    .get("sha1")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                size: server_obj.get("size").and_then(Value::as_u64),
            },
            cancel,
        )?;
        if dl_s {
            on_log(&format!("[OK] Server JAR downloaded: {}", path.display()));
        }
        server_jar = Some(path);
    }

    // All required platform libraries (fixes e.g. lwjgl-freetype-3.4.3 vs 3.4.3-mojang-2.15.0)
    let libs = collect_library_downloads(&meta, out_dir, current_mojang_os(), current_mojang_arch());
    run_batch(&libs, "Libraries", jobs, cancel, on_progress, on_log)?;

    // Matching asset index & objects
    if let Some(idx_obj) = meta.get("assetIndex").and_then(Value::as_object)
        && let (Some(idx_id), Some(idx_url)) = (
            idx_obj.get("id").and_then(Value::as_str),
            idx_obj.get("url").and_then(Value::as_str),
        )
    {
        let idx_path = out_dir
            .join("assets")
            .join("indexes")
            .join(format!("{idx_id}.json"));
        let idx_sha1 = idx_obj
            .get("sha1")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let dl_idx = download_verified_file(
            &agent,
            &DownloadItem {
                url: idx_url.to_owned(),
                dest: idx_path.clone(),
                sha1: idx_sha1,
                size: idx_obj.get("size").and_then(Value::as_u64),
            },
            cancel,
        )?;
        if dl_idx {
            on_log(&format!(
                "[OK] Synced matching asset index {idx_id}.json for pinned {version_id}."
            ));
        }
        let idx_bytes =
            fs::read(&idx_path).map_err(|e| format!("read {}: {e}", idx_path.display()))?;
        let idx_val: Value = serde_json::from_slice(&idx_bytes)
            .map_err(|e| format!("parse asset index: {e}"))?;
        let assets = collect_asset_downloads(&idx_val, out_dir);
        run_batch(&assets, "Assets", jobs, cancel, on_progress, on_log)?;
    }

    Ok(DownloadedVersion {
        version_json,
        client_jar,
        server_jar,
    })
}

/// Downloads a complete official vanilla Minecraft version directly from Mojang's official endpoints.
pub fn download_minecraft_version(
    version_id: &str,
    out_dir: &Path,
    manifest: Option<&VersionManifest>,
    opts: DownloadOptions<'_>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(&str, usize, usize) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<DownloadedVersion, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;

    let (json_url, json_sha1) = if let Some(pinned_sha) = opts.pinned_manifest_sha1 {
        on_log(&format!(
            "Using Horizon-pinned Mojang {version_id}.json ({pinned_sha})..."
        ));
        (
            pinned_version_json_url(version_id, pinned_sha),
            pinned_sha.to_owned(),
        )
    } else {
        let owned_manifest;
        let manifest_ref = match manifest {
            Some(m) => m,
            None => {
                on_log("Fetching official Minecraft version manifest...");
                owned_manifest = fetch_manifest()?;
                &owned_manifest
            }
        };

        let entry = manifest_ref
            .versions
            .iter()
            .find(|v| v.id == version_id)
            .ok_or_else(|| {
                format!("Minecraft version '{version_id}' not found in Mojang manifest.")
            })?;
        (entry.url.clone(), entry.sha1.clone())
    };

    let agent = http_agent();
    let version_dir = out_dir.join("versions").join(version_id);
    let version_json = version_dir.join(format!("{version_id}.json"));

    on_progress(&format!("Fetching {version_id}.json"), 0, 1);
    download_verified_file(
        &agent,
        &DownloadItem {
            url: json_url,
            dest: version_json.clone(),
            sha1: json_sha1,
            size: None,
        },
        cancel,
    )?;
    let meta_bytes =
        fs::read(&version_json).map_err(|e| format!("read {}: {e}", version_json.display()))?;
    let meta: Value =
        serde_json::from_slice(&meta_bytes).map_err(|e| format!("parse {version_id}.json: {e}"))?;
    on_log(&format!("[OK] Version JSON ready: {}", version_json.display()));

    // Client JAR
    let client_obj = meta
        .pointer("/downloads/client")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("Version {version_id} has no downloads.client entry."))?;
    let client_jar = version_dir.join(format!("{version_id}.jar"));
    on_progress(&format!("Downloading {version_id}.jar"), 0, 1);
    let dl_c = download_verified_file(
        &agent,
        &DownloadItem {
            url: client_obj["url"]
                .as_str()
                .ok_or("missing client url")?
                .to_owned(),
            dest: client_jar.clone(),
            sha1: client_obj
                .get("sha1")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            size: client_obj.get("size").and_then(Value::as_u64),
        },
        cancel,
    )?;
    on_log(&format!(
        "[OK] Client JAR {}: {}",
        if dl_c { "downloaded" } else { "verified" },
        client_jar.display()
    ));

    // Optional Server JAR (used by horizon-prepare)
    let mut server_jar = None;
    if opts.include_server {
        if let Some(server_obj) = meta.pointer("/downloads/server").and_then(Value::as_object)
            && let Some(url) = server_obj.get("url").and_then(Value::as_str)
        {
            let path = version_dir.join("server.jar");
            on_progress(&format!("Downloading {version_id} server.jar"), 0, 1);
            let dl_s = download_verified_file(
                &agent,
                &DownloadItem {
                    url: url.to_owned(),
                    dest: path.clone(),
                    sha1: server_obj
                        .get("sha1")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    size: server_obj.get("size").and_then(Value::as_u64),
                },
                cancel,
            )?;
            on_log(&format!(
                "[OK] Server JAR {}: {}",
                if dl_s { "downloaded" } else { "verified" },
                path.display()
            ));
            server_jar = Some(path);
        } else {
            on_log(&format!("[INFO] Version {version_id} has no server.jar."));
        }
    }

    // OS-filtered libraries for current platform
    let libs = collect_library_downloads(&meta, out_dir, current_mojang_os(), current_mojang_arch());
    run_batch(&libs, "Libraries", opts.jobs, cancel, on_progress, on_log)?;

    // Asset index & objects
    if opts.include_assets {
        let idx_obj = meta
            .get("assetIndex")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("Version {version_id} has no assetIndex."))?;
        let idx_id = idx_obj["id"].as_str().ok_or("missing assetIndex.id")?;
        let idx_url = idx_obj["url"].as_str().ok_or("missing assetIndex.url")?;
        let idx_path = out_dir
            .join("assets")
            .join("indexes")
            .join(format!("{idx_id}.json"));
        download_verified_file(
            &agent,
            &DownloadItem {
                url: idx_url.to_owned(),
                dest: idx_path.clone(),
                sha1: idx_obj
                    .get("sha1")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                size: idx_obj.get("size").and_then(Value::as_u64),
            },
            cancel,
        )?;
        let idx_bytes =
            fs::read(&idx_path).map_err(|e| format!("read {}: {e}", idx_path.display()))?;
        let idx_val: Value = serde_json::from_slice(&idx_bytes)
            .map_err(|e| format!("parse asset index: {e}"))?;
        let assets = collect_asset_downloads(&idx_val, out_dir);
        run_batch(&assets, "Assets", opts.jobs, cancel, on_progress, on_log)?;
    }

    on_log(&format!(
        "[DONE] Official vanilla Minecraft {version_id} ready in {}",
        out_dir.display()
    ));
    let _ = HashMap::<String, String>::new();
    Ok(DownloadedVersion {
        version_json,
        client_jar,
        server_jar,
    })
}

/// Collects file downloads from a Mojang Java runtime component manifest (`manifest.json`).
pub fn collect_java_runtime_downloads(runtime_manifest: &Value, dest_dir: &Path) -> Vec<DownloadItem> {
    let mut items = Vec::new();
    let Some(files) = runtime_manifest.get("files").and_then(Value::as_object) else {
        return items;
    };
    for (rel_path, entry) in files {
        let kind = entry.get("type").and_then(Value::as_str).unwrap_or("");
        if kind != "file" {
            continue;
        }
        let Some(raw) = entry.pointer("/downloads/raw").and_then(Value::as_object) else {
            continue;
        };
        let Some(url) = raw.get("url").and_then(Value::as_str) else {
            continue;
        };
        let sha1 = raw
            .get("sha1")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let size = raw.get("size").and_then(Value::as_u64);
        let dest = dest_dir.join(rel_path);
        items.push(DownloadItem {
            url: url.to_owned(),
            dest,
            sha1,
            size,
        });
    }
    items
}

fn resolve_java_home_dir(root: &Path) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) { "java.exe" } else { "java" };
    let direct_candidates = [
        root.to_path_buf(),
        root.join("jre.bundle").join("Contents").join("Home"),
        root.join("Contents").join("Home"),
    ];
    for cand in direct_candidates {
        if cand.join("bin").join(bin_name).is_file() {
            return Some(cand);
        }
    }
    if let Ok(rd) = fs::read_dir(root) {
        for entry in rd.flatten().map(|e| e.path()) {
            if !entry.is_dir() {
                continue;
            }
            for cand in [
                entry.clone(),
                entry.join("jre.bundle").join("Contents").join("Home"),
                entry.join("Contents").join("Home"),
            ] {
                if cand.join("bin").join(bin_name).is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

#[cfg(unix)]
fn apply_java_manifest_unix_extras(runtime_manifest: &Value, dest_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Some(files) = runtime_manifest.get("files").and_then(Value::as_object) else {
        return;
    };
    for (rel_path, entry) in files {
        let kind = entry.get("type").and_then(Value::as_str).unwrap_or("");
        let target = dest_dir.join(rel_path);
        if kind == "file" && entry.get("executable").and_then(Value::as_bool).unwrap_or(false) {
            if let Ok(meta) = fs::metadata(&target) {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o111);
                let _ = fs::set_permissions(&target, perms);
            }
        } else if kind == "link"
            && let Some(link_target) = entry.get("target").and_then(Value::as_str)
        {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::remove_file(&target);
            let _ = std::os::unix::fs::symlink(link_target, &target);
        }
    }
}

/// Downloads Mojang's official Java 25 runtime (`java-runtime-epsilon` for the current platform:
/// `windows-x64`, `mac-os-arm64`, `mac-os`, or `linux`) from `java_manifest_url` (or a direct
/// `.zip` / Adoptium binary URL if not a Mojang `all.json`).
pub fn download_java_runtime(
    endpoint_url: &str,
    component: &str,
    dest_dir: &Path,
    jobs: usize,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(&str, usize, usize) + Sync),
    on_log: &(dyn Fn(&str) + Sync),
) -> Result<PathBuf, String> {
    let url = endpoint_url.trim();
    if url.is_empty() {
        return Err("Java runtime endpoint URL is empty.".to_owned());
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir {}: {e}", dest_dir.display()))?;

    // If the URL points to a Mojang Java runtimes JSON manifest (`all.json` / `manifest.json`).
    if url.ends_with(".json") {
        let agent = http_agent();
        on_log("Fetching official Java 25 runtime manifest...");
        on_progress("Fetching Java runtime manifest", 0, 1);
        let all: Value = agent
            .get(url)
            .call()
            .map_err(|e| format!("GET {url}: {e}"))?
            .into_json()
            .map_err(|e| format!("Invalid Java runtime index JSON: {e}"))?;

        let platform_keys = java_runtime_platform_keys();
        let entry = platform_keys
            .iter()
            .find_map(|plat| all.pointer(&format!("/{plat}/{component}/0")))
            .ok_or_else(|| {
                format!(
                    "Component '{component}' not found for {} in {url}",
                    platform_keys.join("/")
                )
            })?;
        let version_name = entry
            .pointer("/version/name")
            .and_then(Value::as_str)
            .unwrap_or(component);
        let manifest_url = entry
            .pointer("/manifest/url")
            .and_then(Value::as_str)
            .ok_or("Missing Java runtime manifest URL")?;
        let manifest_sha1 = entry
            .pointer("/manifest/sha1")
            .and_then(Value::as_str)
            .unwrap_or("");

        let manifest_path = dest_dir.join("manifest.json");
        download_verified_file(
            &agent,
            &DownloadItem {
                url: manifest_url.to_owned(),
                dest: manifest_path.clone(),
                sha1: manifest_sha1.to_owned(),
                size: entry.pointer("/manifest/size").and_then(Value::as_u64),
            },
            cancel,
        )?;
        let manifest_bytes =
            fs::read(&manifest_path).map_err(|e| format!("read manifest.json: {e}"))?;
        let rt_manifest: Value = serde_json::from_slice(&manifest_bytes)
            .map_err(|e| format!("parse Java runtime manifest: {e}"))?;

        on_log(&format!(
            "[OK] Resolved Mojang {component} ({version_name}); downloading verified runtime files..."
        ));
        let items = collect_java_runtime_downloads(&rt_manifest, dest_dir);
        run_batch(&items, "Java 25", jobs, cancel, on_progress, on_log)?;

        #[cfg(unix)]
        apply_java_manifest_unix_extras(&rt_manifest, dest_dir);

        let resolved = resolve_java_home_dir(dest_dir).ok_or_else(|| {
            format!(
                "Java download finished, but bin/java was not found under {}.",
                dest_dir.display()
            )
        })?;
        on_log(&format!("[DONE] Java {version_name} ready at {}", resolved.display()));
        return Ok(resolved);
    }

    // Otherwise treat URL as a direct zip archive (e.g., Eclipse Adoptium Temurin 25 JRE/JDK).
    let agent = http_agent();
    let zip_path = dest_dir.join("java-runtime.zip.tmp");
    on_log("Downloading Java 25 runtime archive...");
    on_progress("Downloading Java archive", 0, 100);

    let resp = agent.get(url).call().map_err(|e| format!("GET {url}: {e}"))?;
    let total_bytes = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let raw_out = File::create(&zip_path).map_err(|e| format!("create temp zip: {e}"))?;
    let mut out = BufWriter::with_capacity(256 * 1024, raw_out);
    let mut buf = [0u8; 65_536];
    let mut downloaded: u64 = 0;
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
        if let Some(total) = total_bytes
            && total > 0
        {
            let pct = ((downloaded * 75) / total).min(75) as usize;
            on_progress("Downloading Java archive", pct, 100);
        }
    }
    out.flush().map_err(|e| format!("flush zip: {e}"))?;
    drop(out);

    on_log("Extracting Java archive...");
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
                fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
            }
            let raw_dst = File::create(&target).map_err(|e| format!("create {}: {e}", target.display()))?;
            let mut dst = BufWriter::with_capacity(256 * 1024, raw_dst);
            std::io::copy(&mut entry, &mut dst).map_err(|e| format!("extract {}: {e}", target.display()))?;
            dst.flush().map_err(|e| format!("flush {}: {e}", target.display()))?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode));
            }
        }
        let pct = 75 + ((i * 25) / total_entries).min(25);
        on_progress("Extracting Java archive", pct, 100);
    }
    let _ = fs::remove_file(&zip_path);

    // Adoptium zips wrap everything in one top-level folder (and macOS adds Contents/Home).
    let resolved = resolve_java_home_dir(dest_dir)
        .ok_or_else(|| format!("Extracted archive did not contain bin/java under {}", dest_dir.display()))?;

    on_log(&format!("[DONE] Java ready at {}", resolved.display()));
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn library_rules_filter_windows_x64_correctly() {
        assert!(library_allowed_for_os(&json!({"name": "plain"}), "windows", "x64"));
        assert!(library_allowed_for_os(
            &json!({"rules": [{"action": "allow", "os": {"name": "windows"}}]}),
            "windows",
            "x64"
        ));
        assert!(!library_allowed_for_os(
            &json!({"rules": [{"action": "allow", "os": {"name": "osx"}}]}),
            "windows",
            "x64"
        ));
        assert!(!library_allowed_for_os(
            &json!({"rules": [{"action": "allow"}, {"action": "disallow", "os": {"name": "windows"}}]}),
            "windows",
            "x64"
        ));
        assert!(!library_allowed_for_os(
            &json!({"rules": [{"action": "allow", "features": {"is_demo_user": true}}]}),
            "windows",
            "x64"
        ));
    }

    #[test]
    fn collect_libraries_and_assets_deduplicates_and_formats_urls() {
        let root = PathBuf::from("C:/tmp/mc");
        let meta = json!({
            "libraries": [
                {
                    "downloads": {
                        "artifact": {
                            "path": "org/example/a.jar",
                            "url": "https://libraries.minecraft.net/org/example/a.jar",
                            "sha1": "ABCDEF01",
                            "size": 123
                        },
                        "classifiers": {
                            "natives-windows": {
                                "path": "org/example/a-win.jar",
                                "url": "https://libraries.minecraft.net/org/example/a-win.jar",
                                "sha1": "12345678",
                                "size": 456
                            }
                        }
                    }
                },
                {
                    "rules": [{"action": "allow", "os": {"name": "linux"}}],
                    "downloads": {
                        "artifact": {
                            "path": "org/example/linux.jar",
                            "url": "https://libraries.minecraft.net/org/example/linux.jar",
                            "sha1": "9999",
                            "size": 10
                        }
                    }
                }
            ]
        });
        let libs = collect_library_downloads(&meta, &root, "windows", "x64");
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0].sha1, "abcdef01");

        let index = json!({
            "objects": {
                "icons/a.png": {"hash": "ab1234567890", "size": 42},
                "icons/dup.png": {"hash": "AB1234567890", "size": 42}
            }
        });
        let assets = collect_asset_downloads(&index, &root);
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].url, format!("{RESOURCES_BASE_URL}/ab/ab1234567890"));
        assert_eq!(assets[0].dest, root.join("assets").join("objects").join("ab").join("ab1234567890"));
    }

    #[test]
    fn collect_libraries_includes_freetype_and_filters_arm64_natives_on_x64() {
        let root = PathBuf::from("C:/tmp/mc");
        let meta = json!({
            "libraries": [
                {
                    "name": "org.lwjgl:lwjgl-freetype:3.4.3",
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3.jar",
                            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3.jar",
                            "sha1": "d2b12961d44f92860fb1ab501f9c69b7a2975236",
                            "size": 468438
                        }
                    }
                },
                {
                    "name": "org.lwjgl:lwjgl-freetype:3.4.3:natives-windows",
                    "rules": [{"action": "allow", "os": {"name": "windows"}}],
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-windows.jar",
                            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-windows.jar",
                            "sha1": "0c01f319d5eeebaa143feb143cc746687c88075a",
                            "size": 1152710
                        }
                    }
                },
                {
                    "name": "org.lwjgl:lwjgl-freetype:3.4.3:natives-windows-arm64",
                    "rules": [{"action": "allow", "os": {"name": "windows"}}],
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-windows-arm64.jar",
                            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-windows-arm64.jar",
                            "sha1": "c611e83aea59f960d621c79c78de06745bc95a9e",
                            "size": 1010096
                        }
                    }
                },
                {
                    "name": "org.lwjgl:lwjgl-freetype:3.4.3:natives-linux",
                    "rules": [{"action": "allow", "os": {"name": "linux"}}],
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-linux.jar",
                            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-linux.jar",
                            "sha1": "38f27c9a0fbe000bfb38b295c32944d699e246e9",
                            "size": 1385284
                        }
                    }
                }
            ]
        });
        let libs = collect_library_downloads(&meta, &root, "windows", "x64");
        assert_eq!(libs.len(), 2);
        assert!(libs.iter().any(|i| i.dest.ends_with("lwjgl-freetype-3.4.3.jar")));
        assert!(libs.iter().any(|i| i.dest.ends_with("lwjgl-freetype-3.4.3-natives-windows.jar")));
        assert!(!libs.iter().any(|i| i.dest.to_string_lossy().contains("arm64")));
    }

    #[test]
    fn sha1_file_verification_detects_mismatches() {
        let dir = std::env::temp_dir().join(format!("horizon_offline_sha1_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("sample.bin");
        fs::write(&file, b"horizon-offline").unwrap();
        let digest = sha1_hex(&file).unwrap();
        assert!(is_file_verified(&file, &digest, Some(15)));
        assert!(!is_file_verified(&file, "0000000000000000000000000000000000000000", Some(15)));
        assert!(!is_file_verified(&file, &digest, Some(16)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn library_rules_filter_macos_arm64_correctly() {
        assert!(library_allowed_for_os(
            &json!({"rules": [{"action": "allow", "os": {"name": "osx"}}]}),
            "osx",
            "arm64"
        ));
        assert!(!library_allowed_for_os(
            &json!({"rules": [{"action": "allow", "os": {"name": "windows"}}]}),
            "osx",
            "arm64"
        ));
        let meta = json!({
            "libraries": [
                {
                    "name": "org.lwjgl:lwjgl:3.4.3:natives-macos-arm64",
                    "rules": [{"action": "allow", "os": {"name": "osx"}}],
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-macos-arm64.jar",
                            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-macos-arm64.jar",
                            "sha1": "aaa"
                        }
                    }
                },
                {
                    "name": "org.lwjgl:lwjgl:3.4.3:natives-macos-x86_64",
                    "rules": [{"action": "allow", "os": {"name": "osx"}}],
                    "downloads": {
                        "artifact": {
                            "path": "org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-macos-x86_64.jar",
                            "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.4.3/lwjgl-3.4.3-natives-macos-x86_64.jar",
                            "sha1": "bbb"
                        }
                    }
                }
            ]
        });
        let root = PathBuf::from("mc_test_mac");
        let libs = collect_library_downloads(&meta, &root, "osx", "arm64");
        assert!(libs.iter().any(|i| i.dest.ends_with("lwjgl-3.4.3-natives-macos-arm64.jar")));
        assert!(!libs.iter().any(|i| i.dest.ends_with("lwjgl-3.4.3-natives-macos-x86_64.jar")));
    }
}
