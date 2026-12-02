#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod horizon;
mod mojang;
mod ui_kit;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, TextureHandle, Vec2, ViewportCommand,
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
    ACCENT, AMBER, ButtonTone, CANVAS, CHROME, CONTROL_BG, CONTROL_HOVER, GREEN, HAIRLINE,
    PILL_BG, RED, RailIcon, SpringBank, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, compact_path,
    configure_theme_and_fonts, grouped_card, hairline_divider, handle_frameless_resize,
    horizon_window_icon, ios_button, ios_progress_bar, ios_segmented, ios_toggle, lerp_color,
    load_horizon_logo_texture, paint_rail_icon, paint_spinner, pill_badge, pill_chip,
    section_caption, surface_card, window_ctrl_btn, with_alpha,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play = 0,
    Versions = 1,
    Mods = 2,
    Settings = 3,
}

impl Tab {
    const TOP_RAIL: [(Tab, RailIcon, &'static str); 3] = [
        (Tab::Play, RailIcon::Play, "Play"),
        (Tab::Versions, RailIcon::Versions, "Versions"),
        (Tab::Mods, RailIcon::Mods, "Mods"),
    ];

    fn breadcrumb(self) -> &'static str {
        match self {
            Tab::Play => "Play Offline",
            Tab::Versions => "Versions",
            Tab::Mods => "Mods",
            Tab::Settings => "Settings",
        }
    }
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
            status: "Ready offline".to_owned(),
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
    logo: Option<TextureHandle>,
}

