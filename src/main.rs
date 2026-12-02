#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod horizon;
mod mojang;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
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

const BG: Color32 = Color32::from_rgb(15, 17, 23);
const SIDEBAR: Color32 = Color32::from_rgb(22, 26, 36);
const CARD: Color32 = Color32::from_rgb(29, 35, 49);
const BORDER: Color32 = Color32::from_rgb(44, 53, 74);
const TEXT: Color32 = Color32::from_rgb(232, 236, 244);
const MUTED: Color32 = Color32::from_rgb(148, 160, 184);
const ACCENT: Color32 = Color32::from_rgb(124, 92, 255);
const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const RED: Color32 = Color32::from_rgb(239, 68, 68);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Versions,
    Mods,
    Settings,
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
            status: "Ready — Offline mode active.".to_owned(),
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
}

impl HorizonOfflineApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_visuals(&cc.egui_ctx);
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
        };
        app.spawn_manifest_fetch(cc.egui_ctx.clone(), true);
        app.spawn_lan_probe(cc.egui_ctx.clone());
        app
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
            g.status = "Configuring Windows Firewall for Horizon LAN multiplayer...".to_owned();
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
                        g.status = "Windows Firewall updated — LAN hosting & discovery allowed!".to_owned();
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
        let ver = if self.settings.mc_version.trim().is_empty() {
            PINNED_MC_VERSION
        } else {
            self.settings.mc_version.trim()
        };
        let def = default_resources_dir(ver);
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
                            g.status = format!("Mojang manifest loaded (latest release: {latest}).");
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
            g.progress = 0.0;
            g.status = format!("Starting download for Minecraft {version_id}...");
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
                let frac = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
                Self::set_status(&shared, format!("Downloading {version_id} — {stage}"), Some(frac));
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
                        g.status = format!("Downloaded official vanilla Minecraft {version_id}.");
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Download cancelled.".to_owned();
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
            g.progress = 0.0;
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
                        g.status = "Horizon Rust engine downloaded and ready!".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Engine download cancelled.".to_owned();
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
            g.progress = 0.0;
            g.status = "Downloading official Java 25 runtime...".to_owned();
        }

        let shared = Arc::clone(&self.shared);
        let cancel = Arc::clone(&self.cancel);
        let url = self.settings.java_runtime_url.clone();
        let dest = default_java_runtime_dir();
        let jobs = self.settings.download_jobs.clamp(1, 24);

        thread::spawn(move || {
            let on_progress = |stage: &str, done: usize, total: usize| {
                let frac = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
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
                        g.status = "Java 25 runtime downloaded and ready!".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Java download cancelled.".to_owned();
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
                "No Horizon build selected. Set a Horizon folder in Settings.",
                Some(0.0),
            );
            return;
        };
        let ver = if self.settings.mc_version.trim().is_empty() {
            PINNED_MC_VERSION.to_owned()
        } else {
            self.settings.mc_version.trim().to_owned()
        };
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
            g.status = "Verifying vanilla files, Java 25, and preparing Horizon resources...".to_owned();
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
                        g.status = "Horizon resources prepared and ready to play offline!".to_owned();
                        g.progress = 1.0;
                    }
                    Err(err) if err == "Cancelled" => {
                        g.status = "Prepare cancelled.".to_owned();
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
            Self::set_status(
                &self.shared,
                "No Horizon build found. Bundle horizon/ or choose a folder in Settings.",
                Some(0.0),
            );
            return;
        };
        let res = self.effective_resources_dir();
        if res.is_none() {
            Self::set_status(
                &self.shared,
                "Prepared resources not found. Download Vanilla Files and click Prepare Resources.",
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
                    format!("Launched {} offline as {name}.", build.label),
                    Some(1.0),
                );
            }
            Err(err) => {
                Self::push_log(&self.shared, format!("[ERROR] {err}"));
                Self::set_status(&self.shared, format!("Launch failed: {err}"), Some(0.0));
            }
        }
    }

    fn ui_play_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui.heading(RichText::new("Play Horizon Offline").size(22.0).strong().color(TEXT));
        ui.add_space(10.0);

        // Profile & Build card
        card_frame().show(ui, |ui| {
            ui.label(RichText::new("Offline Profile & Horizon Engine").strong().size(14.0));
            ui.add_space(8.0);

            egui::Grid::new("play_grid")
                .num_columns(3)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Offline Username");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.username)
                            .desired_width(240.0)
                            .hint_text("Player"),
                    );
                    ui.label(RichText::new("3–16 letters, digits, or _").color(MUTED).small());
                    ui.end_row();

                    ui.label("Horizon Build");
                    let selected_label = self
                        .current_build()
                        .map(|b| b.label.clone())
                        .unwrap_or_else(|| "No Horizon build detected".to_owned());
                    egui::ComboBox::from_id_salt("horizon_build_combo")
                        .width(340.0)
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            for (idx, b) in self.builds.iter().enumerate() {
                                ui.selectable_value(&mut self.selected_build, idx, &b.label);
                            }
                        });
                    if ui.button("Refresh").clicked() {
                        self.refresh_builds();
                    }
                    ui.end_row();

                    ui.label("Vanilla MC Version");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.mc_version)
                            .desired_width(120.0)
                            .hint_text(PINNED_MC_VERSION),
                    );
                    ui.label(
                        RichText::new(format!("Horizon targets {PINNED_MC_VERSION}"))
                            .color(MUTED)
                            .small(),
                    );
                    ui.end_row();
                });
        });

        ui.add_space(10.0);

        // Actions card
        card_frame().show(ui, |ui| {
            ui.label(RichText::new("Launch & Setup").strong().size(14.0));
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "No external Minecraft launcher required: click 'Prepare Resources' to automatically pull official vanilla files, libraries & Java 25 from Mojang, then play 100% offline.",
                )
                .color(MUTED)
                .small(),
            );
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                let play_btn = egui::Button::new(
                    RichText::new("  ▶  Play Offline  ")
                        .size(15.0)
                        .strong()
                        .color(Color32::from_rgb(8, 18, 11)),
                )
                .fill(GREEN)
                .min_size(Vec2::new(155.0, 38.0))
                .corner_radius(CornerRadius::same(8));

                if ui.add_enabled(!busy, play_btn).clicked() {
                    self.launch_game();
                }

                let dl_btn = egui::Button::new(
                    RichText::new("Download Vanilla MC").strong().color(Color32::WHITE),
                )
                .fill(ACCENT)
                .min_size(Vec2::new(155.0, 36.0))
                .corner_radius(CornerRadius::same(8));
                if ui.add_enabled(!busy, dl_btn).clicked() {
                    let ver = if self.settings.mc_version.trim().is_empty() {
                        PINNED_MC_VERSION.to_owned()
                    } else {
                        self.settings.mc_version.trim().to_owned()
                    };
                    self.spawn_download_version(ctx.clone(), ver);
                }

                let has_java = detect_java_home(&self.settings.java_home).is_some();
                let java_btn = egui::Button::new(
                    RichText::new(if has_java { "Re-download Java 25" } else { "Download Java 25" })
                        .strong()
                        .color(if has_java { TEXT } else { Color32::WHITE }),
                )
                .fill(if has_java {
                    Color32::from_rgb(36, 43, 61)
                } else {
                    AMBER
                })
                .min_size(Vec2::new(140.0, 36.0))
                .corner_radius(CornerRadius::same(8));
                if ui.add_enabled(!busy, java_btn).clicked() {
                    self.spawn_download_java(ctx.clone());
                }

                let prep_btn = egui::Button::new(RichText::new("Prepare Resources").strong())
                    .min_size(Vec2::new(135.0, 36.0))
                    .corner_radius(CornerRadius::same(8));
                if ui.add_enabled(!busy, prep_btn).clicked() {
                    self.spawn_prepare_resources(ctx.clone());
                }

                let eng_label = if self.current_build().is_some() {
                    "Re-download Engine"
                } else {
                    "Download Horizon Engine"
                };
                let eng_btn = egui::Button::new(
                    RichText::new(eng_label)
                        .strong()
                        .color(if self.current_build().is_some() { TEXT } else { Color32::WHITE }),
                )
                .fill(if self.current_build().is_some() {
                    Color32::from_rgb(36, 43, 61)
                } else {
                    AMBER
                })
                .min_size(Vec2::new(165.0, 36.0))
                .corner_radius(CornerRadius::same(8));
                if ui.add_enabled(!busy, eng_btn).clicked() {
                    self.spawn_download_engine(ctx.clone());
                }

                let lan_fw_ok = self.shared.lock().map(|g| g.lan_firewall_ok).unwrap_or(false);
                let lan_btn = egui::Button::new(
                    RichText::new(if lan_fw_ok {
                        "Re-apply LAN Firewall"
                    } else {
                        "Allow LAN (Firewall)"
                    })
                    .strong()
                    .color(if lan_fw_ok { TEXT } else { Color32::WHITE }),
                )
                .fill(if lan_fw_ok {
                    Color32::from_rgb(36, 43, 61)
                } else {
                    AMBER
                })
                .min_size(Vec2::new(150.0, 36.0))
                .corner_radius(CornerRadius::same(8));
                if ui.add_enabled(!busy, lan_btn).clicked() {
                    self.spawn_allow_lan_firewall(ctx.clone());
                }
            });
        });

        ui.add_space(10.0);

        // Readiness checklist card
        card_frame().show(ui, |ui| {
            ui.label(RichText::new("Environment Status").strong().size(14.0));
            ui.add_space(6.0);

            let engine_path = self.current_build().map(|b| b.root.clone());
            let has_engine = engine_path.is_some();
            let ver = if self.settings.mc_version.trim().is_empty() {
                PINNED_MC_VERSION
            } else {
                self.settings.mc_version.trim()
            };
            let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
            let has_mc = mc_dir.join("versions").join(ver).join(format!("{ver}.jar")).is_file();
            let java_home = detect_java_home(&self.settings.java_home);
            let has_java = java_home.is_some();
            let res_dir = self.effective_resources_dir();
            let has_res = res_dir.is_some();
            let game_dir = PathBuf::from(&self.settings.game_dir);

            status_row(
                ui,
                has_engine,
                "Horizon Rust Engine",
                self.current_build()
                    .map(|b| b.client_exe.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Not found — click 'Download Horizon Engine' or set folder in Settings".to_owned()),
                engine_path.as_deref(),
                &self.shared,
            );
            status_row(
                ui,
                has_mc,
                &format!("Official Vanilla {ver}"),
                if has_mc {
                    mc_dir.to_string_lossy().into_owned()
                } else {
                    "Click 'Download Vanilla MC' to pull from Mojang".to_owned()
                },
                Some(mc_dir.as_path()),
                &self.shared,
            );
            status_row(
                ui,
                has_java,
                "Java 25 Runtime",
                java_home
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Missing — click 'Download Java 25' (required by horizon-prepare)".to_owned()),
                java_home.as_deref(),
                &self.shared,
            );
            status_row(
                ui,
                has_res,
                "Prepared Horizon Data",
                res_dir
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Click 'Prepare Resources' (auto-syncs any missing Mojang files & Java 25)".to_owned()),
                res_dir.as_deref(),
                &self.shared,
            );
            status_row(
                ui,
                true,
                "Game Directory",
                self.settings.game_dir.clone(),
                Some(game_dir.as_path()),
                &self.shared,
            );

            let (lan_fw_ok, lan_ip) = self
                .shared
                .lock()
                .map(|g| (g.lan_firewall_ok, g.lan_ip.clone()))
                .unwrap_or((false, None));
            ui.horizontal(|ui| {
                let (dot, color) = if lan_fw_ok { ("●", GREEN) } else { ("●", AMBER) };
                ui.label(RichText::new(dot).color(color));
                ui.label(RichText::new("LAN Multiplayer").strong());
                ui.label(RichText::new("—").color(MUTED));
                let summary = match (&lan_ip, lan_fw_ok) {
                    (Some(ip), true) => format!("Firewall allowed · Your LAN IP: {ip} (Direct Connect: {ip}:<port>)"),
                    (Some(ip), false) => format!("Firewall not set · Your LAN IP: {ip} — click 'Allow LAN'"),
                    (None, true) => "Firewall allowed (UDP 4445 + TCP)".to_owned(),
                    (None, false) => "Firewall not set — click 'Allow LAN' so other PCs can see & join your world".to_owned(),
                };
                ui.label(RichText::new(summary).color(MUTED).small());
                if let Some(ip) = lan_ip
                    && ui.small_button("Copy IP").clicked()
                {
                    ctx.copy_text(ip.clone());
                    Self::set_status(&self.shared, format!("Copied LAN IP {ip} to clipboard."), None);
                }
                if ui.add_enabled(!busy, egui::Button::new("Allow LAN").small()).clicked() {
                    self.spawn_allow_lan_firewall(ctx.clone());
                }
            });
        });
    }

    fn ui_versions_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui.horizontal(|ui| {
            ui.heading(
                RichText::new("Official Vanilla Minecraft Versions")
                    .size(20.0)
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(!busy, egui::Button::new("Refresh Manifest")).clicked() {
                    self.spawn_manifest_fetch(ctx.clone(), false);
                }
            });
        });
        ui.add_space(8.0);

        card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.version_filter, VersionFilter::Release, "Releases");
                ui.selectable_value(&mut self.version_filter, VersionFilter::Snapshot, "Snapshots");
                ui.selectable_value(&mut self.version_filter, VersionFilter::All, "All");
                ui.separator();
                ui.label("Search:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.version_search)
                        .desired_width(150.0)
                        .hint_text("e.g. 26.3"),
                );
                ui.separator();
                ui.checkbox(&mut self.settings.include_server, "Server JAR");
                ui.checkbox(&mut self.settings.include_assets, "Assets");
            });
        });

        ui.add_space(8.0);

        let manifest = self.shared.lock().ok().and_then(|g| g.manifest.clone());
        let Some(manifest) = manifest else {
            ui.label(RichText::new("Loading Mojang Piston Meta manifest...").color(MUTED));
            return;
        };

        let mc_dir = PathBuf::from(&self.settings.minecraft_dir);
        let query = self.version_search.trim().to_ascii_lowercase();
        let mut to_download: Option<String> = None;

        card_frame().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("versions_table")
                        .num_columns(5)
                        .striped(true)
                        .spacing([18.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Version").strong().color(MUTED));
                            ui.label(RichText::new("Type").strong().color(MUTED));
                            ui.label(RichText::new("Released").strong().color(MUTED));
                            ui.label(RichText::new("Status").strong().color(MUTED));
                            ui.label(RichText::new("Action").strong().color(MUTED));
                            ui.end_row();

                            for v in manifest.versions.iter().filter(|v| {
                                let type_ok = match self.version_filter {
                                    VersionFilter::Release => v.kind == "release",
                                    VersionFilter::Snapshot => v.kind == "snapshot",
                                    VersionFilter::All => true,
                                };
                                type_ok && (query.is_empty() || v.id.to_ascii_lowercase().contains(&query))
                            }).take(150) {
                                let installed = mc_dir
                                    .join("versions")
                                    .join(&v.id)
                                    .join(format!("{}.jar", v.id))
                                    .is_file();
                                let date = v.release_time.get(..10).unwrap_or(&v.release_time);

                                ui.label(RichText::new(&v.id).strong());
                                ui.label(RichText::new(&v.kind).color(MUTED));
                                ui.label(RichText::new(date).color(MUTED));
                                if installed {
                                    ui.label(RichText::new("Installed").color(GREEN).strong());
                                } else {
                                    ui.label(RichText::new("Available").color(MUTED));
                                }
                                let btn_label = if installed { "Verify" } else { "Download" };
                                if ui.add_enabled(!busy, egui::Button::new(btn_label)).clicked() {
                                    self.settings.mc_version = v.id.clone();
                                    to_download = Some(v.id.clone());
                                }
                                ui.end_row();
                            }
                        });
                });
        });

        if let Some(vid) = to_download {
            self.spawn_download_version(ctx.clone(), vid);
        }
    }

    fn ui_mods_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Installed Mods").size(20.0).strong().color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Open Mods Folder").clicked() {
                    let dir = PathBuf::from(&self.settings.game_dir).join("horizon-mods");
                    if let Err(err) = open_folder_in_explorer(&dir) {
                        Self::set_status(&self.shared, err, None);
                    }
                }
                if ui.button("Add .hmod...").clicked() {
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
                if ui.button("Refresh").clicked() {
                    self.refresh_mods();
                }
            });
        });
        ui.add_space(8.0);

        let game_dir = PathBuf::from(&self.settings.game_dir);
        let mut toggled: Option<(String, bool)> = None;

        card_frame().show(ui, |ui| {
            if self.mods.is_empty() {
                ui.label(
                    RichText::new("No .hmod files found in horizon-mods/ yet. Click 'Add .hmod...' to install one.")
                        .color(MUTED),
                );
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("mods_grid")
                            .num_columns(5)
                            .striped(true)
                            .spacing([18.0, 8.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Enabled").strong().color(MUTED));
                                ui.label(RichText::new("Name").strong().color(MUTED));
                                ui.label(RichText::new("Mod ID").strong().color(MUTED));
                                ui.label(RichText::new("Version").strong().color(MUTED));
                                ui.label(RichText::new("Kind").strong().color(MUTED));
                                ui.end_row();

                                for m in &self.mods {
                                    let mut on = m.enabled;
                                    if ui.checkbox(&mut on, "").changed() {
                                        toggled = Some((m.mod_id.clone(), on));
                                    }
                                    ui.label(RichText::new(&m.name).strong());
                                    ui.label(RichText::new(&m.mod_id).color(MUTED));
                                    ui.label(RichText::new(&m.version).color(MUTED));
                                    ui.label(RichText::new(&m.kind).color(ACCENT));
                                    ui.end_row();
                                }
                            });
                    });
            }
        });

        if let Some((id, on)) = toggled {
            let _ = set_mod_enabled(&game_dir, &id, on);
            self.refresh_mods();
        }
    }

    fn ui_settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Launcher Settings").size(20.0).strong().color(TEXT));
        ui.add_space(8.0);

        card_frame().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("settings_grid")
                    .num_columns(4)
                    .spacing([10.0, 8.0])
                    .show(ui, |ui| {
                        folder_row(ui, "Game Directory", &mut self.settings.game_dir, &self.shared);
                        folder_row(ui, "Minecraft Download Dir", &mut self.settings.minecraft_dir, &self.shared);
                        folder_row(ui, "Custom Horizon Folder", &mut self.settings.horizon_dir, &self.shared);
                        folder_row(ui, "Prepared Resources Dir", &mut self.settings.resources_dir, &self.shared);
                        folder_row(ui, "Java 25 Home", &mut self.settings.java_home, &self.shared);

                        ui.label("Horizon Engine URL");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.engine_url)
                                .desired_width(340.0)
                                .hint_text("https://.../horizon-engine-windows-x64.zip"),
                        );
                        ui.label("");
                        ui.label("");
                        ui.end_row();

                        ui.label("Java Runtime Endpoint");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.java_runtime_url)
                                .desired_width(340.0)
                                .hint_text("Mojang all.json or Adoptium Java 25 zip URL"),
                        );
                        ui.label("");
                        ui.label("");
                        ui.end_row();

                        ui.label("Auto-Join Server");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.server_address)
                                .desired_width(340.0)
                                .hint_text("optional host:port (offline mode)"),
                        );
                        ui.label("");
                        ui.label("");
                        ui.end_row();

                        ui.label("Extra Launch Args");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.extra_args)
                                .desired_width(340.0)
                                .hint_text("e.g. --render-distance 16"),
                        );
                        ui.label("");
                        ui.label("");
                        ui.end_row();

                        ui.label("Parallel Downloads");
                        ui.add(egui::Slider::new(&mut self.settings.download_jobs, 1..=24));
                        ui.label("");
                        ui.label("");
                        ui.end_row();

                        ui.label("Display");
                        ui.checkbox(&mut self.settings.fullscreen, "Start in Fullscreen");
                        ui.label("");
                        ui.label("");
                        ui.end_row();
                    });

                ui.add_space(10.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("Save Settings").strong().color(Color32::WHITE))
                            .fill(ACCENT)
                            .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    self.save_current_settings();
                    self.refresh_builds();
                    self.refresh_mods();
                    Self::set_status(&self.shared, "Settings saved.", None);
                }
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

        // Left Sidebar
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(185.0)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("HORIZON").size(20.0).strong().color(TEXT));
                ui.label(
                    RichText::new("Offline Launcher · Rust")
                        .size(11.0)
                        .strong()
                        .color(ACCENT),
                );
                ui.add_space(18.0);

                nav_button(ui, &mut self.tab, Tab::Play, "Play");
                nav_button(ui, &mut self.tab, Tab::Versions, "Minecraft Versions");
                nav_button(ui, &mut self.tab, Tab::Mods, "Mods");
                nav_button(ui, &mut self.tab, Tab::Settings, "Settings");

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        RichText::new(format!("v{} · Piston Meta", env!("CARGO_PKG_VERSION")))
                            .size(10.0)
                            .color(MUTED),
                    );
                });
            });

        // Bottom Status, Progress & Collapsible Log Drawer
        egui::TopBottomPanel::bottom("footer")
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                if self.show_logs {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(10, 12, 17))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(135.0)
                                .stick_to_bottom(true)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for line in &logs_snapshot {
                                        ui.label(
                                            RichText::new(line)
                                                .monospace()
                                                .size(11.0)
                                                .color(Color32::from_rgb(203, 213, 225)),
                                        );
                                    }
                                });
                        });
                    ui.add_space(6.0);
                }

                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(progress)
                            .desired_width(ui.available_width() - 180.0)
                            .fill(ACCENT),
                    );
                    if ui
                        .add_enabled(
                            busy,
                            egui::Button::new(RichText::new("Cancel").color(Color32::WHITE))
                                .fill(if busy { RED } else { BORDER }),
                        )
                        .clicked()
                    {
                        self.cancel.store(true, Ordering::Relaxed);
                        Self::set_status(&self.shared, "Cancelling...", None);
                    }
                    let log_lbl = if self.show_logs { "Hide Log" } else { "Show Log" };
                    if ui.button(log_lbl).clicked() {
                        self.show_logs = !self.show_logs;
                    }
                });
                ui.add_space(3.0);
                ui.label(RichText::new(status).size(11.5).color(MUTED));
            });

        // Main Center Panel
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(18)))
            .show(ctx, |ui| match self.tab {
                Tab::Play => self.ui_play_tab(ui, ctx, busy),
                Tab::Versions => self.ui_versions_tab(ui, ctx, busy),
                Tab::Mods => self.ui_mods_tab(ui),
                Tab::Settings => self.ui_settings_tab(ui),
            });
    }
}

