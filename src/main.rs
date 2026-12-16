#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backdrop;
mod horizon;
mod i18n;
mod lan_sync;
mod mod_catalog;
mod mojang;
mod theme;
mod ui_kit;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use backdrop::{BackdropSpec, BackdropState};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, TextureHandle, Vec2, ViewportCommand,
};
use i18n::tr;
use theme::{Appearance, ThemeTokens, UiStyle};
use horizon::{
    DataPackInfo, EngineCatalogItem, EngineSource, HorizonBuild, LaunchOptions, LauncherSettings,
    ModInfo, ModRuntimeSettings, PINNED_MC_VERSION, ResourcePackInfo, ShaderPackInfo, SkinEntry,
    WorldSaveInfo, apply_performance_preset, builtin_engine_catalog, check_lan_firewall_ready,
    closest_existing_dir, compare_versions, configure_lan_firewall, decode_valid_skin_png,
    default_engine_dir, default_java_runtime_dir, default_resources_dir, default_skins_dir,
    delete_all_engines, delete_data_pack, delete_engine_build, delete_mod, detect_java_home,
    detect_lan_ipv4, discover_horizon_builds, discover_mod_config_files, download_horizon_engine,
    exe_dir, extract_hmod_icon_png, fetch_online_engine_releases, format_size_short,
    has_prepared_resources, import_data_pack, import_resource_pack, import_shader_pack,
    import_skin_png, install_horizon_engine_zip, is_managed_resources_dir, launch_horizon_client,
    load_settings, materialize_mod_content_junctions, move_resource_pack, open_folder_in_explorer,
    read_latest_crash_summary, read_mod_runtime_settings, read_research_lock_pin, redact_endpoints,
    remove_mod_keybind, run_horizon_prepare, save_settings, scan_data_packs,
    scan_installed_mc_versions, scan_installed_mods, scan_resource_packs, scan_saved_skins,
    scan_shader_packs, scan_worlds, set_all_mods_enabled, set_data_pack_enabled, set_mod_enabled,
    set_mod_keybind, set_picked_shader_pack, set_resource_pack_enabled, set_wasm_memory_cap,
};
use lan_sync::{
    DiscoveredHost, LAN_SYNC_PORT, LanModHost, LanModManifest, ModSyncDiff, apply_mod_sync,
    compute_enabled_hmod_manifest, compute_sync_diff, fetch_host_manifest, register_lan_skin,
    spawn_lan_discovery_listener, upload_skin_to_lan_host,
};
use mod_catalog::{
    CatalogCompatibility, CatalogIndex, CatalogKind, CatalogProject, CatalogVersion,
    decode_png_rgba, fetch_catalog_index, fetch_or_load_icon_rgba, format_downloads,
    install_catalog_project, load_cached_catalog,
};
use mojang::{
    DEFAULT_JAVA_COMPONENT, DownloadOptions, VersionManifest, download_java_runtime,
    download_minecraft_version, fetch_manifest,
};
#[cfg(not(target_os = "macos"))]
use ui_kit::{WinCtrl, handle_frameless_resize, window_ctrl_btn};
use ui_kit::{
    ACCENT, AMBER, ButtonTone, CANVAS, CTA_PILL_SIZE, GREEN, HAIRLINE, RED, ROW_CHIP_SIZE,
    RailIcon, SplitRow, SpringBank, TEXT_SECONDARY, TEXT_TERTIARY, ToastState, apply_theme_visuals,
    blend_over, build_skin_head_texture, build_skin_preview_texture, collapsible_section_header,
    compact_path, configure_theme_and_fonts, full_grouped_card, full_hero_card, full_surface_card,
    glass_big_icon_button, hairline_divider, horizon_window_icon, icon_refresh_button, ios_button,
    ios_progress_bar, ios_segmented, ios_toggle, left_label, load_horizon_logo_texture,
    page_header, paint_mod_icon, paint_sidebar_item, paint_spinner, pill_badge, quick_stat_tile,
    responsive_container, scroll_content, section_caption, show_floating_toast, split_row,
    status_dot, with_alpha,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play = 0,
    Versions = 1,
    Skins = 2,
    Packs = 3,
    Mods = 4,
    Settings = 5,
}

