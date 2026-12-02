#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod horizon;
mod mojang;
mod ui_kit;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Vec2,
};
use horizon::{
    HorizonBuild, LauncherSettings, ModInfo, PINNED_MC_VERSION, check_lan_firewall_ready,
    closest_existing_dir, configure_lan_firewall, default_engine_dir, default_java_runtime_dir,
    default_resources_dir, detect_java_home, detect_lan_ipv4, discover_horizon_builds,
    download_horizon_engine, exe_dir, has_prepared_resources, launch_horizon_client, load_settings,
    open_folder_in_explorer, read_research_lock_pin, run_horizon_prepare, save_settings,
    scan_installed_mods, set_mod_enabled,
};
use mojang::{
    DEFAULT_JAVA_COMPONENT, DownloadOptions, VersionManifest, download_java_runtime,
    download_minecraft_version, fetch_manifest,
};
use ui_kit::{
    ACCENT, AMBER, ButtonTone, CANVAS, GREEN, HAIRLINE, RED, SIDEBAR_BG, SURFACE_ALT,
    SURFACE_HOVER, SpringBank, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, TOP_EDGE, compact_path,
    configure_theme_and_fonts, grouped_card, hairline_divider, ios_button, ios_progress_bar,
    ios_segmented, ios_toggle, lerp_color, pill_badge, section_caption, surface_card, with_alpha,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play = 0,
    Versions = 1,
    Mods = 2,
    Settings = 3,
}

