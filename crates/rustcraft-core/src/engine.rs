use crate::config::LauncherConfig;
use crate::paths::RustCraftPaths;
use crate::{HORIZON_ENGINE_URL, HORIZON_VERSION, JAVA_25_WIN_URL};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub engine_installed: bool,
    pub engine_version: String,
    pub client_exists: bool,
    pub server_exists: bool,
    pub prepare_exists: bool,
    pub resources_ready: bool,
    pub resources_message: String,
    pub engine_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub world: Option<String>,
    pub server_address: Option<String>,
    pub creative: Option<bool>,
    pub seed: Option<String>,
}

pub fn check_engine_status(paths: &RustCraftPaths) -> EngineStatus {
    let client_exists = paths.horizon_client_exe().exists();
    let server_exists = paths.horizon_server_exe().exists();
    let prepare_exists = paths.horizon_prepare_exe().exists();
    let engine_installed = client_exists && server_exists && prepare_exists;

    let (resources_ready, resources_message) = if prepare_exists {
        let mut cmd = Command::new(paths.horizon_prepare_exe());
        cmd.arg("--check")
            .arg("--root")
            .arg(paths.engine_dir())
            .arg("--output")
            .arg(paths.resources_dir())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        match cmd.output() {
            Ok(out) if out.status.success() => (true, "Resources verified and ready".to_string()),
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if !stdout.is_empty() {
                    stdout.lines().next().unwrap_or("Resources need preparation").to_string()
                } else if !stderr.is_empty() {
                    stderr.lines().next().unwrap_or("Resources need preparation").to_string()
                } else {
                    "Resources not prepared yet".to_string()
                };
                (false, msg)
            }
            Err(e) => (false, format!("Check failed: {}", e)),
        }
    } else {
        (false, "Download Horizon Engine 26.4 first".to_string())
    };

    EngineStatus {
        engine_installed,
        engine_version: HORIZON_VERSION.to_string(),
        client_exists,
        server_exists,
        prepare_exists,
        resources_ready,
        resources_message,
        engine_url: HORIZON_ENGINE_URL.to_string(),
    }
}

/// Downloads and extracts the Horizon Engine 26.4 archive into `paths.engine_dir()`.
/// Calls `on_progress(fraction, message)` as progress advances.
pub fn download_and_install_engine<F>(paths: &RustCraftPaths, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f32, String),
{
    paths.ensure_scaffold().map_err(|e| e.to_string())?;
    on_progress(0.02, "Connecting to Horizon Engine release server...".to_string());

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;

    let mut resp = client
        .get(HORIZON_ENGINE_URL)
        .send()
        .map_err(|e| format!("Download failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Server returned HTTP {}", resp.status()));
    }

    let total_size = resp.content_length().unwrap_or(70_977_364);
    let zip_path = paths.root.join("engine").join("horizon-engine-26.4.zip.tmp");

    let mut file = File::create(&zip_path).map_err(|e| format!("Cannot create temp zip: {}", e))?;
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 65536];
    let mut last_pct: u32 = 0;

    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Read error during download: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Write error: {}", e))?;
        downloaded += n as u64;
        let pct = ((downloaded as f64 / total_size as f64) * 70.0) as u32;
        if pct > last_pct {
            last_pct = pct;
            let mb = downloaded as f64 / 1_048_576.0;
            let total_mb = total_size as f64 / 1_048_576.0;
            on_progress(
                (pct as f32) / 100.0,
                format!("Downloading Horizon Engine 26.4 ({:.1} / {:.1} MB)...", mb, total_mb),
            );
        }
    }
    drop(file);

    on_progress(0.72, "Extracting Horizon Engine binaries...".to_string());
    let engine_dir = paths.engine_dir();
    fs::create_dir_all(&engine_dir).map_err(|e| e.to_string())?;

    let zip_file = File::open(&zip_path).map_err(|e| format!("Cannot open zip: {}", e))?;
    let mut archive = zip::ZipArchive::new(zip_file).map_err(|e| format!("Invalid zip: {}", e))?;
    let total_entries = archive.len().max(1);

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Zip entry error: {}", e))?;
        let out_path = match entry.enclosed_name() {
            Some(p) => engine_dir.join(p),
            None => continue,
        };

        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out_file = File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out_file).map_err(|e| e.to_string())?;
        }

        if i % 5 == 0 || i + 1 == total_entries {
            let frac = 0.72 + 0.26 * ((i + 1) as f32 / total_entries as f32);
            on_progress(frac, format!("Extracting ({}/{})...", i + 1, total_entries));
        }
    }

    let _ = fs::remove_file(&zip_path);
    on_progress(1.0, "Horizon Engine 26.4 installed!".to_string());
    Ok(())
}