impl Tab {
    const TOP_RAIL: [(Tab, RailIcon, &'static str, &'static str); 5] = [
        (Tab::Play, RailIcon::Play, "Play", "Play Horizon (Ctrl+1)"),
        (Tab::Versions, RailIcon::Versions, "Versions", "Minecraft Versions (Ctrl+2)"),
        (Tab::Skins, RailIcon::Skins, "Skins", "Custom Skin (Ctrl+3)"),
        (Tab::Packs, RailIcon::Packs, "Packs", "Shaders, Resource Packs & Data Packs (Ctrl+4)"),
        (Tab::Mods, RailIcon::Mods, "Mods", "Mods & LAN Sync (Ctrl+5)"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PackSubTab {
    Shaders,
    ResourcePacks,
    DataPacks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilterMode {
    All,
    Enabled,
    Disabled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModsSubTab {
    Installed,
    Browse,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogKindFilter {
    All,
    Mods,
    Native,
    Shaders,
    ResourcePacks,
    DataPacks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogSort {
    Downloads,
    Name,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SkinModel {
    Classic,
    Slim,
}

#[derive(Clone, Debug)]
struct PendingLanSync {
    host_ip: String,
    manifest: LanModManifest,
    diff: ModSyncDiff,
}

struct SharedWorker {
    busy: bool,
    status: String,
    progress: f32,
    logs: Vec<String>,
    manifest: Option<Arc<VersionManifest>>,
    online_engines: Option<Vec<EngineCatalogItem>>,
    online_engines_error: Option<String>,
    needs_refresh: bool,
    last_prepared_dir: Option<PathBuf>,
    last_java_home: Option<PathBuf>,
    /// Engine folder installed by the last engine download/import (auto-selected on refresh).
    last_installed_engine: Option<PathBuf>,
    lan_firewall_ok: bool,
    lan_ip: Option<String>,
    pending_lan_sync: Option<PendingLanSync>,
    lan_sync_notice: Option<(String, bool)>,
    lan_probing: bool,
    catalog_index: Option<Arc<CatalogIndex>>,
    catalog_loading: bool,
    catalog_online: bool,
    catalog_error: Option<String>,
    catalog_installing: Option<String>,
    catalog_notice: Option<(String, bool)>,
    catalog_needs_refresh: bool,
}

/// Cached disk/environment probes refreshed only on startup, settings save, or worker completion —
/// eliminates hundreds of per-frame filesystem `stat()` and SHA-256 calls during UI rendering.
#[derive(Default)]
struct EnvCache {
    java_home: Option<PathBuf>,
    res_dir: Option<PathBuf>,
    installed_versions: HashSet<String>,
    local_mod_fingerprint: String,
}

impl Default for SharedWorker {
    fn default() -> Self {
        Self {
            busy: false,
            status: "Ready offline".to_owned(),
            progress: 0.0,
            logs: Vec::new(),
            manifest: None,
            online_engines: None,
            online_engines_error: None,
            needs_refresh: false,
            last_prepared_dir: None,
            last_java_home: None,
            last_installed_engine: None,
            lan_firewall_ok: false,
            lan_ip: None,
            pending_lan_sync: None,
            lan_sync_notice: None,
            lan_probing: false,
            catalog_index: None,
            catalog_loading: false,
            catalog_online: false,
            catalog_error: None,
            catalog_installing: None,
            catalog_notice: None,
            catalog_needs_refresh: false,
        }
    }
}

struct HorizonOfflineApp {
    tab: Tab,
    pack_subtab: PackSubTab,
    settings: LauncherSettings,
    builds: Vec<HorizonBuild>,
    selected_build: usize,
    mods: Vec<ModInfo>,
    mod_runtime_settings: ModRuntimeSettings,
    mod_settings_open_id: Option<String>,
    mod_show_global_settings: bool,
    mod_wasm_cap_input: String,
    mod_new_key_name: String,
    mod_new_key_code: String,
    catalog_show_incompatible: bool,
    game_launching_until: Option<std::time::Instant>,
    shaders: Vec<ShaderPackInfo>,
    resource_packs: Vec<ResourcePackInfo>,
    worlds: Vec<WorldSaveInfo>,
    selected_world: String,
    data_packs: Vec<DataPackInfo>,
    mods_subtab: ModsSubTab,
    mods_search: String,
    mods_filter: FilterMode,
    show_lan_sync: bool,
    catalog_kind: CatalogKindFilter,
    catalog_sort: CatalogSort,
    catalog_search: String,
    catalog_fetched_once: bool,
    mod_icons: HashMap<String, Option<TextureHandle>>,
    mod_icon_requested: HashSet<String>,
    icon_req_tx: mpsc::Sender<(String, String, PathBuf)>,
    ready_icons: Arc<Mutex<Vec<(String, Option<(u32, u32, Vec<u8>)>)>>>,
    packs_search: String,
    packs_filter: FilterMode,
    skins: Vec<SkinEntry>,
    skin_preview: Option<TextureHandle>,
    skin_head: Option<TextureHandle>,
    skin_preview_key: (String, bool),
    skin_notice: Option<(String, bool)>,
    toast: Option<ToastState>,
    show_setup_details: Option<bool>,
    lan_host: Option<LanModHost>,
    lan_hosting_flag: Arc<AtomicBool>,
    discovered_lan_hosts: Arc<Mutex<Vec<DiscoveredHost>>>,
    lan_host_ip_input: String,
    dismissed_lan_hosts: HashSet<(String, String)>,
    auto_probed_lan_hosts: HashSet<(String, String)>,
    confirm_delete_engines: bool,
    show_advanced_engines: bool,
    settings_notice: Option<(String, bool)>,
    show_logs: bool,
    env_cache: EnvCache,
    shared: Arc<Mutex<SharedWorker>>,
    cancel: Arc<AtomicBool>,
    springs: SpringBank,
    backdrop: BackdropState,
    last_theme_key: (Appearance, UiStyle, bool),
    logo: Option<TextureHandle>,
}

impl HorizonOfflineApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_theme_and_fonts(&cc.egui_ctx);
        let logo = load_horizon_logo_texture(&cc.egui_ctx);
        let mut settings = load_settings();
        // Migration: older builds pinned the per-version prepared folder as a global override,
        // which made every engine reuse 26.3 data. Managed folders are now resolved per version.
        if is_managed_resources_dir(std::path::Path::new(settings.resources_dir.trim())) {
            settings.resources_dir.clear();
            let _ = save_settings(&settings);
        }
        let game_dir = PathBuf::from(&settings.game_dir);
        let builds = discover_horizon_builds(&settings.horizon_dir, &exe_dir());
        let mods = scan_installed_mods(&game_dir);
        let mod_runtime_settings = read_mod_runtime_settings(&game_dir);
        let mod_wasm_cap_input = mod_runtime_settings
            .wasm_memory_cap_mib
            .map(|v| v.to_string())
            .unwrap_or_default();
        let shaders = scan_shader_packs(&game_dir);
        let resource_packs = scan_resource_packs(&game_dir);
        let worlds = scan_worlds(&game_dir);
        let selected_world = worlds.first().map(|w| w.folder.clone()).unwrap_or_default();
        let data_packs = worlds
            .first()
            .map(|w| scan_data_packs(&w.path))
            .unwrap_or_default();
        let skins = scan_saved_skins();

        let lan_hosting_flag = Arc::new(AtomicBool::new(false));
        let discovered_lan_hosts = Arc::new(Mutex::new(Vec::new()));
        let local_ip = detect_lan_ipv4();
        let repaint_ctx = cc.egui_ctx.clone();
        spawn_lan_discovery_listener(
            Arc::clone(&discovered_lan_hosts),
            Arc::clone(&lan_hosting_flag),
            local_ip,
            move || repaint_ctx.request_repaint(),
        );

        let (icon_req_tx, icon_req_rx) = mpsc::channel::<(String, String, PathBuf)>();
        let ready_icons: Arc<Mutex<Vec<(String, Option<(u32, u32, Vec<u8>)>)>>> =
            Arc::new(Mutex::new(Vec::new()));
        {
            let rx = Arc::new(Mutex::new(icon_req_rx));
            for _ in 0..3 {
                let rx_c = Arc::clone(&rx);
                let out_c = Arc::clone(&ready_icons);
                let repaint = cc.egui_ctx.clone();
                thread::spawn(move || {
                    loop {
                        let job = rx_c.lock().ok().and_then(|r| r.recv().ok());
                        let Some((id, url, gdir)) = job else { break };
                        let decoded = fetch_or_load_icon_rgba(&gdir, &id, &url);
                        if let Ok(mut q) = out_c.lock() {
                            q.push((id, decoded));
                        }
                        repaint.request_repaint();
                    }
                });
            }
        }

        let init_theme_key = (Appearance::Dark, settings.ui_style, settings.reduced_motion);
        let init_tokens = ThemeTokens::resolve(Appearance::Dark, init_theme_key.1, init_theme_key.2);
        theme::set_active(init_tokens);
        apply_theme_visuals(&cc.egui_ctx, init_tokens);

        let mut app = Self {
            tab: Tab::Play,
            pack_subtab: PackSubTab::Shaders,
            settings,
            builds,
            selected_build: 0,
            mods,
            mod_runtime_settings,
            mod_settings_open_id: None,
            mod_show_global_settings: false,
            mod_wasm_cap_input,
            mod_new_key_name: String::new(),
            mod_new_key_code: "key.keyboard.z".to_owned(),
            catalog_show_incompatible: false,
            game_launching_until: None,
            shaders,
            resource_packs,
            worlds,
            selected_world,
            data_packs,
            mods_subtab: ModsSubTab::Installed,
            mods_search: String::new(),
            mods_filter: FilterMode::All,
            show_lan_sync: false,
            catalog_kind: CatalogKindFilter::Mods,
            catalog_sort: CatalogSort::Downloads,
            catalog_search: String::new(),
            catalog_fetched_once: false,
            mod_icons: HashMap::new(),
            mod_icon_requested: HashSet::new(),
            icon_req_tx,
            ready_icons,
            packs_search: String::new(),
            packs_filter: FilterMode::All,
            skins,
            skin_preview: None,
            skin_head: None,
            skin_preview_key: (String::new(), false),
            skin_notice: None,
            toast: None,
            show_setup_details: None,
            lan_host: None,
            lan_hosting_flag,
            discovered_lan_hosts,
            lan_host_ip_input: String::new(),
            dismissed_lan_hosts: HashSet::new(),
            auto_probed_lan_hosts: HashSet::new(),
            confirm_delete_engines: false,
            show_advanced_engines: false,
            settings_notice: None,
            show_logs: false,
            env_cache: EnvCache::default(),
            shared: Arc::new(Mutex::new(SharedWorker::default())),
            cancel: Arc::new(AtomicBool::new(false)),
            springs: SpringBank::default(),
            backdrop: BackdropState::default(),
            last_theme_key: init_theme_key,
            logo,
        };
        app.restore_selected_build();
        if let Some(cached) = load_cached_catalog(&PathBuf::from(&app.settings.game_dir))
            && let Ok(mut g) = app.shared.lock()
        {
            g.catalog_index = Some(Arc::new(cached));
        }
        app.refresh_env_cache();
        app.sync_skin_preview(&cc.egui_ctx);
        app.spawn_manifest_fetch(cc.egui_ctx.clone(), true);
        app.spawn_engine_catalog_fetch(cc.egui_ctx.clone());
        app.spawn_lan_probe(cc.egui_ctx.clone());
        app
    }

    fn switch_tab(&mut self, next: Tab) {
        if self.tab != next {
            self.tab = next;
            self.springs.reset(Id::new("tab_enter_t"), 0.0);
        }
    }

    fn notify(&mut self, msg: impl Into<String>, accent: Color32) {
        self.toast = Some(ToastState::new(msg, accent));
        self.springs.reset(Id::new("floating_toast_t"), 0.0);
    }

    fn sync_skin_preview(&mut self, ctx: &egui::Context) {
        let key = (self.settings.skin_path.clone(), self.settings.skin_slim);
        if self.skin_preview_key == key && (self.skin_preview.is_some() || key.0.is_empty()) {
            return;
        }
        self.skin_preview_key = key.clone();
        if key.0.trim().is_empty() {
            self.skin_preview = None;
            self.skin_head = None;
            return;
        }
        if let Ok(bytes) = std::fs::read(&key.0)
            && let Ok((w, h, rgba)) = decode_valid_skin_png(&bytes)
        {
            self.skin_preview = Some(build_skin_preview_texture(ctx, &rgba, w, h, key.1));
            self.skin_head = Some(build_skin_head_texture(ctx, &rgba, w, h));
        } else {
            self.skin_preview = None;
            self.skin_head = None;
        }
    }

    fn push_log(shared: &Arc<Mutex<SharedWorker>>, line: impl Into<String>) {
        let clean = redact_endpoints(&line.into());
        if let Ok(mut g) = shared.lock() {
            g.logs.push(clean);
            if g.logs.len() > 600 {
                let drop_n = g.logs.len() - 600;
                g.logs.drain(0..drop_n);
            }
        }
    }

    fn set_status(shared: &Arc<Mutex<SharedWorker>>, status: impl Into<String>, progress: Option<f32>) {
        let clean = redact_endpoints(&status.into());
        if let Ok(mut g) = shared.lock() {
            g.status = clean;
            if let Some(p) = progress {
                g.progress = p.clamp(0.0, 1.0);
            }
        }
    }

    fn spawn_lan_probe(&self, ctx: egui::Context) {
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            let ip = detect_lan_ipv4();
            let fw_ok = check_lan_firewall_ready();
            if let Ok(mut g) = shared.lock() {
                g.lan_ip = ip;
                g.lan_firewall_ok = fw_ok;
            }
            ctx.request_repaint();
        });
    }

    fn spawn_allow_lan_firewall(&mut self, ctx: egui::Context) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        self.show_logs = true;
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.25;
            g.status = "Configuring LAN firewall...".to_owned();
        }
        let shared = Arc::clone(&self.shared);
        let app_dir = exe_dir();
        let extra_exe = self.current_build().map(|b| b.client_exe.clone());

        thread::spawn(move || {
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };
            let res = configure_lan_firewall(&app_dir, extra_exe.as_deref(), &on_log);
            let fw_ok = check_lan_firewall_ready();
            let ip = detect_lan_ipv4();
            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.lan_firewall_ok = fw_ok;
                g.lan_ip = ip;
                match res {
                    Ok(()) => {
                        g.status = "LAN firewall allowed".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) => {
                        g.status = format!("Firewall failed: {err}");
                        g.progress = 0.0;
                        g.logs.push(format!("[ERROR] {err}"));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn refresh_env_cache(&mut self) {
        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let game_dir = PathBuf::from(&self.settings.game_dir);
        self.env_cache.java_home = detect_java_home(&self.settings.java_home);
        self.env_cache.res_dir = self.effective_resources_dir();
        self.env_cache.installed_versions = scan_installed_mc_versions(&mc_dir);
        self.env_cache.local_mod_fingerprint =
            compute_enabled_hmod_manifest(&game_dir, "", LAN_SYNC_PORT).fingerprint;
    }

    fn refresh_builds(&mut self) {
        let prev_exe = self.current_build().map(|b| b.client_exe.clone());
        self.builds = discover_horizon_builds(&self.settings.horizon_dir, &exe_dir());
        self.selected_build = prev_exe
            .and_then(|exe| self.builds.iter().position(|b| b.client_exe == exe))
            .unwrap_or(0);
        self.env_cache.res_dir = self.effective_resources_dir();
    }

    fn refresh_mods(&mut self) {
        let game_dir = PathBuf::from(&self.settings.game_dir);
        self.mods = scan_installed_mods(&game_dir);
        self.mod_runtime_settings = read_mod_runtime_settings(&game_dir);
        self.mod_wasm_cap_input = self
            .mod_runtime_settings
            .wasm_memory_cap_mib
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.env_cache.local_mod_fingerprint =
            compute_enabled_hmod_manifest(&game_dir, "", LAN_SYNC_PORT).fingerprint;
    }

    fn refresh_packs(&mut self) {
        let game_dir = PathBuf::from(&self.settings.game_dir);
        self.shaders = scan_shader_packs(&game_dir);
        self.resource_packs = scan_resource_packs(&game_dir);
        self.worlds = scan_worlds(&game_dir);
        if !self.worlds.iter().any(|w| w.folder == self.selected_world) {
            self.selected_world = self
                .worlds
                .first()
                .map(|w| w.folder.clone())
                .unwrap_or_default();
        }
        self.refresh_data_packs();
    }

    fn refresh_data_packs(&mut self) {
        self.data_packs = self
            .worlds
            .iter()
            .find(|w| w.folder == self.selected_world)
            .map(|w| scan_data_packs(&w.path))
            .unwrap_or_default();
    }

    fn refresh_skins(&mut self) {
        self.skins = scan_saved_skins();
    }

    fn current_build(&self) -> Option<&HorizonBuild> {
        self.builds.get(self.selected_build).or_else(|| self.builds.first())
    }

    /// Re-selects the engine the user picked last session (or one matching their saved version).
    fn restore_selected_build(&mut self) {
        let saved_exe = PathBuf::from(self.settings.selected_engine.trim());
        let wanted_ver = self.settings.mc_version.trim().to_owned();
        let idx = self
            .builds
            .iter()
            .position(|b| !self.settings.selected_engine.trim().is_empty() && b.client_exe == saved_exe)
            .or_else(|| self.builds.iter().position(|b| b.target_mc_version() == wanted_ver));
        if let Some(idx) = idx {
            self.selected_build = idx;
        }
    }

    /// Makes `idx` the active engine and syncs the active Minecraft version to what it targets.
    fn select_build(&mut self, idx: usize) {
        let Some(build) = self.builds.get(idx) else {
            return;
        };
        self.selected_build = idx;
        self.settings.selected_engine = build.client_exe.to_string_lossy().into_owned();
        self.settings.mc_version = build.target_mc_version().to_owned();
        self.save_current_settings();
        self.env_cache.res_dir = self.effective_resources_dir();
    }

    /// Switches to Minecraft `ver` by picking an installed engine that targets it.
    /// Returns `false` when no installed engine plays that version.
    fn select_mc_version(&mut self, ver: &str) -> bool {
        if self.current_build().is_some_and(|b| b.target_mc_version() == ver) {
            return true;
        }
        match self.builds.iter().position(|b| b.target_mc_version() == ver) {
            Some(idx) => {
                self.select_build(idx);
                true
            }
            None => false,
        }
    }

    /// Distinct Minecraft versions playable with the installed engines, newest first.
    fn playable_versions(&self) -> Vec<String> {
        let mut vers: Vec<String> = self
            .builds
            .iter()
            .map(|b| b.target_mc_version().to_owned())
            .collect();
        vers.sort_by(|a, b| compare_versions(b, a));
        vers.dedup();
        vers
    }

    fn active_mc_version(&self) -> String {
        if let Some(build) = self.current_build() {
            return build.target_mc_version().to_owned();
        }
        let trimmed = self.settings.mc_version.trim();
        if trimmed.is_empty() {
            PINNED_MC_VERSION.to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    /// User-chosen prepared-data override (never a launcher-managed per-version folder).
    fn custom_resources_dir(&self) -> Option<PathBuf> {
        let raw = self.settings.resources_dir.trim();
        if raw.is_empty() {
            return None;
        }
        let p = PathBuf::from(raw);
        (!is_managed_resources_dir(&p)).then_some(p)
    }

    fn effective_resources_dir(&self) -> Option<PathBuf> {
        if let Some(p) = self.custom_resources_dir()
            && has_prepared_resources(&p)
        {
            return Some(p);
        }
        if let Some(b) = self.current_build()
            && let Some(r) = &b.resources_dir
            && has_prepared_resources(r)
        {
            return Some(r.clone());
        }
        let ver = self.active_mc_version();
        let def = default_resources_dir(&ver);
        has_prepared_resources(&def).then_some(def)
    }

    fn save_current_settings(&self) {
        let _ = save_settings(&self.settings);
    }

    fn spawn_manifest_fetch(&self, ctx: egui::Context, silent: bool) {
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            if !silent {
                Self::set_status(&shared, "Fetching Mojang manifest...", Some(0.15));
                ctx.request_repaint();
            }
            match fetch_manifest() {
                Ok(manifest) => {
                    let latest = manifest.latest.release.clone();
                    if let Ok(mut g) = shared.lock() {
                        g.manifest = Some(Arc::new(manifest));
                        if !silent {
                            g.status = format!("Manifest synced ({latest})");
                            g.progress = 1.0;
                        }
                    }
                }
                Err(err) => {
                    Self::push_log(&shared, format!("[WARN] {err}"));
                    if !silent {
                        Self::set_status(&shared, format!("Manifest failed: {err}"), Some(0.0));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_download_version(&mut self, ctx: egui::Context, version_id: String) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        self.save_current_settings();
        self.cancel.store(false, Ordering::Relaxed);
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.02;
            g.status = format!("Syncing Minecraft {version_id}...");
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let out_dir = PathBuf::from(&self.settings.minecraft_dir);
        let pinned_sha1 = self
            .current_build()
            .and_then(|b| read_research_lock_pin(&b.root))
            .filter(|pin| pin.version == version_id)
            .map(|pin| pin.manifest_sha1);
        let include_server = self.settings.include_server;
        let include_assets = self.settings.include_assets;
        let jobs = self.settings.download_jobs.clamp(1, 24);
        let manifest = self.shared.lock().ok().and_then(|g| g.manifest.clone());

        thread::spawn(move || {
            let opts = DownloadOptions {
                include_server,
                include_assets,
                jobs,
                pinned_manifest_sha1: pinned_sha1.as_deref(),
            };
            let on_progress = |stage: &str, done: usize, total: usize| {
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                Self::set_status(&shared, format!("MC {version_id} · {stage}"), Some(frac));
                ctx.request_repaint();
            };
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };

            let res = download_minecraft_version(
                &version_id,
                &out_dir,
                manifest.as_deref(),
                opts,
                &cancel,
                &on_progress,
                &on_log,
            );

            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.needs_refresh = true;
                match res {
                    Ok(_) => {
                        g.status = format!("Minecraft {version_id} ready");
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Download cancelled".to_owned();
                        g.progress = 0.0;
                        g.logs.push("[INFO] Download cancelled by user.".to_owned());
                    }
                    Err(err) => {
                        g.status = format!("Download failed: {err}");
                        g.progress = 0.0;
                        g.logs.push(format!("[ERROR] {err}"));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_engine_catalog_fetch(&self, ctx: egui::Context) {
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            match fetch_online_engine_releases() {
                Ok(items) => {
                    if let Ok(mut g) = shared.lock() {
                        g.online_engines = Some(items);
                        g.online_engines_error = None;
                    }
                }
                Err(err) => {
                    if let Ok(mut g) = shared.lock() {
                        if g.online_engines.is_none() {
                            g.online_engines = Some(Vec::new());
                        }
                        g.online_engines_error = Some(err);
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_download_engine(&mut self, ctx: egui::Context) {
        let url = self.settings.engine_url.trim().to_owned();
        if url.is_empty() {
            self.switch_tab(Tab::Versions);
            self.notify("Choose an engine version to download or install", ACCENT);
            return;
        }
        self.spawn_install_engine(ctx, None, url);
    }

    /// Installs a Horizon engine side-by-side, either from a local `.zip` (`zip_file`) or by
    /// downloading `url`. The new engine is auto-selected when the worker finishes.
    fn spawn_install_engine(&mut self, ctx: egui::Context, zip_file: Option<PathBuf>, url: String) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        self.save_current_settings();
        self.cancel.store(false, Ordering::Relaxed);
        self.show_logs = true;
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.02;
            g.status = if zip_file.is_some() {
                "Installing Horizon engine...".to_owned()
            } else {
                "Downloading Horizon engine...".to_owned()
            };
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let dest = default_engine_dir();

        thread::spawn(move || {
            let on_progress = |msg: &str, frac: f32| {
                Self::set_status(&shared, msg.to_owned(), Some(frac));
                ctx.request_repaint();
            };
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };
            let res = match zip_file.as_deref() {
                Some(zip) => install_horizon_engine_zip(zip, &dest, &cancel, &on_progress, &on_log),
                None => download_horizon_engine(&url, &dest, &cancel, &on_progress, &on_log),
            };
            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.needs_refresh = true;
                match res {
                    Ok(dir) => {
                        g.last_installed_engine = Some(dir);
                        g.status = "Horizon engine ready".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Engine download cancelled".to_owned();
                        g.progress = 0.0;
                    }
                    Err(err) => {
                        g.status = format!("Engine download failed: {err}");
                        g.progress = 0.0;
                        g.logs.push(format!("[ERROR] {err}"));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_download_java(&mut self, ctx: egui::Context) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        self.save_current_settings();
        self.cancel.store(false, Ordering::Relaxed);
        self.show_logs = true;
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.02;
            g.status = "Downloading Java 25...".to_owned();
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let url = self.settings.java_runtime_url.clone();
        let dest = default_java_runtime_dir();
        let jobs = self.settings.download_jobs.clamp(1, 24);

        thread::spawn(move || {
            let on_progress = |stage: &str, done: usize, total: usize| {
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                Self::set_status(&shared, format!("Java 25 · {stage}"), Some(frac));
                ctx.request_repaint();
            };
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };
            let res = download_java_runtime(
                &url,
                DEFAULT_JAVA_COMPONENT,
                &dest,
                jobs,
                &cancel,
                &on_progress,
                &on_log,
            );
            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.needs_refresh = true;
                match res {
                    Ok(java_dir) => {
                        g.last_java_home = Some(java_dir);
                        g.status = "Java 25 ready".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Java download cancelled".to_owned();
                        g.progress = 0.0;
                    }
                    Err(err) => {
                        g.status = format!("Java download failed: {err}");
                        g.progress = 0.0;
                        g.logs.push(format!("[ERROR] {err}"));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_prepare_resources(&mut self, ctx: egui::Context) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        let Some(build) = self.current_build().cloned() else {
            Self::set_status(&self.shared, "Download Horizon engine first", Some(0.0));
            return;
        };
        let ver = self.active_mc_version();
        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let out_dir = self
            .custom_resources_dir()
            .unwrap_or_else(|| default_resources_dir(&ver));
        let server_jar = mc_dir.join("versions").join(&ver).join("server.jar");

        self.save_current_settings();
        self.cancel.store(false, Ordering::Relaxed);
        self.show_logs = true;
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.02;
            g.status = "Preparing Horizon resources...".to_owned();
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let java_home = detect_java_home(&self.settings.java_home);
        let java_runtime_url = self.settings.java_runtime_url.clone();
        let jobs = self.settings.download_jobs.clamp(1, 24);
        thread::spawn(move || {
            let on_progress = |msg: &str, frac: f32| {
                Self::set_status(&shared, msg.to_owned(), Some(frac));
                ctx.request_repaint();
            };
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };
            let res = run_horizon_prepare(
                &build,
                &mc_dir,
                &out_dir,
                server_jar.is_file().then_some(server_jar.as_path()),
                java_home.as_deref(),
                &java_runtime_url,
                jobs,
                &cancel,
                &on_progress,
                &on_log,
            );
            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.needs_refresh = true;
                match res {
                    Ok(downloaded_java) => {
                        if let Some(jh) = downloaded_java {
                            g.last_java_home = Some(jh);
                        }
                        g.last_prepared_dir = Some(out_dir);
                        g.status = "Ready offline".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Prepare cancelled".to_owned();
                        g.progress = 0.0;
                    }
                    Err(err) => {
                        g.status = format!("Prepare failed: {err}");
                        g.progress = 0.0;
                        g.logs.push(format!("[ERROR] {err}"));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn launch_game(&mut self, ctx: &egui::Context) {
        self.save_current_settings();
        let Some(build) = self.current_build().cloned() else {
            Self::set_status(&self.shared, "Download Horizon engine first", Some(0.0));
            return;
        };
        let res = self.effective_resources_dir();
        if res.is_none() {
            Self::set_status(&self.shared, "Click Setup & Prepare first", Some(0.0));
            return;
        }
        let game_dir = PathBuf::from(&self.settings.game_dir);
        let skin = (!self.settings.skin_path.trim().is_empty())
            .then(|| PathBuf::from(self.settings.skin_path.trim()));

        // Resolve LAN host target before spawning background launch worker (never block UI thread!)
        let host_authority = self.lan_host.as_ref().map(|host| {
            let ip = self
                .shared
                .lock()
                .ok()
                .and_then(|g| g.lan_ip.clone())
                .or_else(detect_lan_ipv4)
                .unwrap_or_else(|| "127.0.0.1".to_owned());
            format!("{ip}:{}", host.port)
        });
        let remote_host = if host_authority.is_none() {
            self.discovered_lan_hosts
                .lock()
                .ok()
                .and_then(|g| g.first().map(|h| (h.ip.clone(), h.port)))
                .or_else(|| {
                    let ip = self.lan_host_ip_input.trim();
                    if !ip.is_empty() {
                        Some((ip.split(':').next().unwrap_or("").trim().to_owned(), LAN_SYNC_PORT))
                    } else {
                        let srv = self.settings.server_address.trim();
                        (!srv.is_empty()).then(|| {
                            (srv.split(':').next().unwrap_or("").trim().to_owned(), LAN_SYNC_PORT)
                        })
                    }
                })
        } else {
            None
        };

        let mut opts = LaunchOptions {
            build,
            game_dir,
            resources_dir: res,
            username: self.settings.username.clone(),
            fullscreen: self.settings.fullscreen,
            server_address: self.settings.server_address.clone(),
            extra_args: self.settings.extra_args.clone(),
            skin_path: skin,
            skin_slim: self.settings.skin_slim,
            api_discovery_url: None,
            graphics_api: self.settings.graphics_api.clone(),
            gpu_adapter: self.settings.gpu_adapter.clone(),
            disable_hdr: self.settings.disable_hdr,
        };
        let minimize_on_launch = self.settings.minimize_on_launch;
        let shared = Arc::clone(&self.shared);
        let ctx_bg = ctx.clone();

        self.game_launching_until =
            Some(std::time::Instant::now() + std::time::Duration::from_secs(15));
        Self::set_status(&self.shared, "Launching Horizon...", Some(0.65));

        thread::spawn(move || {
            // 1. Register/upload LAN skin off the UI thread so Play Offline never freezes
            if let Some(authority) = host_authority {
                if let Some(skin_p) = opts.skin_path.as_deref()
                    && let Ok(bytes) = std::fs::read(skin_p)
                {
                    match register_lan_skin(
                        &opts.game_dir,
                        &authority,
                        &opts.username,
                        &bytes,
                        opts.skin_slim,
                    ) {
                        Ok(_) => Self::push_log(
                            &shared,
                            "[OK] Registered host custom skin for LAN multiplayer.",
                        ),
                        Err(e) => {
                            Self::push_log(&shared, format!("[WARN] Host LAN skin register: {e}"))
                        }
                    }
                }
                opts.api_discovery_url = Some(format!("http://{authority}/discovery.json"));
            } else if let Some((rip, rport)) = remote_host
                && !rip.is_empty()
            {
                if let Some(skin_p) = opts.skin_path.as_deref()
                    && skin_p.is_file()
                {
                    match upload_skin_to_lan_host(
                        &rip,
                        rport,
                        &opts.username,
                        skin_p,
                        opts.skin_slim,
                    ) {
                        Ok(()) => Self::push_log(
                            &shared,
                            format!("[OK] Uploaded custom skin to LAN host {rip}."),
                        ),
                        Err(e) => Self::push_log(
                            &shared,
                            format!("[WARN] Could not upload skin to LAN host: {e}"),
                        ),
                    }
                }
                opts.api_discovery_url = Some(format!("http://{rip}:{rport}/discovery.json"));
            }

            // 2. Spawn Horizon client
            let mut child = match launch_horizon_client(&opts) {
                Ok(c) => c,
                Err(err) => {
                    Self::push_log(&shared, format!("[ERROR] {err}"));
                    Self::set_status(&shared, format!("Launch failed: {err}"), Some(0.0));
                    ctx_bg.request_repaint();
                    return;
                }
            };

            let name = horizon::sanitize_username(&opts.username);
            let skin_note = opts
                .skin_path
                .as_ref()
                .filter(|p| p.is_file())
                .and_then(|p| p.file_name())
                .map(|n| format!(" with skin {}", n.to_string_lossy()))
                .unwrap_or_default();
            Self::push_log(
                &shared,
                format!(
                    "[LAUNCH] Started {} offline as {name}{skin_note}",
                    opts.build.client_exe.display()
                ),
            );
            Self::set_status(&shared, format!("Playing offline as {name}"), Some(1.0));
            if minimize_on_launch {
                ctx_bg.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            ctx_bg.request_repaint();

            // 3. Startup crash watchdog (15s):
            // - If Horizon hits Windows 11 os error 448 ("untrusted mount point") on NTFS junctions
            //   inside .horizon-cache/mod-content/, materialize them as real hardlinked folders & retry!
            // - Otherwise, if Horizon crashes on Auto/Vulkan (common on Optimus/cold-start laptop GPUs),
            //   auto-retry once with DirectX 12 compatibility mode!
            let start = std::time::Instant::now();
            while start.elapsed() < std::time::Duration::from_secs(15) {
                thread::sleep(std::time::Duration::from_millis(350));
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if status.success() {
                            return;
                        }
                        let detail = read_latest_crash_summary(&opts.game_dir)
                            .unwrap_or_else(|| format!("exit status {status}"));
                        Self::push_log(
                            &shared,
                            format!("[WARN] Horizon closed right after launch ({detail})."),
                        );
                        let detail_lower = detail.to_ascii_lowercase();
                        let is_mount_point_err = detail_lower.contains("untrusted mount point")
                            || detail_lower.contains("os error 448");
                        let can_dx12_retry = cfg!(windows)
                            && matches!(
                                opts.graphics_api.trim().to_ascii_lowercase().as_str(),
                                "auto" | "vulkan" | ""
                            );
                        if is_mount_point_err {
                            Self::push_log(
                                &shared,
                                "[INFO] Fixing Windows 11 mount-point cache junctions (os error 448) and relaunching...",
                            );
                            Self::set_status(
                                &shared,
                                "Fixing Windows 11 junction cache (error 448)...",
                                Some(0.75),
                            );
                            ctx_bg.request_repaint();
                            if let Some(res_dir) = opts
                                .resources_dir
                                .as_deref()
                                .or(opts.build.resources_dir.as_deref())
                            {
                                match materialize_mod_content_junctions(&opts.game_dir, res_dir) {
                                    Ok(n) => Self::push_log(
                                        &shared,
                                        format!("[OK] Materialized {n} mod-content junction(s) as real folders."),
                                    ),
                                    Err(e) => Self::push_log(
                                        &shared,
                                        format!("[WARN] Junction repair: {e}"),
                                    ),
                                }
                            }
                            match launch_horizon_client(&opts) {
                                Ok(_) => {
                                    Self::push_log(
                                        &shared,
                                        "[OK] Relaunched Horizon cleanly after repairing mod-content junctions.",
                                    );
                                    Self::set_status(
                                        &shared,
                                        format!("Playing offline as {name}"),
                                        Some(1.0),
                                    );
                                }
                                Err(err) => {
                                    ctx_bg.send_viewport_cmd(ViewportCommand::Minimized(false));
                                    Self::push_log(&shared, format!("[ERROR] Relaunch failed: {err}"));
                                    Self::set_status(&shared, format!("Launch crashed: {detail}"), Some(0.0));
                                }
                            }
                        } else if can_dx12_retry {
                            Self::push_log(
                                &shared,
                                "[INFO] Auto-retrying launch with DirectX 12 compatibility mode...",
                            );
                            Self::set_status(
                                &shared,
                                "First launch crashed — retrying with DirectX 12...",
                                Some(0.8),
                            );
                            let mut retry_opts = opts.clone();
                            retry_opts.graphics_api = "dx12".to_owned();
                            retry_opts.disable_hdr = true;
                            match launch_horizon_client(&retry_opts) {
                                Ok(_) => {
                                    Self::push_log(
                                        &shared,
                                        "[OK] Relaunched Horizon with DirectX 12 (tip: select DirectX 12 in Settings > Performance).",
                                    );
                                    Self::set_status(
                                        &shared,
                                        format!("Playing offline as {name} (DX12)"),
                                        Some(1.0),
                                    );
                                }
                                Err(err) => {
                                    ctx_bg.send_viewport_cmd(ViewportCommand::Minimized(false));
                                    Self::push_log(&shared, format!("[ERROR] DX12 retry failed: {err}"));
                                    Self::set_status(&shared, format!("Launch crashed: {detail}"), Some(0.0));
                                }
                            }
                        } else {
                            ctx_bg.send_viewport_cmd(ViewportCommand::Minimized(false));
                            Self::set_status(&shared, format!("Launch crashed: {detail}"), Some(0.0));
                        }
                        ctx_bg.request_repaint();
                        return;
                    }
                    Ok(None) => {}
                    Err(_) => return,
                }
            }
        });
    }

    // ── Play Tab ────────────────────────────────────────────────────────────

    fn ui_play_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        self.sync_skin_preview(ctx);

        let engine_path = self.current_build().map(|b| b.root.clone());
        let has_engine = engine_path.is_some();
        let ver = self.active_mc_version();
        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let has_mc = self.env_cache.installed_versions.contains(&ver);
        let java_home = self.env_cache.java_home.clone();
        let has_java = java_home.is_some();
        let res_dir = self.env_cache.res_dir.clone();
        let has_res = res_dir.is_some();
        let game_dir = PathBuf::from(&self.settings.game_dir);
        let ready_to_play = has_engine && has_res;

        let mut do_launch = false;
        let mut do_prepare = false;
        let mut do_engine = false;
        let mut do_refresh = false;
        let mut jump_tab: Option<Tab> = None;

        let display_name = {
            let trimmed = self.settings.username.trim();
            if trimmed.is_empty() { "Player" } else { trimmed }.to_owned()
        };

        // ── 1. Horizon Glass Hero Card (real Gaussian-blurred frosted glass + 56px Play + 56x56 icons) ──
        let th = theme::active();
        let hero_accent = if ready_to_play { th.accent } else { th.warn };
        let win_w = ctx.screen_rect().width();
        let wide_hero = win_w >= 1280.0;
        full_hero_card(ui, hero_accent, |ui| {

                // Top Identity Row (clickable avatar + Bricolage heading + readiness subtitle)
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let (av_rect, av_resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click());
                    if av_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let av_border = if av_resp.hovered() { th.accent } else { th.border };
                    ui.painter().rect(
                        av_rect,
                        th.row_radius(),
                        th.input_bg,
                        Stroke::new(1.2_f32, av_border),
                        StrokeKind::Inside,
                    );
                    if let Some(tex) = self.skin_head.as_ref() {
                        let inner = av_rect.shrink(4.0);
                        egui::Image::new((tex.id(), inner.size()))
                            .corner_radius(CornerRadius::same(6))
                            .paint_at(ui, inner);
                    } else if let Some(tex) = self.logo.as_ref() {
                        let inner = av_rect.shrink(7.0);
                        egui::Image::new((tex.id(), inner.size()))
                            .corner_radius(CornerRadius::same(6))
                            .paint_at(ui, inner);
                    }
                    let dot_pos = Pos2::new(av_rect.right() - 5.0, av_rect.bottom() - 5.0);
                    ui.painter().circle_filled(dot_pos, 5.5, th.panel_bg);
                    ui.painter().circle_filled(dot_pos, 3.6, if ready_to_play { th.live } else { th.warn });
                    if av_resp.on_hover_text(tr("Customize your Minecraft skin")).clicked() {
                        jump_tab = Some(Tab::Skins);
                    }

                    ui.vertical(|ui| {
                        ui.add_space(3.0);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let greeting = if ready_to_play {
                            format!("Ready to play, {display_name}")
                        } else {
                            format!("Welcome, {display_name}")
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(greeting)
                                    .font(theme::heading_font(23.0))
                                    .color(th.ink_primary),
                            )
                            .truncate(),
                        );
                        let subtitle = if ready_to_play {
                            format!("Minecraft {ver} is set up locally — jump in anytime with zero login.")
                        } else if !has_engine {
                            "Step 1 of 2 · Click Download Engine to install Horizon.".to_owned()
                        } else {
                            format!("Step 2 of 2 · Click Setup & Prepare to sync Minecraft {ver} & Java 25.")
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(subtitle).size(12.5).color(th.ink_secondary),
                            )
                            .truncate(),
                        );
                    });
                });

                ui.add_space(14.0);

                // Horizon Hero Action Bar: 56px Primary Play + 56x56 Big Square Icon Buttons
                // >= 1280px: single horizontal line; < 1280px: cleanly stacks quick-config below
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let hero_cta_sz = Vec2::new(178.0, 56.0);
                    if ready_to_play {
                        if ios_button(ui, &mut self.springs, "cta_play", tr("Play Offline"), ButtonTone::PrimaryPill, hero_cta_sz, !busy)
                            .on_hover_text(tr("Launch Horizon offline with your current skin, mods & settings"))
                            .clicked()
                        {
                            do_launch = true;
                        }
                    } else if !has_engine {
                        if ios_button(ui, &mut self.springs, "cta_dl_eng", tr("Download Engine"), ButtonTone::PrimaryPill, hero_cta_sz, !busy)
                            .on_hover_text(tr("Step 1 of 2: Download the Horizon engine"))
                            .clicked()
                        {
                            do_engine = true;
                        }
                    } else if ios_button(ui, &mut self.springs, "cta_prep_now", tr("Setup & Prepare"), ButtonTone::PrimaryPill, hero_cta_sz, !busy)
                        .on_hover_text(tr("Step 2 of 2: Sync Minecraft files, Java 25 & prepare Horizon"))
                        .clicked()
                    {
                        do_prepare = true;
                    }

                    if glass_big_icon_button(ui, &mut self.springs, "hero_mods", RailIcon::Mods, tr("Mods & Catalog")).clicked() {
                        jump_tab = Some(Tab::Mods);
                    }
                    if glass_big_icon_button(ui, &mut self.springs, "hero_packs", RailIcon::Packs, tr("Shaders, Resource Packs & Data Packs")).clicked() {
                        jump_tab = Some(Tab::Packs);
                    }
                    if glass_big_icon_button(ui, &mut self.springs, "hero_settings", RailIcon::Settings, tr("Instance & Launcher Settings")).clicked() {
                        jump_tab = Some(Tab::Settings);
                    }

                    if wide_hero {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ios_button(
                                ui,
                                &mut self.springs,
                                "hero_open_dir",
                                tr("Game Folder"),
                                ButtonTone::Chip,
                                Vec2::new(112.0, 36.0),
                                true,
                            )
                            .clicked()
                            {
                                let _ = open_folder_in_explorer(&game_dir);
                            }
                            pill_badge(ui, &format!("MC {ver}"), th.accent_soft);
                        });
                    }
                });

                ui.add_space(12.0);
                hairline_divider(ui);
                ui.add_space(10.0);

                // Clean inline quick-config bar (Player Name + Version + Engine)
                let inner_w = ui.available_width();
                let user_w = if inner_w < 540.0 { 112.0 } else { 148.0 };
                let combo_w = if inner_w < 540.0 { 136.0 } else { 186.0 };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    ui.label(RichText::new("Player").size(12.2).color(theme::active().ink_secondary));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.username)
                            .margin(Margin::symmetric(10, 6))
                            .desired_width(user_w)
                            .hint_text("Player"),
                    );

                    ui.add_space(4.0);
                    ui.label(RichText::new("Version").size(12.2).color(theme::active().ink_secondary));
                    let playable = self.playable_versions();
                    let mut picked_ver: Option<String> = None;
                    let ver_combo = egui::ComboBox::from_id_salt("mc_version_combo")
                        .width(if inner_w < 540.0 { 92.0 } else { 108.0 })
                        .selected_text(format!("MC {ver}"))
                        .show_ui(ui, |ui| {
                            for v in &playable {
                                if ui.selectable_label(*v == ver, format!("Minecraft {v}")).clicked() {
                                    picked_ver = Some(v.clone());
                                }
                            }
                            ui.separator();
                            if ui.selectable_label(false, "More versions…").clicked() {
                                jump_tab = Some(Tab::Versions);
                            }
                        });
                    let _ = ver_combo.response.on_hover_text(
                        "Pick which Minecraft version to play. Each version needs its matching Horizon engine — install more from the Versions tab.",
                    );
                    if let Some(v) = picked_ver
                        && v != ver
                        && self.select_mc_version(&v)
                    {
                        self.notify(format!("Switched to Minecraft {v}"), ACCENT);
                    }

                    ui.add_space(4.0);
                    ui.label(RichText::new("Engine").size(12.2).color(theme::active().ink_secondary));
                    let selected_label = self
                        .current_build()
                        .map(|b| b.label.clone())
                        .unwrap_or_else(|| "Not installed".to_owned());
                    let mut picked_build: Option<usize> = None;
                    egui::ComboBox::from_id_salt("horizon_build_combo")
                        .width(combo_w)
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            for (idx, b) in self.builds.iter().enumerate() {
                                let text = format!("{} · MC {}", b.label, b.target_mc_version());
                                if ui.selectable_label(idx == self.selected_build, text).clicked() {
                                    picked_build = Some(idx);
                                }
                            }
                        });
                    if let Some(idx) = picked_build
                        && idx != self.selected_build
                    {
                        self.select_build(idx);
                    }
                    if icon_refresh_button(ui, &mut self.springs, "refresh_builds_btn", !busy)
                        .on_hover_text("Rescan installed Horizon builds")
                        .clicked()
                    {
                        do_refresh = true;
                    }
                });
            });

        ui.add_space(12.0);

        // ── 2. Quick-At-A-Glance Interactive Dashboard Tiles ──
        let (lan_fw_ok, lan_ip) = self
            .shared
            .lock()
            .map(|g| (g.lan_firewall_ok, g.lan_ip.clone()))
            .unwrap_or((false, None));
        let first_lan_host = self
            .discovered_lan_hosts
            .lock()
            .ok()
            .and_then(|g| g.first().cloned());

        let enabled_mods = self.mods.iter().filter(|m| m.enabled).count();
        let active_shaders = self.shaders.iter().filter(|s| s.enabled).count();
        let active_rps = self.resource_packs.iter().filter(|r| r.enabled).count();
        let perf_name = match self.settings.performance_preset.as_str() {
            "laptop" => "Laptop 60 FPS",
            "ultra_low" => "Ultra-Low FPS",
            "balanced" => "Balanced",
            _ => "Default",
        };
        let api_short = match self.settings.graphics_api.as_str() {
            "metal" => "Metal",
            "dx12" => "DirectX 12",
            "vulkan" => "Vulkan",
            "opengl" => "OpenGL",
            _ if cfg!(target_os = "macos") => "Auto (Metal)",
            _ => "Auto (DX12 safe)",
        };
        let perf_dot = if self.settings.performance_preset == "default" { TEXT_SECONDARY } else { GREEN };

        let (mods_dot, mods_val, mods_hint) = if self.lan_host.is_some() {
            (GREEN, format!("{enabled_mods} active"), "Sharing on LAN".to_owned())
        } else if let Some(h) = &first_lan_host {
            (ACCENT, "LAN Host Found".to_owned(), format!("{} · {} mod(s)", h.host_name, h.mods_count))
        } else {
            (
                if enabled_mods > 0 { ACCENT } else { TEXT_TERTIARY },
                format!("{enabled_mods} active"),
                format!("{} installed · manage", self.mods.len()),
            )
        };

        let skin_name = if self.settings.skin_path.trim().is_empty() {
            "Default Skin".to_owned()
        } else {
            std::path::Path::new(&self.settings.skin_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Custom Skin")
                .to_owned()
        };
        let packs_hint = match (active_shaders, active_rps) {
            (0, 0) => "Click to customize skin".to_owned(),
            (s, 0) => format!("{s} shader active"),
            (0, r) => format!("{r} resource pack(s)"),
            (s, r) => format!("{s} shader · {r} pack(s)"),
        };

        let (lan_dot, lan_val, lan_hint) = match (&lan_ip, lan_fw_ok) {
            (Some(ip), true) => (GREEN, ip.clone(), "Click to copy LAN IP".to_owned()),
            (Some(ip), false) => (AMBER, ip.clone(), "Click to copy · Allow LAN below".to_owned()),
            (None, true) => (GREEN, "LAN Ready".to_owned(), "Firewall allowed".to_owned()),
            (None, false) => (AMBER, "Setup LAN".to_owned(), "Click to allow firewall".to_owned()),
        };

        let mut act_lan = false;
        let mut copied_ip: Option<String> = None;

        let avail_w = ui.available_width();
        let gap = 10.0_f32;
        if avail_w >= 640.0 {
            let tile_w = ((avail_w - gap * 3.0) / 4.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if quick_stat_tile(ui, &mut self.springs, "tile_perf", tile_w, perf_dot, "Performance", perf_name, api_short)
                    .on_hover_text("Open Performance & Laptop Optimization settings")
                    .clicked()
                {
                    jump_tab = Some(Tab::Settings);
                }
                if quick_stat_tile(ui, &mut self.springs, "tile_mods", tile_w, mods_dot, "Mods", &mods_val, &mods_hint)
                    .on_hover_text("Manage installed .hmod packages & LAN mod sync")
                    .clicked()
                {
                    jump_tab = Some(Tab::Mods);
                }
                if quick_stat_tile(
                    ui,
                    &mut self.springs,
                    "tile_looks",
                    tile_w,
                    if self.settings.skin_path.is_empty() { TEXT_SECONDARY } else { ACCENT },
                    "Skin & Packs",
                    &skin_name,
                    &packs_hint,
                )
                .on_hover_text("Customize your Minecraft skin")
                .clicked()
                {
                    jump_tab = Some(Tab::Skins);
                }
                if quick_stat_tile(ui, &mut self.springs, "tile_lan", tile_w, lan_dot, "LAN Play", &lan_val, &lan_hint)
                    .on_hover_text(if lan_ip.is_some() { "Copy your LAN IP for Direct Connection" } else { "Configure Windows Firewall for LAN" })
                    .clicked()
                {
                    if let Some(ip) = &lan_ip {
                        copied_ip = Some(ip.clone());
                    } else if !busy {
                        act_lan = true;
                    }
                }
            });
        } else {
            let tile_w = ((avail_w - gap) / 2.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if quick_stat_tile(ui, &mut self.springs, "tile_perf", tile_w, perf_dot, "Performance", perf_name, api_short).clicked() {
                    jump_tab = Some(Tab::Settings);
                }
                if quick_stat_tile(ui, &mut self.springs, "tile_mods", tile_w, mods_dot, "Mods", &mods_val, &mods_hint).clicked() {
                    jump_tab = Some(Tab::Mods);
                }
            });
            ui.add_space(gap);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if quick_stat_tile(
                    ui,
                    &mut self.springs,
                    "tile_looks",
                    tile_w,
                    if self.settings.skin_path.is_empty() { TEXT_SECONDARY } else { ACCENT },
                    "Skin & Packs",
                    &skin_name,
                    &packs_hint,
                )
                .clicked()
                {
                    jump_tab = Some(Tab::Skins);
                }
                if quick_stat_tile(ui, &mut self.springs, "tile_lan", tile_w, lan_dot, "LAN Play", &lan_val, &lan_hint).clicked() {
                    if let Some(ip) = &lan_ip {
                        copied_ip = Some(ip.clone());
                    } else if !busy {
                        act_lan = true;
                    }
                }
            });
        }

        ui.add_space(12.0);

        // ── 3. Collapsible "Setup & System Details" (auto-open until ready, tidy once ready) ──
        let mut expanded = self.show_setup_details.unwrap_or(!ready_to_play);
        let missing_steps = usize::from(!has_engine) + usize::from(!has_res);
        let (badge_txt, badge_col) = if ready_to_play {
            ("ALL READY".to_owned(), GREEN)
        } else if missing_steps == 1 {
            ("1 STEP LEFT".to_owned(), AMBER)
        } else {
            (format!("{missing_steps} STEPS LEFT"), AMBER)
        };
        if collapsible_section_header(
            ui,
            &mut self.springs,
            "play_setup_details",
            "Setup & System Details",
            &badge_txt,
            badge_col,
            &mut expanded,
        ) {
            self.show_setup_details = Some(expanded);
        }

        let mut act_engine = false;
        let mut act_vanilla = false;
        let mut act_java = false;
        let mut act_prepare = false;
        let mut act_sync_host: Option<(String, u16)> = None;
        let mut act_open_mods_tab = false;

        if expanded {
            ui.add_space(4.0);
            full_grouped_card(ui, |ui| {
                let res_detail = res_dir
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("Not prepared · auto-syncs Mojang {ver} & Java 25"));
                env_row(
                    ui,
                    &mut self.springs,
                    "row_res",
                    has_res,
                    "Resources",
                    &res_detail,
                    res_dir.as_deref(),
                    if has_res { "Rebuild" } else { "Prepare" },
                    !busy && has_engine,
                    &self.shared,
                    &mut act_prepare,
                );
                hairline_divider(ui);

                let mc_detail = if has_mc {
                    mc_dir.to_string_lossy().into_owned()
                } else {
                    format!("Will pull official {ver} from Mojang CDN")
                };
                env_row(
                    ui,
                    &mut self.springs,
                    "row_mc",
                    has_mc,
                    &format!("Minecraft {ver}"),
                    &mc_detail,
                    Some(mc_dir.as_path()),
                    if has_mc { "Verify" } else { "Download" },
                    !busy,
                    &self.shared,
                    &mut act_vanilla,
                );
                hairline_divider(ui);

                let java_detail = java_home
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Auto-installs Mojang Java 25 on Prepare".to_owned());
                env_row(
                    ui,
                    &mut self.springs,
                    "row_java",
                    has_java,
                    "Java 25",
                    &java_detail,
                    java_home.as_deref(),
                    if has_java { "Reinstall" } else { "Install" },
                    !busy,
                    &self.shared,
                    &mut act_java,
                );
                hairline_divider(ui);

                let engine_detail = self
                    .current_build()
                    .map(|b| b.root.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Not installed".to_owned());
                env_row(
                    ui,
                    &mut self.springs,
                    "row_engine",
                    has_engine,
                    "Horizon engine",
                    &engine_detail,
                    engine_path.as_deref(),
                    if has_engine { "Update" } else { "Download" },
                    !busy,
                    &self.shared,
                    &mut act_engine,
                );
                hairline_divider(ui);

                let game_detail = game_dir.to_string_lossy().into_owned();
                let mut _noop = false;
                env_row(
                    ui,
                    &mut self.springs,
                    "row_game",
                    true,
                    "Game folder",
                    &game_detail,
                    Some(game_dir.as_path()),
                    "",
                    false,
                    &self.shared,
                    &mut _noop,
                );
                hairline_divider(ui);

                // 6. LAN & Firewall (stacks cleanly on narrow widths)
                ui.add_space(5.0);
                let lan_summary = match (&lan_ip, lan_fw_ok) {
                    (Some(ip), true) => format!("Allowed · {ip}"),
                    (Some(ip), false) => format!("Firewall not set · {ip}"),
                    (None, true) => "Allowed (UDP 4445 + TCP)".to_owned(),
                    (None, false) => "Firewall rules not configured".to_owned(),
                };
                let lan_narrow = ui.available_width() < 540.0;
                let right_w = ROW_CHIP_SIZE.x * 2.0 + 14.0;
                let lan_row = SplitRow::new(ui, 28.0, right_w);
                lan_row.paint_hover(ui, &mut self.springs, "row_lan_hover");
                lan_row.left(ui, |ui, left_w| {
                    let dot_col = if lan_fw_ok { GREEN } else { AMBER };
                    status_dot(ui, dot_col);
                    left_label(ui, 114.0, RichText::new("LAN & Firewall").size(12.5).strong().color(theme::active().ink_primary));
                    if !lan_narrow {
                        let avail = (left_w - 134.0).max(40.0);
                        left_label(ui, avail, RichText::new(&lan_summary).size(12.0).color(theme::active().ink_secondary));
                    }
                });
                lan_row.right(ui, |ui| {
                    let lbl = if lan_fw_ok { "Re-apply" } else { "Allow LAN" };
                    if ios_button(ui, &mut self.springs, "row_lan_fw", lbl, ButtonTone::Chip, ROW_CHIP_SIZE, !busy).clicked() {
                        act_lan = true;
                    }
                    if let Some(ip) = lan_ip.as_deref()
                        && ios_button(ui, &mut self.springs, "row_lan_copy", "Copy IP", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true)
                            .on_hover_text(format!("Copy {ip} for Direct Connection (<IP>:<port>)"))
                            .clicked()
                    {
                        copied_ip = Some(ip.to_owned());
                    }
                });
                if lan_narrow {
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.add(egui::Label::new(RichText::new(&lan_summary).size(11.5).color(theme::active().ink_secondary)).wrap());
                    });
                }
                ui.add_space(5.0);
                hairline_divider(ui);

                // 7. Server Mods quick sync row (stacks cleanly on narrow widths)
                ui.add_space(5.0);
                let (dot_col, summary) = if let Some(h) = &first_lan_host {
                    (
                        ACCENT,
                        format!("Found {} ({}) · {} mod(s)", h.host_name, h.ip, h.mods_count),
                    )
                } else {
                    (
                        TEXT_TERTIARY,
                        "Auto-download & match a LAN or dedicated server's mods".to_owned(),
                    )
                };
                let srv_narrow = ui.available_width() < 540.0;
                let sync_row = SplitRow::new(ui, 28.0, ROW_CHIP_SIZE.x + 12.0);
                sync_row.paint_hover(ui, &mut self.springs, "row_srv_hover");
                sync_row.left(ui, |ui, left_w| {
                    status_dot(ui, dot_col);
                    left_label(ui, 114.0, RichText::new("Server Mods").size(12.5).strong().color(theme::active().ink_primary));
                    if !srv_narrow {
                        left_label(
                            ui,
                            (left_w - 134.0).max(40.0),
                            RichText::new(&summary).size(12.0).color(theme::active().ink_secondary),
                        );
                    }
                });
                sync_row.right(ui, |ui| {
                    let tone = if first_lan_host.is_some() {
                        ButtonTone::Chip
                    } else {
                        ButtonTone::ChipSoft
                    };
                    if ios_button(ui, &mut self.springs, "row_srv_sync", "Sync Mods", tone, ROW_CHIP_SIZE, !busy).clicked() {
                        if let Some(h) = &first_lan_host {
                            act_sync_host = Some((h.ip.clone(), h.port));
                        } else {
                            act_open_mods_tab = true;
                        }
                    }
                });
                if srv_narrow {
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.add(egui::Label::new(RichText::new(&summary).size(11.5).color(theme::active().ink_secondary)).wrap());
                    });
                }
                ui.add_space(5.0);
            });
        }

        if let Some(ip) = copied_ip {
            ctx.copy_text(ip.clone());
            Self::set_status(&self.shared, format!("Copied LAN IP {ip}"), None);
            self.notify(format!("Copied LAN IP {ip}"), GREEN);
        }
        if do_refresh {
            self.refresh_builds();
            self.refresh_env_cache();
            self.notify("Rescanned Horizon engines", ACCENT);
        }
        if do_launch {
            self.notify(format!("Launching Horizon as {display_name}..."), ACCENT);
            self.launch_game(ctx);
        } else if do_engine || act_engine {
            self.spawn_download_engine(ctx.clone());
        } else if do_prepare || act_prepare {
            self.spawn_prepare_resources(ctx.clone());
        } else if act_vanilla {
            self.spawn_download_version(ctx.clone(), ver);
        } else if act_java {
            self.spawn_download_java(ctx.clone());
        } else if act_lan {
            self.spawn_allow_lan_firewall(ctx.clone());
        } else if let Some((ip, port)) = act_sync_host {
            self.spawn_check_lan_host(ctx.clone(), ip, port, true);
        } else if act_open_mods_tab {
            self.switch_tab(Tab::Mods);
        } else if let Some(next_tab) = jump_tab {
            self.switch_tab(next_tab);
        }
    }

    // ── Versions Tab ────────────────────────────────────────────────────────

    fn ui_versions_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        page_header(
            ui,
            "Versions",
            "Pick which Minecraft version to play. Horizon handles engines and files for you.",
            CTA_PILL_SIZE.x + 8.0,
            |ui| {
                if ios_button(ui, &mut self.springs, "ver_refresh", "Refresh", ButtonTone::ChipSoft, CTA_PILL_SIZE, !busy).clicked() {
                    self.spawn_manifest_fetch(ctx.clone(), false);
                    self.spawn_engine_catalog_fetch(ctx.clone());
                    self.refresh_builds();
                    self.refresh_env_cache();
                }
            },
        );
        ui.add_space(12.0);

        let active_ver = self.active_mc_version();
        let has_active_engine = self.current_build().is_some();
        let has_active_res = self.env_cache.res_dir.is_some();
        let narrow = ui.available_width() < 540.0;

        let mut go_play = false;
        let mut use_build: Option<usize> = None;
        let mut remove_build: Option<usize> = None;
        let mut install_catalog: Option<EngineCatalogItem> = None;
        let mut install_url = false;
        let mut install_zip = false;
        let mut to_download: Option<String> = None;
        let mut to_switch: Option<String> = None;

        let (manifest, online_engines, online_err) = self
            .shared
            .lock()
            .map(|g| {
                (
                    g.manifest.clone(),
                    g.online_engines.clone(),
                    g.online_engines_error.clone(),
                )
            })
            .unwrap_or((None, None, None));

        // Combine official dl.playhorizon.dev & GitHub releases first, then built-in hosted fallbacks.
        let mut catalog: Vec<EngineCatalogItem> = Vec::new();
        if let Some(remote) = &online_engines {
            catalog.extend(remote.iter().cloned());
        }
        for item in builtin_engine_catalog() {
            let dup = catalog.iter().any(|c| c.source == item.source);
            if !dup {
                catalog.push(item);
            }
        }

        let playable: HashSet<String> = self.playable_versions().into_iter().collect();
        let installed_engine_vers: HashSet<String> = self
            .builds
            .iter()
            .filter_map(|b| b.mc_version.clone())
            .collect();

        // Only show Minecraft versions supported by Horizon (installed or in the engine catalog).
        let mut supported_vers: Vec<String> = Vec::new();
        for v in &playable {
            supported_vers.push(v.clone());
        }
        for item in &catalog {
            if let Some(v) = &item.mc_version {
                supported_vers.push(v.clone());
            }
        }
        if supported_vers.is_empty() {
            supported_vers.push(PINNED_MC_VERSION.to_owned());
        }
        supported_vers.sort_by(|a, b| compare_versions(b, a));
        supported_vers.dedup();

        // ── Level 1: Hero Card (Active Version) ──
        let hero_accent = if has_active_engine && has_active_res {
            GREEN
        } else if has_active_engine {
            ACCENT
        } else {
            AMBER
        };
        full_hero_card(ui, hero_accent, |ui| {
            let hero_subtitle = if has_active_engine && has_active_res {
                "Ready to play · Horizon engine and game files are set up.".to_owned()
            } else if has_active_engine {
                "Engine installed · Open Play and click Setup & Prepare once.".to_owned()
            } else {
                "No engine installed yet · Pick a version below to install.".to_owned()
            };
            let hero_cta = |ui: &mut egui::Ui, springs: &mut SpringBank, go_play: &mut bool| {
                if ios_button(
                    ui,
                    springs,
                    "ver_hero_play",
                    if has_active_engine { "Go to Play" } else { "Install 26.4" },
                    ButtonTone::PrimaryPill,
                    CTA_PILL_SIZE,
                    !busy,
                )
                .clicked()
                {
                    *go_play = true;
                }
            };
            if narrow {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Minecraft {active_ver}"))
                            .size(21.0)
                            .strong()
                            .color(theme::active().ink_primary),
                    );
                    ui.add_space(6.0);
                    if has_active_engine {
                        pill_badge(ui, "ACTIVE", GREEN);
                    } else {
                        pill_badge(ui, "NOT INSTALLED", AMBER);
                    }
                });
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&hero_subtitle).size(12.5).color(theme::active().ink_secondary)).wrap());
                ui.add_space(10.0);
                hero_cta(ui, &mut self.springs, &mut go_play);
            } else {
                let left_w = (ui.available_width() - CTA_PILL_SIZE.x - 20.0).max(180.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_max_width(left_w);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Minecraft {active_ver}"))
                                        .size(22.0)
                                        .strong()
                                        .color(theme::active().ink_primary),
                                );
                                ui.add_space(8.0);
                                if has_active_engine {
                                    pill_badge(ui, "ACTIVE", GREEN);
                                } else {
                                    pill_badge(ui, "NOT INSTALLED", AMBER);
                                }
                            });
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&hero_subtitle).size(12.8).color(theme::active().ink_secondary),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        hero_cta(ui, &mut self.springs, &mut go_play);
                    });
                });
            }
        });
        ui.add_space(14.0);

        // ── Official Upstream Horizon Engine Card (direct from playhorizon.dev) ──
        let official_upstream = catalog
            .iter()
            .find(|c| c.title.contains("Official Horizon"))
            .cloned();
        let official_ver = official_upstream
            .as_ref()
            .and_then(|o| o.mc_version.as_deref())
            .unwrap_or("26.3");
        let has_official_ver_installed = installed_engine_vers.contains(official_ver);
        let mut install_official: Option<EngineCatalogItem> = None;
        section_caption(ui, "Official Horizon Engine (playhorizon.dev)");
        full_grouped_card(ui, |ui| {
            ui.add_space(5.0);
            let row = SplitRow::new(ui, 44.0, 152.0);
            row.left(ui, |ui, left_w| {
                status_dot(
                    ui,
                    if official_upstream.is_some() {
                        GREEN
                    } else if online_engines.is_none() {
                        ACCENT
                    } else {
                        AMBER
                    },
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = official_upstream
                        .as_ref()
                        .map(|o| o.title.as_str())
                        .unwrap_or("Official Horizon (dl.playhorizon.dev)");
                    left_label(
                        ui,
                        (left_w - 22.0).max(120.0),
                        RichText::new(title)
                            .size(13.0)
                            .strong()
                            .color(theme::active().ink_primary),
                    );
                    let sub = if let Some(ref o) = official_upstream {
                        let sz = o
                            .size_bytes
                            .map(|b| format!(" · {}", format_size_short(b)))
                            .unwrap_or_default();
                        format!(
                            "Official upstream build for MC {official_ver} from playhorizon.dev{sz}"
                        )
                    } else if online_engines.is_none() {
                        "Checking dl.playhorizon.dev for the latest official Horizon release…".to_owned()
                    } else {
                        "Could not reach dl.playhorizon.dev — check your connection or click Refresh.".to_owned()
                    };
                    left_label(
                        ui,
                        (left_w - 22.0).max(120.0),
                        RichText::new(sub)
                            .size(11.3)
                            .color(theme::active().ink_secondary),
                    );
                });
            });
            row.right(ui, |ui| {
                let lbl = if has_official_ver_installed {
                    format!("Update Official {official_ver}")
                } else {
                    format!("Install Official {official_ver}")
                };
                if ios_button(
                    ui,
                    &mut self.springs,
                    "ver_official_26_4_btn",
                    &lbl,
                    ButtonTone::Chip,
                    Vec2::new(146.0, 28.0),
                    !busy && official_upstream.is_some(),
                )
                .clicked()
                {
                    install_official = official_upstream.clone();
                }
            });
            ui.add_space(5.0);
        });
        if let Some(item) = install_official {
            install_catalog = Some(item);
        }
        ui.add_space(12.0);

        // ── Level 2: Clean Unified "Choose a Version" List (one row per version) ──
        section_caption(ui, "Choose a version");
        full_grouped_card(ui, |ui| {
            for (idx, vid) in supported_vers.iter().enumerate() {
                if idx > 0 {
                    hairline_divider(ui);
                }
                let has_files = self.env_cache.installed_versions.contains(vid);
                let can_play = playable.contains(vid);
                let is_active = has_active_engine && *vid == active_ver;
                let release_date = manifest
                    .as_ref()
                    .and_then(|m| m.versions.iter().find(|v| &v.id == vid))
                    .map(|v| v.release_time.get(..10).unwrap_or(&v.release_time));

                // Pick the best install source for this version (prefer official dl.playhorizon.dev release).
                let best_source = catalog
                    .iter()
                    .find(|c| {
                        c.mc_version.as_deref() == Some(vid.as_str())
                            && c.title.contains("Official Horizon")
                    })
                    .or_else(|| {
                        catalog
                            .iter()
                            .find(|c| c.mc_version.as_deref() == Some(vid.as_str()))
                    })
                    .cloned();

                let mut meta_parts: Vec<String> = Vec::new();
                if can_play {
                    meta_parts.push("Installed".to_owned());
                } else if let Some(src) = &best_source {
                    if matches!(src.source, EngineSource::LocalZip(_)) {
                        meta_parts.push("Ready to install offline".to_owned());
                    } else {
                        meta_parts.push("Available to download".to_owned());
                    }
                    if let Some(sz) = src.size_bytes {
                        meta_parts.push(format_size_short(sz));
                    }
                }
                if let Some(date) = release_date {
                    meta_parts.push(format!("Released {date}"));
                }
                if has_files {
                    meta_parts.push("Game files ready".to_owned());
                }
                let subtitle = meta_parts.join(" · ");

                ui.add_space(8.0);
                let left_w = (ui.available_width() - ROW_CHIP_SIZE.x - 20.0).max(160.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_max_width(left_w);
                            ui.horizontal(|ui| {
                                status_dot(
                                    ui,
                                    if is_active {
                                        GREEN
                                    } else if can_play {
                                        ACCENT
                                    } else {
                                        TEXT_TERTIARY
                                    },
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("Minecraft {vid}"))
                                        .size(14.5)
                                        .strong()
                                        .color(theme::active().ink_primary),
                                );
                                ui.add_space(6.0);
                                if is_active {
                                    pill_badge(ui, "ACTIVE", GREEN);
                                } else if can_play {
                                    pill_badge(ui, "READY", ACCENT);
                                }
                            });
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.add_space(16.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&subtitle).size(12.0).color(theme::active().ink_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if is_active {
                            ui.label(RichText::new("Selected").size(12.0).color(theme::active().live));
                        } else if can_play {
                            if ios_button(ui, &mut self.springs, ("ver_use", vid), "Switch", ButtonTone::Chip, ROW_CHIP_SIZE, !busy)
                                .on_hover_text(format!("Switch active version to Minecraft {vid}"))
                                .clicked()
                            {
                                to_switch = Some(vid.clone());
                            }
                        } else if let Some(src) = best_source {
                            let btn_lbl = if matches!(src.source, EngineSource::LocalZip(_)) {
                                "Install"
                            } else {
                                "Download"
                            };
                            if ios_button(ui, &mut self.springs, ("ver_get_eng", vid), btn_lbl, ButtonTone::Chip, ROW_CHIP_SIZE, !busy)
                                .on_hover_text(format!("Install the Horizon engine for Minecraft {vid}"))
                                .clicked()
                            {
                                install_catalog = Some(src);
                            }
                        }
                    });
                });
                ui.add_space(8.0);
            }
        });
        ui.add_space(12.0);

        // ── Level 3: Collapsible "Advanced & Custom Engines" (hidden by default for new users) ──
        let adv_badge = format!("{} installed", self.builds.len());
        collapsible_section_header(
            ui,
            &mut self.springs,
            "ver_adv_hdr",
            "Advanced & custom engines",
            &adv_badge,
            TEXT_SECONDARY,
            &mut self.show_advanced_engines,
        );
        if self.show_advanced_engines {
            ui.add_space(6.0);
            full_grouped_card(ui, |ui| {
                // Installed engines management
                if !self.builds.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Installed engines")
                            .size(11.8)
                            .strong()
                            .color(theme::active().ink_secondary),
                    );
                    ui.add_space(4.0);
                    for (idx, b) in self.builds.iter().enumerate() {
                        if idx > 0 {
                            hairline_divider(ui);
                        }
                        let is_active = idx == self.selected_build;
                        let removable = b.root.parent().is_some_and(|p| p == default_engine_dir().as_path());
                        let b_ver = b.target_mc_version().to_owned();
                        ui.add_space(4.0);
                        let right_w = ROW_CHIP_SIZE.x * 2.0 + 14.0;
                        let row = SplitRow::new(ui, 28.0, right_w);
                        row.paint_hover(ui, &mut self.springs, ("eng_row", idx));
                        row.left(ui, |ui, left_w| {
                            status_dot(ui, if is_active { GREEN } else { TEXT_TERTIARY });
                            left_label(
                                ui,
                                74.0,
                                RichText::new(format!("MC {b_ver}")).size(12.8).strong().color(theme::active().ink_primary),
                            );
                            if !narrow {
                                left_label(
                                    ui,
                                    (left_w - 100.0).max(40.0),
                                    RichText::new(&b.label).size(12.0).color(theme::active().ink_secondary),
                                );
                            }
                        });
                        row.right(ui, |ui| {
                            if ios_button(ui, &mut self.springs, ("eng_ver", idx), "Verify", ButtonTone::ChipSoft, ROW_CHIP_SIZE, !busy)
                                .on_hover_text(format!("Re-verify official Mojang files for Minecraft {b_ver}"))
                                .clicked()
                            {
                                to_download = Some(b_ver);
                            }
                            if removable {
                                if ios_button(ui, &mut self.springs, ("eng_rm", idx), "Remove", ButtonTone::ChipSoft, ROW_CHIP_SIZE, !busy)
                                    .on_hover_text("Delete this engine version (keeps worlds, mods & skins)")
                                    .clicked()
                                {
                                    remove_build = Some(idx);
                                }
                            } else if !is_active
                                && ios_button(ui, &mut self.springs, ("eng_use", idx), "Use", ButtonTone::Chip, ROW_CHIP_SIZE, !busy).clicked()
                            {
                                use_build = Some(idx);
                            }
                        });
                        ui.add_space(4.0);
                    }
                    hairline_divider(ui);
                }

                // Engine download sources (Hosted, Local bundles, GitHub releases)
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Engine sources & nightlies")
                            .size(11.8)
                            .strong()
                            .color(theme::active().ink_secondary),
                    );
                    if online_engines.is_none() {
                        ui.add_space(6.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                        paint_spinner(ui, r.center(), 5.0, ACCENT);
                        ui.label(RichText::new("Checking playhorizon.dev & GitHub…").size(11.0).color(theme::active().ink_tertiary));
                    } else if let Some(err) = &online_err
                        && catalog.is_empty()
                    {
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("Offline ({err})")).size(11.0).color(theme::active().ink_tertiary));
                    }
                });
                ui.add_space(4.0);
                for (cidx, item) in catalog.iter().enumerate() {
                    if cidx > 0 {
                        hairline_divider(ui);
                    }
                    let is_local = matches!(item.source, EngineSource::LocalZip(_));
                    let already = item
                        .mc_version
                        .as_ref()
                        .is_some_and(|v| installed_engine_vers.contains(v));
                    ui.add_space(4.0);
                    let row = SplitRow::new(ui, 26.0, ROW_CHIP_SIZE.x + 12.0);
                    row.paint_hover(ui, &mut self.springs, ("eng_cat", cidx));
                    row.left(ui, |ui, left_w| {
                        status_dot(ui, if already { GREEN } else if is_local { ACCENT } else { AMBER });
                        let size_txt = item
                            .size_bytes
                            .map(|b| format!(" · {}", format_size_short(b)))
                            .unwrap_or_default();
                        let label = if narrow {
                            format!("{}{}", item.title, size_txt)
                        } else {
                            format!("{} — {}{}", item.title, item.detail, size_txt)
                        };
                        left_label(
                            ui,
                            (left_w - 22.0).max(80.0),
                            RichText::new(label).size(12.0).color(theme::active().ink_primary),
                        );
                    });
                    row.right(ui, |ui| {
                        let (btn_lbl, tone) = match (is_local, already) {
                            (true, false) => ("Install", ButtonTone::Chip),
                            (true, true) => ("Reinstall", ButtonTone::ChipSoft),
                            (false, false) => ("Download", ButtonTone::Chip),
                            (false, true) => ("Update", ButtonTone::ChipSoft),
                        };
                        if ios_button(ui, &mut self.springs, ("eng_cat_btn", cidx), btn_lbl, tone, ROW_CHIP_SIZE, !busy)
                            .clicked()
                        {
                            install_catalog = Some(item.clone());
                        }
                    });
                    ui.add_space(4.0);
                }
                hairline_divider(ui);
                ui.add_space(6.0);

                // Custom URL & Import .zip
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    ui.label(RichText::new("Custom URL").size(12.0).color(theme::active().ink_secondary));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.engine_url)
                            .margin(Margin::symmetric(10, 6))
                            .desired_width((ui.available_width() - 2.0 * ROW_CHIP_SIZE.x - 40.0).clamp(140.0, 340.0))
                            .hint_text("https://…/horizon-engine-26.4-windows-x64.zip"),
                    );
                    if ios_button(ui, &mut self.springs, "eng_add_url", "Download", ButtonTone::Chip, ROW_CHIP_SIZE, !busy && !self.settings.engine_url.trim().is_empty())
                        .clicked()
                    {
                        install_url = true;
                    }
                    if ios_button(ui, &mut self.springs, "eng_add_zip", "Import .zip", ButtonTone::ChipSoft, ROW_CHIP_SIZE, !busy)
                        .clicked()
                    {
                        install_zip = true;
                    }
                });
                ui.add_space(6.0);
                hairline_divider(ui);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 6.0);
                    ui.label(RichText::new("Mojang sync options").size(12.0).color(theme::active().ink_secondary));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Server").size(12.0).color(theme::active().ink_secondary));
                        ios_toggle(ui, &mut self.springs, "ver_inc_srv", &mut self.settings.include_server);
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Assets").size(12.0).color(theme::active().ink_secondary));
                        ios_toggle(ui, &mut self.springs, "ver_inc_assets", &mut self.settings.include_assets);
                    });
                });
                ui.add_space(4.0);
            });
        }

        if go_play {
            if has_active_engine {
                self.switch_tab(Tab::Play);
            } else if let Some(first) = catalog.first().cloned() {
                install_catalog = Some(first);
            }
        }
        if let Some(item) = install_catalog {
            match item.source {
                EngineSource::LocalZip(path) => {
                    self.spawn_install_engine(ctx.clone(), Some(path), String::new());
                }
                EngineSource::RemoteUrl(url) => {
                    self.spawn_install_engine(ctx.clone(), None, url);
                }
            }
        }
        if let Some(idx) = use_build {
            self.select_build(idx);
            let v = self.active_mc_version();
            self.notify(format!("Switched to Minecraft {v}"), ACCENT);
        }
        if let Some(idx) = remove_build
            && let Some(b) = self.builds.get(idx).cloned()
        {
            match delete_engine_build(&b.root) {
                Ok(()) => {
                    self.refresh_builds();
                    if let Some(i) = self.builds.iter().position(|x| x.target_mc_version() == active_ver) {
                        self.select_build(i);
                    } else if !self.builds.is_empty() {
                        self.select_build(0);
                    }
                    self.refresh_env_cache();
                    self.notify(format!("Removed engine for Minecraft {}", b.target_mc_version()), AMBER);
                }
                Err(err) => {
                    Self::push_log(&self.shared, format!("[ERROR] {err}"));
                    self.notify(err, RED);
                }
            }
        }
        if install_url {
            self.spawn_download_engine(ctx.clone());
        } else if install_zip
            && let Some(zip) = rfd::FileDialog::new()
                .add_filter("Horizon engine archive", &["zip"])
                .set_title("Import Horizon engine .zip")
                .pick_file()
        {
            self.spawn_install_engine(ctx.clone(), Some(zip), String::new());
        }
        if let Some(vid) = to_switch
            && self.select_mc_version(&vid)
        {
            self.notify(format!("Switched to Minecraft {vid}"), ACCENT);
        }
        if let Some(vid) = to_download {
            self.spawn_download_version(ctx.clone(), vid);
        }
    }

    // ── Custom Skin Tab ─────────────────────────────────────────────────────

    fn ui_skins_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_skin_preview(ctx);

        let mut do_upload = false;
        page_header(
            ui,
            "Custom skin",
            "Upload any 64×64, 64×32, or 128×128 skin PNG — HD skins auto-convert cleanly for Horizon.",
            CTA_PILL_SIZE.x + 8.0,
            |ui| {
                if ios_button(ui, &mut self.springs, "skin_upload", "Upload PNG", ButtonTone::PrimaryPill, CTA_PILL_SIZE, true).clicked() {
                    do_upload = true;
                }
            },
        );
        ui.add_space(10.0);

        if do_upload {
            let mut dialog = rfd::FileDialog::new().add_filter("Minecraft Skin PNG", &["png"]);
            if let Some(start) = closest_existing_dir(&default_skins_dir()) {
                dialog = dialog.set_directory(start);
            }
            if let Some(src) = dialog.pick_file() {
                match import_skin_png(&src) {
                    Ok(imported) => {
                        let fname = imported
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        self.settings.skin_path = imported.path.to_string_lossy().into_owned();
                        self.save_current_settings();
                        self.refresh_skins();
                        // Force texture reload even if re-uploading the same filename
                        self.skin_preview_key = (String::new(), false);
                        self.sync_skin_preview(ctx);
                        let msg = if let Some((dw, dh)) = imported.converted_size {
                            let (ow, oh) = imported.original_size;
                            format!("Active skin: {fname} (auto-converted {ow}×{oh} → {dw}×{dh})")
                        } else {
                            format!("Active skin updated: {fname}")
                        };
                        self.skin_notice = Some((msg.clone(), false));
                        self.notify(format!("Skin applied: {fname}"), GREEN);
                        Self::push_log(&self.shared, format!("[OK] {msg}"));
                        Self::set_status(&self.shared, msg, None);
                    }
                    Err(err) => {
                        self.skin_notice = Some((err.clone(), true));
                        self.notify("Skin upload failed", RED);
                        Self::push_log(&self.shared, format!("[WARN] Skin upload failed: {err}"));
                        Self::set_status(&self.shared, err, None);
                    }
                }
            }
        }

        if let Some((msg, is_err)) = &self.skin_notice {
            let accent = if *is_err { RED } else { GREEN };
            egui::Frame::new()
                .fill(with_alpha(accent, 30))
                .stroke(Stroke::new(1.0_f32, with_alpha(accent, 96)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        status_dot(ui, accent);
                        ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(theme::active().ink_primary)).wrap());
                    });
                });
            ui.add_space(10.0);
        }

        let mut model = if self.settings.skin_slim {
            SkinModel::Slim
        } else {
            SkinModel::Classic
        };
        let mut select_skin: Option<PathBuf> = None;
        let mut delete_skin: Option<PathBuf> = None;
        let mut reset_skin = false;
        let mut refresh_skins = false;

        let wide = ui.available_width() >= 620.0;

        let render_preview_card = |ui: &mut egui::Ui,
                                   springs: &mut SpringBank,
                                   preview: Option<&TextureHandle>,
                                   active_path: &str,
                                   model: &mut SkinModel,
                                   reset_skin: &mut bool| {
            full_surface_card(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    if let Some(tex) = preview {
                        egui::Frame::new()
                            .fill(theme::active().input_bg)
                            .stroke(Stroke::new(1.0_f32, HAIRLINE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                ui.image((tex.id(), Vec2::new(172.0, 152.0)));
                            });
                        ui.add_space(4.0);
                        ui.label(RichText::new("Front  ·  Back").size(10.5).color(theme::active().ink_tertiary));
                    } else {
                        egui::Frame::new()
                            .fill(theme::active().input_bg)
                            .stroke(Stroke::new(1.0_f32, HAIRLINE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(24, 54))
                            .show(ui, |ui| {
                                ui.label(RichText::new("Default Skin").size(13.0).strong().color(theme::active().ink_secondary));
                                ui.add_space(4.0);
                                ui.label(RichText::new("Upload a 64×64 PNG").size(11.5).color(theme::active().ink_tertiary));
                            });
                    }

                    ui.add_space(8.0);
                    let active_name = if active_path.trim().is_empty() {
                        "Using Horizon default skin".to_owned()
                    } else {
                        std::path::Path::new(active_path)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Custom skin")
                            .to_owned()
                    };
                    ui.add(egui::Label::new(RichText::new(active_name).size(13.0).strong().color(theme::active().ink_primary)).truncate());
                    ui.add_space(8.0);

                    ios_segmented(
                        ui,
                        springs,
                        "skin_model_seg",
                        model,
                        &[(SkinModel::Classic, "Classic"), (SkinModel::Slim, "Slim")],
                        94.0,
                    );
                    ui.add_space(8.0);
                    if ios_button(
                        ui,
                        springs,
                        "skin_reset",
                        "Reset Default",
                        ButtonTone::ChipSoft,
                        Vec2::new(116.0, 26.0),
                        !active_path.trim().is_empty(),
                    )
                    .clicked()
                    {
                        *reset_skin = true;
                    }
                    ui.add_space(4.0);
                });
            });
        };

        let render_library_card = |ui: &mut egui::Ui,
                                   springs: &mut SpringBank,
                                   skins: &[SkinEntry],
                                   active_path: &str,
                                   shared: &Arc<Mutex<SharedWorker>>,
                                   select_skin: &mut Option<PathBuf>,
                                   delete_skin: &mut Option<PathBuf>,
                                   refresh_skins: &mut bool| {
            full_grouped_card(ui, |ui| {
                ui.add_space(6.0);
                let hdr = SplitRow::new(ui, 28.0, ROW_CHIP_SIZE.x + 42.0);
                hdr.left(ui, |ui, _| {
                    ui.label(
                        RichText::new(format!("SAVED SKINS ({})", skins.len()))
                            .size(10.5)
                            .strong()
                            .color(theme::active().ink_tertiary),
                    );
                });
                hdr.right(ui, |ui| {
                    if icon_refresh_button(ui, springs, "skins_ref", true)
                        .on_hover_text("Rescan skins folder")
                        .clicked()
                    {
                        *refresh_skins = true;
                    }
                    if ios_button(ui, springs, "skins_open", "Open", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked()
                        && let Err(err) = open_folder_in_explorer(&default_skins_dir())
                    {
                        Self::set_status(shared, err, None);
                    }
                });
                ui.add_space(6.0);
                hairline_divider(ui);

                if skins.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No custom skins yet").size(13.5).strong().color(theme::active().ink_primary));
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("Click 'Upload PNG' to import a 64×64 or 64×32 Minecraft skin.")
                                    .size(12.0)
                                    .color(theme::active().ink_secondary),
                            )
                            .wrap(),
                        );
                    });
                    ui.add_space(28.0);
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            scroll_content(ui, |ui| {
                                for (idx, s) in skins.iter().enumerate() {
                                    if idx > 0 {
                                        hairline_divider(ui);
                                    }
                                    let is_active = s.path.to_string_lossy().eq_ignore_ascii_case(active_path);
                                    ui.add_space(5.0);
                                    let right_w = ROW_CHIP_SIZE.x * 2.0 + 16.0;
                                    let row = SplitRow::new(ui, 28.0, right_w);
                                    row.paint_hover(ui, springs, ("skin_row", idx));
                                    row.left(ui, |ui, left_w| {
                                        status_dot(ui, if is_active { GREEN } else { TEXT_TERTIARY });
                                        left_label(
                                            ui,
                                            (left_w - 18.0).max(50.0),
                                            RichText::new(&s.name).size(12.5).strong().color(theme::active().ink_primary),
                                        );
                                    });
                                    row.right(ui, |ui| {
                                        if ios_button(ui, springs, ("skin_del", idx), "Delete", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked() {
                                            *delete_skin = Some(s.path.clone());
                                        }
                                        let (lbl, tone) = if is_active {
                                            ("Active", ButtonTone::ChipSoft)
                                        } else {
                                            ("Use", ButtonTone::Chip)
                                        };
                                        if ios_button(ui, springs, ("skin_use", idx), lbl, tone, ROW_CHIP_SIZE, !is_active).clicked() {
                                            *select_skin = Some(s.path.clone());
                                        }
                                    });
                                    ui.add_space(5.0);
                                }
                            });
                        });
                }
            });
        };

        if wide {
            let total_w = ui.available_width();
            let avail_h = ui.available_height();
            let left_col_w = 248.0_f32;
            let gap = 14.0_f32;
            let right_col_w = (total_w - left_col_w - gap).max(200.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_col_w, avail_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        render_preview_card(
                            ui,
                            &mut self.springs,
                            self.skin_preview.as_ref(),
                            &self.settings.skin_path,
                            &mut model,
                            &mut reset_skin,
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_col_w, avail_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        render_library_card(
                            ui,
                            &mut self.springs,
                            &self.skins,
                            &self.settings.skin_path,
                            &self.shared,
                            &mut select_skin,
                            &mut delete_skin,
                            &mut refresh_skins,
                        );
                    },
                );
            });
        } else {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                scroll_content(ui, |ui| {
                    render_preview_card(
                        ui,
                        &mut self.springs,
                        self.skin_preview.as_ref(),
                        &self.settings.skin_path,
                        &mut model,
                        &mut reset_skin,
                    );
                    ui.add_space(10.0);
                    render_library_card(
                        ui,
                        &mut self.springs,
                        &self.skins,
                        &self.settings.skin_path,
                        &self.shared,
                        &mut select_skin,
                        &mut delete_skin,
                        &mut refresh_skins,
                    );
                });
            });
        }

        if refresh_skins {
            self.refresh_skins();
            self.skin_preview_key = (String::new(), false);
            self.sync_skin_preview(ctx);
            self.notify("Rescanned saved skins", ACCENT);
        }
        let new_slim = matches!(model, SkinModel::Slim);
        if new_slim != self.settings.skin_slim {
            self.settings.skin_slim = new_slim;
            self.save_current_settings();
            self.sync_skin_preview(ctx);
            self.notify(if new_slim { "Switched to Slim arms" } else { "Switched to Classic arms" }, ACCENT);
        }
        if reset_skin {
            self.settings.skin_path.clear();
            self.save_current_settings();
            self.sync_skin_preview(ctx);
            self.skin_notice = Some(("Reset to default Horizon skin".to_owned(), false));
            self.notify("Reset to default skin", ACCENT);
            Self::set_status(&self.shared, "Reset to default Horizon skin", None);
        } else if let Some(path) = select_skin {
            let fname = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.settings.skin_path = path.to_string_lossy().into_owned();
            self.save_current_settings();
            self.skin_preview_key = (String::new(), false);
            self.sync_skin_preview(ctx);
            self.skin_notice = Some((format!("Active skin: {fname}"), false));
            self.notify(format!("Selected skin: {fname}"), GREEN);
            Self::set_status(&self.shared, "Custom skin selected", None);
        } else if let Some(path) = delete_skin {
            if self.settings.skin_path.eq_ignore_ascii_case(&path.to_string_lossy()) {
                self.settings.skin_path.clear();
                self.save_current_settings();
            }
            let _ = std::fs::remove_file(&path);
            self.refresh_skins();
            self.skin_preview_key = (String::new(), false);
            self.sync_skin_preview(ctx);
            self.notify("Skin removed", AMBER);
        }
    }

    // ── Shaders & Resource Packs Tab ────────────────────────────────────────

    fn ui_packs_tab(&mut self, ui: &mut egui::Ui) {
        let game_dir = PathBuf::from(&self.settings.game_dir);
        let mut do_add = false;

        let active_shader_count = self.shaders.iter().filter(|s| s.enabled).count();
        let active_rp_count = self.resource_packs.iter().filter(|r| r.enabled).count();
        let active_dp_count = self.data_packs.iter().filter(|d| d.enabled).count();

        let (cta_lbl, sub, cta_enabled) = match self.pack_subtab {
            PackSubTab::Shaders => (
                "+ Add Shader",
                "Install & switch Horizon (.hshader) or classic (.zip) shader packs.",
                true,
            ),
            PackSubTab::ResourcePacks => (
                "+ Add Pack",
                "Manage Minecraft resource packs and load order priority in options.txt.",
                true,
            ),
            PackSubTab::DataPacks => (
                "+ Add Data Pack",
                "Install & toggle per-world Minecraft data packs in saves/<world>/datapacks/.",
                !self.selected_world.is_empty(),
            ),
        };
        page_header(ui, "Packs & shaders", sub, CTA_PILL_SIZE.x + 126.0, |ui| {
            if ios_button(
                ui,
                &mut self.springs,
                "packs_add",
                cta_lbl,
                ButtonTone::PrimaryPill,
                Vec2::new(CTA_PILL_SIZE.x + 12.0, CTA_PILL_SIZE.y),
                cta_enabled,
            )
            .clicked()
            {
                do_add = true;
            }
            if ios_button(
                ui,
                &mut self.springs,
                "packs_browse_online",
                "Browse Online",
                ButtonTone::Chip,
                Vec2::new(102.0, 26.0),
                true,
            )
            .clicked()
            {
                self.catalog_kind = match self.pack_subtab {
                    PackSubTab::Shaders => CatalogKindFilter::Shaders,
                    PackSubTab::ResourcePacks => CatalogKindFilter::ResourcePacks,
                    PackSubTab::DataPacks => CatalogKindFilter::DataPacks,
                };
                self.mods_subtab = ModsSubTab::Browse;
                self.switch_tab(Tab::Mods);
            }
        });
        ui.add_space(10.0);

        if do_add {
            match self.pack_subtab {
                PackSubTab::Shaders => {
                    let mut dialog = rfd::FileDialog::new()
                        .add_filter("Shader Pack", &["zip", "hshader"]);
                    if let Some(start) = closest_existing_dir(&game_dir.join("shaderpacks")) {
                        dialog = dialog.set_directory(start);
                    }
                    if let Some(files) = dialog.pick_files() {
                        let mut added = 0usize;
                        for src in files {
                            if import_shader_pack(&game_dir, &src).is_ok() {
                                added += 1;
                            }
                        }
                        if added > 0 {
                            let msg = if added == 1 {
                                "Added 1 shader pack".to_owned()
                            } else {
                                format!("Added {added} shader packs")
                            };
                            self.notify(msg.clone(), GREEN);
                            Self::set_status(&self.shared, msg, None);
                            self.refresh_packs();
                        }
                    }
                }
                PackSubTab::ResourcePacks => {
                    let mut dialog = rfd::FileDialog::new().add_filter("Resource Pack", &["zip"]);
                    if let Some(start) = closest_existing_dir(&game_dir.join("resourcepacks")) {
                        dialog = dialog.set_directory(start);
                    }
                    if let Some(files) = dialog.pick_files() {
                        let mut added = 0usize;
                        for src in files {
                            if import_resource_pack(&game_dir, &src).is_ok() {
                                added += 1;
                            }
                        }
                        if added > 0 {
                            let msg = if added == 1 {
                                "Added 1 resource pack".to_owned()
                            } else {
                                format!("Added {added} resource packs")
                            };
                            self.notify(msg.clone(), GREEN);
                            Self::set_status(&self.shared, msg, None);
                            self.refresh_packs();
                        }
                    }
                }
                PackSubTab::DataPacks => {
                    if let Some(world) = self.worlds.iter().find(|w| w.folder == self.selected_world).cloned() {
                        let mut dialog = rfd::FileDialog::new().add_filter("Data Pack", &["zip"]);
                        if let Some(start) = closest_existing_dir(&world.path.join("datapacks")) {
                            dialog = dialog.set_directory(start);
                        }
                        if let Some(files) = dialog.pick_files() {
                            let mut added = 0usize;
                            for src in files {
                                if import_data_pack(&world.path, &src).is_ok() {
                                    added += 1;
                                }
                            }
                            if added > 0 {
                                let msg = if added == 1 {
                                    format!("Added 1 data pack to {}", world.folder)
                                } else {
                                    format!("Added {added} data packs to {}", world.folder)
                                };
                                self.notify(msg.clone(), GREEN);
                                Self::set_status(&self.shared, msg, None);
                                self.refresh_packs();
                            }
                        }
                    }
                }
            }
        }

        // Toolbar card: 3-way Segmented switcher + Open + Refresh + Search & Filter
        let open_dir = match self.pack_subtab {
            PackSubTab::Shaders => game_dir.join("shaderpacks"),
            PackSubTab::ResourcePacks => game_dir.join("resourcepacks"),
            PackSubTab::DataPacks => self
                .worlds
                .iter()
                .find(|w| w.folder == self.selected_world)
                .map(|w| w.path.join("datapacks"))
                .unwrap_or_else(|| game_dir.join("saves")),
        };

        full_grouped_card(ui, |ui| {
            ui.add_space(4.0);
            let shaders_lbl = format!("Shaders ({}/{})", active_shader_count, self.shaders.len());
            let rp_lbl = format!("Resource Packs ({}/{})", active_rp_count, self.resource_packs.len());
            let dp_lbl = format!("Data Packs ({}/{})", active_dp_count, self.data_packs.len());

            let stacked = ui.available_width() < 640.0;
            if stacked {
                ios_segmented(
                    ui,
                    &mut self.springs,
                    "packs_sub_seg",
                    &mut self.pack_subtab,
                    &[
                        (PackSubTab::Shaders, &shaders_lbl),
                        (PackSubTab::ResourcePacks, &rp_lbl),
                        (PackSubTab::DataPacks, &dp_lbl),
                    ],
                    118.0,
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ios_button(ui, &mut self.springs, "packs_open", "Open Folder", ButtonTone::ChipSoft, Vec2::new(96.0, 28.0), true).clicked() {
                        let _ = std::fs::create_dir_all(&open_dir);
                        if let Err(err) = open_folder_in_explorer(&open_dir) {
                            Self::set_status(&self.shared, err, None);
                        }
                    }
                    if icon_refresh_button(ui, &mut self.springs, "packs_ref", true)
                        .on_hover_text("Rescan packs & worlds")
                        .clicked()
                    {
                        self.refresh_packs();
                        self.notify("Rescanned packs", ACCENT);
                    }
                });
            } else {
                let row = SplitRow::new(ui, 32.0, 136.0);
                row.left(ui, |ui, _| {
                    ios_segmented(
                        ui,
                        &mut self.springs,
                        "packs_sub_seg",
                        &mut self.pack_subtab,
                        &[
                            (PackSubTab::Shaders, &shaders_lbl),
                            (PackSubTab::ResourcePacks, &rp_lbl),
                            (PackSubTab::DataPacks, &dp_lbl),
                        ],
                        136.0,
                    );
                });
                row.right(ui, |ui| {
                    if icon_refresh_button(ui, &mut self.springs, "packs_ref", true)
                        .on_hover_text("Rescan packs & worlds")
                        .clicked()
                    {
                        self.refresh_packs();
                        self.notify("Rescanned packs", ACCENT);
                    }
                    if ios_button(ui, &mut self.springs, "packs_open", "Open Folder", ButtonTone::ChipSoft, Vec2::new(96.0, 28.0), true).clicked() {
                        let _ = std::fs::create_dir_all(&open_dir);
                        if let Err(err) = open_folder_in_explorer(&open_dir) {
                            Self::set_status(&self.shared, err, None);
                        }
                    }
                });
            }
            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            // Search + Status filter row
            let filter_row = SplitRow::new(ui, 32.0, 210.0);
            filter_row.left(ui, |ui, left_w| {
                let hint = match self.pack_subtab {
                    PackSubTab::Shaders => "Search shaders...",
                    PackSubTab::ResourcePacks => "Search resource packs or descriptions...",
                    PackSubTab::DataPacks => "Search data packs or descriptions...",
                };
                ui.add(
                    egui::TextEdit::singleline(&mut self.packs_search)
                        .margin(Margin::symmetric(10, 5))
                        .desired_width((left_w - 8.0).max(110.0))
                        .hint_text(hint),
                );
            });
            filter_row.right(ui, |ui| {
                ios_segmented(
                    ui,
                    &mut self.springs,
                    "packs_filter_seg",
                    &mut self.packs_filter,
                    &[
                        (FilterMode::All, "All"),
                        (FilterMode::Enabled, "Active"),
                        (FilterMode::Disabled, "Off"),
                    ],
                    60.0,
                );
            });
            ui.add_space(4.0);
        });
        ui.add_space(10.0);

        let query = self.packs_search.trim().to_ascii_lowercase();
        let filter = self.packs_filter;

        match self.pack_subtab {
            PackSubTab::Shaders => {
                let mut picked_change: Option<Option<String>> = None;
                let mut delete_path: Option<PathBuf> = None;

                // Active shader status banner
                let active_shader = self.shaders.iter().find(|s| s.enabled).map(|s| s.file.clone());
                full_surface_card(ui, |ui| {
                    let row = SplitRow::new(ui, 30.0, 96.0);
                    row.left(ui, |ui, left_w| {
                        status_dot(ui, if active_shader.is_some() { GREEN } else { TEXT_TERTIARY });
                        let txt = match &active_shader {
                            Some(name) => format!("Active shader: {name}"),
                            None => "Shaders off (vanilla rendering)".to_owned(),
                        };
                        left_label(
                            ui,
                            (left_w - 18.0).max(80.0),
                            RichText::new(txt).size(12.2).strong().color(theme::active().ink_primary),
                        );
                    });
                    row.right(ui, |ui| {
                        if active_shader.is_some()
                            && ios_button(ui, &mut self.springs, "sh_disable_all", "Disable", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked()
                        {
                            picked_change = Some(None);
                        }
                    });
                });
                ui.add_space(8.0);

                let filtered: Vec<&ShaderPackInfo> = self
                    .shaders
                    .iter()
                    .filter(|sp| {
                        let ok_filter = match filter {
                            FilterMode::All => true,
                            FilterMode::Enabled => sp.enabled,
                            FilterMode::Disabled => !sp.enabled,
                        };
                        let ok_q = query.is_empty()
                            || sp.file.to_ascii_lowercase().contains(&query)
                            || sp.kind.to_ascii_lowercase().contains(&query);
                        ok_filter && ok_q
                    })
                    .collect();

                if self.shaders.is_empty() {
                    full_surface_card(ui, |ui| {
                        ui.add_space(28.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No shader packs found").size(14.0).strong().color(theme::active().ink_primary));
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Click '+ Add Shader' or drag & drop .zip / .hshader packs here.")
                                        .size(12.0)
                                        .color(theme::active().ink_secondary),
                                )
                                .wrap(),
                            );
                        });
                        ui.add_space(28.0);
                    });
                } else if filtered.is_empty() {
                    full_surface_card(ui, |ui| {
                        ui.add_space(22.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No shaders match your filter").size(13.0).color(theme::active().ink_secondary));
                        });
                        ui.add_space(22.0);
                    });
                } else {
                    full_grouped_card(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                scroll_content(ui, |ui| {
                                    for (idx, sp) in filtered.iter().enumerate() {
                                        if idx > 0 {
                                            hairline_divider(ui);
                                        }
                                        ui.add_space(6.0);
                                        let right_w = ROW_CHIP_SIZE.x + 96.0;
                                        let row = SplitRow::new(ui, 30.0, right_w);
                                        row.paint_hover(ui, &mut self.springs, ("sh_row", &sp.file));
                                        row.left(ui, |ui, left_w| {
                                            let mut on = sp.enabled;
                                            if ios_toggle(ui, &mut self.springs, ("sh_sw", &sp.file), &mut on) {
                                                picked_change = Some(if on { Some(sp.file.clone()) } else { None });
                                            }
                                            ui.add_space(6.0);
                                            let sz = format_size_short(sp.size_bytes);
                                            let show_sz = left_w > 220.0;
                                            let name_w = if show_sz { (left_w - 118.0).max(70.0) } else { (left_w - 56.0).max(60.0) };
                                            left_label(
                                                ui,
                                                name_w,
                                                RichText::new(&sp.file).size(12.5).strong().color(theme::active().ink_primary),
                                            );
                                            if show_sz {
                                                ui.label(RichText::new(sz).size(11.0).color(theme::active().ink_tertiary));
                                            }
                                        });
                                        row.right(ui, |ui| {
                                            if ios_button(ui, &mut self.springs, ("sh_del", &sp.file), "Delete", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked() {
                                                delete_path = Some(sp.path.clone());
                                            }
                                            let col = if sp.kind == "horizon" { ACCENT } else { GREEN };
                                            pill_badge(ui, &sp.kind.to_ascii_uppercase(), col);
                                        });
                                        ui.add_space(6.0);
                                    }
                                });
                            });
                    });
                }

                if let Some(new_pick) = picked_change {
                    if let Err(err) = set_picked_shader_pack(&game_dir, new_pick.as_deref()) {
                        Self::set_status(&self.shared, err, None);
                    } else {
                        let msg = match new_pick {
                            Some(name) => format!("Shader enabled: {name}"),
                            None => "Shaders disabled".to_owned(),
                        };
                        self.notify(msg.clone(), GREEN);
                        Self::set_status(&self.shared, msg, None);
                        self.refresh_packs();
                    }
                }
                if let Some(p) = delete_path {
                    let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                    self.notify("Deleted shader pack", TEXT_SECONDARY);
                    self.refresh_packs();
                }
            }
            PackSubTab::ResourcePacks => {
                let mut toggle_rp: Option<(String, bool)> = None;
                let mut move_rp: Option<(String, bool)> = None;
                let mut delete_path: Option<PathBuf> = None;

                let enabled_total = self.resource_packs.iter().filter(|r| r.enabled).count();
                let filtered: Vec<&ResourcePackInfo> = self
                    .resource_packs
                    .iter()
                    .filter(|rp| {
                        let ok_filter = match filter {
                            FilterMode::All => true,
                            FilterMode::Enabled => rp.enabled,
                            FilterMode::Disabled => !rp.enabled,
                        };
                        let ok_q = query.is_empty()
                            || rp.file.to_ascii_lowercase().contains(&query)
                            || rp.description.to_ascii_lowercase().contains(&query);
                        ok_filter && ok_q
                    })
                    .collect();

                if self.resource_packs.is_empty() {
                    full_surface_card(ui, |ui| {
                        ui.add_space(28.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No resource packs found").size(14.0).strong().color(theme::active().ink_primary));
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Click '+ Add Pack' or drag & drop .zip packs into resourcepacks/.")
                                        .size(12.0)
                                        .color(theme::active().ink_secondary),
                                )
                                .wrap(),
                            );
                        });
                        ui.add_space(28.0);
                    });
                } else if filtered.is_empty() {
                    full_surface_card(ui, |ui| {
                        ui.add_space(22.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No resource packs match your filter").size(13.0).color(theme::active().ink_secondary));
                        });
                        ui.add_space(22.0);
                    });
                } else {
                    full_grouped_card(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                scroll_content(ui, |ui| {
                                    for (idx, rp) in filtered.iter().enumerate() {
                                        if idx > 0 {
                                            hairline_divider(ui);
                                        }
                                        ui.add_space(6.0);
                                        let right_w = if rp.enabled {
                                            ROW_CHIP_SIZE.x + 152.0
                                        } else {
                                            ROW_CHIP_SIZE.x + 88.0
                                        };
                                        let row = SplitRow::new(ui, 46.0, right_w);
                                        row.paint_hover(ui, &mut self.springs, ("rp_row", &rp.file));
                                        row.left(ui, |ui, _| {
                                            let mut on = rp.enabled;
                                            if ios_toggle(ui, &mut self.springs, ("rp_sw", &rp.file), &mut on) {
                                                toggle_rp = Some((rp.file.clone(), on));
                                            }
                                            ui.add_space(8.0);
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                ui.horizontal(|ui| {
                                                    if let Some(prio) = rp.priority {
                                                        ui.label(
                                                            RichText::new(format!("#{}", prio + 1))
                                                                .size(11.0)
                                                                .strong()
                                                                .color(theme::active().accent_soft),
                                                        );
                                                    }
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&rp.file)
                                                                .size(12.5)
                                                                .strong()
                                                                .color(theme::active().ink_primary),
                                                        )
                                                        .truncate(),
                                                    );
                                                    ui.label(
                                                        RichText::new(format_size_short(rp.size_bytes))
                                                            .size(10.8)
                                                            .color(theme::active().ink_tertiary),
                                                    );
                                                });
                                                let subtitle = if !rp.has_mcmeta {
                                                    "Missing pack.mcmeta (may not be a Minecraft resource pack)".to_owned()
                                                } else if !rp.description.is_empty() {
                                                    rp.description.clone()
                                                } else {
                                                    "Minecraft resource pack".to_owned()
                                                };
                                                let sub_col = if rp.has_mcmeta { TEXT_SECONDARY } else { AMBER };
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(subtitle).size(11.0).color(sub_col),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                        });
                                        row.right(ui, |ui| {
                                            if ios_button(ui, &mut self.springs, ("rp_del", &rp.file), "Delete", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked() {
                                                delete_path = Some(rp.path.clone());
                                            }
                                            if rp.enabled {
                                                let prio = rp.priority.unwrap_or(0);
                                                let can_down = prio + 1 < enabled_total;
                                                let can_up = prio > 0;
                                                if ios_button(ui, &mut self.springs, ("rp_dn", &rp.file), "v", ButtonTone::ChipSoft, Vec2::new(26.0, 26.0), can_down)
                                                    .on_hover_text("Lower priority")
                                                    .clicked()
                                                {
                                                    move_rp = Some((rp.file.clone(), false));
                                                }
                                                if ios_button(ui, &mut self.springs, ("rp_up", &rp.file), "^", ButtonTone::ChipSoft, Vec2::new(26.0, 26.0), can_up)
                                                    .on_hover_text("Raise priority")
                                                    .clicked()
                                                {
                                                    move_rp = Some((rp.file.clone(), true));
                                                }
                                            }
                                            let badge_col = if rp.has_mcmeta { ACCENT } else { AMBER };
                                            pill_badge(ui, &rp.kind.to_ascii_uppercase(), badge_col);
                                        });
                                        ui.add_space(6.0);
                                    }
                                });
                            });
                    });
                }

                if let Some((file, on)) = toggle_rp {
                    if let Err(err) = set_resource_pack_enabled(&game_dir, &file, on) {
                        Self::set_status(&self.shared, err, None);
                        self.notify("Could not update pack", RED);
                    } else {
                        self.notify(
                            if on { format!("Enabled {file}") } else { format!("Disabled {file}") },
                            if on { GREEN } else { TEXT_SECONDARY },
                        );
                        self.refresh_packs();
                    }
                }
                if let Some((file, up)) = move_rp {
                    if let Err(err) = move_resource_pack(&game_dir, &file, up) {
                        Self::set_status(&self.shared, err, None);
                    } else {
                        self.refresh_packs();
                    }
                }
                if let Some(p) = delete_path {
                    let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                    self.notify("Deleted resource pack", TEXT_SECONDARY);
                    self.refresh_packs();
                }
            }
            PackSubTab::DataPacks => {
                // World selector card
                let mut world_changed = false;
                full_surface_card(ui, |ui| {
                    if self.worlds.is_empty() {
                        ui.horizontal(|ui| {
                            status_dot(ui, AMBER);
                            ui.label(
                                RichText::new("No worlds found in saves/. Launch Horizon and create a world first.")
                                    .size(12.2)
                                    .color(theme::active().ink_secondary),
                            );
                        });
                    } else {
                        let row = SplitRow::new(ui, 28.0, 120.0);
                        row.left(ui, |ui, _| {
                            ui.label(RichText::new("World:").size(12.5).strong().color(theme::active().ink_primary));
                            ui.add_space(6.0);
                            egui::ComboBox::from_id_salt("datapacks_world_select")
                                .width(240.0)
                                .selected_text(if self.selected_world.is_empty() {
                                    "Select a world".to_owned()
                                } else {
                                    self.selected_world.clone()
                                })
                                .show_ui(ui, |ui| {
                                    for w in &self.worlds {
                                        let label = format!("{} ({})", w.folder, w.datapack_count);
                                        if ui
                                            .selectable_label(self.selected_world == w.folder, label)
                                            .clicked()
                                        {
                                            self.selected_world = w.folder.clone();
                                            world_changed = true;
                                        }
                                    }
                                });
                        });
                        row.right(ui, |ui| {
                            let cnt = format!("{} pack(s)", self.data_packs.len());
                            pill_badge(ui, &cnt, ACCENT);
                        });
                    }
                });
                if world_changed {
                    self.refresh_data_packs();
                }
                ui.add_space(8.0);

                if !self.worlds.is_empty() {
                    let mut toggle_dp: Option<(DataPackInfo, bool)> = None;
                    let mut delete_dp: Option<DataPackInfo> = None;

                    let filtered: Vec<&DataPackInfo> = self
                        .data_packs
                        .iter()
                        .filter(|dp| {
                            let ok_filter = match filter {
                                FilterMode::All => true,
                                FilterMode::Enabled => dp.enabled,
                                FilterMode::Disabled => !dp.enabled,
                            };
                            let ok_q = query.is_empty()
                                || dp.display_name.to_ascii_lowercase().contains(&query)
                                || dp.description.to_ascii_lowercase().contains(&query);
                            ok_filter && ok_q
                        })
                        .collect();

                    if self.data_packs.is_empty() {
                        full_surface_card(ui, |ui| {
                            ui.add_space(28.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(format!("No data packs in '{}'", self.selected_world))
                                        .size(14.0)
                                        .strong()
                                        .color(theme::active().ink_primary),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new("Click '+ Add Data Pack' or drag & drop .zip data packs here.")
                                            .size(12.0)
                                            .color(theme::active().ink_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                            ui.add_space(28.0);
                        });
                    } else if filtered.is_empty() {
                        full_surface_card(ui, |ui| {
                            ui.add_space(22.0);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("No data packs match your filter").size(13.0).color(theme::active().ink_secondary));
                            });
                            ui.add_space(22.0);
                        });
                    } else {
                        full_grouped_card(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    scroll_content(ui, |ui| {
                                        for (idx, dp) in filtered.iter().enumerate() {
                                            if idx > 0 {
                                                hairline_divider(ui);
                                            }
                                            ui.add_space(6.0);
                                            let right_w = ROW_CHIP_SIZE.x + 92.0;
                                            let row = SplitRow::new(ui, 46.0, right_w);
                                            row.paint_hover(ui, &mut self.springs, ("dp_row", &dp.file));
                                            row.left(ui, |ui, _| {
                                                let mut on = dp.enabled;
                                                if ios_toggle(ui, &mut self.springs, ("dp_sw", &dp.file), &mut on) {
                                                    toggle_dp = Some(((*dp).clone(), on));
                                                }
                                                ui.add_space(8.0);
                                                ui.vertical(|ui| {
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    ui.horizontal(|ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&dp.display_name)
                                                                    .size(12.5)
                                                                    .strong()
                                                                    .color(theme::active().ink_primary),
                                                            )
                                                            .truncate(),
                                                        );
                                                        ui.label(
                                                            RichText::new(format_size_short(dp.size_bytes))
                                                                .size(10.8)
                                                                .color(theme::active().ink_tertiary),
                                                        );
                                                    });
                                                    let subtitle = if !dp.has_mcmeta {
                                                        "Missing pack.mcmeta".to_owned()
                                                    } else if !dp.description.is_empty() {
                                                        dp.description.clone()
                                                    } else {
                                                        "World data pack".to_owned()
                                                    };
                                                    let sub_col = if dp.has_mcmeta { TEXT_SECONDARY } else { AMBER };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(subtitle).size(11.0).color(sub_col),
                                                        )
                                                        .truncate(),
                                                    );
                                                });
                                            });
                                            row.right(ui, |ui| {
                                                if ios_button(ui, &mut self.springs, ("dp_del", &dp.file), "Delete", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked() {
                                                    delete_dp = Some((*dp).clone());
                                                }
                                                let col = if dp.enabled { GREEN } else { TEXT_TERTIARY };
                                                pill_badge(ui, &dp.kind.to_ascii_uppercase(), col);
                                            });
                                            ui.add_space(6.0);
                                        }
                                    });
                                });
                        });
                    }

                    if let Some((dp, on)) = toggle_dp {
                        match set_data_pack_enabled(&dp, on) {
                            Ok(_) => {
                                self.notify(
                                    if on {
                                        format!("Enabled data pack {}", dp.display_name)
                                    } else {
                                        format!("Disabled data pack {}", dp.display_name)
                                    },
                                    if on { GREEN } else { TEXT_SECONDARY },
                                );
                                self.refresh_packs();
                            }
                            Err(err) => {
                                Self::set_status(&self.shared, err, None);
                                self.notify("Could not toggle data pack", RED);
                            }
                        }
                    }
                    if let Some(dp) = delete_dp {
                        if let Err(err) = delete_data_pack(&dp) {
                            Self::set_status(&self.shared, err, None);
                            self.notify("Could not delete data pack", RED);
                        } else {
                            self.notify(format!("Deleted {}", dp.display_name), TEXT_SECONDARY);
                            self.refresh_packs();
                        }
                    }
                }
            }
        }
    }

    fn toggle_lan_mod_hosting(&mut self, enable: bool) {
        if enable {
            if self.lan_host.is_some() {
                return;
            }
            let game_dir = PathBuf::from(&self.settings.game_dir);
            let name = if self.settings.username.trim().is_empty() {
                "Player".to_owned()
            } else {
                self.settings.username.trim().to_owned()
            };
            match LanModHost::start(game_dir, name, LAN_SYNC_PORT) {
                Ok(host) => {
                    self.lan_hosting_flag.store(true, Ordering::Relaxed);
                    self.lan_host = Some(host);
                    let msg = format!("Sharing enabled .hmod mods on LAN port {LAN_SYNC_PORT}.");
                    Self::push_log(&self.shared, format!("[OK] {msg}"));
                    self.notify("Sharing mods & skins on LAN", GREEN);
                    if let Ok(mut g) = self.shared.lock() {
                        g.lan_sync_notice = Some((msg, false));
                    }
                }
                Err(err) => {
                    self.lan_hosting_flag.store(false, Ordering::Relaxed);
                    Self::push_log(&self.shared, format!("[ERROR] {err}"));
                    self.notify("Could not start LAN sharing", RED);
                    if let Ok(mut g) = self.shared.lock() {
                        g.lan_sync_notice = Some((err, true));
                    }
                }
            }
        } else if let Some(host) = self.lan_host.take() {
            host.stop();
            self.lan_hosting_flag.store(false, Ordering::Relaxed);
            Self::push_log(&self.shared, "Stopped sharing LAN mods.");
            self.notify("Stopped LAN sharing", TEXT_SECONDARY);
            if let Ok(mut g) = self.shared.lock() {
                g.lan_sync_notice = None;
            }
        }
    }

    fn spawn_check_lan_host(&mut self, ctx: egui::Context, host_ip: String, port: u16, manual: bool) {
        if let Ok(mut g) = self.shared.lock() {
            if g.lan_probing || g.busy {
                return;
            }
            g.lan_probing = true;
            if manual {
                g.lan_sync_notice = Some((format!("Checking LAN host {host_ip}..."), false));
            }
        }
        let shared = Arc::clone(&self.shared);
        let game_dir = PathBuf::from(&self.settings.game_dir);
        thread::spawn(move || {
            match fetch_host_manifest(&host_ip, port) {
                Ok(manifest) => {
                    let diff = compute_sync_diff(&game_dir, &manifest);
                    if let Ok(mut g) = shared.lock() {
                        g.lan_probing = false;
                        if diff.is_in_sync() {
                            if manual {
                                g.lan_sync_notice = Some((
                                    format!(
                                        "Your mods already match {} ({host_ip}) — ready to join LAN!",
                                        manifest.host_name
                                    ),
                                    false,
                                ));
                            }
                        } else {
                            g.lan_sync_notice = None;
                            g.pending_lan_sync = Some(PendingLanSync {
                                host_ip: host_ip.clone(),
                                manifest,
                                diff,
                            });
                        }
                    }
                }
                Err(err) => {
                    if let Ok(mut g) = shared.lock() {
                        g.lan_probing = false;
                        if manual {
                            g.lan_sync_notice = Some((err, true));
                        }
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_apply_lan_sync(&mut self, ctx: egui::Context, pending: PendingLanSync) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.05;
            g.status = format!("Syncing LAN mods from {}...", pending.manifest.host_name);
            g.pending_lan_sync = None;
            g.lan_sync_notice = None;
        }
        let shared = Arc::clone(&self.shared);
        let game_dir = PathBuf::from(&self.settings.game_dir);
        thread::spawn(move || {
            let on_progress = |msg: &str, frac: f32| {
                Self::set_status(&shared, msg, Some(frac));
                ctx.request_repaint();
            };
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };
            let res = apply_mod_sync(
                &game_dir,
                &pending.host_ip,
                &pending.manifest,
                &pending.diff,
                &on_progress,
                &on_log,
            );
            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.needs_refresh = true;
                match res {
                    Ok(()) => {
                        g.progress = 1.0;
                        g.status = "LAN mods synced!".to_owned();
                        g.lan_sync_notice = Some((
                            format!(
                                "Synced {} mod(s) from {} — ready to launch & join LAN!",
                                pending.manifest.mods.len(),
                                pending.manifest.host_name
                            ),
                            false,
                        ));
                    }
                    Err(err) => {
                        g.progress = 0.0;
                        g.status = format!("LAN sync failed: {err}");
                        g.lan_sync_notice = Some((err.clone(), true));
                        g.logs.push(redact_endpoints(&format!("[ERROR] {err}")));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn check_discovered_lan_hosts(&mut self, ctx: &egui::Context, busy: bool) {
        if self.lan_host.is_some() || busy {
            return;
        }
        let already_prompting = self
            .shared
            .lock()
            .map(|g| g.pending_lan_sync.is_some() || g.lan_probing)
            .unwrap_or(true);
        if already_prompting {
            return;
        }
        let hosts: Vec<DiscoveredHost> = self
            .discovered_lan_hosts
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        if hosts.is_empty() {
            return;
        }
        let local_fp = self.env_cache.local_mod_fingerprint.as_str();
        for h in hosts {
            let key = (h.ip.clone(), h.fingerprint.clone());
            if h.fingerprint == local_fp
                || self.dismissed_lan_hosts.contains(&key)
                || self.auto_probed_lan_hosts.contains(&key)
            {
                continue;
            }
            self.auto_probed_lan_hosts.insert(key);
            self.spawn_check_lan_host(ctx.clone(), h.ip, h.port, false);
            break;
        }
    }

    fn ui_lan_sync_modal(&mut self, ctx: &egui::Context, busy: bool) {
        let pending = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.pending_lan_sync.clone());
        let modal_t = self.springs.animate(
            ctx,
            Id::new("lan_modal_t"),
            if pending.is_some() { 1.0 } else { 0.0 },
            0.94,
            0.18,
        );
        let Some(pending) = pending else {
            return;
        };

        let screen = ctx.screen_rect();
        let backdrop_a = (185.0 * modal_t.clamp(0.0, 1.0)).round() as u8;
        egui::Area::new(Id::new("lan_sync_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 10, 20, backdrop_a),
                );
            });

        let mut accept = false;
        let mut dismiss = false;
        let base_w = (screen.width() - 48.0).clamp(320.0, 480.0);
        let modal_scale = 0.95 + 0.05 * modal_t.clamp(0.0, 1.0);
        let modal_w = base_w * modal_scale;
        let y_slide = (1.0 - modal_t.clamp(0.0, 1.0)) * 8.0;

        egui::Area::new(Id::new("lan_sync_modal"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::new(0.0, y_slide))
            .show(ctx, |ui| {
                ui.set_width(modal_w);
                egui::Frame::new()
                    .fill(theme::active().panel_bg)
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 66, 104)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            status_dot(ui, ACCENT);
                            ui.label(
                                RichText::new("LAN Mod Sync Required")
                                    .size(16.0)
                                    .strong()
                                    .color(theme::active().ink_primary),
                            );
                        });
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{} ({}) is hosting a LAN world with different mods. Download & match the required mods for LAN play?",
                                    pending.manifest.host_name, pending.host_ip
                                ))
                                .size(12.5)
                                .color(theme::active().ink_secondary),
                            )
                            .wrap(),
                        );
                        ui.add_space(12.0);

                        egui::Frame::new()
                            .fill(theme::active().input_bg)
                            .stroke(Stroke::new(1.0_f32, HAIRLINE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .max_height(160.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        if !pending.diff.to_download.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Download ({} · {})",
                                                    pending.diff.to_download.len(),
                                                    format_size_short(pending.diff.download_bytes())
                                                ))
                                                .size(11.0)
                                                .strong()
                                                .color(theme::active().live),
                                            );
                                            for m in &pending.diff.to_download {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "  + {} v{} ({})",
                                                        m.name,
                                                        m.version,
                                                        format_size_short(m.size_bytes)
                                                    ))
                                                    .size(12.0)
                                                    .color(theme::active().ink_primary),
                                                );
                                            }
                                            ui.add_space(4.0);
                                        }
                                        if !pending.diff.to_enable.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Enable local ({})",
                                                    pending.diff.to_enable.len()
                                                ))
                                                .size(11.0)
                                                .strong()
                                                .color(theme::active().accent_soft),
                                            );
                                            for id in &pending.diff.to_enable {
                                                ui.label(
                                                    RichText::new(format!("  • {id}"))
                                                        .size(12.0)
                                                        .color(theme::active().ink_primary),
                                                );
                                            }
                                            ui.add_space(4.0);
                                        }
                                        if !pending.diff.to_disable.is_empty() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Disable extra ({})",
                                                    pending.diff.to_disable.len()
                                                ))
                                                .size(11.0)
                                                .strong()
                                                .color(theme::active().warn),
                                            );
                                            for id in &pending.diff.to_disable {
                                                ui.label(
                                                    RichText::new(format!("  − {id}"))
                                                        .size(12.0)
                                                        .color(theme::active().ink_secondary),
                                                );
                                            }
                                        }
                                    });
                            });

                        ui.add_space(14.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ios_button(
                                ui,
                                &mut self.springs,
                                "lan_modal_sync",
                                "Download & Sync",
                                ButtonTone::PrimaryPill,
                                Vec2::new(146.0, 32.0),
                                !busy,
                            )
                            .clicked()
                            {
                                accept = true;
                            }
                            if ios_button(
                                ui,
                                &mut self.springs,
                                "lan_modal_skip",
                                "Not Now",
                                ButtonTone::ChipSoft,
                                Vec2::new(94.0, 32.0),
                                true,
                            )
                            .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
            });

        if accept {
            self.spawn_apply_lan_sync(ctx.clone(), pending);
        } else if dismiss {
            self.dismissed_lan_hosts
                .insert((pending.host_ip, pending.manifest.fingerprint));
            if let Ok(mut g) = self.shared.lock() {
                g.pending_lan_sync = None;
            }
        }
    }

    // ── Mods Tab ────────────────────────────────────────────────────────────

    fn drain_ready_mod_icons(&mut self, ctx: &egui::Context) {
        let batch: Vec<(String, Option<(u32, u32, Vec<u8>)>)> = self
            .ready_icons
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (id, decoded) in batch {
            let tex = decoded.map(|(w, h, rgba)| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                ctx.load_texture(format!("mod_icon_{id}"), img, egui::TextureOptions::LINEAR)
            });
            self.mod_icons.insert(id, tex);
        }
    }

    fn request_catalog_icon(&mut self, id: &str, url: &str) {
        if self.mod_icons.contains_key(id) || self.mod_icon_requested.contains(id) {
            return;
        }
        self.mod_icon_requested.insert(id.to_owned());
        let _ = self.icon_req_tx.send((
            id.to_owned(),
            url.trim().to_owned(),
            PathBuf::from(&self.settings.game_dir),
        ));
    }

    fn ensure_installed_mod_icon(&mut self, ctx: &egui::Context, m: &ModInfo, catalog: Option<&CatalogIndex>) {
        if self.mod_icons.contains_key(&m.mod_id) {
            return;
        }
        if let Some(png_bytes) = extract_hmod_icon_png(&m.path, &m.mod_id)
            && let Some((w, h, rgba)) = decode_png_rgba(&png_bytes)
        {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            let tex = ctx.load_texture(
                format!("mod_icon_{}", m.mod_id),
                img,
                egui::TextureOptions::LINEAR,
            );
            self.mod_icons.insert(m.mod_id.clone(), Some(tex));
            return;
        }
        let url = catalog
            .and_then(|c| c.projects.iter().find(|p| p.id == m.mod_id))
            .map(|p| p.icon.as_str())
            .unwrap_or("");
        self.request_catalog_icon(&m.mod_id, url);
    }

    fn spawn_catalog_fetch(&mut self, ctx: egui::Context) {
        if let Ok(mut g) = self.shared.lock() {
            if g.catalog_loading {
                return;
            }
            g.catalog_loading = true;
            g.catalog_error = None;
        }
        self.catalog_fetched_once = true;
        let shared = Arc::clone(&self.shared);
        let game_dir = PathBuf::from(&self.settings.game_dir);
        thread::spawn(move || {
            let res = fetch_catalog_index(&game_dir);
            if let Ok(mut g) = shared.lock() {
                g.catalog_loading = false;
                match res {
                    Ok((idx, online)) => {
                        g.catalog_index = Some(Arc::new(idx));
                        g.catalog_online = online;
                        g.catalog_error = None;
                    }
                    Err(err) => {
                        g.catalog_error = Some(err);
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_catalog_install(
        &mut self,
        ctx: egui::Context,
        project: CatalogProject,
        version: CatalogVersion,
    ) {
        if let Ok(mut g) = self.shared.lock() {
            if g.catalog_installing.is_some() {
                return;
            }
            g.catalog_installing = Some(project.id.clone());
            g.catalog_notice = None;
        }
        let shared = Arc::clone(&self.shared);
        let game_dir = PathBuf::from(&self.settings.game_dir);
        let world = if self.selected_world.is_empty() {
            None
        } else {
            Some(self.selected_world.clone())
        };
        thread::spawn(move || {
            let res = install_catalog_project(&game_dir, &project, &version, world.as_deref());
            if let Ok(mut g) = shared.lock() {
                g.catalog_installing = None;
                match res {
                    Ok(_) => {
                        g.catalog_notice =
                            Some((format!("Installed {} v{}", project.name, version.version), false));
                        g.catalog_needs_refresh = true;
                    }
                    Err(err) => {
                        g.catalog_notice = Some((err, true));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn is_catalog_project_installed(&self, p: &CatalogProject, v: &CatalogVersion) -> bool {
        match p.parsed_kind() {
            CatalogKind::Mod | CatalogKind::NativeMod => self
                .mods
                .iter()
                .any(|m| m.mod_id == p.id || m.file_name.eq_ignore_ascii_case(&v.file.name)),
            CatalogKind::ResourcePack => self
                .resource_packs
                .iter()
                .any(|r| r.file.eq_ignore_ascii_case(&v.file.name)),
            CatalogKind::Shader | CatalogKind::ShaderPack => self
                .shaders
                .iter()
                .any(|s| s.file.eq_ignore_ascii_case(&v.file.name)),
            CatalogKind::DataPack => self.data_packs.iter().any(|d| {
                d.file.eq_ignore_ascii_case(&v.file.name)
                    || d.file
                        .strip_suffix(".disabled")
                        .is_some_and(|s| s.eq_ignore_ascii_case(&v.file.name))
            }),
            _ => false,
        }
    }

    fn ui_catalog_browser(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.catalog_fetched_once {
            self.spawn_catalog_fetch(ctx.clone());
        }

        let (catalog, loading, online, error, installing, notice) = self
            .shared
            .lock()
            .map(|g| {
                (
                    g.catalog_index.clone(),
                    g.catalog_loading,
                    g.catalog_online,
                    g.catalog_error.clone(),
                    g.catalog_installing.clone(),
                    g.catalog_notice.clone(),
                )
            })
            .unwrap_or((None, false, false, None, None, None));

        let projects = catalog.as_ref().map(|c| c.projects.as_slice()).unwrap_or(&[]);
        let count_mods = projects.iter().filter(|p| p.parsed_kind() == CatalogKind::Mod).count();
        let count_native = projects.iter().filter(|p| p.parsed_kind() == CatalogKind::NativeMod).count();
        let count_shaders = projects
            .iter()
            .filter(|p| matches!(p.parsed_kind(), CatalogKind::Shader | CatalogKind::ShaderPack))
            .count();
        let count_rp = projects
            .iter()
            .filter(|p| p.parsed_kind() == CatalogKind::ResourcePack)
            .count();
        let count_dp = projects
            .iter()
            .filter(|p| p.parsed_kind() == CatalogKind::DataPack)
            .count();

        let mut do_refresh = false;
        full_grouped_card(ui, |ui| {
            ui.add_space(4.0);
            // Kind filter bar (matching playhorizon.dev/mods)
            let kind_row = SplitRow::new(ui, 28.0, 38.0);
            kind_row.left(ui, |ui, _| {
                egui::ScrollArea::horizontal()
                    .id_salt("cat_kinds_scroll")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let kinds = [
                                (CatalogKindFilter::All, format!("All ({})", projects.len())),
                                (CatalogKindFilter::Mods, format!("Mods ({count_mods})")),
                                (CatalogKindFilter::Native, format!("Native ({count_native})")),
                                (CatalogKindFilter::Shaders, format!("Shaders ({count_shaders})")),
                                (CatalogKindFilter::ResourcePacks, format!("Packs ({count_rp})")),
                                (CatalogKindFilter::DataPacks, format!("Data ({count_dp})")),
                            ];
                            for (k, lbl) in kinds {
                                let tone = if self.catalog_kind == k {
                                    ButtonTone::Chip
                                } else {
                                    ButtonTone::ChipSoft
                                };
                                let w = (lbl.len() as f32 * 6.4 + 22.0).max(66.0);
                                if ios_button(
                                    ui,
                                    &mut self.springs,
                                    ("cat_kind", k as usize),
                                    &lbl,
                                    tone,
                                    Vec2::new(w, 26.0),
                                    true,
                                )
                                .clicked()
                                {
                                    self.catalog_kind = k;
                                }
                            }
                        });
                    });
            });
            kind_row.right(ui, |ui| {
                if icon_refresh_button(ui, &mut self.springs, "cat_ref", !loading)
                    .on_hover_text("Refresh Horizon mod catalog")
                    .clicked()
                {
                    do_refresh = true;
                }
            });
            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            // Search + Sort row
            let search_row = SplitRow::new(ui, 32.0, 196.0);
            search_row.left(ui, |ui, left_w| {
                let hint = format!("Search {} Horizon projects by name, author, or tag...", projects.len());
                ui.add(
                    egui::TextEdit::singleline(&mut self.catalog_search)
                        .margin(Margin::symmetric(10, 5))
                        .desired_width((left_w - 8.0).max(110.0))
                        .hint_text(hint),
                );
            });
            search_row.right(ui, |ui| {
                ios_segmented(
                    ui,
                    &mut self.springs,
                    "cat_sort_seg",
                    &mut self.catalog_sort,
                    &[
                        (CatalogSort::Downloads, "Popular"),
                        (CatalogSort::Name, "A-Z"),
                    ],
                    88.0,
                );
            });
            ui.add_space(4.0);
        });

        if do_refresh {
            self.spawn_catalog_fetch(ctx.clone());
        }

        // Target world picker when browsing Data Packs
        if self.catalog_kind == CatalogKindFilter::DataPacks {
            ui.add_space(8.0);
            let mut changed = false;
            full_surface_card(ui, |ui| {
                if self.worlds.is_empty() {
                    ui.horizontal(|ui| {
                        status_dot(ui, AMBER);
                        ui.label(
                            RichText::new("Create a world in Horizon first to install Data Packs into it.")
                                .size(12.0)
                                .color(theme::active().ink_secondary),
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Install Data Packs into world:").size(12.2).strong().color(theme::active().ink_primary));
                        egui::ComboBox::from_id_salt("cat_dp_world")
                            .width(220.0)
                            .selected_text(&self.selected_world)
                            .show_ui(ui, |ui| {
                                for w in &self.worlds {
                                    if ui
                                        .selectable_label(self.selected_world == w.folder, &w.folder)
                                        .clicked()
                                    {
                                        self.selected_world = w.folder.clone();
                                        changed = true;
                                    }
                                }
                            });
                    });
                }
            });
            if changed {
                self.refresh_data_packs();
            }
        }

        if let Some((msg, is_err)) = notice {
            ui.add_space(8.0);
            let accent = if is_err { RED } else { GREEN };
            egui::Frame::new()
                .fill(with_alpha(accent, 30))
                .stroke(Stroke::new(1.0_f32, with_alpha(accent, 96)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        status_dot(ui, accent);
                        ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(theme::active().ink_primary)).wrap());
                    });
                });
        }

        if let Some(err) = error
            && catalog.is_none()
        {
            ui.add_space(10.0);
            full_surface_card(ui, |ui| {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Could not load Horizon catalog").size(14.0).strong().color(theme::active().danger));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(err).size(12.0).color(theme::active().ink_secondary)).wrap());
                });
                ui.add_space(24.0);
            });
            return;
        }

        if catalog.is_none() {
            ui.add_space(10.0);
            full_surface_card(ui, |ui| {
                ui.add_space(32.0);
                ui.vertical_centered(|ui| {
                    let (spin_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    paint_spinner(ui, spin_rect.center(), 10.0, ACCENT);
                    ui.add_space(8.0);
                    ui.label(RichText::new("Loading Horizon mod catalog...").size(13.0).color(theme::active().ink_secondary));
                });
                ui.add_space(32.0);
            });
            return;
        }

        ui.add_space(8.0);
        let mc_ver = self.active_mc_version();
        let query = self.catalog_search.trim().to_ascii_lowercase();
        let cat_idx = catalog.as_ref().expect("checked above");
        let mut hidden_incompatible = 0usize;
        let mut items: Vec<(&CatalogProject, &CatalogVersion, CatalogCompatibility)> = projects
            .iter()
            .filter_map(|p| {
                let kind = p.parsed_kind();
                let kind_ok = match self.catalog_kind {
                    CatalogKindFilter::All => !matches!(kind, CatalogKind::Modpack | CatalogKind::Other),
                    CatalogKindFilter::Mods => kind == CatalogKind::Mod,
                    CatalogKindFilter::Native => kind == CatalogKind::NativeMod,
                    CatalogKindFilter::Shaders => {
                        matches!(kind, CatalogKind::Shader | CatalogKind::ShaderPack)
                    }
                    CatalogKindFilter::ResourcePacks => kind == CatalogKind::ResourcePack,
                    CatalogKindFilter::DataPacks => kind == CatalogKind::DataPack,
                };
                if !kind_ok || !p.matches_query(&query) {
                    return None;
                }
                let (compat, ver_opt) = cat_idx.compatibility(p, &mc_ver);
                let ver = ver_opt?;
                let force_show = self.catalog_show_incompatible
                    || self.catalog_kind == CatalogKindFilter::Native;
                if !compat.is_installable() && !force_show {
                    hidden_incompatible += 1;
                    return None;
                }
                Some((p, ver, compat))
            })
            .collect();

        match self.catalog_sort {
            CatalogSort::Downloads => {
                items.sort_by(|a, b| {
                    b.2.is_installable()
                        .cmp(&a.2.is_installable())
                        .then(b.0.downloads.cmp(&a.0.downloads))
                        .then(a.0.name.cmp(&b.0.name))
                });
            }
            CatalogSort::Name => {
                items.sort_by(|a, b| {
                    b.2.is_installable()
                        .cmp(&a.2.is_installable())
                        .then(
                            a.0.name
                                .to_ascii_lowercase()
                                .cmp(&b.0.name.to_ascii_lowercase()),
                        )
                });
            }
        }

        let mut want_install: Option<(CatalogProject, CatalogVersion)> = None;
        let mut icons_to_fetch: Vec<(String, String)> = Vec::new();
        let status_line = format!(
            "Showing {} compatible project(s) for MC {}{}{}",
            items.len(),
            mc_ver,
            if hidden_incompatible > 0 {
                format!(" · {hidden_incompatible} incompatible hidden")
            } else {
                String::new()
            },
            if loading {
                " · refreshing..."
            } else if online {
                " · live from playhorizon.dev"
            } else {
                " · cached"
            }
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new(status_line).size(11.2).color(theme::active().ink_tertiary));
            if hidden_incompatible > 0 || self.catalog_show_incompatible {
                ui.add_space(6.0);
                let tog_lbl = if self.catalog_show_incompatible {
                    "Hide incompatible"
                } else {
                    "Show incompatible"
                };
                if ios_button(
                    ui,
                    &mut self.springs,
                    "cat_toggle_incompat",
                    tog_lbl,
                    ButtonTone::ChipSoft,
                    Vec2::new(122.0, 22.0),
                    true,
                )
                .clicked()
                {
                    self.catalog_show_incompatible = !self.catalog_show_incompatible;
                }
            }
        });
        ui.add_space(6.0);

        if items.is_empty() {
            full_surface_card(ui, |ui| {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No compatible projects match your search").size(13.0).color(theme::active().ink_secondary));
                });
                ui.add_space(24.0);
            });
        } else {
            let max_show = items.len().min(120);
            full_grouped_card(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("cat_list_scroll")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        scroll_content(ui, |ui| {
                            for (idx, (p, v, compat)) in items.iter().take(max_show).enumerate() {
                                if idx > 0 {
                                    hairline_divider(ui);
                                }
                                ui.add_space(6.0);
                                let installed = self.is_catalog_project_installed(p, v);
                                let is_this_installing = installing.as_deref() == Some(p.id.as_str());
                                let kind = p.parsed_kind();
                                let kcol = match kind {
                                    CatalogKind::Mod => theme::active().accent_soft,
                                    CatalogKind::NativeMod => theme::active().live,
                                    CatalogKind::Shader | CatalogKind::ShaderPack => theme::active().warn,
                                    CatalogKind::ResourcePack => theme::active().accent_soft,
                                    CatalogKind::DataPack => theme::active().live,
                                    _ => theme::active().ink_secondary,
                                };
                                let row = SplitRow::new(ui, 54.0, 178.0);
                                row.paint_hover(ui, &mut self.springs, ("cat_row", &p.id));
                                row.left(ui, |ui, _| {
                                    if ui.is_rect_visible(ui.max_rect())
                                        && !self.mod_icons.contains_key(&p.id)
                                        && !self.mod_icon_requested.contains(&p.id)
                                    {
                                        icons_to_fetch.push((p.id.clone(), p.icon.clone()));
                                    }
                                    let icon_tex = self.mod_icons.get(&p.id).and_then(|o| o.as_ref());
                                    paint_mod_icon(ui, icon_tex, &p.name, kcol);
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&p.name)
                                                        .size(13.0)
                                                        .strong()
                                                        .color(theme::active().ink_primary),
                                                )
                                                .truncate(),
                                            );
                                            let author = p
                                                .authors
                                                .first()
                                                .map(String::as_str)
                                                .unwrap_or("Horizon");
                                            let meta = format!(
                                                "v{} · {} · {} downloads",
                                                v.version,
                                                author,
                                                format_downloads(p.downloads)
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(meta)
                                                        .size(10.8)
                                                        .color(theme::active().ink_tertiary),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        if !p.summary.is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&p.summary)
                                                        .size(11.3)
                                                        .color(theme::active().ink_secondary),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    });
                                });
                                row.right(ui, |ui| {
                                    let is_compat = compat.is_installable();
                                    let btn_lbl = if !is_compat {
                                        match compat {
                                            CatalogCompatibility::NeedsNativeBuild => "Native SDK",
                                            CatalogCompatibility::EarlierModSystem => "Old API",
                                            CatalogCompatibility::Revoked(_) => "Removed",
                                            _ => "Unsupported",
                                        }
                                    } else if is_this_installing {
                                        "Installing"
                                    } else if installed {
                                        "Installed"
                                    } else {
                                        "Install"
                                    };
                                    let tone = if !is_compat || installed {
                                        ButtonTone::ChipSoft
                                    } else {
                                        ButtonTone::Chip
                                    };
                                    let can_click = is_compat
                                        && installing.is_none()
                                        && !(p.parsed_kind() == CatalogKind::DataPack
                                            && self.selected_world.is_empty());
                                    let mut btn_resp = ios_button(
                                        ui,
                                        &mut self.springs,
                                        ("cat_inst", &p.id),
                                        btn_lbl,
                                        tone,
                                        Vec2::new(88.0, 26.0),
                                        can_click,
                                    );
                                    if let Some(reason) = compat.reason() {
                                        btn_resp = btn_resp.on_hover_text(reason);
                                    }
                                    if btn_resp.clicked() && is_compat {
                                        want_install = Some(((*p).clone(), (*v).clone()));
                                    }
                                    let kind = p.parsed_kind();
                                    let kcol = match kind {
                                        CatalogKind::Mod => ACCENT,
                                        CatalogKind::NativeMod => AMBER,
                                        CatalogKind::Shader | CatalogKind::ShaderPack => AMBER,
                                        CatalogKind::ResourcePack => ACCENT,
                                        CatalogKind::DataPack => GREEN,
                                        _ => TEXT_SECONDARY,
                                    };
                                    pill_badge(ui, kind.label(), kcol);
                                });
                                ui.add_space(6.0);
                            }
                        });
                    });
            });
        }

        for (id, url) in icons_to_fetch {
            self.request_catalog_icon(&id, &url);
        }
        if let Some((p, v)) = want_install {
            self.spawn_catalog_install(ctx.clone(), p, v);
        }
    }

    fn ui_mods_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        let mut do_add = false;
        let mut do_open = false;
        let mut do_ref = false;

        page_header(
            ui,
            "Your mods",
            "Toggle installed .hmod packages, browse playhorizon.dev mods, or sync on LAN.",
            CTA_PILL_SIZE.x + ROW_CHIP_SIZE.x + 56.0,
            |ui| {
                if ios_button(ui, &mut self.springs, "mods_add", "+ Add .hmod", ButtonTone::PrimaryPill, CTA_PILL_SIZE, true).clicked() {
                    do_add = true;
                }
                if ios_button(ui, &mut self.springs, "mods_open", "Open", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true).clicked() {
                    do_open = true;
                }
                if icon_refresh_button(ui, &mut self.springs, "mods_ref", true)
                    .on_hover_text("Rescan mods")
                    .clicked()
                {
                    do_ref = true;
                }
            },
        );
        ui.add_space(8.0);

        let catalog_total = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.catalog_index.as_ref().map(|c| c.projects.len()))
            .unwrap_or(0);
        let inst_lbl = format!("Installed ({})", self.mods.len());
        let browse_lbl = if catalog_total > 0 {
            format!("Browse Catalog ({catalog_total})")
        } else {
            "Browse Catalog".to_owned()
        };
        ui.horizontal(|ui| {
            ios_segmented(
                ui,
                &mut self.springs,
                "mods_subtab_seg",
                &mut self.mods_subtab,
                &[
                    (ModsSubTab::Installed, &inst_lbl),
                    (ModsSubTab::Browse, &browse_lbl),
                ],
                156.0,
            );
        });
        ui.add_space(10.0);

        let game_dir = PathBuf::from(&self.settings.game_dir);
        if do_open {
            let dir = game_dir.join("horizon-mods");
            let _ = std::fs::create_dir_all(&dir);
            if let Err(err) = open_folder_in_explorer(&dir) {
                Self::set_status(&self.shared, err, None);
            }
        }
        if do_ref {
            self.refresh_mods();
            if self.mods_subtab == ModsSubTab::Browse {
                self.spawn_catalog_fetch(ctx.clone());
            }
            self.notify("Rescanned mods", ACCENT);
        }
        if do_add {
            let mut dialog = rfd::FileDialog::new().add_filter("Horizon Mod", &["hmod"]);
            let mods_dir = game_dir.join("horizon-mods");
            if let Some(start) = closest_existing_dir(&mods_dir) {
                dialog = dialog.set_directory(start);
            }
            if let Some(files) = dialog.pick_files() {
                let _ = std::fs::create_dir_all(&mods_dir);
                let mut added = 0usize;
                for src in files {
                    if let Some(name) = src.file_name() {
                        let dst = mods_dir.join(name);
                        if std::fs::copy(&src, &dst).is_ok() {
                            added += 1;
                        }
                    }
                }
                if added > 0 {
                    let msg = if added == 1 {
                        "Added 1 mod".to_owned()
                    } else {
                        format!("Added {added} mods")
                    };
                    Self::set_status(&self.shared, msg.clone(), None);
                    self.notify(msg, GREEN);
                    self.refresh_mods();
                }
            }
        }

        if self.mods_subtab == ModsSubTab::Browse {
            self.ui_catalog_browser(ui, ctx);
            return;
        }
        let enabled_count = self.mods.iter().filter(|m| m.enabled).count();
        let total_size: u64 = self.mods.iter().map(|m| m.size_bytes).sum();

        // ── Search, Filter, Mod Settings & Bulk Actions Bar ──
        let mut bulk_enable: Option<bool> = None;
        full_grouped_card(ui, |ui| {
            ui.add_space(4.0);
            let top = SplitRow::new(ui, 28.0, 282.0);
            top.left(ui, |ui, left_w| {
                status_dot(ui, if enabled_count > 0 { GREEN } else { TEXT_TERTIARY });
                let summary = format!(
                    "{enabled_count} of {} enabled · {}",
                    self.mods.len(),
                    format_size_short(total_size)
                );
                left_label(
                    ui,
                    (left_w - 18.0).max(80.0),
                    RichText::new(summary).size(12.2).strong().color(theme::active().ink_primary),
                );
            });
            top.right(ui, |ui| {
                let any_enabled = enabled_count > 0;
                let any_disabled = enabled_count < self.mods.len();
                if ios_button(
                    ui,
                    &mut self.springs,
                    "mods_global_settings_btn",
                    if self.mod_show_global_settings { "Hide Settings" } else { "Mod Settings" },
                    if self.mod_show_global_settings { ButtonTone::Chip } else { ButtonTone::ChipSoft },
                    Vec2::new(98.0, 26.0),
                    true,
                )
                .clicked()
                {
                    self.mod_show_global_settings = !self.mod_show_global_settings;
                }
                if ios_button(
                    ui,
                    &mut self.springs,
                    "mods_dis_all",
                    "Disable All",
                    ButtonTone::ChipSoft,
                    Vec2::new(84.0, 26.0),
                    any_enabled,
                )
                .clicked()
                {
                    bulk_enable = Some(false);
                }
                if ios_button(
                    ui,
                    &mut self.springs,
                    "mods_en_all",
                    "Enable All",
                    ButtonTone::ChipSoft,
                    Vec2::new(84.0, 26.0),
                    any_disabled,
                )
                .clicked()
                {
                    bulk_enable = Some(true);
                }
            });
            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            let filter_row = SplitRow::new(ui, 32.0, 210.0);
            filter_row.left(ui, |ui, left_w| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.mods_search)
                        .margin(Margin::symmetric(10, 5))
                        .desired_width((left_w - 8.0).max(110.0))
                        .hint_text("Search mods by name, ID, or description..."),
                );
            });
            filter_row.right(ui, |ui| {
                ios_segmented(
                    ui,
                    &mut self.springs,
                    "mods_filter_seg",
                    &mut self.mods_filter,
                    &[
                        (FilterMode::All, "All"),
                        (FilterMode::Enabled, "Active"),
                        (FilterMode::Disabled, "Off"),
                    ],
                    60.0,
                );
            });
            ui.add_space(4.0);
        });
        if let Some(on) = bulk_enable {
            if let Err(err) = set_all_mods_enabled(&game_dir, &self.mods, on) {
                Self::set_status(&self.shared, err, None);
                self.notify("Could not update mods", RED);
            } else {
                self.notify(
                    if on { "Enabled all mods" } else { "Disabled all mods" },
                    if on { GREEN } else { TEXT_SECONDARY },
                );
                self.refresh_mods();
            }
        }
        if self.mod_show_global_settings {
            ui.add_space(8.0);
            let mut save_wasm_cap = false;
            let mut clear_wasm_cap = false;
            let mut open_config_dir = false;
            full_grouped_card(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Mod Runtime Settings")
                            .size(12.6)
                            .strong()
                            .color(theme::active().ink_primary),
                    );
                    ui.label(
                        RichText::new("· Stored in horizon-mods.txt & config/")
                            .size(11.0)
                            .color(theme::active().ink_tertiary),
                    );
                });
                ui.add_space(6.0);
                hairline_divider(ui);
                ui.add_space(6.0);
                let cap_row = SplitRow::new(ui, 30.0, 232.0);
                cap_row.left(ui, |ui, left_w| {
                    left_label(
                        ui,
                        152.0,
                        RichText::new("WASM memory cap (MiB)")
                            .size(12.0)
                            .color(theme::active().ink_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.mod_wasm_cap_input)
                            .margin(Margin::symmetric(8, 5))
                            .desired_width((left_w - 164.0).clamp(72.0, 120.0))
                            .hint_text("Auto (4096)"),
                    );
                });
                cap_row.right(ui, |ui| {
                    if ios_button(
                        ui,
                        &mut self.springs,
                        "mod_open_cfg_dir",
                        "Config Folder",
                        ButtonTone::ChipSoft,
                        Vec2::new(98.0, 26.0),
                        true,
                    )
                    .clicked()
                    {
                        open_config_dir = true;
                    }
                    if ios_button(
                        ui,
                        &mut self.springs,
                        "mod_wasm_cap_clear",
                        "Reset",
                        ButtonTone::ChipSoft,
                        Vec2::new(58.0, 26.0),
                        self.mod_runtime_settings.wasm_memory_cap_mib.is_some(),
                    )
                    .clicked()
                    {
                        clear_wasm_cap = true;
                    }
                    if ios_button(
                        ui,
                        &mut self.springs,
                        "mod_wasm_cap_save",
                        "Save",
                        ButtonTone::Chip,
                        Vec2::new(58.0, 26.0),
                        true,
                    )
                    .clicked()
                    {
                        save_wasm_cap = true;
                    }
                });
                ui.add_space(4.0);
            });
            if open_config_dir {
                let cfg_dir = game_dir.join("config");
                let _ = std::fs::create_dir_all(&cfg_dir);
                if let Err(err) = open_folder_in_explorer(&cfg_dir) {
                    Self::set_status(&self.shared, err, None);
                }
            }
            if clear_wasm_cap {
                match set_wasm_memory_cap(&game_dir, None) {
                    Ok(()) => {
                        self.notify("Reset WASM memory cap to default", GREEN);
                        self.refresh_mods();
                    }
                    Err(e) => self.notify(e, RED),
                }
            } else if save_wasm_cap {
                let trimmed = self.mod_wasm_cap_input.trim();
                let parsed = if trimmed.is_empty() {
                    Ok(None)
                } else {
                    trimmed
                        .parse::<u32>()
                        .map(|v| Some(v.clamp(1, 4096)))
                        .map_err(|_| "Enter a number between 1 and 4096 MiB.".to_owned())
                };
                match parsed.and_then(|v| set_wasm_memory_cap(&game_dir, v)) {
                    Ok(()) => {
                        self.notify("Saved WASM memory cap", GREEN);
                        self.refresh_mods();
                    }
                    Err(e) => self.notify(e, RED),
                }
            }
        }
        ui.add_space(8.0);

        // ── Collapsible LAN Mod Sync Card ──
        let (lan_ip, lan_notice, lan_probing) = self
            .shared
            .lock()
            .map(|g| (g.lan_ip.clone(), g.lan_sync_notice.clone(), g.lan_probing))
            .unwrap_or((None, None, false));
        let discovered: Vec<DiscoveredHost> = self
            .discovered_lan_hosts
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        let mut want_host_toggle: Option<bool> = None;
        let mut check_host: Option<(String, u16)> = None;
        let is_sharing_now = self.lan_host.is_some();
        let lan_expanded = self.show_lan_sync || is_sharing_now || !discovered.is_empty();

        full_grouped_card(ui, |ui| {
            ui.add_space(4.0);
            let mut is_sharing = self.lan_host.is_some();
            let enabled_hmod_count = self
                .mods
                .iter()
                .filter(|m| m.enabled && m.kind != "native")
                .count();
            let detail = if let Some(host) = &self.lan_host {
                let ip_txt = lan_ip.as_deref().unwrap_or("LAN");
                format!("Sharing {enabled_hmod_count} .hmod(s) + LAN skins on {ip_txt}:{}", host.port)
            } else if !discovered.is_empty() {
                format!("{} LAN host(s) found on your network", discovered.len())
            } else {
                "Share enabled mods & skins or sync from a LAN host".to_owned()
            };
            let hdr = SplitRow::new(ui, 28.0, 134.0);
            hdr.left(ui, |ui, left_w| {
                status_dot(ui, if is_sharing { GREEN } else if !discovered.is_empty() { ACCENT } else { TEXT_TERTIARY });
                left_label(ui, 118.0, RichText::new("LAN Mod Sync").size(12.5).strong().color(theme::active().ink_primary));
                if left_w > 240.0 {
                    left_label(
                        ui,
                        (left_w - 138.0).max(50.0),
                        RichText::new(&detail).size(11.5).color(theme::active().ink_secondary),
                    );
                }
            });
            hdr.right(ui, |ui| {
                if ios_toggle(ui, &mut self.springs, "lan_share_mods_sw", &mut is_sharing) {
                    want_host_toggle = Some(is_sharing);
                }
                let exp_lbl = if lan_expanded { "Hide" } else { "Sync" };
                if ios_button(
                    ui,
                    &mut self.springs,
                    "lan_expand_btn",
                    exp_lbl,
                    ButtonTone::ChipSoft,
                    Vec2::new(66.0, 26.0),
                    true,
                )
                .clicked()
                {
                    self.show_lan_sync = !lan_expanded;
                }
            });
            ui.add_space(4.0);

            if lan_expanded {
                hairline_divider(ui);
                ui.add_space(5.0);
                let row2 = SplitRow::new(ui, 30.0, 102.0);
                row2.left(ui, |ui, left_w| {
                    if left_w > 260.0 {
                        left_label(ui, 120.0, RichText::new("Sync from Host IP").size(12.0).color(theme::active().ink_secondary));
                        let input_w = (left_w - 132.0).clamp(100.0, 220.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.lan_host_ip_input)
                                .margin(Margin::symmetric(10, 5))
                                .desired_width(input_w)
                                .hint_text("e.g. 192.168.100.49"),
                        );
                    } else {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.lan_host_ip_input)
                                .margin(Margin::symmetric(10, 5))
                                .desired_width((left_w - 8.0).max(90.0))
                                .hint_text("Host IP (e.g. 192.168.1.10)"),
                        );
                    }
                });
                row2.right(ui, |ui| {
                    let can_check = !busy && !lan_probing && !self.lan_host_ip_input.trim().is_empty();
                    let lbl = if lan_probing { "Checking..." } else { "Check LAN" };
                    if ios_button(
                        ui,
                        &mut self.springs,
                        "lan_check_btn",
                        lbl,
                        ButtonTone::Chip,
                        Vec2::new(96.0, 26.0),
                        can_check,
                    )
                    .clicked()
                    {
                        check_host = Some((self.lan_host_ip_input.trim().to_owned(), LAN_SYNC_PORT));
                    }
                });
                ui.add_space(5.0);

                if self.lan_host.is_none() && !discovered.is_empty() {
                    for (idx, h) in discovered.iter().enumerate() {
                        hairline_divider(ui);
                        ui.add_space(5.0);
                        let row_h = SplitRow::new(ui, 26.0, 102.0);
                        row_h.left(ui, |ui, left_w| {
                            status_dot(ui, ACCENT);
                            left_label(
                                ui,
                                (left_w - 18.0).max(80.0),
                                RichText::new(format!(
                                    "LAN host found: {} ({}) · {} mod(s)",
                                    h.host_name, h.ip, h.mods_count
                                ))
                                .size(12.0)
                                .color(theme::active().ink_primary),
                            );
                        });
                        row_h.right(ui, |ui| {
                            if ios_button(
                                ui,
                                &mut self.springs,
                                ("lan_disc_sync", idx),
                                "Sync Mods",
                                ButtonTone::Chip,
                                Vec2::new(96.0, 26.0),
                                !busy && !lan_probing,
                            )
                            .clicked()
                            {
                                check_host = Some((h.ip.clone(), h.port));
                            }
                        });
                        ui.add_space(5.0);
                    }
                }
            }
        });

        if let Some((msg, is_err)) = lan_notice {
            ui.add_space(8.0);
            let accent = if is_err { RED } else { GREEN };
            egui::Frame::new()
                .fill(with_alpha(accent, 30))
                .stroke(Stroke::new(1.0_f32, with_alpha(accent, 96)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        status_dot(ui, accent);
                        ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(theme::active().ink_primary)).wrap());
                    });
                });
        }

        if let Some(enable) = want_host_toggle {
            self.toggle_lan_mod_hosting(enable);
        }
        if let Some((ip, port)) = check_host {
            self.spawn_check_lan_host(ctx.clone(), ip, port, true);
        }
        ui.add_space(10.0);

        let mut toggled: Option<(String, bool)> = None;
        let mut to_delete: Option<ModInfo> = None;
        let mut save_keybind: Option<(String, String, String)> = None;
        let mut remove_keybind: Option<(String, String)> = None;
        let mut open_mod_cfg_file: Option<PathBuf> = None;

        // Pre-populate installed mod icons from .hmod archives or catalog cache
        let cat_ref = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.catalog_index.clone());
        let mods_snapshot: Vec<ModInfo> = self.mods.clone();
        for m in &mods_snapshot {
            self.ensure_installed_mod_icon(ctx, m, cat_ref.as_deref());
        }

        let query = self.mods_search.trim().to_ascii_lowercase();
        let filter = self.mods_filter;
        let filtered_mods: Vec<&ModInfo> = self
            .mods
            .iter()
            .filter(|m| {
                let ok_f = match filter {
                    FilterMode::All => true,
                    FilterMode::Enabled => m.enabled,
                    FilterMode::Disabled => !m.enabled,
                };
                let ok_q = query.is_empty()
                    || m.name.to_ascii_lowercase().contains(&query)
                    || m.mod_id.to_ascii_lowercase().contains(&query)
                    || m.description.to_ascii_lowercase().contains(&query);
                ok_f && ok_q
            })
            .collect();

        if self.mods.is_empty() {
            full_surface_card(ui, |ui| {
                ui.add_space(34.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No mods installed yet").size(14.5).strong().color(theme::active().ink_primary));
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new("Click '+ Add .hmod' above or drag & drop .hmod files onto this window.")
                                .size(12.5)
                                .color(theme::active().ink_secondary),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(34.0);
            });
        } else if filtered_mods.is_empty() {
            full_surface_card(ui, |ui| {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No mods match your search or filter").size(13.0).color(theme::active().ink_secondary));
                });
                ui.add_space(24.0);
            });
        } else {
            full_grouped_card(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        scroll_content(ui, |ui| {
                            for (idx, m) in filtered_mods.iter().enumerate() {
                                if idx > 0 {
                                    hairline_divider(ui);
                                }
                                ui.add_space(6.0);
                                let has_desc = !m.description.is_empty();
                                let row_h = if has_desc { 54.0 } else { 48.0 };
                                let kind_accent = match m.kind.as_str() {
                                    "native" => theme::active().live,
                                    "wasm" => theme::active().accent_soft,
                                    _ => theme::active().warn,
                                };
                                let row = SplitRow::new(ui, row_h, ROW_CHIP_SIZE.x + 242.0);
                                row.paint_hover(ui, &mut self.springs, ("mod_row", &m.mod_id));
                                row.left(ui, |ui, _| {
                                    let mut on = m.enabled;
                                    if ios_toggle(ui, &mut self.springs, ("mod_sw", &m.mod_id), &mut on) {
                                        toggled = Some((m.mod_id.clone(), on));
                                    }
                                    ui.add_space(10.0);
                                    let icon_tex = self.mod_icons.get(&m.mod_id).and_then(|o| o.as_ref());
                                    paint_mod_icon(ui, icon_tex, &m.name, kind_accent);
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&m.name)
                                                        .size(13.0)
                                                        .strong()
                                                        .color(theme::active().ink_primary),
                                                )
                                                .truncate(),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "v{} · {} · {}",
                                                    m.version,
                                                    m.mod_id,
                                                    format_size_short(m.size_bytes)
                                                ))
                                                .size(10.8)
                                                .color(theme::active().ink_tertiary),
                                            );
                                        });
                                        if has_desc {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&m.description)
                                                        .size(11.2)
                                                        .color(theme::active().ink_secondary),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    });
                                });
                                row.right(ui, |ui| {
                                    if ios_button(
                                        ui,
                                        &mut self.springs,
                                        ("mod_del", &m.mod_id),
                                        "Delete",
                                        ButtonTone::ChipSoft,
                                        ROW_CHIP_SIZE,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        to_delete = Some((*m).clone());
                                    }
                                    let is_cfg_open =
                                        self.mod_settings_open_id.as_deref() == Some(m.mod_id.as_str());
                                    if ios_button(
                                        ui,
                                        &mut self.springs,
                                        ("mod_cfg", &m.mod_id),
                                        if is_cfg_open { "Close" } else { "Settings" },
                                        if is_cfg_open { ButtonTone::Chip } else { ButtonTone::ChipSoft },
                                        Vec2::new(72.0, 26.0),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        if is_cfg_open {
                                            self.mod_settings_open_id = None;
                                        } else {
                                            self.mod_settings_open_id = Some(m.mod_id.clone());
                                        }
                                    }
                                    let kind_col = match m.kind.as_str() {
                                        "native" => GREEN,
                                        "wasm" => ACCENT,
                                        _ => AMBER,
                                    };
                                    pill_badge(ui, &m.kind.to_ascii_uppercase(), kind_col);
                                    let side_col = match m.side.as_str() {
                                        "client" => ACCENT,
                                        "server" => AMBER,
                                        _ => TEXT_SECONDARY,
                                    };
                                    pill_badge(ui, &m.side.to_ascii_uppercase(), side_col);
                                });
                                // Inline expandable Mod Settings drawer (keybinds + config files)
                                if self.mod_settings_open_id.as_deref() == Some(m.mod_id.as_str()) {
                                    ui.add_space(6.0);
                                    let th = theme::active();
                                    egui::Frame::new()
                                        .fill(th.input_bg)
                                        .stroke(Stroke::new(1.0_f32, th.border))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::symmetric(12, 10))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!("{} — Mod Settings", m.name))
                                                        .size(12.2)
                                                        .strong()
                                                        .color(th.ink_primary),
                                                );
                                                ui.label(
                                                    RichText::new(format!("id: {}", m.mod_id))
                                                        .size(11.0)
                                                        .color(th.ink_tertiary),
                                                );
                                            });
                                            ui.add_space(6.0);
                                            // Keybinds section
                                            ui.label(
                                                RichText::new("Keybinds (horizon-mods.txt)")
                                                    .size(11.3)
                                                    .strong()
                                                    .color(th.ink_secondary),
                                            );
                                            ui.add_space(4.0);
                                            let binds = self.mod_runtime_settings.keys.get(&m.mod_id);
                                            if let Some(map) = binds
                                                && !map.is_empty()
                                            {
                                                for (kname, kval) in map {
                                                    let kr = SplitRow::new(ui, 26.0, 74.0);
                                                    kr.left(ui, |ui, _| {
                                                        ui.label(
                                                            RichText::new(format!("{kname}  ->  {kval}"))
                                                                .size(11.6)
                                                                .color(th.ink_primary),
                                                        );
                                                    });
                                                    kr.right(ui, |ui| {
                                                        if ios_button(
                                                            ui,
                                                            &mut self.springs,
                                                            ("mod_k_rm", &m.mod_id, kname),
                                                            "Reset",
                                                            ButtonTone::ChipSoft,
                                                            Vec2::new(62.0, 22.0),
                                                            true,
                                                        )
                                                        .clicked()
                                                        {
                                                            remove_keybind = Some((m.mod_id.clone(), kname.clone()));
                                                        }
                                                    });
                                                }
                                            } else {
                                                ui.label(
                                                    RichText::new("No custom keybinds set for this mod yet.")
                                                        .size(11.2)
                                                        .color(th.ink_tertiary),
                                                );
                                            }
                                            ui.add_space(5.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut self.mod_new_key_name)
                                                        .margin(Margin::symmetric(8, 4))
                                                        .desired_width(120.0)
                                                        .hint_text("action (e.g. zoom)"),
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut self.mod_new_key_code)
                                                        .margin(Margin::symmetric(8, 4))
                                                        .desired_width(146.0)
                                                        .hint_text("key.keyboard.z"),
                                                );
                                                let can_save_k = !self.mod_new_key_name.trim().is_empty()
                                                    && !self.mod_new_key_code.trim().is_empty();
                                                if ios_button(
                                                    ui,
                                                    &mut self.springs,
                                                    ("mod_k_add", &m.mod_id),
                                                    "Save Keybind",
                                                    ButtonTone::Chip,
                                                    Vec2::new(98.0, 24.0),
                                                    can_save_k,
                                                )
                                                .clicked()
                                                {
                                                    save_keybind = Some((
                                                        m.mod_id.clone(),
                                                        self.mod_new_key_name.trim().to_owned(),
                                                        self.mod_new_key_code.trim().to_owned(),
                                                    ));
                                                }
                                            });
                                            ui.add_space(6.0);
                                            hairline_divider(ui);
                                            ui.add_space(6.0);
                                            // Config files section
                                            let cfg_files = discover_mod_config_files(&game_dir, &m.mod_id);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(
                                                    RichText::new(format!("Config files ({})", cfg_files.len()))
                                                        .size(11.3)
                                                        .strong()
                                                        .color(th.ink_secondary),
                                                );
                                                if cfg_files.is_empty() {
                                                    ui.label(
                                                        RichText::new("· No config files found in config/ or .horizon-mod-data/")
                                                            .size(11.0)
                                                            .color(th.ink_tertiary),
                                                    );
                                                } else {
                                                    for (cidx, cf) in cfg_files.iter().enumerate() {
                                                        let fname = cf
                                                            .file_name()
                                                            .and_then(|s| s.to_str())
                                                            .unwrap_or("config");
                                                        if ios_button(
                                                            ui,
                                                            &mut self.springs,
                                                            ("mod_cfg_open", &m.mod_id, cidx),
                                                            fname,
                                                            ButtonTone::ChipSoft,
                                                            Vec2::new((fname.len() as f32 * 6.8 + 20.0).clamp(76.0, 180.0), 22.0),
                                                            true,
                                                        )
                                                        .clicked()
                                                        {
                                                            open_mod_cfg_file = Some(cf.clone());
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                }
                                ui.add_space(6.0);
                            }
                        });
                    });
            });
        }

        if let Some((id, on)) = toggled {
            let _ = set_mod_enabled(&game_dir, &id, on);
            self.notify(
                if on { format!("Enabled mod {id}") } else { format!("Disabled mod {id}") },
                if on { GREEN } else { TEXT_SECONDARY },
            );
            self.refresh_mods();
        }
        if let Some((mid, kname, kval)) = save_keybind {
            match set_mod_keybind(&game_dir, &mid, &kname, &kval) {
                Ok(()) => {
                    self.mod_new_key_name.clear();
                    self.notify(format!("Saved keybind {kname} for {mid}"), GREEN);
                    self.refresh_mods();
                }
                Err(e) => self.notify(e, RED),
            }
        }
        if let Some((mid, kname)) = remove_keybind {
            match remove_mod_keybind(&game_dir, &mid, &kname) {
                Ok(()) => {
                    self.notify(format!("Reset keybind {kname} for {mid}"), TEXT_SECONDARY);
                    self.refresh_mods();
                }
                Err(e) => self.notify(e, RED),
            }
        }
        if let Some(cf) = open_mod_cfg_file {
            if let Some(parent) = cf.parent()
                && let Err(err) = open_folder_in_explorer(parent)
            {
                Self::set_status(&self.shared, err, None);
            }
        }
        if let Some(m) = to_delete {
            match delete_mod(&game_dir, &m) {
                Ok(()) => {
                    self.notify(format!("Removed mod {}", m.name), TEXT_SECONDARY);
                    self.refresh_mods();
                }
                Err(err) => {
                    Self::set_status(&self.shared, err, None);
                    self.notify("Could not delete mod", RED);
                }
            }
        }
    }

    // ── Settings Tab ────────────────────────────────────────────────────────

    fn ui_settings_tab(&mut self, ui: &mut egui::Ui) {
        let mut do_save = false;
        page_header(
            ui,
            "Settings",
            "Configure game directories, multiplayer auto-join, and offline launch flags.",
            CTA_PILL_SIZE.x + 8.0,
            |ui| {
                if ios_button(ui, &mut self.springs, "settings_save", "Save Settings", ButtonTone::PrimaryPill, CTA_PILL_SIZE, true).clicked() {
                    do_save = true;
                }
            },
        );
        if do_save {
            self.save_current_settings();
            self.refresh_builds();
            self.refresh_mods();
            self.refresh_packs();
            self.refresh_env_cache();
            self.notify("Settings saved", GREEN);
            Self::set_status(&self.shared, "Settings saved", None);
        }
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                scroll_content(ui, |ui| {
                    // ── Appearance & Interface (Glass / Blocks, Dark / Light, Rain, Reduced Motion) ──
                    section_caption(ui, tr("Appearance & Interface"));
                    let mut theme_changed = false;
                    full_grouped_card(ui, |ui| {
                        let th = theme::active();
                        ui.add_space(5.0);
                        let r1 = SplitRow::new(ui, 44.0, 196.0);
                        r1.left(ui, |ui, _| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(RichText::new(tr("Visual Style")).size(12.5).strong().color(th.ink_primary));
                                ui.label(
                                    RichText::new(tr("Glass floats frosted plates over the sky; Blocks uses solid structured plates."))
                                        .size(11.0)
                                        .color(th.ink_secondary),
                                );
                            });
                        });
                        r1.right(ui, |ui| {
                            if ios_segmented(
                                ui,
                                &mut self.springs,
                                "set_ui_style_seg",
                                &mut self.settings.ui_style,
                                &[(UiStyle::Glass, tr("Glass")), (UiStyle::Blocks, tr("Blocks"))],
                                88.0,
                            ) {
                                theme_changed = true;
                            }
                        });
                        ui.add_space(5.0);
                        hairline_divider(ui);
                        ui.add_space(5.0);

                        let r3 = SplitRow::new(ui, 44.0, 48.0);
                        r3.left(ui, |ui, _| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(RichText::new(tr("Ambient Rain")).size(12.5).strong().color(th.ink_primary));
                                ui.label(
                                    RichText::new(tr("Subtle drifting rain streaks over the Glass sky backdrop."))
                                        .size(11.0)
                                        .color(th.ink_secondary),
                                );
                            });
                        });
                        r3.right(ui, |ui| {
                            if ios_toggle(ui, &mut self.springs, "set_ambient_rain_sw", &mut self.settings.ambient_rain) {
                                theme_changed = true;
                            }
                        });
                        ui.add_space(5.0);
                        hairline_divider(ui);
                        ui.add_space(5.0);

                        let r4 = SplitRow::new(ui, 44.0, 48.0);
                        r4.left(ui, |ui, _| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(RichText::new(tr("Reduced Motion")).size(12.5).strong().color(th.ink_primary));
                                ui.label(
                                    RichText::new(tr("Freeze ambient sky animations and snap UI transitions immediately."))
                                        .size(11.0)
                                        .color(th.ink_secondary),
                                );
                            });
                        });
                        r4.right(ui, |ui| {
                            if ios_toggle(ui, &mut self.springs, "set_reduced_motion_sw", &mut self.settings.reduced_motion) {
                                theme_changed = true;
                            }
                        });
                        ui.add_space(5.0);
                    });
                    if theme_changed {
                        self.save_current_settings();
                    }
                    ui.add_space(12.0);
                    ui.add_space(4.0);
                    let label_w = if ui.available_width() < 520.0 { 108.0 } else { 126.0 };

                    section_caption(ui, "Directories");
                    full_grouped_card(ui, |ui| {
                        folder_setting_row(ui, &mut self.springs, label_w, "Game folder", &mut self.settings.game_dir, &self.shared);
                        hairline_divider(ui);
                        folder_setting_row(ui, &mut self.springs, label_w, "Minecraft dir", &mut self.settings.minecraft_dir, &self.shared);
                        hairline_divider(ui);
                        folder_setting_row(ui, &mut self.springs, label_w, "Custom Horizon", &mut self.settings.horizon_dir, &self.shared);
                        hairline_divider(ui);
                        folder_setting_row(ui, &mut self.springs, label_w, "Prepared data", &mut self.settings.resources_dir, &self.shared);
                        hairline_divider(ui);
                        folder_setting_row(ui, &mut self.springs, label_w, "Java 25 home", &mut self.settings.java_home, &self.shared);
                    });

                    ui.add_space(12.0);
                    section_caption(ui, "Multiplayer & Launch");
                    full_grouped_card(ui, |ui| {
                        text_setting_row(ui, label_w, "Auto-join server", &mut self.settings.server_address, "optional host:port (offline/LAN)", None);
                        hairline_divider(ui);
                        text_setting_row(ui, label_w, "Extra args", &mut self.settings.extra_args, "e.g. --render-distance 16", None);
                        hairline_divider(ui);
                        ui.add_space(5.0);
                        ui.horizontal_wrapped(|ui| {
                            left_label(ui, label_w, RichText::new("Parallel jobs").size(12.5).color(theme::active().ink_secondary));
                            ui.add(egui::Slider::new(&mut self.settings.download_jobs, 1..=24));
                        });
                        ui.add_space(5.0);
                        hairline_divider(ui);
                        toggle_setting_row(
                            ui,
                            &mut self.springs,
                            label_w,
                            "settings_fs",
                            "Start fullscreen",
                            "Launch Horizon directly in fullscreen mode",
                            &mut self.settings.fullscreen,
                        );
                    });

                    ui.add_space(12.0);
                    section_caption(ui, "Performance & Laptop Optimization");
                    let mut do_apply_preset = false;
                    full_grouped_card(ui, |ui| {
                        ui.add_space(5.0);
                        let preset_label = match self.settings.performance_preset.as_str() {
                            "laptop" => "Laptop / 2 GB VRAM (60 FPS)",
                            "ultra_low" => "Ultra-Low / Potato (Max FPS)",
                            "balanced" => "Balanced Desktop",
                            _ => "Default (Keep In-Game)",
                        };
                        let avail_card_w = ui.available_width();
                        if avail_card_w < 500.0 {
                            ui.label(RichText::new("Graphics preset").size(12.0).color(theme::active().ink_secondary));
                            ui.add_space(4.0);
                            let row = SplitRow::new(ui, 30.0, 114.0);
                            row.left(ui, |ui, left_w| {
                                egui::ComboBox::from_id_salt("settings_perf_preset")
                                    .width((left_w - 8.0).max(120.0))
                                    .selected_text(preset_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut self.settings.performance_preset, "default".to_owned(), "Default (Keep In-Game)");
                                        ui.selectable_value(&mut self.settings.performance_preset, "laptop".to_owned(), "Laptop / 2 GB VRAM (60 FPS)");
                                        ui.selectable_value(&mut self.settings.performance_preset, "ultra_low".to_owned(), "Ultra-Low / Potato (Max FPS)");
                                        ui.selectable_value(&mut self.settings.performance_preset, "balanced".to_owned(), "Balanced Desktop");
                                    });
                            });
                            row.right(ui, |ui| {
                                if ios_button(ui, &mut self.springs, "settings_apply_preset", "Apply Preset", ButtonTone::Chip, Vec2::new(108.0, 26.0), true).clicked() {
                                    do_apply_preset = true;
                                }
                            });
                        } else {
                            let row = SplitRow::new(ui, 30.0, 116.0);
                            row.left(ui, |ui, left_w| {
                                left_label(ui, label_w, RichText::new("Graphics preset").size(12.5).color(theme::active().ink_secondary));
                                let combo_w = (left_w - label_w - 14.0).clamp(150.0, 260.0);
                                egui::ComboBox::from_id_salt("settings_perf_preset")
                                    .width(combo_w)
                                    .selected_text(preset_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut self.settings.performance_preset, "default".to_owned(), "Default (Keep In-Game)");
                                        ui.selectable_value(&mut self.settings.performance_preset, "laptop".to_owned(), "Laptop / 2 GB VRAM (60 FPS)");
                                        ui.selectable_value(&mut self.settings.performance_preset, "ultra_low".to_owned(), "Ultra-Low / Potato (Max FPS)");
                                        ui.selectable_value(&mut self.settings.performance_preset, "balanced".to_owned(), "Balanced Desktop");
                                    });
                            });
                            row.right(ui, |ui| {
                                if ios_button(
                                    ui,
                                    &mut self.springs,
                                    "settings_apply_preset",
                                    "Apply Preset",
                                    ButtonTone::Chip,
                                    Vec2::new(108.0, 26.0),
                                    true,
                                )
                                .clicked()
                                {
                                    do_apply_preset = true;
                                }
                            });
                        }
                        ui.add_space(5.0);
                        hairline_divider(ui);

                        ui.add_space(5.0);
                        let combo_w = (ui.available_width() - label_w - 18.0).clamp(150.0, 260.0);
                        ui.horizontal(|ui| {
                            left_label(ui, label_w, RichText::new("Graphics API").size(12.5).color(theme::active().ink_secondary));
                            let api_label = match self.settings.graphics_api.as_str() {
                                "metal" => "Metal (Best for macOS)",
                                "dx12" => "DirectX 12 (Best for Laptops)",
                                "vulkan" => "Vulkan",
                                "opengl" => "OpenGL (Legacy)",
                                _ if cfg!(target_os = "macos") => "Auto (Metal)",
                                _ => "Auto (Vulkan + DX12 Fallback)",
                            };
                            egui::ComboBox::from_id_salt("settings_gfx_api")
                                .width(combo_w)
                                .selected_text(api_label)
                                .show_ui(ui, |ui| {
                                    if cfg!(target_os = "macos") {
                                        ui.selectable_value(&mut self.settings.graphics_api, "auto".to_owned(), "Auto (Metal)");
                                        ui.selectable_value(&mut self.settings.graphics_api, "metal".to_owned(), "Metal (Best for macOS)");
                                        ui.selectable_value(&mut self.settings.graphics_api, "vulkan".to_owned(), "Vulkan (MoltenVK)");
                                        ui.selectable_value(&mut self.settings.graphics_api, "opengl".to_owned(), "OpenGL (Legacy)");
                                    } else {
                                        ui.selectable_value(&mut self.settings.graphics_api, "auto".to_owned(), "Auto (Vulkan + DX12 Fallback)");
                                        ui.selectable_value(&mut self.settings.graphics_api, "dx12".to_owned(), "DirectX 12 (Best for Laptops)");
                                        ui.selectable_value(&mut self.settings.graphics_api, "vulkan".to_owned(), "Vulkan");
                                        ui.selectable_value(&mut self.settings.graphics_api, "opengl".to_owned(), "OpenGL (Legacy)");
                                    }
                                });
                        });
                        ui.add_space(5.0);
                        hairline_divider(ui);

                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            left_label(ui, label_w, RichText::new("GPU preference").size(12.5).color(theme::active().ink_secondary));
                            let gpu_label = match self.settings.gpu_adapter.as_str() {
                                "intel" => "Intel (Iris Xe / Integrated)",
                                "nvidia" => "NVIDIA (GeForce)",
                                "amd" => "AMD (Radeon)",
                                _ => "Auto (System Default)",
                            };
                            egui::ComboBox::from_id_salt("settings_gpu_pref")
                                .width(combo_w)
                                .selected_text(gpu_label)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.settings.gpu_adapter, "auto".to_owned(), "Auto (System Default)");
                                    ui.selectable_value(&mut self.settings.gpu_adapter, "intel".to_owned(), "Intel (Iris Xe / Integrated)");
                                    ui.selectable_value(&mut self.settings.gpu_adapter, "nvidia".to_owned(), "NVIDIA (GeForce)");
                                    ui.selectable_value(&mut self.settings.gpu_adapter, "amd".to_owned(), "AMD (Radeon)");
                                });
                        });
                        ui.add_space(5.0);
                        hairline_divider(ui);

                        toggle_setting_row(
                            ui,
                            &mut self.springs,
                            label_w,
                            "settings_no_hdr",
                            "Disable HDR",
                            "Saves GPU memory & prevents scRGB lag on non-HDR screens",
                            &mut self.settings.disable_hdr,
                        );
                        hairline_divider(ui);

                        toggle_setting_row(
                            ui,
                            &mut self.springs,
                            label_w,
                            "settings_min_play",
                            "Minimize on play",
                            "Frees launcher GPU/VRAM while Horizon is running",
                            &mut self.settings.minimize_on_launch,
                        );
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new("Tip: On 2 GB VRAM laptops (e.g. MX330 + Intel Iris Xe), apply Laptop / 2 GB VRAM preset + DirectX 12 + Intel GPU.")
                                .size(11.5)
                                .color(theme::active().ink_tertiary),
                        )
                        .wrap(),
                    );

                    if do_apply_preset {
                        let game_dir = PathBuf::from(&self.settings.game_dir);
                        self.save_current_settings();
                        match apply_performance_preset(
                            &game_dir,
                            &self.settings.performance_preset,
                            &self.settings.graphics_api,
                        ) {
                            Ok(msg) => {
                                self.refresh_packs();
                                self.settings_notice = Some((msg.clone(), false));
                                self.notify("Performance preset applied", GREEN);
                                Self::push_log(&self.shared, format!("[OK] {msg}"));
                                Self::set_status(&self.shared, "Performance preset applied", None);
                            }
                            Err(err) => {
                                self.settings_notice = Some((err.clone(), true));
                                self.notify("Failed to apply preset", RED);
                                Self::push_log(&self.shared, format!("[ERROR] {err}"));
                            }
                        }
                    }

                    ui.add_space(12.0);
                    section_caption(ui, "Maintenance");
                    let mut do_delete_engines = false;
                    full_grouped_card(ui, |ui| {
                        ui.add_space(5.0);
                        let narrow_maint = ui.available_width() < 540.0;
                        let right_w = if self.confirm_delete_engines {
                            ROW_CHIP_SIZE.x + 98.0
                        } else {
                            138.0
                        };
                        let row = SplitRow::new(ui, 30.0, right_w);
                        row.left(ui, |ui, left_w| {
                            left_label(ui, label_w, RichText::new("Horizon engines").size(12.5).color(theme::active().ink_secondary));
                            if !narrow_maint {
                                left_label(
                                    ui,
                                    (left_w - label_w - 10.0).max(60.0),
                                    RichText::new("Delete all downloaded & cached engine builds (keeps worlds, mods & skins)")
                                        .size(11.8)
                                        .color(theme::active().ink_tertiary),
                                );
                            }
                        });
                        row.right(ui, |ui| {
                            if self.confirm_delete_engines {
                                if ios_button(
                                    ui,
                                    &mut self.springs,
                                    "settings_del_eng_confirm",
                                    "Confirm",
                                    ButtonTone::Danger,
                                    Vec2::new(82.0, 26.0),
                                    true,
                                )
                                .clicked()
                                {
                                    do_delete_engines = true;
                                }
                                if ios_button(
                                    ui,
                                    &mut self.springs,
                                    "settings_del_eng_cancel",
                                    "Cancel",
                                    ButtonTone::ChipSoft,
                                    ROW_CHIP_SIZE,
                                    true,
                                )
                                .clicked()
                                {
                                    self.confirm_delete_engines = false;
                                }
                            } else if ios_button(
                                ui,
                                &mut self.springs,
                                "settings_del_eng",
                                "Delete All Engines",
                                ButtonTone::Danger,
                                Vec2::new(132.0, 26.0),
                                !self.builds.is_empty(),
                            )
                            .clicked()
                            {
                                self.confirm_delete_engines = true;
                            }
                        });
                        if narrow_maint {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Delete all downloaded & cached engine builds (keeps worlds, mods & skins)")
                                        .size(11.5)
                                        .color(theme::active().ink_tertiary),
                                )
                                .wrap(),
                            );
                        }
                        ui.add_space(5.0);
                    });

                    if do_delete_engines {
                        self.confirm_delete_engines = false;
                        match delete_all_engines(&exe_dir()) {
                            Ok(n) => {
                                self.settings.horizon_dir.clear();
                                self.save_current_settings();
                                self.refresh_builds();
                                let msg = format!("Deleted {n} Horizon engine build(s). Click Download Engine on Play to install fresh.");
                                self.settings_notice = Some((msg.clone(), false));
                                self.notify(format!("Deleted {n} engine build(s)"), AMBER);
                                Self::push_log(&self.shared, format!("[OK] {msg}"));
                                Self::set_status(&self.shared, format!("Deleted {n} engine build(s)"), None);
                            }
                            Err(err) => {
                                self.settings_notice = Some((err.clone(), true));
                                Self::push_log(&self.shared, format!("[ERROR] {err}"));
                                Self::set_status(&self.shared, err, None);
                            }
                        }
                    }

                    if let Some((msg, is_err)) = &self.settings_notice {
                        ui.add_space(8.0);
                        let accent = if *is_err { RED } else { GREEN };
                        egui::Frame::new()
                            .fill(blend_over(CANVAS, accent, 0.12))
                            .stroke(Stroke::new(1.0_f32, blend_over(CANVAS, accent, 0.35)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    status_dot(ui, accent);
                                    ui.add(egui::Label::new(RichText::new(msg).size(12.0).color(theme::active().ink_primary)).wrap());
                                });
                            });
                    }
                    ui.add_space(12.0);
                });
            });
    }
}

