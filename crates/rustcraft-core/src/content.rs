use crate::paths::{dir_stats, RustCraftPaths};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::path::Path;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldInfo {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub last_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentItem {
    pub name: String,
    pub file_name: String,
    pub path: String,
    pub enabled: bool,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub kind: String, // "resourcepack" | "mod"
}

pub fn list_worlds(paths: &RustCraftPaths) -> Vec<WorldInfo> {
    let saves = paths.saves_dir();
    let mut worlds = Vec::new();
    let Ok(entries) = fs::read_dir(&saves) else {
        return worlds;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            let (size_bytes, _) = dir_stats(&path);
            let last_modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .map(|t| {
                    let dt: DateTime<Local> = t.into();
                    dt.format("%Y-%m-%d %H:%M").to_string()
                })
                .unwrap_or_else(|_| "Unknown".to_string());

            worlds.push(WorldInfo {
                name,
                path: path.to_string_lossy().to_string(),
                size_bytes,
                last_modified,
            });
        }
    }

    worlds.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));
    worlds
}

pub fn delete_world(paths: &RustCraftPaths, name: &str) -> Result<(), String> {
    let safe = sanitize_name(name)?;
    let target = paths.saves_dir().join(&safe);
    if !target.exists() {
        return Err("World not found".to_string());
    }
    fs::remove_dir_all(target).map_err(|e| format!("Failed to delete world: {}", e))
}

pub fn backup_world(paths: &RustCraftPaths, name: &str) -> Result<String, String> {
    let safe = sanitize_name(name)?;
    let source = paths.saves_dir().join(&safe);
    if !source.exists() {
        return Err("World not found".to_string());
    }

    let backups_dir = paths.root.join("backups").join("worlds");
    fs::create_dir_all(&backups_dir).map_err(|e| e.to_string())?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let zip_path = backups_dir.join(format!("{}-{}.zip", safe, stamp));

    let file = File::create(&zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for entry in WalkDir::new(&source).into_iter().flatten() {
        let p = entry.path();
        let rel = p.strip_prefix(&source).map_err(|e| e.to_string())?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if p.is_dir() {
            zip.add_directory(rel_str, options).map_err(|e| e.to_string())?;
        } else {
            zip.start_file(rel_str, options).map_err(|e| e.to_string())?;
            let mut f = File::open(p).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
        }
    }

    zip.finish().map_err(|e| e.to_string())?;
    Ok(zip_path.to_string_lossy().to_string())
}

pub fn list_content(paths: &RustCraftPaths, kind: &str) -> Vec<ContentItem> {
    let dir = match kind {
        "resourcepack" => paths.resourcepacks_dir(),
        "mod" => paths.mods_dir(),
        _ => return Vec::new(),
    };

    let mut items = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return items;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        if file_name.starts_with('.') {
            continue;
        }
        let is_dir = path.is_dir();
        let enabled = !file_name.ends_with(".disabled");
        let display_name = file_name
            .trim_end_matches(".disabled")
            .trim_end_matches(".zip")
            .trim_end_matches(".hmod")
            .trim_end_matches(".wasm")
            .to_string();

        let size_bytes = if is_dir {
            dir_stats(&path).0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };

        items.push(ContentItem {
            name: display_name,
            file_name,
            path: path.to_string_lossy().to_string(),
            enabled,
            is_dir,
            size_bytes,
            kind: kind.to_string(),
        });
    }

    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    items
}

pub fn toggle_content(paths: &RustCraftPaths, kind: &str, file_name: &str) -> Result<bool, String> {
    let safe = sanitize_name(file_name)?;
    let dir = match kind {
        "resourcepack" => paths.resourcepacks_dir(),
        "mod" => paths.mods_dir(),
        _ => return Err("Unknown content kind".to_string()),
    };

    let current = dir.join(&safe);
    if !current.exists() {
        return Err("Item not found".to_string());
    }

    let (new_name, now_enabled) = if safe.ends_with(".disabled") {
        (safe.trim_end_matches(".disabled").to_string(), true)
    } else {
        (format!("{}.disabled", safe), false)
    };

    fs::rename(&current, dir.join(new_name)).map_err(|e| format!("Failed to toggle item: {}", e))?;
    if kind == "mod" {
        sync_horizon_mods_txt(&paths.game_dir(), &dir);
        sync_horizon_mods_txt(&paths.player_dir(), &dir);
    }
    Ok(now_enabled)
}