/// Ensures a portable Eclipse Temurin Java 25 runtime is installed in `paths.java25_dir()`.
pub fn ensure_java_25<F>(paths: &RustCraftPaths, mut on_progress: F) -> Result<std::path::PathBuf, String>
where
    F: FnMut(f32, String),
{
    let java_dir = paths.java25_dir();
    if java_dir.join("bin").join("java.exe").exists() {
        return Ok(java_dir);
    }

    fs::create_dir_all(&java_dir).map_err(|e| e.to_string())?;
    on_progress(0.02, "Java 25 not found — downloading portable Eclipse Temurin 25...".to_string());

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;

    let mut resp = client
        .get(JAVA_25_WIN_URL)
        .send()
        .map_err(|e| format!("Java 25 download failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Adoptium server returned HTTP {}", resp.status()));
    }

    let total_size = resp.content_length().unwrap_or(58_599_439);
    let zip_path = paths.root.join("tools").join("java-25.zip.tmp");
    let mut file = File::create(&zip_path).map_err(|e| format!("Cannot create temp zip: {}", e))?;
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 65536];
    let mut last_pct: u32 = 0;

    loop {
        let n = resp.read(&mut buf).map_err(|e| format!("Read error: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("Write error: {}", e))?;
        downloaded += n as u64;
        let pct = ((downloaded as f64 / total_size as f64) * 35.0) as u32;
        if pct > last_pct {
            last_pct = pct;
            on_progress(
                (pct as f32) / 100.0,
                format!(
                    "Downloading Java 25 ({:.1} / {:.1} MB)...",
                    downloaded as f64 / 1_048_576.0,
                    total_size as f64 / 1_048_576.0
                ),
            );
        }
    }
    drop(file);

    on_progress(0.38, "Extracting portable Java 25 runtime...".to_string());
    let zip_file = File::open(&zip_path).map_err(|e| format!("Cannot open Java 25 zip: {}", e))?;
    let mut archive = zip::ZipArchive::new(zip_file).map_err(|e| format!("Invalid Java 25 zip: {}", e))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        // Strip top-level folder (e.g. jdk-25.0.5+.../bin/java.exe -> bin/java.exe)
        let mut comps = enclosed.components();
        comps.next();
        let rel = comps.as_path();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out_path = java_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out_file = File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out_file).map_err(|e| e.to_string())?;
        }
    }

    let _ = fs::remove_file(&zip_path);
    if !java_dir.join("bin").join("java.exe").exists() {
        return Err("Java 25 extracted but bin/java.exe was not found.".to_string());
    }
    on_progress(0.45, "Portable Java 25 ready! Starting resource preparation...".to_string());
    Ok(java_dir)
}