impl eframe::App for HorizonOfflineApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Low-end optimization: skip UI rendering & spring ticks while minimized (0% GPU/CPU while playing)
        if ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            return;
        }
        self.drain_ready_mod_icons(ctx);
        #[cfg(not(target_os = "macos"))]
        handle_frameless_resize(ctx);

        // Drag-and-drop installer for .hmod, .hshader, and .zip packs
        let dropped_paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped_paths.is_empty() {
            let game_dir = PathBuf::from(&self.settings.game_dir);
            let mut mods_added = 0usize;
            let mut packs_added = 0usize;
            for src in dropped_paths {
                let ext = src
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase());
                match ext.as_deref() {
                    Some("hmod") => {
                        let mods_dir = game_dir.join("horizon-mods");
                        let _ = std::fs::create_dir_all(&mods_dir);
                        if let Some(name) = src.file_name()
                            && std::fs::copy(&src, mods_dir.join(name)).is_ok()
                        {
                            mods_added += 1;
                        }
                    }
                    Some("hshader") => {
                        if import_shader_pack(&game_dir, &src).is_ok() {
                            packs_added += 1;
                        }
                    }
                    Some("zip") => {
                        let ok = match (self.tab, self.pack_subtab) {
                            (Tab::Packs, PackSubTab::Shaders) => import_shader_pack(&game_dir, &src).is_ok(),
                            (Tab::Packs, PackSubTab::DataPacks) => self
                                .worlds
                                .iter()
                                .find(|w| w.folder == self.selected_world)
                                .is_some_and(|w| import_data_pack(&w.path, &src).is_ok()),
                            _ => import_resource_pack(&game_dir, &src).is_ok(),
                        };
                        if ok {
                            packs_added += 1;
                        }
                    }
                    _ => {}
                }
            }
            if mods_added > 0 {
                self.refresh_mods();
                self.notify(format!("Added {mods_added} mod(s)"), GREEN);
            }
            if packs_added > 0 {
                self.refresh_packs();
                self.notify(format!("Added {packs_added} pack(s)"), GREEN);
            }
        }

        let want_logs = self.show_logs;
        let (busy, status, progress, logs_snapshot, needs_refresh, catalog_refresh, catalog_toast, prepared_dir, downloaded_java, installed_engine) = {
            if let Ok(mut g) = self.shared.lock() {
                let nr = std::mem::take(&mut g.needs_refresh);
                let cr = std::mem::take(&mut g.catalog_needs_refresh);
                let ct = if cr { g.catalog_notice.clone() } else { None };
                let pd = g.last_prepared_dir.take();
                let jh = g.last_java_home.take();
                let ie = g.last_installed_engine.take();
                let logs = if want_logs { g.logs.clone() } else { Vec::new() };
                let status = if g.busy { g.status.clone() } else { String::new() };
                (g.busy, status, g.progress, logs, nr, cr, ct, pd, jh, ie)
            } else {
                (false, String::new(), 0.0, Vec::new(), false, false, None, None, None, None)
            }
        };

        if catalog_refresh {
            self.refresh_mods();
            self.refresh_packs();
            if let Some((msg, is_err)) = catalog_toast {
                self.notify(msg, if is_err { RED } else { GREEN });
            }
        }

        let mut env_dirty = false;
        if let Some(dir) = prepared_dir {
            if !is_managed_resources_dir(&dir) {
                self.settings.resources_dir = dir.to_string_lossy().into_owned();
                self.save_current_settings();
            }
            env_dirty = true;
        }
        if let Some(java_dir) = downloaded_java {
            self.settings.java_home = java_dir.to_string_lossy().into_owned();
            self.save_current_settings();
            env_dirty = true;
        }
        if needs_refresh {
            self.refresh_builds();
            if let Some(root) = installed_engine
                && let Some(idx) = self.builds.iter().position(|b| b.root == root)
            {
                self.select_build(idx);
                let ver = self.active_mc_version();
                self.notify(format!("Switched to Minecraft {ver}"), GREEN);
            }
            self.refresh_mods();
            self.refresh_packs();
            env_dirty = true;
        }
        if env_dirty {
            self.refresh_env_cache();
        }

        #[cfg(not(target_os = "macos"))]
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        // ── 0. Resolve Active Theme Tokens & Paint Separated Backdrop Sibling Layer ──
        let theme_key = (
            Appearance::Dark,
            self.settings.ui_style,
            self.settings.reduced_motion,
        );
        let tokens = ThemeTokens::resolve(Appearance::Dark, theme_key.1, theme_key.2);
        theme::set_active(tokens);
        if theme_key != self.last_theme_key {
            self.last_theme_key = theme_key;
            apply_theme_visuals(ctx, tokens);
        }
        let launch_quiet = self
            .game_launching_until
            .is_some_and(|until| std::time::Instant::now() < until);
        let mut backdrop_tokens = tokens;
        if launch_quiet {
            backdrop_tokens.reduced_motion = true;
        }
        self.backdrop.paint(
            ctx,
            BackdropSpec {
                tokens: backdrop_tokens,
                dimmed: self.tab != Tab::Play,
                rain: self.settings.ambient_rain && !launch_quiet,
            },
        );

        // Keyboard shortcuts for snappy tab switching (Cmd on macOS, Ctrl on Windows/Linux)
        if !ctx.wants_keyboard_input() {
            let mut key_tab = None;
            let mut toggle_logs = false;
            let mut toggle_style = false;
            ctx.input(|i| {
                if i.modifiers.command {
                    if i.key_pressed(egui::Key::Num1) {
                        key_tab = Some(Tab::Play);
                    } else if i.key_pressed(egui::Key::Num2) {
                        key_tab = Some(Tab::Versions);
                    } else if i.key_pressed(egui::Key::Num3) {
                        key_tab = Some(Tab::Skins);
                    } else if i.key_pressed(egui::Key::Num4) {
                        key_tab = Some(Tab::Packs);
                    } else if i.key_pressed(egui::Key::Num5) {
                        key_tab = Some(Tab::Mods);
                    } else if i.key_pressed(egui::Key::Num6) || i.key_pressed(egui::Key::Comma) {
                        key_tab = Some(Tab::Settings);
                    } else if i.key_pressed(egui::Key::L) {
                        toggle_logs = true;
                    } else if i.key_pressed(egui::Key::B) {
                        toggle_style = true;
                    }
                }
            });
            if let Some(t) = key_tab {
                self.switch_tab(t);
            }
            if toggle_logs {
                self.show_logs = !self.show_logs;
            }
            if toggle_style {
                self.settings.ui_style = match self.settings.ui_style {
                    UiStyle::Glass => UiStyle::Blocks,
                    UiStyle::Blocks => UiStyle::Glass,
                };
                self.save_current_settings();
            }
        }

        // ── 1. Clean Integrated Top Bar (44px, genuine Gaussian-blurred Glass or solid Blocks) ──
        egui::TopBottomPanel::top("header_bar")
            .exact_height(44.0)
            .frame(
                egui::Frame::new()
                    .fill(if tokens.is_glass() { Color32::TRANSPARENT } else { tokens.chrome_bg })
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                if tokens.is_glass() {
                    let full = ui.max_rect().expand2(Vec2::new(14.0, 0.0));
                    backdrop::paint_frosted_rect(ui.painter(), full, 0.0, tokens.chrome_bg, Color32::TRANSPARENT, false);
                }
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.logo {
                        ui.add(
                            egui::Image::new((tex.id(), Vec2::splat(22.0)))
                                .corner_radius(CornerRadius::same(5)),
                        );
                    }
                    ui.label(RichText::new(tr("Horizon")).size(14.0).strong().color(tokens.ink_primary));
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .font(theme::mono_font(10.8))
                            .color(tokens.ink_tertiary),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        #[cfg(not(target_os = "macos"))]
                        {
                            if window_ctrl_btn(ui, &mut self.springs, "win_close", WinCtrl::Close).clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                            if window_ctrl_btn(ui, &mut self.springs, "win_max", WinCtrl::Maximize(is_max)).clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                            }
                            if window_ctrl_btn(ui, &mut self.springs, "win_min", WinCtrl::Minimize).clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }
                        }

                        // Quick Style switcher right in the header bar (Glass / Blocks)
                        let style_lbl = match self.settings.ui_style {
                            UiStyle::Glass => tr("Glass"),
                            UiStyle::Blocks => tr("Blocks"),
                        };
                        if ios_button(
                            ui,
                            &mut self.springs,
                            "hdr_style_toggle",
                            style_lbl,
                            ButtonTone::Chip,
                            Vec2::new(66.0, 24.0),
                            true,
                        )
                        .on_hover_text(tr("Switch visual style (Glass / Blocks · Ctrl+B)"))
                        .clicked()
                        {
                            self.settings.ui_style = match self.settings.ui_style {
                                UiStyle::Glass => UiStyle::Blocks,
                                UiStyle::Blocks => UiStyle::Glass,
                            };
                            self.save_current_settings();
                        }

                        if busy {
                            let (sep_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep_r.center_top(), sep_r.center_bottom()],
                                Stroke::new(1.0_f32, HAIRLINE),
                            );
                            let short_status = if status.chars().count() > 26 {
                                let s: String = status.chars().take(25).collect();
                                format!("{s}…")
                            } else {
                                status.clone()
                            };
                            let pill_resp = egui::Frame::new()
                                .fill(tokens.pill_bg)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(99))
                                .inner_margin(Margin::symmetric(10, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                                        paint_spinner(ui, sr.center(), 4.5, ACCENT);
                                        ui.label(RichText::new(short_status).size(11.5).color(theme::active().ink_secondary));
                                    });
                                })
                                .response
                                .interact(Sense::click());
                            if pill_resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if pill_resp.on_hover_text("Toggle activity log").clicked() {
                                self.show_logs = !self.show_logs;
                            }
                        }

                        #[cfg(not(target_os = "macos"))]
                        {
                            let drag_w = ui.available_width().max(16.0);
                            let (_, drag_resp) = ui.allocate_exact_size(Vec2::new(drag_w, 44.0), Sense::click_and_drag());
                            if drag_resp.double_clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                            } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                            }
                        }
                    });
                });

                let r = ui.max_rect();
                ui.painter().line_segment(
                    [Pos2::new(r.left() - 14.0, r.bottom()), Pos2::new(r.right() + 14.0, r.bottom())],
                    Stroke::new(1.0_f32, tokens.hairline),
                );
            });

        // ── 2. Responsive Labeled Sidebar (154px normal / 54px compact on narrow screens) ──
        let wide_nav = ctx.screen_rect().width() >= 740.0;
        let rail_w = if wide_nav { 154.0 } else { 54.0 };
        let enabled_mods_count = self.mods.iter().filter(|m| m.enabled).count();
        let active_packs_count = self.shaders.iter().filter(|s| s.enabled).count()
            + self.resource_packs.iter().filter(|r| r.enabled).count();
        let has_discovered_host = self
            .discovered_lan_hosts
            .lock()
            .ok()
            .is_some_and(|g| !g.is_empty());

        egui::SidePanel::left("icon_rail")
            .resizable(false)
            .exact_width(rail_w)
            .frame(
                egui::Frame::new()
                    .fill(if tokens.is_glass() { Color32::TRANSPARENT } else { tokens.chrome_bg })
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(8, 12)),
            )
            .show(ctx, |ui| {
                let rail_full = ui.max_rect();
                if tokens.is_glass() {
                    let full = rail_full.expand2(Vec2::new(8.0, 12.0));
                    backdrop::paint_frosted_rect(ui.painter(), full, 0.0, tokens.chrome_bg, Color32::TRANSPARENT, false);
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(rail_full.right() + 8.0, rail_full.top() - 12.0),
                        Pos2::new(rail_full.right() + 8.0, rail_full.bottom() + 12.0),
                    ],
                    Stroke::new(1.0_f32, tokens.hairline),
                );
                let item_w = rail_w - 16.0;
                let item_h = 36.0_f32;
                let gap = 5.0_f32;
                let step = item_h + gap;
                let top_h = step * Tab::TOP_RAIL.len() as f32 - gap;
                let (rail_rect, _) = ui.allocate_exact_size(Vec2::new(item_w, top_h), Sense::hover());

                let top_active = Tab::TOP_RAIL.iter().position(|(t, _, _, _)| *t == self.tab);
                let pill_alpha = self.springs.animate(
                    ctx,
                    Id::new("rail_top_vis"),
                    if top_active.is_some() { 1.0 } else { 0.0 },
                    1.0,
                    0.16,
                );
                let target_idx = top_active.unwrap_or(0) as f32;
                let pill_idx = self.springs.animate(ctx, Id::new("rail_pill"), target_idx, 1.0, 0.17);

                if pill_alpha > 0.02 {
                    let pill_r = Rect::from_min_size(
                        Pos2::new(rail_rect.left(), rail_rect.top() + pill_idx * step),
                        Vec2::new(item_w, item_h),
                    );
                    let painter = ui.painter();
                    painter.rect_filled(
                        pill_r,
                        tokens.control_radius(),
                        with_alpha(tokens.accent, (46.0 * pill_alpha).round() as u8),
                    );
                    // Subtle gliding left accent indicator bar
                    let bar_r = Rect::from_min_size(
                        Pos2::new(pill_r.left() + 1.5, pill_r.center().y - 8.5),
                        Vec2::new(3.0, 17.0),
                    );
                    painter.rect_filled(
                        bar_r,
                        CornerRadius::same(2),
                        with_alpha(tokens.accent, (255.0 * pill_alpha).round() as u8),
                    );
                }

                let mut clicked_tab = None;
                for (idx, (tab, icon, label, tip)) in Tab::TOP_RAIL.iter().enumerate() {
                    let btn_r = Rect::from_min_size(
                        Pos2::new(rail_rect.left(), rail_rect.top() + idx as f32 * step),
                        Vec2::new(item_w, item_h),
                    );
                    let active_mix = if top_active.is_some() {
                        1.0 - (pill_idx - idx as f32).abs().clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let (badge, dot) = match tab {
                        Tab::Mods => {
                            if self.lan_host.is_some() {
                                (None, Some(GREEN))
                            } else if has_discovered_host {
                                (None, Some(ACCENT))
                            } else {
                                (Some(enabled_mods_count), None)
                            }
                        }
                        Tab::Packs => (Some(active_packs_count), None),
                        _ => (None, None),
                    };
                    let resp = paint_sidebar_item(
                        ui,
                        &mut self.springs,
                        btn_r,
                        Id::new(("rail_btn", idx)),
                        *icon,
                        label,
                        tip,
                        active_mix,
                        wide_nav,
                        badge,
                        dot,
                    );
                    if resp.clicked() {
                        clicked_tab = Some(*tab);
                    }
                }

                // Bottom utility items (Activity Log + Settings)
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;

                    let (set_r, _) = ui.allocate_exact_size(Vec2::new(item_w, item_h), Sense::hover());
                    let on_settings = self.tab == Tab::Settings;
                    let set_mix = self.springs.animate(
                        ctx,
                        Id::new("rail_set_vis"),
                        if on_settings { 1.0 } else { 0.0 },
                        1.0,
                        0.16,
                    );
                    if set_mix > 0.02 {
                        ui.painter().rect_filled(
                            set_r,
                            CornerRadius::same(10),
                            with_alpha(tokens.accent, (46.0 * set_mix).round() as u8),
                        );
                        let bar_r = Rect::from_min_size(
                            Pos2::new(set_r.left() + 1.5, set_r.center().y - 8.5),
                            Vec2::new(3.0, 17.0),
                        );
                        ui.painter().rect_filled(
                            bar_r,
                            CornerRadius::same(2),
                            with_alpha(tokens.accent, (255.0 * set_mix).round() as u8),
                        );
                    }
                    let set_resp = paint_sidebar_item(
                        ui,
                        &mut self.springs,
                        set_r,
                        Id::new("rail_btn_settings"),
                        RailIcon::Settings,
                        "Settings",
                        "Settings & Performance (Ctrl+6)",
                        set_mix,
                        wide_nav,
                        None,
                        None,
                    );
                    if set_resp.clicked() {
                        clicked_tab = Some(Tab::Settings);
                    }

                    let (log_r, _) = ui.allocate_exact_size(Vec2::new(item_w, item_h), Sense::hover());
                    if self.show_logs {
                        ui.painter().rect_filled(
                            log_r,
                            tokens.control_radius(),
                            with_alpha(tokens.accent, 42),
                        );
                    }
                    let log_resp = paint_sidebar_item(
                        ui,
                        &mut self.springs,
                        log_r,
                        Id::new("rail_btn_logs"),
                        RailIcon::Logs,
                        "Activity",
                        "Activity Log (Ctrl+L)",
                        if self.show_logs { 0.85 } else { 0.0 },
                        wide_nav,
                        None,
                        busy.then_some(ACCENT),
                    );
                    if log_resp.clicked() {
                        self.show_logs = !self.show_logs;
                    }
                });

                if let Some(next) = clicked_tab {
                    self.switch_tab(next);
                }

                let r = ui.max_rect();
                ui.painter().line_segment(
                    [Pos2::new(r.right() + 8.0, r.top() - 12.0), Pos2::new(r.right() + 8.0, r.bottom() + 12.0)],
                    Stroke::new(1.0_f32, HAIRLINE),
                );
            });

        // ── 3. Compact Collapsible Spring Console Drawer (zero clipping at any height) ──
        let win_h = ctx.screen_rect().height();
        let max_drawer = (win_h * 0.24).clamp(96.0, 128.0);
        let drawer_target = if self.show_logs {
            max_drawer
        } else if busy {
            30.0
        } else {
            0.0
        };
        let drawer_h = self.springs.animate(ctx, Id::new("log_drawer_h"), drawer_target, 0.88, 0.22);

        if drawer_h > 2.0 {
            egui::TopBottomPanel::bottom("activity_drawer")
                .exact_height(drawer_h)
                .frame(
                    egui::Frame::new()
                        .fill(if tokens.is_glass() { Color32::TRANSPARENT } else { tokens.chrome_bg })
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::symmetric(14, 5)),
                )
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let top_r = ui.max_rect();
                    if tokens.is_glass() {
                        let full = top_r.expand2(Vec2::new(14.0, 5.0));
                        backdrop::paint_frosted_rect(ui.painter(), full, 0.0, tokens.chrome_bg, Color32::TRANSPARENT, false);
                    }
                    ui.painter().line_segment(
                        [Pos2::new(top_r.left() - 14.0, top_r.top() - 5.0), Pos2::new(top_r.right() + 14.0, top_r.top() - 5.0)],
                        Stroke::new(1.0_f32, tokens.hairline),
                    );

                    let show_clear = self.show_logs && !logs_snapshot.is_empty();
                    let mut right_w = 58.0;
                    if show_clear {
                        right_w += 60.0;
                    }
                    if busy {
                        right_w += 66.0;
                    }
                    let row = SplitRow::new(ui, 20.0, right_w);
                    row.left(ui, |ui, left_w| {
                        ios_progress_bar(ui, &mut self.springs, progress, busy, left_w);
                    });
                    row.right(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let lbl = if self.show_logs { "Hide" } else { "Logs" };
                        if ios_button(ui, &mut self.springs, "drawer_toggle", lbl, ButtonTone::ChipSoft, Vec2::new(54.0, 20.0), true).clicked() {
                            self.show_logs = !self.show_logs;
                        }
                        if show_clear
                            && ios_button(ui, &mut self.springs, "drawer_clear", "Clear", ButtonTone::ChipSoft, Vec2::new(54.0, 20.0), true).clicked()
                            && let Ok(mut g) = self.shared.lock()
                        {
                            g.logs.clear();
                        }
                        if busy
                            && ios_button(ui, &mut self.springs, "drawer_cancel", "Cancel", ButtonTone::Danger, Vec2::new(60.0, 20.0), true).clicked()
                        {
                            self.cancel.store(true, Ordering::Relaxed);
                            Self::set_status(&self.shared, "Cancelling...", None);
                        }
                    });

                    let remaining = ui.available_height();
                    if drawer_h > 44.0 && remaining > 18.0 {
                        let inner_h = (remaining - 8.0).max(12.0);
                        egui::Frame::new()
                            .fill(tokens.input_bg)
                            .stroke(Stroke::new(1.0_f32, tokens.hairline))
                            .corner_radius(tokens.control_radius())
                            .inner_margin(Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .min_scrolled_height(inner_h)
                                    .max_height(inner_h)
                                    .stick_to_bottom(true)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 1.5;
                                        if logs_snapshot.is_empty() {
                                            ui.label(
                                                RichText::new("No console activity yet.")
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(theme::active().ink_tertiary),
                                            );
                                        } else {
                                            for line in &logs_snapshot {
                                                let col = if line.starts_with("[ERROR]") || line.contains("error:") {
                                                    RED
                                                } else if line.starts_with("[OK]")
                                                    || line.starts_with("[DONE]")
                                                    || line.starts_with("[LAUNCH]")
                                                {
                                                    GREEN
                                                } else if line.starts_with("[WARN]") {
                                                    AMBER
                                                } else {
                                                    Color32::from_rgb(186, 198, 220)
                                                };
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(line).monospace().size(10.5).color(col),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        }
                                    });
                            });
                    }
                });
        }

        // ── 4. Foreground Content Shell (transparent over Glass backdrop, solid in Blocks) ──
        let tab_enter = self.springs.animate(ctx, Id::new("tab_enter_t"), 1.0, 1.0, 0.15);
        let enter_offset = if tokens.reduced_motion {
            0.0
        } else {
            ((1.0 - tab_enter).max(0.0) * 7.0).round()
        };
        let pad_x = if ctx.screen_rect().width() < 760.0 { 16 } else { 24 };
        let central_fill = if tokens.is_glass() {
            Color32::TRANSPARENT
        } else {
            tokens.page_bg
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(central_fill).inner_margin(Margin::symmetric(pad_x, 18)))
            .show(ctx, |ui| {
                responsive_container(ui, 1020.0, |ui| {
                    if enter_offset > 0.2 {
                        ui.add_space(enter_offset);
                    }
                    match self.tab {
                        Tab::Play => {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    scroll_content(ui, |ui| self.ui_play_tab(ui, ctx, busy));
                                });
                        }
                        Tab::Versions => {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    scroll_content(ui, |ui| self.ui_versions_tab(ui, ctx, busy));
                                });
                        }
                        Tab::Skins => self.ui_skins_tab(ui, ctx),
                        Tab::Packs => self.ui_packs_tab(ui),
                        Tab::Mods => self.ui_mods_tab(ui, ctx, busy),
                        Tab::Settings => self.ui_settings_tab(ui),
                    }
                });
            });

        self.check_discovered_lan_hosts(ctx, busy);
        self.ui_lan_sync_modal(ctx, busy);
        show_floating_toast(ctx, &mut self.springs, &mut self.toast, drawer_h);
    }
}