impl Tab {
    const ALL: [(Tab, &'static str, &'static str); 4] = [
        (Tab::Play, "▶", "Play"),
        (Tab::Versions, "⬇", "Versions"),
        (Tab::Mods, "◈", "Mods"),
        (Tab::Settings, "⚙", "Settings"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VersionFilter {
    Release,
    Snapshot,
    All,
}

struct SharedWorker {
    busy: bool,
    status: String,
    progress: f32,
    logs: Vec<String>,
    manifest: Option<VersionManifest>,
    needs_refresh: bool,
    last_prepared_dir: Option<PathBuf>,
    last_java_home: Option<PathBuf>,
    lan_firewall_ok: bool,
    lan_ip: Option<String>,
}

impl Default for SharedWorker {
    fn default() -> Self {
        Self {
            busy: false,
            status: "Ready — Offline mode active".to_owned(),
            progress: 0.0,
            logs: Vec::new(),
            manifest: None,
            needs_refresh: false,
            last_prepared_dir: None,
            last_java_home: None,
            lan_firewall_ok: false,
            lan_ip: None,
        }
    }
}

struct HorizonOfflineApp {
    tab: Tab,
    settings: LauncherSettings,
    builds: Vec<HorizonBuild>,
    selected_build: usize,
    mods: Vec<ModInfo>,
    version_filter: VersionFilter,
    version_search: String,
    show_logs: bool,
    shared: Arc<Mutex<SharedWorker>>,
    cancel: Arc<AtomicBool>,
    springs: SpringBank,
}

impl HorizonOfflineApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_theme_and_fonts(&cc.egui_ctx);
        let settings = load_settings();
        let builds = discover_horizon_builds(&settings.horizon_dir, &exe_dir());
        let mods = scan_installed_mods(&PathBuf::from(&settings.game_dir));

        let app = Self {
            tab: Tab::Play,
            settings,
            builds,
            selected_build: 0,
            mods,
            version_filter: VersionFilter::Release,
            version_search: String::new(),
            show_logs: false,
            shared: Arc::new(Mutex::new(SharedWorker::default())),
            cancel: Arc::new(AtomicBool::new(false)),
            springs: SpringBank::default(),
        };
        app.spawn_manifest_fetch(cc.egui_ctx.clone(), true);
        app.spawn_lan_probe(cc.egui_ctx.clone());
        app
    }

    fn switch_tab(&mut self, next: Tab) {
        if self.tab != next {
            self.tab = next;
            // Subtle critically-damped page arrival settle (starts 8px down -> settles at 0)
            self.springs.snap(Id::new("page_settle"), 1.0, 1.0, 0.22);
        }
    }

    fn push_log(shared: &Arc<Mutex<SharedWorker>>, line: impl Into<String>) {
        if let Ok(mut g) = shared.lock() {
            g.logs.push(line.into());
            if g.logs.len() > 600 {
                let drop_n = g.logs.len() - 600;
                g.logs.drain(0..drop_n);
            }
        }
    }

    fn set_status(shared: &Arc<Mutex<SharedWorker>>, status: impl Into<String>, progress: Option<f32>) {
        if let Ok(mut g) = shared.lock() {
            g.status = status.into();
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
            g.status = "Configuring Windows Firewall for Horizon LAN...".to_owned();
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
                        g.status = "Windows Firewall updated — LAN hosting & discovery allowed".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) => {
                        g.status = format!("Firewall setup failed: {err}");
                        g.progress = 0.0;
                        g.logs.push(format!("[ERROR] {err}"));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn refresh_builds(&mut self) {
        let prev_exe = self.current_build().map(|b| b.client_exe.clone());
        self.builds = discover_horizon_builds(&self.settings.horizon_dir, &exe_dir());
        self.selected_build = prev_exe
            .and_then(|exe| self.builds.iter().position(|b| b.client_exe == exe))
            .unwrap_or(0);
    }

    fn refresh_mods(&mut self) {
        self.mods = scan_installed_mods(&PathBuf::from(&self.settings.game_dir));
    }

    fn current_build(&self) -> Option<&HorizonBuild> {
        self.builds.get(self.selected_build).or_else(|| self.builds.first())
    }

    fn active_mc_version(&self) -> String {
        let trimmed = self.settings.mc_version.trim();
        if trimmed.is_empty() {
            PINNED_MC_VERSION.to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    fn effective_resources_dir(&self) -> Option<PathBuf> {
        if !self.settings.resources_dir.trim().is_empty() {
            let p = PathBuf::from(self.settings.resources_dir.trim());
            if has_prepared_resources(&p) {
                return Some(p);
            }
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
                Self::set_status(&shared, "Fetching Mojang Piston Meta manifest...", Some(0.15));
                ctx.request_repaint();
            }
            match fetch_manifest() {
                Ok(manifest) => {
                    let latest = manifest.latest.release.clone();
                    if let Ok(mut g) = shared.lock() {
                        g.manifest = Some(manifest);
                        if !silent {
                            g.status = format!("Mojang manifest synced (latest: {latest})");
                            g.progress = 1.0;
                        }
                    }
                }
                Err(err) => {
                    Self::push_log(&shared, format!("[WARN] {err}"));
                    if !silent {
                        Self::set_status(&shared, format!("Manifest fetch failed: {err}"), Some(0.0));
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
            g.status = format!("Syncing official Minecraft {version_id}...");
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
                Self::set_status(&shared, format!("Minecraft {version_id} — {stage}"), Some(frac));
                ctx.request_repaint();
            };
            let on_log = |line: &str| {
                Self::push_log(&shared, line.to_owned());
                ctx.request_repaint();
            };

            let res = download_minecraft_version(
                &version_id,
                &out_dir,
                manifest.as_ref(),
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
                        g.status = format!("Minecraft {version_id} verified & ready");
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

    fn spawn_download_engine(&mut self, ctx: egui::Context) {
        if self.shared.lock().map(|g| g.busy).unwrap_or(true) {
            return;
        }
        self.save_current_settings();
        self.cancel.store(false, Ordering::Relaxed);
        self.show_logs = true;
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.02;
            g.status = "Downloading Horizon Rust engine...".to_owned();
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let url = self.settings.engine_url.clone();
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
            let res = download_horizon_engine(&url, &dest, &cancel, &on_progress, &on_log);
            if let Ok(mut g) = shared.lock() {
                g.busy = false;
                g.needs_refresh = true;
                match res {
                    Ok(_) => {
                        g.status = "Horizon Rust engine ready".to_owned();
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
            g.status = "Downloading official Java 25 runtime...".to_owned();
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let url = self.settings.java_runtime_url.clone();
        let dest = default_java_runtime_dir();
        let jobs = self.settings.download_jobs.clamp(1, 24);

        thread::spawn(move || {
            let on_progress = |stage: &str, done: usize, total: usize| {
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                Self::set_status(&shared, format!("Java 25 — {stage}"), Some(frac));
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
                        g.status = "Java 25 runtime ready".to_owned();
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
            Self::set_status(
                &self.shared,
                "No Horizon build found — click Download Engine first",
                Some(0.0),
            );
            return;
        };
        let ver = self.active_mc_version();
        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let out_dir = if self.settings.resources_dir.trim().is_empty() {
            default_resources_dir(&ver)
        } else {
            PathBuf::from(self.settings.resources_dir.trim())
        };
        let server_jar = mc_dir.join("versions").join(&ver).join("server.jar");

        self.save_current_settings();
        self.cancel.store(false, Ordering::Relaxed);
        self.show_logs = true;
        if let Ok(mut g) = self.shared.lock() {
            g.busy = true;
            g.progress = 0.02;
            g.status = "Verifying Mojang files, Java 25 & preparing resources...".to_owned();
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
                        g.status = "Horizon resources prepared — ready to play offline!".to_owned();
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

    fn launch_game(&mut self) {
        self.save_current_settings();
        let Some(build) = self.current_build().cloned() else {
            Self::set_status(&self.shared, "No Horizon build found — download engine first", Some(0.0));
            return;
        };
        let res = self.effective_resources_dir();
        if res.is_none() {
            Self::set_status(
                &self.shared,
                "Resources not prepared yet — click Prepare Resources once",
                Some(0.0),
            );
            return;
        }
        let game_dir = PathBuf::from(&self.settings.game_dir);
        match launch_horizon_client(
            &build,
            &game_dir,
            res.as_deref(),
            &self.settings.username,
            self.settings.fullscreen,
            &self.settings.server_address,
            &self.settings.extra_args,
        ) {
            Ok(()) => {
                let name = horizon::sanitize_username(&self.settings.username);
                Self::push_log(
                    &self.shared,
                    format!("[LAUNCH] Started {} offline as {name}", build.client_exe.display()),
                );
                Self::set_status(
                    &self.shared,
                    format!("Launched {} offline as {name}", build.label),
                    Some(1.0),
                );
            }
            Err(err) => {
                Self::push_log(&self.shared, format!("[ERROR] {err}"));
                Self::set_status(&self.shared, format!("Launch failed: {err}"), Some(0.0));
            }
        }
    }

    // ── Play Tab ────────────────────────────────────────────────────────────

    fn ui_play_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        let engine_path = self.current_build().map(|b| b.root.clone());
        let has_engine = engine_path.is_some();
        let ver = self.active_mc_version();
        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let has_mc = mc_dir.join("versions").join(&ver).join(format!("{ver}.jar")).is_file();
        let java_home = detect_java_home(&self.settings.java_home);
        let has_java = java_home.is_some();
        let res_dir = self.effective_resources_dir();
        let has_res = res_dir.is_some();
        let game_dir = PathBuf::from(&self.settings.game_dir);
        let ready_to_play = has_engine && has_res;

        // Compact header with live state pill
        ui.horizontal(|ui| {
            ui.label(RichText::new("Play Offline").size(21.0).strong().color(TEXT_PRIMARY));
            ui.add_space(6.0);
            if ready_to_play {
                pill_badge(ui, "READY", GREEN);
            } else {
                pill_badge(ui, "SETUP NEEDED", AMBER);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pill_badge(ui, &format!("MC {ver}"), ACCENT);
            });
        });
        ui.add_space(8.0);

        // Hero Launch Card (responsive 2-column on wide windows, stacked on compact windows)
        let avail_w = ui.available_width();
        let compact = avail_w < 610.0;

        surface_card().show(ui, |ui| {
            let render_profile = |ui: &mut egui::Ui, springs: &mut SpringBank, settings: &mut LauncherSettings, builds: &[HorizonBuild], selected_build: &mut usize| -> bool {
                let mut want_refresh = false;
                let field_w = if compact { (ui.available_width() - 95.0).clamp(140.0, 320.0) } else { 220.0 };
                egui::Grid::new("hero_profile_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Username").size(12.5).color(TEXT_SECONDARY));
                        ui.add(
                            egui::TextEdit::singleline(&mut settings.username)
                                .desired_width(field_w)
                                .hint_text("Player (3–16 chars)"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Engine").size(12.5).color(TEXT_SECONDARY));
                        ui.horizontal(|ui| {
                            let selected_label = builds
                                .get(*selected_build)
                                .or_else(|| builds.first())
                                .map(|b| b.label.clone())
                                .unwrap_or_else(|| "Not installed".to_owned());
                            egui::ComboBox::from_id_salt("horizon_build_combo")
                                .width((field_w - 36.0).max(120.0))
                                .selected_text(selected_label)
                                .show_ui(ui, |ui| {
                                    for (idx, b) in builds.iter().enumerate() {
                                        ui.selectable_value(selected_build, idx, &b.label);
                                    }
                                });
                            if ios_button(ui, springs, "refresh_builds_btn", "↻", ButtonTone::Subtle, Vec2::new(28.0, 24.0), !busy)
                                .on_hover_text("Rescan Horizon builds")
                                .clicked()
                            {
                                want_refresh = true;
                            }
                        });
                        ui.end_row();
                    });
                want_refresh
            };

            let mut do_launch = false;
            let mut do_prepare = false;
            let mut do_engine = false;
            let mut do_refresh = false;

            if compact {
                do_refresh = render_profile(ui, &mut self.springs, &mut self.settings, &self.builds, &mut self.selected_build);
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ready_to_play {
                        if ios_button(ui, &mut self.springs, "cta_play", "▶  Play Offline", ButtonTone::PrimaryGreen, Vec2::new(150.0, 38.0), !busy).clicked() {
                            do_launch = true;
                        }
                        if ios_button(ui, &mut self.springs, "cta_reprep", "Re-prepare", ButtonTone::Subtle, Vec2::new(100.0, 38.0), !busy).clicked() {
                            do_prepare = true;
                        }
                    } else if !has_engine {
                        if ios_button(ui, &mut self.springs, "cta_dl_eng", "Download Engine", ButtonTone::Amber, Vec2::new(165.0, 38.0), !busy).clicked() {
                            do_engine = true;
                        }
                    } else {
                        if ios_button(ui, &mut self.springs, "cta_prep_now", "Setup & Prepare", ButtonTone::Accent, Vec2::new(160.0, 38.0), !busy).clicked() {
                            do_prepare = true;
                        }
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        do_refresh = render_profile(ui, &mut self.springs, &mut self.settings, &self.builds, &mut self.selected_build);
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ready_to_play {
                                    if ios_button(ui, &mut self.springs, "cta_play", "▶  Play Offline", ButtonTone::PrimaryGreen, Vec2::new(162.0, 40.0), !busy).clicked() {
                                        do_launch = true;
                                    }
                                } else if !has_engine {
                                    if ios_button(ui, &mut self.springs, "cta_dl_eng", "Download Engine", ButtonTone::Amber, Vec2::new(162.0, 40.0), !busy).clicked() {
                                        do_engine = true;
                                    }
                                } else if ios_button(ui, &mut self.springs, "cta_prep_now", "Setup & Prepare", ButtonTone::Accent, Vec2::new(162.0, 40.0), !busy)
                                    .on_hover_text("Auto-downloads Vanilla MC, libraries & Java 25, then prepares Horizon")
                                    .clicked()
                                {
                                    do_prepare = true;
                                }
                            });
                            ui.add_space(4.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let hint = if ready_to_play {
                                    "100% offline · zero login needed"
                                } else if !has_engine {
                                    "Step 1: Fetch Horizon Rust engine"
                                } else {
                                    "1-click auto-syncs Mojang + Java 25"
                                };
                                ui.label(RichText::new(hint).size(11.0).color(TEXT_TERTIARY));
                            });
                        });
                    });
                });
            }

            if do_refresh {
                self.refresh_builds();
            }
            if do_launch {
                self.launch_game();
            } else if do_engine {
                self.spawn_download_engine(ctx.clone());
            } else if do_prepare {
                self.spawn_prepare_resources(ctx.clone());
            }
        });

        ui.add_space(10.0);
        section_caption(ui, "Environment & LAN");

        // Compact iOS Grouped Inset List — every item has its own clean inline actions
        let (lan_fw_ok, lan_ip) = self
            .shared
            .lock()
            .map(|g| (g.lan_firewall_ok, g.lan_ip.clone()))
            .unwrap_or((false, None));

        let mut act_engine = false;
        let mut act_vanilla = false;
        let mut act_java = false;
        let mut act_prepare = false;
        let mut act_lan = false;
        let path_chars = ((avail_w - 300.0) / 6.8).clamp(22.0, 56.0) as usize;

        grouped_card().show(ui, |ui| {
            // 1. Horizon Rust Engine
            let engine_detail = self
                .current_build()
                .map(|b| b.root.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Not installed".to_owned());
            env_row(
                ui,
                &mut self.springs,
                "row_engine",
                has_engine,
                "Horizon Engine",
                &engine_detail,
                path_chars,
                engine_path.as_deref(),
                if has_engine { "Update" } else { "Download" },
                if has_engine { ButtonTone::Subtle } else { ButtonTone::Amber },
                !busy,
                &self.shared,
                &mut act_engine,
            );
            hairline_divider(ui);

            // 2. Vanilla Minecraft files
            let mc_detail = if has_mc {
                mc_dir.to_string_lossy().into_owned()
            } else {
                format!("Will auto-pull Minecraft {ver} from Mojang")
            };
            env_row(
                ui,
                &mut self.springs,
                "row_mc",
                has_mc,
                &format!("Vanilla {ver}"),
                &mc_detail,
                path_chars,
                Some(mc_dir.as_path()),
                if has_mc { "Verify" } else { "Download" },
                if has_mc { ButtonTone::Subtle } else { ButtonTone::Accent },
                !busy,
                &self.shared,
                &mut act_vanilla,
            );
            hairline_divider(ui);

            // 3. Java 25 Runtime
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
                path_chars,
                java_home.as_deref(),
                if has_java { "Reinstall" } else { "Install" },
                ButtonTone::Subtle,
                !busy,
                &self.shared,
                &mut act_java,
            );
            hairline_divider(ui);

            // 4. Prepared Horizon Data
            let res_detail = res_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Run Prepare once to build offline assets".to_owned());
            env_row(
                ui,
                &mut self.springs,
                "row_res",
                has_res,
                "Prepared Data",
                &res_detail,
                path_chars,
                res_dir.as_deref(),
                if has_res { "Rebuild" } else { "Prepare" },
                if has_res { ButtonTone::Subtle } else { ButtonTone::Accent },
                !busy && has_engine,
                &self.shared,
                &mut act_prepare,
            );
            hairline_divider(ui);

            // 5. Game Saves & Mods Folder
            let game_detail = game_dir.to_string_lossy().into_owned();
            let mut _noop = false;
            env_row(
                ui,
                &mut self.springs,
                "row_game",
                true,
                "Game Directory",
                &game_detail,
                path_chars,
                Some(game_dir.as_path()),
                "",
                ButtonTone::Subtle,
                false,
                &self.shared,
                &mut _noop,
            );
            hairline_divider(ui);

            // 6. LAN Multiplayer & Firewall
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let dot_col = if lan_fw_ok { GREEN } else { AMBER };
                ui.label(RichText::new("●").size(10.0).color(dot_col));
                ui.add_sized(
                    [104.0, 20.0],
                    egui::Label::new(RichText::new("LAN & Firewall").size(12.5).strong().color(TEXT_PRIMARY)),
                );
                let lan_summary = match (&lan_ip, lan_fw_ok) {
                    (Some(ip), true) => format!("Allowed · IP {ip}"),
                    (Some(ip), false) => format!("Firewall blocked · IP {ip}"),
                    (None, true) => "Allowed (UDP 4445 + TCP)".to_owned(),
                    (None, false) => "Firewall not configured".to_owned(),
                };
                ui.label(RichText::new(lan_summary).size(11.5).color(TEXT_SECONDARY));

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let tone = if lan_fw_ok { ButtonTone::Subtle } else { ButtonTone::Amber };
                    let lbl = if lan_fw_ok { "Re-apply" } else { "Allow LAN" };
                    if ios_button(ui, &mut self.springs, "row_lan_fw", lbl, tone, Vec2::new(72.0, 24.0), !busy).clicked() {
                        act_lan = true;
                    }
                    if let Some(ip) = lan_ip
                        && ios_button(ui, &mut self.springs, "row_lan_copy", "Copy IP", ButtonTone::Subtle, Vec2::new(62.0, 24.0), true)
                            .on_hover_text(format!("Copy {ip} for Direct Connection (<IP>:<port>)"))
                            .clicked()
                    {
                        ctx.copy_text(ip.clone());
                        Self::set_status(&self.shared, format!("Copied LAN IP {ip} to clipboard"), None);
                    }
                });
            });
            ui.add_space(4.0);
        });

        if act_engine {
            self.spawn_download_engine(ctx.clone());
        } else if act_vanilla {
            self.spawn_download_version(ctx.clone(), ver);
        } else if act_java {
            self.spawn_download_java(ctx.clone());
        } else if act_prepare {
            self.spawn_prepare_resources(ctx.clone());
        } else if act_lan {
            self.spawn_allow_lan_firewall(ctx.clone());
        }
    }

    // ── Versions Tab ────────────────────────────────────────────────────────

    fn ui_versions_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Minecraft Versions").size(21.0).strong().color(TEXT_PRIMARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ios_button(ui, &mut self.springs, "ver_refresh", "Refresh", ButtonTone::Subtle, Vec2::new(76.0, 28.0), !busy).clicked() {
                    self.spawn_manifest_fetch(ctx.clone(), false);
                }
            });
        });
        ui.add_space(8.0);

        // Compact iOS filter bar with sliding segmented control
        surface_card().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ios_segmented(
                    ui,
                    &mut self.springs,
                    "ver_filter_seg",
                    &mut self.version_filter,
                    &[
                        (VersionFilter::Release, "Releases"),
                        (VersionFilter::Snapshot, "Snapshots"),
                        (VersionFilter::All, "All"),
                    ],
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.version_search)
                        .desired_width(130.0)
                        .hint_text("Search e.g. 26.3"),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Server").size(12.0).color(TEXT_SECONDARY));
                ios_toggle(ui, &mut self.springs, "ver_inc_srv", &mut self.settings.include_server);
                ui.add_space(4.0);
                ui.label(RichText::new("Assets").size(12.0).color(TEXT_SECONDARY));
                ios_toggle(ui, &mut self.springs, "ver_inc_assets", &mut self.settings.include_assets);
            });
        });

        ui.add_space(8.0);

        let manifest = self.shared.lock().ok().and_then(|g| g.manifest.clone());
        let Some(manifest) = manifest else {
            surface_card().show(ui, |ui| {
                ui.label(RichText::new("Loading Mojang Piston Meta manifest...").color(TEXT_SECONDARY));
            });
            return;
        };

        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let query = self.version_search.trim().to_ascii_lowercase();
        let mut to_download: Option<String> = None;

        grouped_card().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let filtered: Vec<_> = manifest
                        .versions
                        .iter()
                        .filter(|v| {
                            let type_ok = match self.version_filter {
                                VersionFilter::Release => v.kind == "release",
                                VersionFilter::Snapshot => v.kind == "snapshot",
                                VersionFilter::All => true,
                            };
                            type_ok && (query.is_empty() || v.id.to_ascii_lowercase().contains(&query))
                        })
                        .take(140)
                        .collect();

                    for (idx, v) in filtered.iter().enumerate() {
                        if idx > 0 {
                            hairline_divider(ui);
                        }
                        let installed = mc_dir
                            .join("versions")
                            .join(&v.id)
                            .join(format!("{}.jar", v.id))
                            .is_file();
                        let date = v.release_time.get(..10).unwrap_or(&v.release_time);

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [88.0, 22.0],
                                egui::Label::new(RichText::new(&v.id).size(13.0).strong().color(TEXT_PRIMARY)),
                            );
                            if v.id == PINNED_MC_VERSION {
                                pill_badge(ui, "HORIZON", ACCENT);
                            } else {
                                ui.label(RichText::new(&v.kind).size(11.5).color(TEXT_TERTIARY));
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new(date).monospace().size(11.0).color(TEXT_SECONDARY));

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (lbl, tone) = if installed {
                                    ("Verify", ButtonTone::Subtle)
                                } else {
                                    ("Download", ButtonTone::Accent)
                                };
                                if ios_button(
                                    ui,
                                    &mut self.springs,
                                    ("ver_dl", &v.id),
                                    lbl,
                                    tone,
                                    Vec2::new(76.0, 24.0),
                                    !busy,
                                )
                                .clicked()
                                {
                                    self.settings.mc_version = v.id.clone();
                                    to_download = Some(v.id.clone());
                                }
                                if installed {
                                    pill_badge(ui, "INSTALLED", GREEN);
                                }
                            });
                        });
                        ui.add_space(4.0);
                    }
                });
        });

        if let Some(vid) = to_download {
            self.spawn_download_version(ctx.clone(), vid);
        }
    }

    // ── Mods Tab ────────────────────────────────────────────────────────────

    fn ui_mods_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mods").size(21.0).strong().color(TEXT_PRIMARY));
            ui.add_space(6.0);
            pill_badge(ui, &format!("{} installed", self.mods.len()), ACCENT);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ios_button(ui, &mut self.springs, "mods_open", "Open Folder", ButtonTone::Subtle, Vec2::new(88.0, 28.0), true).clicked() {
                    let dir = PathBuf::from(&self.settings.game_dir).join("horizon-mods");
                    if let Err(err) = open_folder_in_explorer(&dir) {
                        Self::set_status(&self.shared, err, None);
                    }
                }
                if ios_button(ui, &mut self.springs, "mods_add", "+ Add .hmod", ButtonTone::Accent, Vec2::new(96.0, 28.0), true).clicked() {
                    let mut dialog = rfd::FileDialog::new().add_filter("Horizon Mod", &["hmod"]);
                    let mods_dir = PathBuf::from(&self.settings.game_dir).join("horizon-mods");
                    if let Some(start) = closest_existing_dir(&mods_dir) {
                        dialog = dialog.set_directory(start);
                    }
                    if let Some(src) = dialog.pick_file()
                        && let Some(name) = src.file_name()
                    {
                        let dst = mods_dir.join(name);
                        if let Some(p) = dst.parent() {
                            let _ = std::fs::create_dir_all(p);
                        }
                        if let Err(err) = std::fs::copy(&src, &dst) {
                            Self::set_status(&self.shared, format!("Copy failed: {err}"), None);
                        } else {
                            Self::set_status(&self.shared, format!("Added {}", name.to_string_lossy()), None);
                            self.refresh_mods();
                        }
                    }
                }
                if ios_button(ui, &mut self.springs, "mods_ref", "↻", ButtonTone::Subtle, Vec2::new(28.0, 28.0), true)
                    .on_hover_text("Rescan mods")
                    .clicked()
                {
                    self.refresh_mods();
                }
            });
        });
        ui.add_space(8.0);

        let game_dir = PathBuf::from(&self.settings.game_dir);
        let mut toggled: Option<(String, bool)> = None;

        grouped_card().show(ui, |ui| {
            if self.mods.is_empty() {
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No .hmod files installed").size(14.0).strong().color(TEXT_PRIMARY));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Click '+ Add .hmod' or drop mods into horizon-mods/ to manage them here.")
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.add_space(18.0);
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, m) in self.mods.iter().enumerate() {
                            if idx > 0 {
                                hairline_divider(ui);
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let mut on = m.enabled;
                                if ios_toggle(ui, &mut self.springs, ("mod_sw", &m.mod_id), &mut on) {
                                    toggled = Some((m.mod_id.clone(), on));
                                }
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&m.name).size(13.0).strong().color(TEXT_PRIMARY));
                                    ui.label(
                                        RichText::new(format!("{} · v{}", m.mod_id, m.version))
                                            .size(11.0)
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let kind_col = match m.kind.as_str() {
                                        "native" => GREEN,
                                        "wasm" => ACCENT,
                                        _ => AMBER,
                                    };
                                    pill_badge(ui, &m.kind.to_ascii_uppercase(), kind_col);
                                });
                            });
                            ui.add_space(6.0);
                        }
                    });
            }
        });

        if let Some((id, on)) = toggled {
            let _ = set_mod_enabled(&game_dir, &id, on);
            self.refresh_mods();
        }
    }

    // ── Settings Tab ────────────────────────────────────────────────────────

    fn ui_settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Settings").size(21.0).strong().color(TEXT_PRIMARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ios_button(ui, &mut self.springs, "settings_save", "Save Changes", ButtonTone::Accent, Vec2::new(108.0, 28.0), true).clicked() {
                    self.save_current_settings();
                    self.refresh_builds();
                    self.refresh_mods();
                    Self::set_status(&self.shared, "Settings saved", None);
                }
            });
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let input_w = (ui.available_width() - 295.0).clamp(160.0, 460.0);

                section_caption(ui, "Directories");
                grouped_card().show(ui, |ui| {
                    folder_setting_row(ui, &mut self.springs, "Game Directory", &mut self.settings.game_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Minecraft Dir", &mut self.settings.minecraft_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Custom Horizon", &mut self.settings.horizon_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Prepared Data", &mut self.settings.resources_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Java 25 Home", &mut self.settings.java_home, input_w, &self.shared);
                });

                ui.add_space(10.0);
                section_caption(ui, "Endpoints & Multiplayer");
                let wide_w = (ui.available_width() - 170.0).clamp(180.0, 560.0);
                grouped_card().show(ui, |ui| {
                    text_setting_row(ui, "Engine Zip URL", &mut self.settings.engine_url, "https://.../horizon-engine-windows-x64.zip", wide_w);
                    hairline_divider(ui);
                    text_setting_row(ui, "Java Endpoint", &mut self.settings.java_runtime_url, "Mojang all.json or Adoptium Java 25 zip URL", wide_w);
                    hairline_divider(ui);
                    text_setting_row(ui, "Auto-Join Server", &mut self.settings.server_address, "optional host:port (offline/LAN)", wide_w);
                });

                ui.add_space(10.0);
                section_caption(ui, "Launch & Downloads");
                grouped_card().show(ui, |ui| {
                    text_setting_row(ui, "Target MC Version", &mut self.settings.mc_version, PINNED_MC_VERSION, 140.0);
                    hairline_divider(ui);
                    text_setting_row(ui, "Extra Args", &mut self.settings.extra_args, "e.g. --render-distance 16", wide_w);
                    hairline_divider(ui);
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([124.0, 22.0], egui::Label::new(RichText::new("Parallel Jobs").size(12.5).color(TEXT_SECONDARY)));
                        ui.add(egui::Slider::new(&mut self.settings.download_jobs, 1..=24));
                    });
                    ui.add_space(5.0);
                    hairline_divider(ui);
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([124.0, 22.0], egui::Label::new(RichText::new("Start Fullscreen").size(12.5).color(TEXT_SECONDARY)));
                        ios_toggle(ui, &mut self.springs, "settings_fs", &mut self.settings.fullscreen);
                    });
                    ui.add_space(5.0);
                });
            });
    }
}