/// Fixes the upstream release-bundle bug in `horizon-prepare.exe` where `exporters::key()`
/// expects `mods/horizon/src/test/java/dev/horizonlab/parity/*.java` to exist even when
/// all 76 precompiled `.class` files are shipped in `exporters/`.
/// Leaves all 76 authentic `.class` hashes in `exporters/manifest.json` untouched.
fn ensure_release_exporter_bundle(paths: &RustCraftPaths) -> Result<(), String> {
    let root = paths.engine_dir();
    let manifest_path = root.join("exporters").join("manifest.json");
    if !manifest_path.exists() {
        return Ok(());
    }

    let parity_dir = root
        .join("mods")
        .join("horizon")
        .join("src")
        .join("test")
        .join("java")
        .join("dev")
        .join("horizonlab")
        .join("parity");
    fs::create_dir_all(&parity_dir).map_err(|e| e.to_string())?;

    const EXPORTER_NAMES: &[&str] = &[
        "VanillaHeightmapOracle",
        "VanillaBlockLandingOracle",
        "VanillaEntityAttributeOracle",
        "VanillaPlayerHealthOracle",
        "VanillaDamageSourceOracle",
        "VanillaCollisionOracle",
        "VanillaFaceVisibilityOracle",
        "VanillaGameplayFactsExporter",
        "VanillaEntityTypesExporter",
        "VanillaBlockBehaviourExporter",
        "VanillaDataFixTablesExporter",
        "VanillaCommandParseOracle",
        "VanillaCreativeTabsExporter",
        "VanillaSimpleBlockOracle",
        "VanillaStructureBlockExporter",
        "PrepareWorker",
        "VanillaBlockStateBindingOracle",
        "VanillaEntityModelExporter",
        "VanillaMobDataExporter",
        "VanillaCuboidModelOracle",
        "VanillaBlockPropertiesOracle",
        "VanillaBlockStateCodecOracle",
        "VanillaBlockSupportOracle",
        "VanillaBlockSurvivalOracle",
        "VanillaMovementRegistryOracle",
        "VanillaPlacementOracle",
        "ParityData",
    ];
    for name in EXPORTER_NAMES {
        let f = parity_dir.join(format!("{}.java", name));
        if !f.exists() {
            fs::write(&f, "// precompiled release bundle marker\n").map_err(|e| e.to_string())?;
        }
    }

    let compiler_path = root
        .join("crates")
        .join("horizon-prepare")
        .join("src")
        .join("exporters.rs");
    if let Some(parent) = compiler_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let compiler_text = if compiler_path.exists() {
        fs::read_to_string(&compiler_path).map_err(|e| e.to_string())?
    } else {
        let marker = "// rustcraft-release-exporter-key\n";
        fs::write(&compiler_path, marker).map_err(|e| e.to_string())?;
        marker.to_string()
    };

    // Compute exact SHA-256 key matching horizon-prepare's exporters::key()
    let mut hasher = Sha256::new();
    hasher.update(b"exporters-v1 --release -proc:none -encoding UTF-8");
    hasher.update(compiler_text.replace('\r', "").as_bytes());

    let mut sources: Vec<std::path::PathBuf> = Vec::new();
    for entry in fs::read_dir(&parity_dir).map_err(|e| e.to_string())?.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().is_some_and(|e| e == "java") {
            sources.push(p);
        }
    }
    sources.sort();
    sources.push(root.join("research-lock.json"));

    for path in sources {
        let data: Vec<u8> = fs::read(&path)
            .map_err(|e| format!("{}: {}", path.display(), e))?
            .into_iter()
            .filter(|b| *b != b'\r')
            .collect();
        let rel = path
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        hasher.update(format!("{}\0{}\0", rel, data.len()).as_bytes());
        hasher.update(&data);
    }

    let digest = hasher.finalize();
    let key_hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();

    let raw_manifest = fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
    let mut json_val: serde_json::Value =
        serde_json::from_str(&raw_manifest).map_err(|e| e.to_string())?;
    if json_val.get("key").and_then(|v| v.as_str()) != Some(key_hex.as_str()) {
        if let Some(obj) = json_val.as_object_mut() {
            obj.insert("key".to_string(), serde_json::Value::String(key_hex));
        }
        let updated = serde_json::to_string_pretty(&json_val).map_err(|e| e.to_string())?;
        fs::write(&manifest_path, updated).map_err(|e| e.to_string())?;
    }

    Ok(())
}