fn configure_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG;
    visuals.panel_fill = BG;
    visuals.extreme_bg_color = Color32::from_rgb(12, 14, 20);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(36, 43, 61);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 57, 82);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.selection.bg_fill = ACCENT;
    ctx.set_visuals(visuals);
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
}

fn nav_button(ui: &mut egui::Ui, current: &mut Tab, target: Tab, label: &str) {
    let active = *current == target;
    let btn = egui::Button::new(
        RichText::new(label)
            .size(13.5)
            .strong()
            .color(if active { Color32::WHITE } else { MUTED }),
    )
    .fill(if active { CARD } else { Color32::TRANSPARENT })
    .stroke(if active {
        Stroke::new(1.0_f32, ACCENT)
    } else {
        Stroke::NONE
    })
    .min_size(Vec2::new(160.0, 34.0))
    .corner_radius(CornerRadius::same(7));
    if ui.add(btn).clicked() {
        *current = target;
    }
    ui.add_space(4.0);
}

fn status_row(
    ui: &mut egui::Ui,
    ok: bool,
    label: &str,
    detail: String,
    open_path: Option<&std::path::Path>,
    shared: &Arc<Mutex<SharedWorker>>,
) {
    ui.horizontal(|ui| {
        let (dot, color) = if ok { ("●", GREEN) } else { ("●", AMBER) };
        ui.label(RichText::new(dot).color(color));
        ui.label(RichText::new(format!("{label}:")).strong());
        ui.label(RichText::new(detail).color(MUTED).small());
        if let Some(path) = open_path {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Open").clicked()
                    && let Err(err) = open_folder_in_explorer(path)
                {
                    HorizonOfflineApp::set_status(shared, err, None);
                }
            });
        }
    });
}

fn folder_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    shared: &Arc<Mutex<SharedWorker>>,
) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(320.0));
    if ui.button("Browse...").clicked() {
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
    if ui
        .add_enabled(!value.trim().is_empty(), egui::Button::new("Open"))
        .clicked()
    {
        if let Err(err) = open_folder_in_explorer(std::path::Path::new(value.trim())) {
            HorizonOfflineApp::set_status(shared, err, None);
        }
    }
    ui.end_row();
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Horizon Offline Launcher v{}", env!("CARGO_PKG_VERSION")))
            .with_inner_size([940.0, 620.0])
            .with_min_inner_size([800.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Horizon Offline Launcher",
        options,
        Box::new(|cc| Ok(Box::new(HorizonOfflineApp::new(cc)))),
    )
}
