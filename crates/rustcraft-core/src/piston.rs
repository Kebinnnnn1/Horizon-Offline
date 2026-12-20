use crate::paths::RustCraftPaths;
use crate::HORIZON_VERSION;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

pub const PISTON_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RESOURCES_BASE_URL: &str = "https://resources.download.minecraft.net";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PistonVersionInfo {
    pub id: String,
    pub release_type: String,
    pub release_time: String,
    pub version_url: String,
    pub downloaded: bool,
    pub has_sounds: bool,
}

#[derive(Debug, Deserialize)]
struct VersionManifest {
    versions: Vec<ManifestEntry>,
}

#[derive(Debug, Deserialize)]
struct ManifestEntry {
    id: String,
    #[serde(rename = "type")]
    release_type: String,
    url: String,
    #[serde(rename = "releaseTime")]
    release_time: String,
}

/// Queries Mojang's Piston Meta API and returns ONLY the `26.4` version entry supported by Horizon Engine.
pub fn fetch_piston_26_4_info(paths: &RustCraftPaths) -> Result<PistonVersionInfo, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;

    let manifest: VersionManifest = client
        .get(PISTON_MANIFEST_URL)
        .send()
        .map_err(|e| format!("Piston API request failed: {}", e))?
        .json()
        .map_err(|e| format!("Failed to parse Piston manifest: {}", e))?;

    let entry = manifest
        .versions
        .into_iter()
        .find(|v| v.id == HORIZON_VERSION)
        .ok_or_else(|| format!("Version {} not found in Piston manifest", HORIZON_VERSION))?;

    let mc_dir = paths.piston_mc_dir();
    let downloaded = mc_dir.join("versions").join("26.4").join("26.4.json").exists()
        && mc_dir.join("versions").join("26.4").join("26.4.jar").exists()
        && mc_dir.join("versions").join("26.4").join("server.jar").exists();
    let has_sounds = mc_dir.join("assets").join("objects").exists();

    Ok(PistonVersionInfo {
        id: entry.id,
        release_type: entry.release_type,
        release_time: entry.release_time,
        version_url: entry.url,
        downloaded,
        has_sounds,
    })
}

/// Reads `minecraft.manifest_sha1` from Horizon's `research-lock.json` (falling back to the 26.4 pinned hash)
/// and returns the exact Mojang Piston Meta URL that `horizon-prepare.exe` verifies.
pub fn pinned_26_4_manifest_url(paths: &RustCraftPaths) -> (String, String) {
    let fallback = "f28593f100192e4ff35c66734d29aad86fc7afd8".to_string();
    let lock_path = paths.engine_dir().join("research-lock.json");
    let sha1 = fs::read_to_string(&lock_path)
        .ok()
        .and_then(|txt| serde_json::from_str::<Value>(&txt).ok())
        .and_then(|v| v.pointer("/minecraft/manifest_sha1")?.as_str().map(String::from))
        .unwrap_or(fallback);
    let url = format!(
        "https://piston-meta.mojang.com/v1/packages/{}/{}.json",
        sha1, HORIZON_VERSION
    );
    (sha1, url)
}

/// Ensures the exact Horizon-pinned `26.4.json` manifest is written to both `piston/minecraft-26.4/versions/26.4/26.4.json`
/// and `engine/horizon-26.4/.local/minecraft/26.4/manifest.json` so `horizon-prepare` accepts it cleanly.
pub fn ensure_pinned_manifest(paths: &RustCraftPaths) -> Result<String, String> {
    let (_sha1, pinned_url) = pinned_26_4_manifest_url(paths);
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let text = client
        .get(&pinned_url)
        .send()
        .map_err(|e| format!("Failed to fetch pinned 26.4 manifest: {}", e))?
        .text()
        .map_err(|e| e.to_string())?;

    let ver_dir = paths.piston_mc_dir().join("versions").join(HORIZON_VERSION);
    let _ = fs::create_dir_all(&ver_dir);
    fs::write(ver_dir.join("26.4.json"), &text).map_err(|e| e.to_string())?;

    let local_mc = paths
        .engine_dir()
        .join(".local")
        .join("minecraft")
        .join(HORIZON_VERSION);
    let _ = fs::create_dir_all(&local_mc);
    let _ = fs::write(local_mc.join("manifest.json"), &text);

    Ok(text)
}