// ── Strictly Non-Overlapping Responsive Row Helpers ─────────────────────────

fn toggle_setting_row(
    ui: &mut egui::Ui,
    springs: &mut SpringBank,
    label_w: f32,
    id_salt: &str,
    title: &str,
    hint: &str,
    value: &mut bool,
) -> bool {
    ui.add_space(5.0);
    let mut changed = false;
    let narrow = ui.available_width() < 520.0;
    if narrow {
        let row = SplitRow::new(ui, 24.0, 46.0);
        row.left(ui, |ui, _| {
            ui.label(RichText::new(title).size(12.5).color(theme::active().ink_secondary));
        });
        row.right(ui, |ui| {
            changed = ios_toggle(ui, springs, id_salt, value);
        });
        if !hint.is_empty() {
            ui.add(egui::Label::new(RichText::new(hint).size(11.3).color(theme::active().ink_tertiary)).wrap());
        }
    } else {
        let row = SplitRow::new(ui, 26.0, 48.0);
        row.left(ui, |ui, left_w| {
            left_label(ui, label_w, RichText::new(title).size(12.5).color(theme::active().ink_secondary));
            if !hint.is_empty() {
                left_label(
                    ui,
                    (left_w - label_w - 10.0).max(60.0),
                    RichText::new(hint).size(11.5).color(theme::active().ink_tertiary),
                );
            }
        });
        row.right(ui, |ui| {
            changed = ios_toggle(ui, springs, id_salt, value);
        });
    }
    ui.add_space(5.0);
    changed
}