impl eframe::App for HorizonOfflineApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let (busy, status, progress, logs_snapshot, needs_refresh, prepared_dir, downloaded_java) = {
            if let Ok(mut g) = self.shared.lock() {
                let nr = std::mem::take(&mut g.needs_refresh);
                let pd = g.last_prepared_dir.take();
                let jh = g.last_java_home.take();
                (g.busy, g.status.clone(), g.progress, g.logs.clone(), nr, pd, jh)
            } else {
                (false, String::new(), 0.0, Vec::new(), false, None, None)
            }
        };

        if let Some(dir) = prepared_dir {
            self.settings.resources_dir = dir.to_string_lossy().into_owned();
            self.save_current_settings();
        }
        if let Some(java_dir) = downloaded_java {
            self.settings.java_home = java_dir.to_string_lossy().into_owned();
            self.save_current_settings();
        }
        if needs_refresh {
            self.refresh_builds();
            self.refresh_mods();
        }

        let win_w = ctx.screen_rect().width();
        let sidebar_w = if win_w < 780.0 { 150.0 } else { 172.0 };
        let ready = self.current_build().is_some() && self.effective_resources_dir().is_some();

        // ── Left Sidebar with Spring-Gliding Active Pill ────────────────────
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(sidebar_w)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR_BG)
                    .stroke(Stroke::new(1.0_f32, HAIRLINE))
                    .inner_margin(Margin::symmetric(12, 14)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("Horizon").size(20.0).strong().color(TEXT_PRIMARY));
                ui.label(RichText::new("Offline · Rust").size(11.0).color(ACCENT));
                ui.add_space(16.0);

                // Custom spring-animated sidebar nav list
                let nav_h = 34.0_f32;
                let nav_gap = 4.0_f32;
                let step = nav_h + nav_gap;
                let nav_w = ui.available_width();
                let total_h = step * Tab::ALL.len() as f32 - nav_gap;
                let (list_rect, _) = ui.allocate_exact_size(Vec2::new(nav_w, total_h), Sense::hover());

                let active_idx = self.tab as usize as f32;
                let pill_idx = self.springs.animate(ctx, Id::new("nav_pill"), active_idx, 0.85, 0.24);
                let pill_rect = Rect::from_min_size(
                    Pos2::new(list_rect.left(), list_rect.top() + pill_idx * step),
                    Vec2::new(nav_w, nav_h),
                );
                let painter = ui.painter();
                painter.rect(
                    pill_rect,
                    CornerRadius::same(9),
                    SURFACE_ALT,
                    Stroke::new(1.0_f32, TOP_EDGE),
                    StrokeKind::Inside,
                );
                // Crisp iOS left accent indicator bar inside sliding pill
                let bar = Rect::from_min_size(
                    Pos2::new(pill_rect.left() + 3.0, pill_rect.top() + 8.0),
                    Vec2::new(3.0, nav_h - 16.0),
                );
                painter.rect_filled(bar, CornerRadius::same(2), ACCENT);

                let mut clicked_tab = None;
                let font = FontId::proportional(13.0);
                let icon_font = FontId::proportional(12.5);
                for (idx, (tab, icon, label)) in Tab::ALL.iter().enumerate() {
                    let row = Rect::from_min_size(
                        Pos2::new(list_rect.left(), list_rect.top() + idx as f32 * step),
                        Vec2::new(nav_w, nav_h),
                    );
                    let resp = ui.interact(row, Id::new(("nav_item", idx)), Sense::click());
                    if resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        if *tab != self.tab {
                            painter.rect_filled(row, CornerRadius::same(9), with_alpha(SURFACE_HOVER, 110));
                        }
                    }
                    if resp.clicked() {
                        clicked_tab = Some(*tab);
                    }
                    let dist = (pill_idx - idx as f32).abs().clamp(0.0, 1.0);
                    let text_col = lerp_color(Color32::WHITE, TEXT_SECONDARY, dist);
                    let icon_col = lerp_color(ACCENT, TEXT_TERTIARY, dist);
                    painter.text(
                        Pos2::new(row.left() + 18.0, row.center().y),
                        Align2::CENTER_CENTER,
                        *icon,
                        icon_font.clone(),
                        icon_col,
                    );
                    painter.text(
                        Pos2::new(row.left() + 32.0, row.center().y),
                        Align2::LEFT_CENTER,
                        *label,
                        font.clone(),
                        text_col,
                    );
                }
                if let Some(next) = clicked_tab {
                    self.switch_tab(next);
                }

                // Bottom readiness pill + version caption
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(
                        RichText::new(format!("v{} · Mojang CDN", env!("CARGO_PKG_VERSION")))
                            .size(10.0)
                            .color(TEXT_TERTIARY),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let (col, text) = if busy {
                            (ACCENT, "Working...")
                        } else if ready {
                            (GREEN, "Ready offline")
                        } else {
                            (AMBER, "Setup needed")
                        };
                        ui.label(RichText::new("●").size(9.5).color(col));
                        ui.label(RichText::new(text).size(11.0).color(TEXT_SECONDARY));
                    });
                });
            });

        // ── Bottom Status Bar + Spring-Animated Collapsible Log Drawer ──────
        let drawer_h = self.springs.animate(
            ctx,
            Id::new("log_drawer_h"),
            if self.show_logs { 142.0 } else { 0.0 },
            0.88,
            0.26,
        );

        egui::TopBottomPanel::bottom("footer")
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR_BG)
                    .stroke(Stroke::new(1.0_f32, HAIRLINE))
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                if drawer_h > 2.0 {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(9, 10, 14))
                        .stroke(Stroke::new(1.0_f32, HAIRLINE))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .min_scrolled_height((drawer_h - 12.0).max(0.0))
                                .max_height((drawer_h - 12.0).max(0.0))
                                .stick_to_bottom(true)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for line in &logs_snapshot {
                                        let col = if line.starts_with("[ERROR]") || line.contains("error:") {
                                            RED
                                        } else if line.starts_with("[OK]") || line.starts_with("[DONE]") || line.starts_with("[LAUNCH]") {
                                            GREEN
                                        } else if line.starts_with("[WARN]") {
                                            AMBER
                                        } else {
                                            Color32::from_rgb(194, 204, 222)
                                        };
                                        ui.label(RichText::new(line).monospace().size(10.8).color(col));
                                    }
                                });
                        });
                    ui.add_space(6.0);
                }

                ui.horizontal(|ui| {
                    let right_controls_w = if busy { 164.0 } else { 88.0 };
                    let bar_w = (ui.available_width() - right_controls_w).max(80.0);
                    ios_progress_bar(ui, &mut self.springs, progress, busy, bar_w);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let log_lbl = if self.show_logs { "Hide Log" } else { "Log" };
                        if ios_button(ui, &mut self.springs, "footer_log_btn", log_lbl, ButtonTone::Subtle, Vec2::new(68.0, 24.0), true).clicked() {
                            self.show_logs = !self.show_logs;
                        }
                        if busy
                            && ios_button(ui, &mut self.springs, "footer_cancel_btn", "Cancel", ButtonTone::Danger, Vec2::new(66.0, 24.0), true).clicked()
                        {
                            self.cancel.store(true, Ordering::Relaxed);
                            Self::set_status(&self.shared, "Cancelling...", None);
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(RichText::new(status).size(11.5).color(TEXT_SECONDARY));
            });

        // ── Main Content Area with Subtle Critically-Damped Arrival Settle ──
        let settle = self.springs.animate(ctx, Id::new("page_settle"), 0.0, 1.0, 0.22);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(CANVAS).inner_margin(Margin::symmetric(18, 14)))
            .show(ctx, |ui| {
                if settle > 0.002 {
                    ui.add_space((settle * 8.0).clamp(0.0, 8.0));
                }
                match self.tab {
                    Tab::Play => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.ui_play_tab(ui, ctx, busy));
                    }
                    Tab::Versions => self.ui_versions_tab(ui, ctx, busy),
                    Tab::Mods => self.ui_mods_tab(ui),
                    Tab::Settings => self.ui_settings_tab(ui),
                }
            });
    }
}