impl HorizonOfflineApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_theme_and_fonts(&cc.egui_ctx);
        let logo = load_horizon_logo_texture(&cc.egui_ctx);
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
            logo,
        };
        app.spawn_manifest_fetch(cc.egui_ctx.clone(), true);
        app.spawn_lan_probe(cc.egui_ctx.clone());
        app
    }

    fn switch_tab(&mut self, next: Tab) {
        if self.tab != next {
            self.tab = next;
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
                Self::set_status(&shared, "Fetching Mojang manifest...", Some(0.15));
                ctx.request_repaint();
            }
            match fetch_manifest() {
                Ok(manifest) => {
                    let latest = manifest.latest.release.clone();
                    if let Ok(mut g) = shared.lock() {
                        g.manifest = Some(manifest);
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
            g.status = "Downloading Horizon engine...".to_owned();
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

    fn launch_game(&mut self) {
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
                Self::set_status(&self.shared, format!("Playing offline as {name}"), Some(1.0));
            }
            Err(err) => {
                Self::push_log(&self.shared, format!("[ERROR] {err}"));
                Self::set_status(&self.shared, format!("Launch failed: {err}"), Some(0.0));
            }
        }
    }

    // ── Play Tab (Presentia Header + Profile Bar + Midnight Environment Card) ──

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

        let mut do_launch = false;
        let mut do_prepare = false;
        let mut do_engine = false;

        // Presentia-style Page Header Row: bold title + 1-line subtitle on left, luminous pill CTA on right
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Play Horizon").size(27.0).strong().color(TEXT_PRIMARY));
                ui.add_space(2.0);
                let sub = if ready_to_play {
                    format!("Minecraft {ver} is prepared locally. Launch offline anytime with zero login.")
                } else {
                    format!("Auto-pulls official Mojang {ver} files & Java 25 once, then runs completely offline.")
                };
                ui.label(RichText::new(sub).size(12.5).color(TEXT_SECONDARY));
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ready_to_play {
                    if ios_button(
                        ui,
                        &mut self.springs,
                        "cta_play",
                        "▶  Play Offline",
                        ButtonTone::PrimaryPill,
                        Vec2::new(142.0, 38.0),
                        !busy,
                    )
                    .clicked()
                    {
                        do_launch = true;
                    }
                } else if !has_engine {
                    if ios_button(
                        ui,
                        &mut self.springs,
                        "cta_dl_eng",
                        "Download Engine",
                        ButtonTone::PrimaryPill,
                        Vec2::new(152.0, 38.0),
                        !busy,
                    )
                    .clicked()
                    {
                        do_engine = true;
                    }
                } else if ios_button(
                    ui,
                    &mut self.springs,
                    "cta_prep_now",
                    "Setup & Prepare",
                    ButtonTone::PrimaryPill,
                    Vec2::new(150.0, 38.0),
                    !busy,
                )
                .on_hover_text("Auto-syncs official Mojang files, Java 25 & prepares Horizon")
                .clicked()
                {
                    do_prepare = true;
                }
            });
        });

        ui.add_space(14.0);

        // Compact Profile & Build Card
        let mut do_refresh = false;
        surface_card().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);

                ui.label(RichText::new("Username").size(12.5).color(TEXT_SECONDARY));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.username)
                        .desired_width(148.0)
                        .hint_text("Player"),
                );

                ui.add_space(6.0);
                ui.label(RichText::new("Engine").size(12.5).color(TEXT_SECONDARY));
                let selected_label = self
                    .current_build()
                    .map(|b| b.label.clone())
                    .unwrap_or_else(|| "Not installed".to_owned());
                egui::ComboBox::from_id_salt("horizon_build_combo")
                    .width(190.0)
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        for (idx, b) in self.builds.iter().enumerate() {
                            ui.selectable_value(&mut self.selected_build, idx, &b.label);
                        }
                    });
                if ios_button(
                    ui,
                    &mut self.springs,
                    "refresh_builds_btn",
                    "↻",
                    ButtonTone::Subtle,
                    Vec2::new(28.0, 26.0),
                    !busy,
                )
                .on_hover_text("Rescan Horizon builds")
                .clicked()
                {
                    do_refresh = true;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pill_badge(ui, &format!("MC {ver}"), ACCENT);
                });
            });
        });

        ui.add_space(12.0);
        section_caption(ui, "Environment & LAN");

        // Grouped Midnight Card for Environment & LAN (matches Presentia's clean rounded card container!)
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
        let path_chars = ((ui.available_width() - 320.0) / 6.8).clamp(24.0, 62.0) as usize;

        grouped_card().show(ui, |ui| {
            // 1. Prepared Resources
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
                path_chars,
                res_dir.as_deref(),
                if has_res { "Rebuild" } else { "Prepare" },
                if has_res { ButtonTone::Ghost } else { ButtonTone::Subtle },
                !busy && has_engine,
                &self.shared,
                &mut act_prepare,
            );
            hairline_divider(ui);

            // 2. Vanilla Minecraft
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
                path_chars,
                Some(mc_dir.as_path()),
                if has_mc { "Verify" } else { "Download" },
                ButtonTone::Ghost,
                !busy,
                &self.shared,
                &mut act_vanilla,
            );
            hairline_divider(ui);

            // 3. Java 25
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
                ButtonTone::Ghost,
                !busy,
                &self.shared,
                &mut act_java,
            );
            hairline_divider(ui);

            // 4. Horizon Engine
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
                path_chars,
                engine_path.as_deref(),
                if has_engine { "Update" } else { "Download" },
                if has_engine { ButtonTone::Ghost } else { ButtonTone::Subtle },
                !busy,
                &self.shared,
                &mut act_engine,
            );
            hairline_divider(ui);

            // 5. Game Folder
            let game_detail = game_dir.to_string_lossy().into_owned();
            let mut _noop = false;
            env_row(
                ui,
                &mut self.springs,
                "row_game",
                true,
                "Game folder",
                &game_detail,
                path_chars,
                Some(game_dir.as_path()),
                "",
                ButtonTone::Ghost,
                false,
                &self.shared,
                &mut _noop,
            );
            hairline_divider(ui);

            // 6. LAN & Firewall
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let dot_col = if lan_fw_ok { GREEN } else { AMBER };
                ui.label(RichText::new("●").size(8.5).color(dot_col));
                ui.add_sized(
                    [110.0, 22.0],
                    egui::Label::new(RichText::new("LAN & Firewall").size(12.5).strong().color(TEXT_PRIMARY)),
                );
                let lan_summary = match (&lan_ip, lan_fw_ok) {
                    (Some(ip), true) => format!("Allowed · {ip}"),
                    (Some(ip), false) => format!("Firewall not set · {ip}"),
                    (None, true) => "Allowed (UDP 4445 + TCP)".to_owned(),
                    (None, false) => "Firewall rules not configured".to_owned(),
                };
                ui.label(RichText::new(lan_summary).size(12.0).color(TEXT_SECONDARY));

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (lbl, tone) = if lan_fw_ok {
                        ("Re-apply", ButtonTone::Ghost)
                    } else {
                        ("Allow LAN", ButtonTone::Subtle)
                    };
                    if ios_button(ui, &mut self.springs, "row_lan_fw", lbl, tone, Vec2::new(72.0, 24.0), !busy).clicked() {
                        act_lan = true;
                    }
                    if let Some(ip) = lan_ip
                        && ios_button(ui, &mut self.springs, "row_lan_copy", "Copy IP", ButtonTone::Ghost, Vec2::new(60.0, 24.0), true)
                            .on_hover_text(format!("Copy {ip} for Direct Connection (<IP>:<port>)"))
                            .clicked()
                    {
                        ctx.copy_text(ip.clone());
                        Self::set_status(&self.shared, format!("Copied LAN IP {ip}"), None);
                    }
                });
            });
            ui.add_space(6.0);
        });

        if do_refresh {
            self.refresh_builds();
        }
        if do_launch {
            self.launch_game();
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
        }
    }

    // ── Versions Tab ────────────────────────────────────────────────────────

    fn ui_versions_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, busy: bool) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Minecraft versions").size(27.0).strong().color(TEXT_PRIMARY));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Pull official client, server, libraries & assets straight from Mojang's Piston Meta CDN.")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ios_button(ui, &mut self.springs, "ver_refresh", "↻  Refresh", ButtonTone::PrimaryPill, Vec2::new(108.0, 36.0), !busy).clicked() {
                    self.spawn_manifest_fetch(ctx.clone(), false);
                }
            });
        });
        ui.add_space(14.0);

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
                        .desired_width(142.0)
                        .hint_text("Search e.g. 26.3"),
                );
                ui.add_space(8.0);
                ui.label(RichText::new("Server").size(12.0).color(TEXT_SECONDARY));
                ios_toggle(ui, &mut self.springs, "ver_inc_srv", &mut self.settings.include_server);
                ui.add_space(4.0);
                ui.label(RichText::new("Assets").size(12.0).color(TEXT_SECONDARY));
                ios_toggle(ui, &mut self.springs, "ver_inc_assets", &mut self.settings.include_assets);
            });
        });
        ui.add_space(10.0);

        let manifest = self.shared.lock().ok().and_then(|g| g.manifest.clone());
        let Some(manifest) = manifest else {
            // Matches Presentia's centered loading card with spinner!
            surface_card().show(ui, |ui| {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    paint_spinner(ui, r.center(), 9.0, ACCENT);
                    ui.add_space(8.0);
                    ui.label(RichText::new("Loading Mojang Piston Meta manifest...").size(12.5).color(TEXT_SECONDARY));
                });
                ui.add_space(28.0);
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

                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [86.0, 22.0],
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
                                    ("Verify", ButtonTone::Ghost)
                                } else {
                                    ("Download", ButtonTone::Subtle)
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
                        ui.add_space(5.0);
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
            ui.vertical(|ui| {
                ui.label(RichText::new("Your mods").size(27.0).strong().color(TEXT_PRIMARY));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Toggle installed Horizon .hmod packages or add new ones to your game folder.")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ios_button(ui, &mut self.springs, "mods_add", "+ Add .hmod", ButtonTone::PrimaryPill, Vec2::new(120.0, 36.0), true).clicked() {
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
                if ios_button(ui, &mut self.springs, "mods_open", "Open Folder", ButtonTone::Subtle, Vec2::new(90.0, 32.0), true).clicked() {
                    let dir = PathBuf::from(&self.settings.game_dir).join("horizon-mods");
                    if let Err(err) = open_folder_in_explorer(&dir) {
                        Self::set_status(&self.shared, err, None);
                    }
                }
                if ios_button(ui, &mut self.springs, "mods_ref", "↻", ButtonTone::Ghost, Vec2::new(30.0, 32.0), true)
                    .on_hover_text("Rescan mods")
                    .clicked()
                {
                    self.refresh_mods();
                }
            });
        });
        ui.add_space(14.0);

        let game_dir = PathBuf::from(&self.settings.game_dir);
        let mut toggled: Option<(String, bool)> = None;

        if self.mods.is_empty() {
            surface_card().show(ui, |ui| {
                ui.add_space(34.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No mods installed yet").size(14.5).strong().color(TEXT_PRIMARY));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Click '+ Add .hmod' above or drop files into horizon-mods/ to manage them here.")
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.add_space(34.0);
            });
        } else {
            grouped_card().show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, m) in self.mods.iter().enumerate() {
                            if idx > 0 {
                                hairline_divider(ui);
                            }
                            ui.add_space(7.0);
                            ui.horizontal(|ui| {
                                let mut on = m.enabled;
                                if ios_toggle(ui, &mut self.springs, ("mod_sw", &m.mod_id), &mut on) {
                                    toggled = Some((m.mod_id.clone(), on));
                                }
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&m.name).size(13.5).strong().color(TEXT_PRIMARY));
                                    ui.label(
                                        RichText::new(format!("{} · v{}", m.mod_id, m.version))
                                            .size(11.5)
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
                            ui.add_space(7.0);
                        }
                    });
            });
        }

        if let Some((id, on)) = toggled {
            let _ = set_mod_enabled(&game_dir, &id, on);
            self.refresh_mods();
        }
    }

    // ── Settings Tab ────────────────────────────────────────────────────────

    fn ui_settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Settings").size(27.0).strong().color(TEXT_PRIMARY));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Configure game directories, Mojang/engine endpoints, and offline launch flags.")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ios_button(ui, &mut self.springs, "settings_save", "Save Settings", ButtonTone::PrimaryPill, Vec2::new(124.0, 36.0), true).clicked() {
                    self.save_current_settings();
                    self.refresh_builds();
                    self.refresh_mods();
                    Self::set_status(&self.shared, "Settings saved", None);
                }
            });
        });
        ui.add_space(12.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let input_w = (ui.available_width() - 290.0).clamp(160.0, 480.0);

                section_caption(ui, "Directories");
                grouped_card().show(ui, |ui| {
                    folder_setting_row(ui, &mut self.springs, "Game folder", &mut self.settings.game_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Minecraft dir", &mut self.settings.minecraft_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Custom Horizon", &mut self.settings.horizon_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Prepared data", &mut self.settings.resources_dir, input_w, &self.shared);
                    hairline_divider(ui);
                    folder_setting_row(ui, &mut self.springs, "Java 25 home", &mut self.settings.java_home, input_w, &self.shared);
                });

                ui.add_space(12.0);
                section_caption(ui, "Endpoints & Multiplayer");
                let wide_w = (ui.available_width() - 170.0).clamp(180.0, 580.0);
                grouped_card().show(ui, |ui| {
                    text_setting_row(ui, "Engine zip URL", &mut self.settings.engine_url, "https://.../horizon-engine-windows-x64.zip", wide_w);
                    hairline_divider(ui);
                    text_setting_row(ui, "Java endpoint", &mut self.settings.java_runtime_url, "Mojang all.json or Adoptium Java 25 zip URL", wide_w);
                    hairline_divider(ui);
                    text_setting_row(ui, "Auto-join server", &mut self.settings.server_address, "optional host:port (offline/LAN)", wide_w);
                });

                ui.add_space(12.0);
                section_caption(ui, "Launch & Downloads");
                grouped_card().show(ui, |ui| {
                    text_setting_row(ui, "MC version", &mut self.settings.mc_version, PINNED_MC_VERSION, 130.0);
                    hairline_divider(ui);
                    text_setting_row(ui, "Extra args", &mut self.settings.extra_args, "e.g. --render-distance 16", wide_w);
                    hairline_divider(ui);
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([120.0, 22.0], egui::Label::new(RichText::new("Parallel jobs").size(12.5).color(TEXT_SECONDARY)));
                        ui.add(egui::Slider::new(&mut self.settings.download_jobs, 1..=24));
                    });
                    ui.add_space(5.0);
                    hairline_divider(ui);
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([120.0, 22.0], egui::Label::new(RichText::new("Start fullscreen").size(12.5).color(TEXT_SECONDARY)));
                        ios_toggle(ui, &mut self.springs, "settings_fs", &mut self.settings.fullscreen);
                    });
                    ui.add_space(5.0);
                });
            });
    }
}