#[allow(clippy::too_many_arguments)]
fn env_row(
    ui: &mut egui::Ui,
    springs: &mut SpringBank,
    id_salt: &str,
    ok: bool,
    title: &str,
    detail: &str,
    open_path: Option<&std::path::Path>,
    action_label: &str,
    action_enabled: bool,
    shared: &Arc<Mutex<SharedWorker>>,
    action_clicked: &mut bool,
) {
    ui.add_space(5.0);
    let narrow = ui.available_width() < 540.0;
    let right_w = ROW_CHIP_SIZE.x * 2.0 + 14.0;
    let row = SplitRow::new(ui, 28.0, right_w);
    row.paint_hover(ui, springs, ("env_h", id_salt));
    row.left(ui, |ui, left_w| {
        let dot_col = if ok { GREEN } else { AMBER };
        status_dot(ui, dot_col);
        left_label(ui, 114.0, RichText::new(title).size(12.5).strong().color(theme::active().ink_primary));
        if !narrow {
            let path_w = (left_w - 134.0).max(40.0);
            let max_chars = ((path_w / 6.7) as usize).clamp(16, 66);
            let shown = compact_path(detail, max_chars);
            ui.allocate_ui_with_layout(
                Vec2::new(path_w, 22.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(egui::Label::new(RichText::new(shown).size(12.0).color(theme::active().ink_secondary)).truncate())
                        .on_hover_text(detail);
                },
            );
        }
    });
    row.right(ui, |ui| {
        if !action_label.is_empty() {
            if ios_button(ui, springs, (id_salt, "act"), action_label, ButtonTone::Chip, ROW_CHIP_SIZE, action_enabled).clicked() {
                *action_clicked = true;
            }
        } else {
            ui.allocate_exact_size(ROW_CHIP_SIZE, Sense::hover());
        }
        if let Some(path) = open_path
            && ios_button(ui, springs, (id_salt, "open"), "Open", ButtonTone::ChipSoft, ROW_CHIP_SIZE, true)
                .on_hover_text(format!("Open {}", path.display()))
                .clicked()
            && let Err(err) = open_folder_in_explorer(path)
        {
            HorizonOfflineApp::set_status(shared, err, None);
        }
    });
    if narrow {
        let max_chars = ((ui.available_width() / 6.5) as usize).clamp(24, 72);
        let shown = compact_path(detail, max_chars);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.add(egui::Label::new(RichText::new(shown).size(11.3).color(theme::active().ink_secondary)).truncate())
                .on_hover_text(detail);
        });
    }
    ui.add_space(5.0);
}