/// Downloads Minecraft `26.4` files from Mojang's Piston API into `<InstallRoot>/piston/minecraft-26.4/`
/// (version JSON, client JAR, server JAR, Windows libraries, and asset index + assets).
pub fn download_piston_26_4<F>(
    paths: &RustCraftPaths,
    include_all_assets: bool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(f32, String),
{
    let mc_dir = paths.piston_mc_dir();
    let ver_dir = mc_dir.join("versions").join(HORIZON_VERSION);
    let libs_dir = mc_dir.join("libraries");
    let assets_dir = mc_dir.join("assets");
    let indexes_dir = assets_dir.join("indexes");
    let objects_dir = assets_dir.join("objects");

    for d in [&ver_dir, &libs_dir, &indexes_dir, &objects_dir] {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }

    on_progress(0.02, "Fetching Horizon-pinned Minecraft 26.4 manifest from Piston API...".to_string());
    let ver_json_text = ensure_pinned_manifest(paths)?;
    let ver_json: Value = serde_json::from_str(&ver_json_text).map_err(|e| e.to_string())?;

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;

    // 2. Download client.jar -> versions/26.4/26.4.jar
    let client_url = ver_json["downloads"]["client"]["url"]
        .as_str()
        .ok_or("Missing client download URL in 26.4.json")?;
    let client_jar_path = ver_dir.join("26.4.jar");
    if !client_jar_path.exists() {
        download_file_progress(&client, client_url, &client_jar_path, |frac, mb, total| {
            on_progress(
                0.05 + frac * 0.25,
                format!("Downloading 26.4 client.jar ({:.1} / {:.1} MB)...", mb, total),
            );
        })?;
    }

    // 3. Download server.jar -> versions/26.4/server.jar
    let server_url = ver_json["downloads"]["server"]["url"]
        .as_str()
        .ok_or("Missing server download URL in 26.4.json")?;
    let server_jar_path = ver_dir.join("server.jar");
    if !server_jar_path.exists() {
        download_file_progress(&client, server_url, &server_jar_path, |frac, mb, total| {
            on_progress(
                0.30 + frac * 0.25,
                format!("Downloading 26.4 server.jar ({:.1} / {:.1} MB)...", mb, total),
            );
        })?;
    }

    // 4. Download Windows-applicable Maven libraries concurrently
    on_progress(0.56, "Collecting 26.4 libraries...".to_string());
    let mut lib_tasks: Vec<(String, PathBuf)> = Vec::new();
    if let Some(libs) = ver_json["libraries"].as_array() {
        for lib in libs {
            if !library_allowed_on_windows(lib) {
                continue;
            }
            if let Some(artifact) = lib.pointer("/downloads/artifact") {
                if let (Some(url), Some(rel)) =
                    (artifact["url"].as_str(), artifact["path"].as_str())
                {
                    let dest = libs_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                    if !dest.exists() {
                        lib_tasks.push((url.to_string(), dest));
                    }
                }
            }
        }
    }

    if !lib_tasks.is_empty() {
        let total = lib_tasks.len();
        on_progress(0.58, format!("Downloading {} libraries...", total));
        download_batch_parallel(lib_tasks, 8, |done| {
            let frac = 0.58 + (done as f32 / total as f32) * 0.20;
            on_progress(frac, format!("Downloading libraries ({}/{})...", done, total));
        })?;
    }

    // 5. Download asset index JSON
    let asset_id = ver_json["assetIndex"]["id"].as_str().unwrap_or("36");
    let asset_url = ver_json["assetIndex"]["url"]
        .as_str()
        .ok_or("Missing assetIndex URL in 26.4.json")?;
    on_progress(0.79, format!("Downloading asset index {}.json...", asset_id));
    let index_text = client
        .get(asset_url)
        .send()
        .map_err(|e| format!("Failed to download asset index: {}", e))?
        .text()
        .map_err(|e| e.to_string())?;
    fs::write(indexes_dir.join(format!("{}.json", asset_id)), &index_text)
        .map_err(|e| e.to_string())?;

    // 6. Download asset objects (either essential non-sound assets or full assets including sounds)
    if let Ok(index_json) = serde_json::from_str::<Value>(&index_text) {
        if let Some(objs) = index_json["objects"].as_object() {
            let mut asset_tasks: Vec<(String, PathBuf)> = Vec::new();
            for (name, meta) in objs {
                if !include_all_assets && name.starts_with("minecraft/sounds/") {
                    continue;
                }
                if let Some(hash) = meta["hash"].as_str() {
                    if hash.len() >= 2 {
                        let prefix = &hash[..2];
                        let dest = objects_dir.join(prefix).join(hash);
                        if !dest.exists() {
                            let url = format!("{}/{}/{}", RESOURCES_BASE_URL, prefix, hash);
                            asset_tasks.push((url, dest));
                        }
                    }
                }
            }

            if !asset_tasks.is_empty() {
                let total = asset_tasks.len();
                on_progress(0.81, format!("Downloading {} game assets...", total));
                download_batch_parallel(asset_tasks, 12, |done| {
                    if done % 15 == 0 || done == total {
                        let frac = 0.81 + (done as f32 / total as f32) * 0.18;
                        on_progress(frac, format!("Downloading assets ({}/{})...", done, total));
                    }
                })?;
            }
        }
    }

    on_progress(1.0, "Minecraft 26.4 Piston files ready!".to_string());
    Ok(mc_dir)
}

fn library_allowed_on_windows(lib: &Value) -> bool {
    let Some(rules) = lib["rules"].as_array() else {
        return true;
    };
    let mut allowed = false;
    for rule in rules {
        let action = rule["action"].as_str().unwrap_or("allow");
        let os_match = match rule.pointer("/os/name").and_then(|v| v.as_str()) {
            None => true,
            Some("windows") => true,
            Some(_) => false,
        };
        if os_match {
            allowed = action == "allow";
        }
    }
    allowed
}

fn download_file_progress<F>(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &PathBuf,
    mut on_prog: F,
) -> Result<(), String>
where
    F: FnMut(f32, f64, f64),
{
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut last_err = String::new();
    for attempt in 0..4u32 {
        if attempt > 0 {
            thread::sleep(std::time::Duration::from_millis(500 * (1 << attempt)));
        }
        let resp_res = client.get(url).send();
        let mut resp = match resp_res {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = format!("HTTP {} for {}", r.status(), url);
                continue;
            }
            Err(e) => {
                last_err = format!("Download failed ({}): {}", url, e);
                continue;
            }
        };

        let total = resp.content_length().unwrap_or(1) as f64;
        let tmp = dest.with_extension("tmp");
        let mut file = match File::create(&tmp) {
            Ok(f) => f,
            Err(e) => return Err(e.to_string()),
        };
        let mut buf = [0u8; 65536];
        let mut downloaded = 0u64;
        let mut last_step = 0u32;
        let mut read_failed = false;

        loop {
            match resp.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = file.write_all(&buf[..n]) {
                        last_err = e.to_string();
                        read_failed = true;
                        break;
                    }
                    downloaded += n as u64;
                    let step = ((downloaded as f64 / total) * 20.0) as u32;
                    if step > last_step {
                        last_step = step;
                        on_prog(
                            (downloaded as f64 / total) as f32,
                            downloaded as f64 / 1_048_576.0,
                            total / 1_048_576.0,
                        );
                    }
                }
                Err(e) => {
                    last_err = format!("Stream error ({}): {}", url, e);
                    read_failed = true;
                    break;
                }
            }
        }
        drop(file);
        if !read_failed {
            return fs::rename(&tmp, dest).map_err(|e| e.to_string());
        }
        let _ = fs::remove_file(&tmp);
    }

    Err(last_err)
}