impl eframe::App for HorizonOfflineApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        handle_frameless_resize(ctx);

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

        let ready = self.current_build().is_some() && self.effective_resources_dir().is_some();
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        // ── 1. Presentia-Style Integrated Top Bar (46px, draggable, live status pill) ──
        egui::TopBottomPanel::top("header_bar")
            .exact_height(46.0)
            .frame(
                egui::Frame::new()
                    .fill(CHROME)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Left: Real Horizon Logo + Brand Name + Version + Breadcrumb Pill
                    if let Some(tex) = &self.logo {
                        ui.image((tex.id(), Vec2::splat(24.0)));
                    }
                    ui.label(RichText::new("Horizon").size(14.5).strong().color(TEXT_PRIMARY));
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(TEXT_TERTIARY),
                    );
                    ui.add_space(4.0);
                    pill_chip(ui, self.tab.breadcrumb(), TEXT_SECONDARY, PILL_BG);

                    // Right-aligned live status pill + divider + minimal window controls
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if window_ctrl_btn(ui, &mut self.springs, "win_close", "×", true).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        let max_glyph = if is_max { "❐" } else { "□" };
                        if window_ctrl_btn(ui, &mut self.springs, "win_max", max_glyph, false).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }
                        if window_ctrl_btn(ui, &mut self.springs, "win_min", "—", false).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }

                        // Subtle vertical separator between window controls and live status pill
                        let (sep_r, _) = ui.allocate_exact_size(Vec2::new(10.0, 18.0), Sense::hover());
                        ui.painter().line_segment(
                            [sep_r.center_top(), sep_r.center_bottom()],
                            Stroke::new(1.0_f32, HAIRLINE),
                        );

                        // Live Status Pill (just like `● Starting engine...` in Presentia!)
                        let short_status = if status.chars().count() > 30 {
                            let s: String = status.chars().take(29).collect();
                            format!("{s}…")
                        } else if status.is_empty() {
                            if ready { "Ready offline".to_owned() } else { "Setup needed".to_owned() }
                        } else {
                            status.clone()
                        };
                        let pill_resp = egui::Frame::new()
                            .fill(PILL_BG)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(99))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if busy {
                                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                                        paint_spinner(ui, sr.center(), 4.5, ACCENT);
                                    } else {
                                        let dot_col = if ready { GREEN } else { AMBER };
                                        ui.label(RichText::new("●").size(8.5).color(dot_col));
                                    }
                                    ui.label(RichText::new(short_status).size(11.5).color(TEXT_SECONDARY));
                                });
                            })
                            .response
                            .interact(Sense::click());
                        if pill_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if pill_resp.on_hover_text("Click to toggle activity log").clicked() {
                            self.show_logs = !self.show_logs;
                        }

                        // Remaining middle area is the seamless native window drag strip
                        let drag_w = ui.available_width().max(16.0);
                        let (_, drag_resp) = ui.allocate_exact_size(Vec2::new(drag_w, 46.0), Sense::click_and_drag());
                        if drag_resp.double_clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                    });
                });

                // Crisp bottom hairline under header
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [Pos2::new(r.left() - 12.0, r.bottom()), Pos2::new(r.right() + 12.0, r.bottom())],
                    Stroke::new(1.0_f32, HAIRLINE),
                );
            });

        // ── 2. Presentia-Style Slim 52px Left Icon Rail ─────────────────────
        egui::SidePanel::left("icon_rail")
            .resizable(false)
            .exact_width(52.0)
            .frame(
                egui::Frame::new()
                    .fill(CHROME)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(8, 12)),
            )
            .show(ctx, |ui| {
                // Top nav icon stack with spring-gliding active squircle pill
                let item_sz = 36.0_f32;
                let gap = 6.0_f32;
                let step = item_sz + gap;
                let top_h = step * Tab::TOP_RAIL.len() as f32 - gap;
                let (rail_rect, _) = ui.allocate_exact_size(Vec2::new(item_sz, top_h), Sense::hover());

                let top_active = Tab::TOP_RAIL.iter().position(|(t, _, _)| *t == self.tab);
                let pill_alpha = self.springs.animate(
                    ctx,
                    Id::new("rail_top_vis"),
                    if top_active.is_some() { 1.0 } else { 0.0 },
                    1.0,
                    0.18,
                );
                let target_idx = top_active.unwrap_or(0) as f32;
                let pill_idx = self.springs.animate(ctx, Id::new("rail_pill"), target_idx, 0.84, 0.24);

                let painter = ui.painter();
                if pill_alpha > 0.02 {
                    let pill_r = Rect::from_min_size(
                        Pos2::new(rail_rect.left(), rail_rect.top() + pill_idx * step),
                        Vec2::splat(item_sz),
                    );
                    painter.rect_filled(
                        pill_r,
                        CornerRadius::same(10),
                        with_alpha(ACCENT, (38.0 * pill_alpha).round() as u8),
                    );
                }

                let mut clicked_tab = None;
                for (idx, (tab, icon, tip)) in Tab::TOP_RAIL.iter().enumerate() {
                    let btn_r = Rect::from_min_size(
                        Pos2::new(rail_rect.left(), rail_rect.top() + idx as f32 * step),
                        Vec2::splat(item_sz),
                    );
                    let resp = ui.interact(btn_r, Id::new(("rail_btn", idx)), Sense::click());
                    if resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                        if *tab != self.tab {
                            painter.rect_filled(btn_r, CornerRadius::same(10), CONTROL_BG);
                        }
                    }
                    if resp.on_hover_text(*tip).clicked() {
                        clicked_tab = Some(*tab);
                    }
                    let active_mix = if top_active.is_some() {
                        1.0 - (pill_idx - idx as f32).abs().clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let col = lerp_color(TEXT_SECONDARY, ACCENT, active_mix);
                    paint_rail_icon(painter, btn_r.center(), *icon, col);
                }

                // Bottom-pinned utility icons (Console Log + Settings — mirrors Presentia's bottom-left pair!)
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;

                    // Settings icon
                    let (set_r, set_resp) = ui.allocate_exact_size(Vec2::splat(item_sz), Sense::click());
                    let on_settings = self.tab == Tab::Settings;
                    if set_resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if on_settings {
                        ui.painter().rect_filled(set_r, CornerRadius::same(10), with_alpha(ACCENT, 38));
                    } else if set_resp.hovered() {
                        ui.painter().rect_filled(set_r, CornerRadius::same(10), CONTROL_BG);
                    }
                    paint_rail_icon(
                        ui.painter(),
                        set_r.center(),
                        RailIcon::Settings,
                        if on_settings { ACCENT } else { TEXT_SECONDARY },
                    );
                    if set_resp.on_hover_text("Settings").clicked() {
                        clicked_tab = Some(Tab::Settings);
                    }

                    // Activity Log / Console icon
                    let (log_r, log_resp) = ui.allocate_exact_size(Vec2::splat(item_sz), Sense::click());
                    if log_resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if self.show_logs {
                        ui.painter().rect_filled(log_r, CornerRadius::same(10), CONTROL_HOVER);
                    } else if log_resp.hovered() {
                        ui.painter().rect_filled(log_r, CornerRadius::same(10), CONTROL_BG);
                    }
                    paint_rail_icon(
                        ui.painter(),
                        log_r.center(),
                        RailIcon::Logs,
                        if self.show_logs || busy { ACCENT } else { TEXT_SECONDARY },
                    );
                    if busy {
                        ui.painter().circle_filled(
                            Pos2::new(log_r.right() - 7.0, log_r.top() + 7.0),
                            3.0,
                            ACCENT,
                        );
                    }
                    if log_resp.on_hover_text("Activity Log").clicked() {
                        self.show_logs = !self.show_logs;
                    }
                });

                if let Some(next) = clicked_tab {
                    self.switch_tab(next);
                }

                // Crisp vertical hairline separating slim icon rail from canvas
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [Pos2::new(r.right() + 8.0, r.top() - 12.0), Pos2::new(r.right() + 8.0, r.bottom() + 12.0)],
                    Stroke::new(1.0_f32, HAIRLINE),
                );
            });

        // ── 3. Collapsible Spring Log & Progress Sheet (hidden when idle!) ──
        let drawer_target = if self.show_logs {
            168.0
        } else if busy {
            34.0
        } else {
            0.0
        };
        let drawer_h = self.springs.animate(ctx, Id::new("log_drawer_h"), drawer_target, 0.88, 0.25);

        if drawer_h > 2.0 {
            egui::TopBottomPanel::bottom("activity_drawer")
                .exact_height(drawer_h)
                .frame(
                    egui::Frame::new()
                        .fill(CHROME)
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin::symmetric(16, 7)),
                )
                .show(ctx, |ui| {
                    let top_r = ui.max_rect();
                    ui.painter().line_segment(
                        [Pos2::new(top_r.left() - 16.0, top_r.top() - 7.0), Pos2::new(top_r.right() + 16.0, top_r.top() - 7.0)],
                        Stroke::new(1.0_f32, HAIRLINE),
                    );

                    ui.horizontal(|ui| {
                        let right_w = if busy { 150.0 } else { 78.0 };
                        let bar_w = (ui.available_width() - right_w).max(80.0);
                        ios_progress_bar(ui, &mut self.springs, progress, busy, bar_w);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if self.show_logs { "Hide" } else { "Logs" };
                            if ios_button(ui, &mut self.springs, "drawer_toggle", lbl, ButtonTone::Ghost, Vec2::new(56.0, 20.0), true).clicked() {
                                self.show_logs = !self.show_logs;
                            }
                            if busy
                                && ios_button(ui, &mut self.springs, "drawer_cancel", "Cancel", ButtonTone::Danger, Vec2::new(62.0, 20.0), true).clicked()
                            {
                                self.cancel.store(true, Ordering::Relaxed);
                                Self::set_status(&self.shared, "Cancelling...", None);
                            }
                        });
                    });

                    if drawer_h > 50.0 {
                        ui.add_space(6.0);
                        let log_h = (drawer_h - 46.0).max(20.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(9, 13, 24))
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .min_scrolled_height(log_h)
                                    .max_height(log_h)
                                    .stick_to_bottom(true)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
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
                                            ui.label(RichText::new(line).monospace().size(10.8).color(col));
                                        }
                                    });
                            });
                    }
                });
        }

        // ── 4. Main Midnight Navy Canvas with Critically-Damped Page Settle ──
        let settle = self.springs.animate(ctx, Id::new("page_settle"), 0.0, 1.0, 0.22);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(CANVAS).inner_margin(Margin::symmetric(28, 20)))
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
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let dot_col = if ok { GREEN } else { AMBER };
        ui.label(RichText::new("●").size(8.5).color(dot_col));
        ui.add_sized(
            [110.0, 22.0],
            egui::Label::new(RichText::new(title).size(12.5).strong().color(TEXT_PRIMARY)),
        );
        let shown = compact_path(detail, max_chars);
        ui.label(RichText::new(shown).size(12.0).color(TEXT_SECONDARY))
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
                    ButtonTone::Ghost,
                    Vec2::new(48.0, 24.0),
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
    ui.add_space(6.0);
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
            [120.0, 22.0],
            egui::Label::new(RichText::new(label).size(12.5).color(TEXT_SECONDARY)),
        );
        ui.add(egui::TextEdit::singleline(value).desired_width(input_w));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ios_button(
                ui,
                springs,
                ("set_open", label),
                "Open",
                ButtonTone::Ghost,
                Vec2::new(48.0, 24.0),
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
                Vec2::new(60.0, 24.0),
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
            [120.0, 22.0],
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
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Horizon Offline")
        .with_decorations(false)
        .with_inner_size([920.0, 580.0])
        .with_min_inner_size([700.0, 470.0]);
    if let Some(icon) = horizon_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Horizon Offline",
        options,
        Box::new(|cc| Ok(Box::new(HorizonOfflineApp::new(cc)))),
    )
}