fn folder_setting_row(
    ui: &mut egui::Ui,
    springs: &mut SpringBank,
    label_w: f32,
    label: &str,
    value: &mut String,
    shared: &Arc<Mutex<SharedWorker>>,
) {
    ui.add_space(5.0);
    let narrow = ui.available_width() < 520.0;
    let right_w = ROW_CHIP_SIZE.x * 2.0 + 14.0;
    if narrow {
        ui.label(RichText::new(label).size(12.0).color(theme::active().ink_secondary));
        ui.add_space(3.0);
        let row = SplitRow::new(ui, 30.0, right_w);
        row.left(ui, |ui, left_w| {
            ui.add(
                egui::TextEdit::singleline(value)
                    .margin(Margin::symmetric(10, 6))
                    .desired_width((left_w - 6.0).max(80.0)),
            );
        });
        row.right(ui, |ui| {
            if ios_button(ui, springs, ("set_open", label), "Open", ButtonTone::ChipSoft, ROW_CHIP_SIZE, !value.trim().is_empty()).clicked()
                && let Err(err) = open_folder_in_explorer(std::path::Path::new(value.trim()))
            {
                HorizonOfflineApp::set_status(shared, err, None);
            }
            if ios_button(ui, springs, ("set_browse", label), "Browse", ButtonTone::Chip, ROW_CHIP_SIZE, true).clicked() {
                let mut dialog = rfd::FileDialog::new();
                if !value.trim().is_empty()
                    && let Some(start) = closest_existing_dir(std::path::Path::new(value.trim()))
                {
                    dialog = dialog.set_directory(start);
                }
                if let Some(dir) = dialog.pick_folder() {
                    *value = dir.to_string_lossy().into_owned();
                }
            }
        });
    } else {
        let row = SplitRow::new(ui, 30.0, right_w);
        row.left(ui, |ui, left_w| {
            left_label(ui, label_w, RichText::new(label).size(12.5).color(theme::active().ink_secondary));
            let input_w = (left_w - label_w - 10.0).max(80.0);
            ui.add(
                egui::TextEdit::singleline(value)
                    .margin(Margin::symmetric(10, 6))
                    .desired_width(input_w),
            );
        });
        row.right(ui, |ui| {
            if ios_button(ui, springs, ("set_open", label), "Open", ButtonTone::ChipSoft, ROW_CHIP_SIZE, !value.trim().is_empty()).clicked()
                && let Err(err) = open_folder_in_explorer(std::path::Path::new(value.trim()))
            {
                HorizonOfflineApp::set_status(shared, err, None);
            }
            if ios_button(ui, springs, ("set_browse", label), "Browse", ButtonTone::Chip, ROW_CHIP_SIZE, true).clicked() {
                let mut dialog = rfd::FileDialog::new();
                if !value.trim().is_empty()
                    && let Some(start) = closest_existing_dir(std::path::Path::new(value.trim()))
                {
                    dialog = dialog.set_directory(start);
                }
                if let Some(dir) = dialog.pick_folder() {
                    *value = dir.to_string_lossy().into_owned();
                }
            }
        });
    }
    ui.add_space(5.0);
}