pub fn delete_content(paths: &RustCraftPaths, kind: &str, file_name: &str) -> Result<(), String> {
    let safe = sanitize_name(file_name)?;
    let dir = match kind {
        "resourcepack" => paths.resourcepacks_dir(),
        "mod" => paths.mods_dir(),
        _ => return Err("Unknown content kind".to_string()),
    };

    let target = dir.join(&safe);
    if !target.exists() {
        return Err("Item not found".to_string());
    }
    let res = if target.is_dir() {
        fs::remove_dir_all(target).map_err(|e| e.to_string())
    } else {
        fs::remove_file(target).map_err(|e| e.to_string())
    };
    if res.is_ok() && kind == "mod" {
        sync_horizon_mods_txt(&paths.game_dir(), &dir);
        sync_horizon_mods_txt(&paths.player_dir(), &dir);
    }
    res
}

pub fn import_content_file(
    paths: &RustCraftPaths,
    kind: &str,
    source_path: &Path,
) -> Result<String, String> {
    let dir = match kind {
        "resourcepack" => paths.resourcepacks_dir(),
        "mod" => paths.mods_dir(),
        _ => return Err("Unknown content kind".to_string()),
    };
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let file_name = source_path
        .file_name()
        .ok_or_else(|| "Invalid file path".to_string())?
        .to_string_lossy()
        .to_string();

    let dest = dir.join(&file_name);
    fs::copy(source_path, &dest).map_err(|e| format!("Failed to import file: {}", e))?;
    if kind == "mod" {
        sync_horizon_mods_txt(&paths.game_dir(), &dir);
        sync_horizon_mods_txt(&paths.player_dir(), &dir);
    }
    Ok(file_name)
}

/// Extracts `id = "..."` from a `.hmod` zip's `horizon-mod.toml` (or folder's `horizon-mod.toml`).
fn extract_hmod_id(path: &Path) -> Option<String> {
    use std::io::Read;
    let parse_id = |text: &str| -> Option<String> {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("id") {
                let rest = rest.trim_start();
                if let Some(val) = rest.strip_prefix('=') {
                    let id = val.trim().trim_matches('"').trim_matches('\'').trim();
                    if !id.is_empty() {
                        return Some(id.to_string());
                    }
                }
            }
        }
        None
    };

    if path.is_dir() {
        let toml = fs::read_to_string(path.join("horizon-mod.toml")).ok()?;
        return parse_id(&toml);
    }
    let file = File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut entry = archive.by_name("horizon-mod.toml").ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    parse_id(&text)
}

/// Syncs `<base_dir>/horizon-mods.txt` so every enabled `.hmod` in `mods_dir` has `mod.<id>:true`
/// and every `.disabled` `.hmod` has `mod.<id>:false`, while preserving keybind/other lines.
pub fn sync_horizon_mods_txt(base_dir: &Path, mods_dir: &Path) {
    let txt_path = base_dir.join("horizon-mods.txt");
    let mut preserved: Vec<String> = Vec::new();
    if let Ok(existing) = fs::read_to_string(&txt_path) {
        for line in existing.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("mod.") {
                continue;
            }
            preserved.push(line.to_string());
        }
    }

    let mut mod_entries: Vec<(String, bool)> = Vec::new();
    if let Ok(entries) = fs::read_dir(mods_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') {
                continue;
            }
            let enabled = !fname.ends_with(".disabled");
            let clean = fname.trim_end_matches(".disabled");
            if !clean.ends_with(".hmod") && !p.is_dir() {
                continue;
            }
            let id = extract_hmod_id(&p).unwrap_or_else(|| {
                clean.trim_end_matches(".hmod").to_lowercase()
            });
            mod_entries.push((id, enabled));
        }
    }
    mod_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::new();
    for (id, enabled) in mod_entries {
        out.push(format!("mod.{}:{}", id, if enabled { "true" } else { "false" }));
    }
    out.extend(preserved);
    let _ = fs::write(&txt_path, out.join("\n") + if out.is_empty() { "" } else { "\n" });
}

fn sanitize_name(name: &str) -> Result<String, String> {
    if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("Invalid name".to_string());
    }
    Ok(name.to_string())
}