// ── Shared Row Helpers ──────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn env_row(
    ui: &mut egui::Ui,
    springs: &mut SpringBank,
    id_salt: &str,
    ok: bool,
    title: &str,
    detail: &str,
    max_chars: usize,
    open_path: Option<&std::path::Path>,
    action_label: &str,
    action_tone: ButtonTone,
    action_enabled: bool,
    shared: &Arc<Mutex<SharedWorker>>,
    action_clicked: &mut bool,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let dot_col = if ok { GREEN } else { AMBER };
        ui.label(RichText::new("●").size(10.0).color(dot_col));
        ui.add_sized(
            [104.0, 20.0],
            egui::Label::new(RichText::new(title).size(12.5).strong().color(TEXT_PRIMARY)),
        );
        let shown = compact_path(detail, max_chars);
        ui.label(RichText::new(shown).size(11.5).color(TEXT_SECONDARY))
            .on_hover_text(detail);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !action_label.is_empty()
                && ios_button(
                    ui,
                    springs,
                    (id_salt, "act"),
                    action_label,
                    action_tone,
                    Vec2::new(72.0, 24.0),
                    action_enabled,
                )
                .clicked()
            {
                *action_clicked = true;
            }
            if let Some(path) = open_path
                && ios_button(
                    ui,
                    springs,
                    (id_salt, "open"),
                    "Open",
                    ButtonTone::Subtle,
                    Vec2::new(50.0, 24.0),
                    true,
                )
                .on_hover_text(format!("Open {}", path.display()))
                .clicked()
                && let Err(err) = open_folder_in_explorer(path)
            {
                HorizonOfflineApp::set_status(shared, err, None);
            }
        });
    });
    ui.add_space(4.0);
}