fn download_batch_parallel<F>(
    tasks: Vec<(String, PathBuf)>,
    workers: usize,
    mut on_done: F,
) -> Result<(), String>
where
    F: FnMut(usize),
{
    let queue = Arc::new(Mutex::new(tasks));
    let completed = Arc::new(AtomicUsize::new(0));
    let first_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let total = queue.lock().unwrap().len();

    // Shared pooled HTTPS client with keep-alive and connect timeout (much friendlier to Wi-Fi/ISPs)
    let shared_client = Arc::new(
        reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .build()
            .map_err(|e| e.to_string())?,
    );

    let mut handles = Vec::new();
    for _ in 0..workers.min(6).min(total.max(1)) {
        let q = Arc::clone(&queue);
        let c = Arc::clone(&completed);
        let err_slot = Arc::clone(&first_err);
        let client = Arc::clone(&shared_client);
        handles.push(thread::spawn(move || {
            loop {
                let next = {
                    let mut guard = q.lock().unwrap();
                    guard.pop()
                };
                let Some((url, dest)) = next else { break };
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }

                let mut succeeded = false;
                let mut last_err = String::new();
                for attempt in 0..4u32 {
                    if attempt > 0 {
                        thread::sleep(std::time::Duration::from_millis(400 * (1 << attempt)));
                    }
                    match client.get(&url).send() {
                        Ok(resp) if resp.status().is_success() => match resp.bytes() {
                            Ok(bytes) => {
                                let tmp = dest.with_extension("tmp");
                                if fs::write(&tmp, &bytes).and_then(|_| fs::rename(&tmp, &dest)).is_ok() {
                                    succeeded = true;
                                    break;
                                } else {
                                    let _ = fs::remove_file(&tmp);
                                    last_err = format!("Failed to write {}", dest.display());
                                }
                            }
                            Err(e) => last_err = format!("Read failed ({}): {}", url, e),
                        },
                        Ok(resp) => last_err = format!("HTTP {} for {}", resp.status(), url),
                        Err(e) => last_err = format!("Failed {}: {}", url, e),
                    }
                }

                if !succeeded {
                    let mut eg = err_slot.lock().unwrap();
                    if eg.is_none() {
                        *eg = Some(last_err);
                    }
                }
                c.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }

    let mut last_reported = 0usize;
    loop {
        let done = completed.load(Ordering::Relaxed);
        if done > last_reported {
            last_reported = done;
            on_done(done);
        }
        if done >= total {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(120));
    }

    for h in handles {
        let _ = h.join();
    }

    if let Some(err) = first_err.lock().unwrap().take() {
        return Err(err);
    }
    Ok(())
}