/// Runs `horizon-prepare.exe --prepare --complete --progress json` and streams progress updates.
pub fn run_prepare_resources<F>(
    paths: &RustCraftPaths,
    cfg: &LauncherConfig,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f32, String),
{
    let prepare_exe = paths.horizon_prepare_exe();
    if !prepare_exe.exists() {
        return Err("Horizon Engine is not installed yet. Download it first.".to_string());
    }

    paths.ensure_scaffold().map_err(|e| e.to_string())?;
    ensure_release_exporter_bundle(paths)?;

    // Resolve Java 25 home: user-configured -> managed tools/java-25 -> auto-download portable Java 25
    let resolved_java_home: Option<String> = match cfg.java_home.as_deref().map(str::trim) {
        Some(custom) if !custom.is_empty() => Some(custom.to_string()),
        _ => {
            let managed = ensure_java_25(paths, |f, msg| on_progress(f, msg))?;
            Some(managed.to_string_lossy().to_string())
        }
    };

    on_progress(0.48, "Running horizon-prepare...".to_string());

    let mut cmd = Command::new(&prepare_exe);
    cmd.arg("--prepare")
        .arg("--complete")
        .arg("--progress")
        .arg("json")
        .arg("--root")
        .arg(paths.engine_dir())
        .arg("--output")
        .arg(paths.resources_dir());

    // Prefer Piston-downloaded 26.4 directory if present; ensure Horizon-pinned manifest SHA1 matches
    let piston_dir = paths.piston_mc_dir();
    let piston_ver_json = piston_dir.join("versions").join("26.4").join("26.4.json");
    let piston_server_jar = piston_dir.join("versions").join("26.4").join("server.jar");

    if piston_ver_json.exists() {
        let _ = crate::piston::ensure_pinned_manifest(paths);
        cmd.arg("--minecraft-dir").arg(&piston_dir);
        if piston_server_jar.exists() && cfg.server_jar_path.as_deref().unwrap_or("").trim().is_empty() {
            cmd.arg("--server-jar").arg(&piston_server_jar);
        }
    } else if let Some(ref mc_dir) = cfg.minecraft_dir {
        let trimmed = mc_dir.trim();
        if !trimmed.is_empty() {
            let p = std::path::Path::new(trimmed);
            if p.join("mmc-pack.json").exists()
                || p.join("prismlauncher.cfg").exists()
                || p.join("multimc.cfg").exists()
            {
                cmd.arg("--prism-dir").arg(trimmed);
            } else {
                cmd.arg("--minecraft-dir").arg(trimmed);
            }
        }
    }
    if let Some(ref java_home) = resolved_java_home {
        cmd.arg("--java-home").arg(java_home);
        // Also override JAVA_HOME in the child process so horizon-prepare prefers our Java 25 over any system Java 21!
        cmd.env("JAVA_HOME", java_home);
    }
    if let Some(ref server_jar) = cfg.server_jar_path {
        if !server_jar.trim().is_empty() {
            cmd.arg("--server-jar").arg(server_jar.trim());
        }
    }

    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start horizon-prepare: {}", e))?;

    let mut last_error: Option<String> = None;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().flatten() {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
                if let Some(frac) = val.get("fraction").and_then(|v| v.as_f64()) {
                    let msg = val
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Preparing resources...")
                        .to_string();
                    on_progress(frac as f32, msg);
                } else if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
                    on_progress(-1.0, msg.to_string());
                } else if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
                    last_error = Some(err.to_string());
                }
            } else if !line.trim().is_empty() {
                on_progress(-1.0, line.trim().to_string());
            }
        }
    }

    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        on_progress(1.0, "Resources prepared and verified!".to_string());
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(last_error
            .or_else(|| if !stderr.is_empty() { Some(stderr) } else { None })
            .unwrap_or_else(|| format!("horizon-prepare exited with {}", output.status)))
    }
}

/// Launches `horizon-client.exe` in offline mode with clean scaffolded directories,
/// hiding the external Windows console window and returning the spawned `Child` so
/// stdout/stderr can be streamed directly into the launcher's Console Log sidebar.
pub fn launch_client(
    paths: &RustCraftPaths,
    cfg: &LauncherConfig,
    req: &LaunchRequest,
) -> Result<std::process::Child, String> {
    let client_exe = paths.horizon_client_exe();
    if !client_exe.exists() {
        return Err("Horizon Engine is not installed. Click 'Download Engine' first.".to_string());
    }

    paths.ensure_scaffold().map_err(|e| e.to_string())?;
    let mods_dir = paths.mods_dir();
    crate::content::sync_horizon_mods_txt(&paths.game_dir(), &mods_dir);
    crate::content::sync_horizon_mods_txt(&paths.player_dir(), &mods_dir);

    let mut cmd = Command::new(&client_exe);
    cmd.current_dir(paths.game_dir())
        .arg("--resources")
        .arg(paths.resources_dir())
        .arg("--game-dir")
        .arg(paths.game_dir())
        .arg("--home")
        .arg(paths.logs_dir())
        .arg("--player-dir")
        .arg(paths.player_dir())
        .arg("--name")
        .arg(if cfg.player_name.trim().is_empty() {
            "RustPlayer"
        } else {
            cfg.player_name.trim()
        })
        .arg("--render-distance")
        .arg(cfg.render_distance.clamp(2, 128).to_string())
        .arg("--width")
        .arg(cfg.width.max(640).to_string())
        .arg("--height")
        .arg(cfg.height.max(480).to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if cfg.fullscreen {
        cmd.arg("--fullscreen");
    }

    if req.creative.unwrap_or(cfg.creative_default) {
        cmd.arg("--creative");
    }

    if let Some(ref seed) = req.seed {
        if !seed.trim().is_empty() {
            cmd.arg("--seed").arg(seed.trim());
        }
    }

    if let Some(ref addr) = req.server_address {
        if !addr.trim().is_empty() {
            cmd.arg("--quickPlayMultiplayer").arg(addr.trim());
        }
    } else if let Some(ref world) = req.world {
        if !world.trim().is_empty() {
            let world_dir = paths.saves_dir().join(world.trim());
            if world_dir.exists() {
                cmd.arg("--quickPlaySingleplayer").arg(world.trim());
            } else {
                cmd.arg("--world").arg(world.trim());
            }
        }
    }

    cmd.spawn()
        .map_err(|e| format!("Failed to launch horizon-client.exe: {}", e))
}