fn folder_setting_row(
    ui: &mut egui::Ui,
    springs: &mut SpringBank,
    label: &str,
    value: &mut String,
    input_w: f32,
    shared: &Arc<Mutex<SharedWorker>>,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_sized(
            [124.0, 22.0],
            egui::Label::new(RichText::new(label).size(12.5).color(TEXT_SECONDARY)),
        );
        ui.add(egui::TextEdit::singleline(value).desired_width(input_w));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ios_button(
                ui,
                springs,
                ("set_open", label),
                "Open",
                ButtonTone::Subtle,
                Vec2::new(50.0, 24.0),
                !value.trim().is_empty(),
            )
            .clicked()
                && let Err(err) = open_folder_in_explorer(std::path::Path::new(value.trim()))
            {
                HorizonOfflineApp::set_status(shared, err, None);
            }
            if ios_button(
                ui,
                springs,
                ("set_browse", label),
                "Browse",
                ButtonTone::Subtle,
                Vec2::new(62.0, 24.0),
                true,
            )
            .clicked()
            {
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
    });
    ui.add_space(4.0);
}

fn text_setting_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    input_w: f32,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_sized(
            [124.0, 22.0],
            egui::Label::new(RichText::new(label).size(12.5).color(TEXT_SECONDARY)),
        );
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(input_w)
                .hint_text(hint),
        );
    });
    ui.add_space(4.0);
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Horizon Offline v{}", env!("CARGO_PKG_VERSION")))
            .with_inner_size([900.0, 590.0])
            .with_min_inner_size([700.0, 470.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Horizon Offline",
        options,
        Box::new(|cc| Ok(Box::new(HorizonOfflineApp::new(cc)))),
    )
}