fn text_setting_row(
    ui: &mut egui::Ui,
    label_w: f32,
    label: &str,
    value: &mut String,
    hint: &str,
    fixed_w: Option<f32>,
) {
    ui.add_space(5.0);
    if ui.available_width() < 460.0 {
        ui.label(RichText::new(label).size(12.0).color(theme::active().ink_secondary));
        ui.add_space(3.0);
        let input_w = fixed_w
            .map(|w| w.min((ui.available_width() - 8.0).max(80.0)))
            .unwrap_or_else(|| (ui.available_width() - 8.0).max(80.0));
        ui.add(
            egui::TextEdit::singleline(value)
                .margin(Margin::symmetric(10, 6))
                .desired_width(input_w)
                .hint_text(hint),
        );
    } else {
        split_row(
            ui,
            30.0,
            0.0,
            |ui, left_w| {
                left_label(ui, label_w, RichText::new(label).size(12.5).color(theme::active().ink_secondary));
                let input_w = fixed_w
                    .map(|w| w.min((left_w - label_w - 10.0).max(80.0)))
                    .unwrap_or_else(|| (left_w - label_w - 10.0).max(80.0));
                ui.add(
                    egui::TextEdit::singleline(value)
                        .margin(Margin::symmetric(10, 6))
                        .desired_width(input_w)
                        .hint_text(hint),
                );
            },
            |_| {},
        );
    }
    ui.add_space(5.0);
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Horizon Offline")
        .with_decorations(cfg!(target_os = "macos"))
        .with_inner_size([960.0, 600.0])
        .with_min_inner_size([660.0, 460.0]);
    if let Some(icon) = horizon_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        multisampling: 0,
        ..Default::default()
    };
    eframe::run_native(
        "Horizon Offline",
        options,
        Box::new(|cc| Ok(Box::new(HorizonOfflineApp::new(cc)))),
    )
}
