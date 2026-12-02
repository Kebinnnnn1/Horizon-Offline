"""Horizon Offline Launcher — dark-themed standalone Windows GUI launcher.

Features:
- Offline Horizon play with custom username & zero black console popups
- Direct official Mojang Piston Meta + Resources CDN Minecraft downloader (SHA-1 verified)
- One-click `horizon-prepare` resource extraction from downloaded vanilla Minecraft files
- Built-in WASM/content/native `.hmod` manager (`horizon-mods.txt`)
"""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import sys
import threading
import tkinter as tk
from tkinter import filedialog, messagebox, ttk

from launcher import __version__
from launcher.horizon import (
    HorizonBuild,
    PINNED_MC_VERSION,
    default_resources_dir,
    discover_horizon_builds,
    launch_horizon_client,
    load_settings,
    run_horizon_prepare,
    save_settings,
    scan_installed_mods,
    set_mod_enabled,
)
from launcher.mojang import download_minecraft_version, fetch_manifest

BG = "#0F1117"
SURFACE = "#171B24"
CARD = "#1E2433"
BORDER = "#2B3347"
TEXT = "#E8ECF4"
MUTED = "#94A0B8"
ACCENT = "#7C5CFF"
ACCENT_HOVER = "#9076FF"
PLAY_GREEN = "#22C55E"
PLAY_GREEN_HOVER = "#16A34A"
DANGER = "#EF4444"


def _app_base_dir() -> Path:
    if getattr(sys, "frozen", False):
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parent.parent


class HorizonOfflineApp:
    def __init__(self, root: tk.Tk) -> None:
        self.root = root
        self.root.title(f"Horizon Offline Launcher v{__version__}")
        self.root.geometry("920x610")
        self.root.minsize(820, 540)
        self.root.configure(bg=BG)

        self.settings = load_settings()
        self.builds: list[HorizonBuild] = []
        self.manifest: dict | None = None
        self.worker_busy = False
        self.cancel_event = threading.Event()
        self.log_visible = False

        # Tk Variables
        self.var_username = tk.StringVar(value=self.settings.get("username", "Player"))
        self.var_mc_version = tk.StringVar(value=self.settings.get("mc_version", PINNED_MC_VERSION))
        self.var_build = tk.StringVar(value="")
        self.var_game_dir = tk.StringVar(value=self.settings.get("game_dir", ""))
        self.var_mc_dir = tk.StringVar(value=self.settings.get("minecraft_dir", ""))
        self.var_horizon_dir = tk.StringVar(value=self.settings.get("horizon_dir", ""))
        self.var_resources_dir = tk.StringVar(value=self.settings.get("resources_dir", ""))
        self.var_extra_args = tk.StringVar(value=self.settings.get("extra_args", ""))
        self.var_fullscreen = tk.BooleanVar(value=bool(self.settings.get("fullscreen", False)))
        self.var_include_server = tk.BooleanVar(value=bool(self.settings.get("include_server", True)))
        self.var_include_assets = tk.BooleanVar(value=bool(self.settings.get("include_assets", True)))
        self.var_jobs = tk.IntVar(value=int(self.settings.get("download_jobs", 12)))
        self.var_ver_filter = tk.StringVar(value="release")
        self.var_ver_search = tk.StringVar(value="")
        self.var_status = tk.StringVar(value="Ready — Offline mode active.")
        self.var_progress = tk.DoubleVar(value=0.0)

        self._configure_styles()
        self._build_layout()
        self.refresh_builds()
        self.refresh_mods()
        self._select_page("play")
        # Fetch Mojang manifest quietly in background for the Versions tab.
        self.root.after(150, lambda: self.refresh_manifest(silent=True))

    def _configure_styles(self) -> None:
        style = ttk.Style(self.root)
        style.theme_use("clam")
        style.configure(".", background=BG, foreground=TEXT, font=("Segoe UI", 10))
        style.configure("TFrame", background=BG)
        style.configure("Surface.TFrame", background=SURFACE)
        style.configure("Card.TFrame", background=CARD)
        style.configure("TLabel", background=BG, foreground=TEXT)
        style.configure("Card.TLabel", background=CARD, foreground=TEXT)
        style.configure("Muted.TLabel", background=CARD, foreground=MUTED, font=("Segoe UI", 9))
        style.configure("Title.TLabel", background=BG, foreground=TEXT, font=("Segoe UI", 16, "bold"))
        style.configure("Section.TLabel", background=CARD, foreground=TEXT, font=("Segoe UI", 11, "bold"))
        style.configure(
            "TEntry",
            fieldbackground=SURFACE,
            foreground=TEXT,
            insertcolor=TEXT,
            bordercolor=BORDER,
            lightcolor=BORDER,
            darkcolor=BORDER,
            padding=6,
        )
        style.configure(
            "TCombobox",
            fieldbackground=SURFACE,
            background=SURFACE,
            foreground=TEXT,
            arrowcolor=TEXT,
            bordercolor=BORDER,
            padding=5,
        )
        style.map(
            "TCombobox",
            fieldbackground=[("readonly", SURFACE)],
            foreground=[("readonly", TEXT)],
        )
        style.configure(
            "TCheckbutton",
            background=CARD,
            foreground=TEXT,
        )
        style.map("TCheckbutton", background=[("active", CARD)])
        style.configure(
            "Accent.TButton",
            background=ACCENT,
            foreground="#FFFFFF",
            borderwidth=0,
            focusthickness=0,
            padding=(14, 8),
            font=("Segoe UI", 10, "bold"),
        )
        style.map("Accent.TButton", background=[("active", ACCENT_HOVER), ("disabled", "#383F52")])
        style.configure(
            "Play.TButton",
            background=PLAY_GREEN,
            foreground="#08120B",
            borderwidth=0,
            padding=(24, 12),
            font=("Segoe UI", 12, "bold"),
        )
        style.map("Play.TButton", background=[("active", PLAY_GREEN_HOVER), ("disabled", "#2D4737")])
        style.configure(
            "Secondary.TButton",
            background=BORDER,
            foreground=TEXT,
            borderwidth=0,
            padding=(12, 7),
        )
        style.map("Secondary.TButton", background=[("active", "#3A4560")])
        style.configure(
            "Danger.TButton",
            background=DANGER,
            foreground="#FFFFFF",
            borderwidth=0,
            padding=(10, 6),
        )
        style.configure(
            "Treeview",
            background=SURFACE,
            foreground=TEXT,
            fieldbackground=SURFACE,
            borderwidth=0,
            rowheight=26,
        )
        style.configure(
            "Treeview.Heading",
            background=CARD,
            foreground=MUTED,
            borderwidth=0,
            font=("Segoe UI", 9, "bold"),
        )
        style.map("Treeview", background=[("selected", ACCENT)], foreground=[("selected", "#FFFFFF")])
        style.configure(
            "Horizontal.TProgressbar",
            troughcolor=SURFACE,
            background=ACCENT,
            bordercolor=SURFACE,
            lightcolor=ACCENT,
            darkcolor=ACCENT,
            thickness=8,
        )

    def _build_layout(self) -> None:
        body = ttk.Frame(self.root)
        body.pack(fill="both", expand=True)

        # Left sidebar
        sidebar = ttk.Frame(body, style="Surface.TFrame", width=185)
        sidebar.pack(side="left", fill="y")
        sidebar.pack_propagate(False)

        brand = tk.Frame(sidebar, bg=SURFACE, pady=18, padx=16)
        brand.pack(fill="x")
        tk.Label(brand, text="HORIZON", bg=SURFACE, fg=TEXT, font=("Segoe UI", 15, "bold")).pack(anchor="w")
        tk.Label(brand, text="Offline Launcher", bg=SURFACE, fg=ACCENT, font=("Segoe UI", 9, "bold")).pack(anchor="w")

        self.nav_buttons: dict[str, tk.Button] = {}
        for page_id, label in [
            ("play", "  Play"),
            ("versions", "  Minecraft Versions"),
            ("mods", "  Mods"),
            ("settings", "  Settings"),
        ]:
            btn = tk.Button(
                sidebar,
                text=label,
                anchor="w",
                bg=SURFACE,
                fg=MUTED,
                activebackground=CARD,
                activeforeground=TEXT,
                relief="flat",
                bd=0,
                padx=14,
                pady=10,
                font=("Segoe UI", 10, "bold"),
                cursor="hand2",
                command=lambda p=page_id: self._select_page(p),
            )
            btn.pack(fill="x", padx=8, pady=2)
            self.nav_buttons[page_id] = btn

        tk.Frame(sidebar, bg=SURFACE).pack(fill="both", expand=True)
        tk.Label(
            sidebar,
            text=f"v{__version__} · Mojang Piston Meta",
            bg=SURFACE,
            fg=MUTED,
            font=("Segoe UI", 8),
            pady=10,
        ).pack(side="bottom")

        # Main right container
        right = ttk.Frame(body)
        right.pack(side="left", fill="both", expand=True)

        self.content = ttk.Frame(right)
        self.content.pack(fill="both", expand=True, padx=18, pady=(16, 8))

        self.pages: dict[str, ttk.Frame] = {
            "play": self._build_play_page(self.content),
            "versions": self._build_versions_page(self.content),
            "mods": self._build_mods_page(self.content),
            "settings": self._build_settings_page(self.content),
        }

        # Collapsible log drawer
        self.log_frame = ttk.Frame(right, style="Surface.TFrame")
        self.log_text = tk.Text(
            self.log_frame,
            height=8,
            bg="#0B0D12",
            fg="#CBD5E1",
            insertbackground=TEXT,
            relief="flat",
            font=("Consolas", 9),
            state="disabled",
        )
        self.log_text.pack(fill="both", expand=True, padx=10, pady=6)

        # Bottom status & progress bar
        footer = ttk.Frame(right, style="Surface.TFrame")
        footer.pack(side="bottom", fill="x")

        bar_row = ttk.Frame(footer, style="Surface.TFrame")
        bar_row.pack(fill="x", padx=14, pady=(8, 4))
        self.progress_bar = ttk.Progressbar(bar_row, variable=self.var_progress, maximum=100.0)
        self.progress_bar.pack(side="left", fill="x", expand=True)
        self.btn_cancel = ttk.Button(bar_row, text="Cancel", style="Danger.TButton", command=self._cancel_worker)
        self.btn_cancel.pack(side="left", padx=(8, 0))
        self.btn_cancel.state(["disabled"])

        status_row = ttk.Frame(footer, style="Surface.TFrame")
        status_row.pack(fill="x", padx=14, pady=(0, 8))
        tk.Label(status_row, textvariable=self.var_status, bg=SURFACE, fg=MUTED, font=("Segoe UI", 9)).pack(
            side="left"
        )
        self.btn_log_toggle = ttk.Button(
            status_row, text="Show Log", style="Secondary.TButton", command=self._toggle_log
        )
        self.btn_log_toggle.pack(side="right")

    def _select_page(self, page_id: str) -> None:
        for pid, frame in self.pages.items():
            frame.pack_forget()
            btn = self.nav_buttons[pid]
            if pid == page_id:
                btn.configure(bg=CARD, fg=TEXT)
            else:
                btn.configure(bg=SURFACE, fg=MUTED)
        self.pages[page_id].pack(fill="both", expand=True)

    def _toggle_log(self) -> None:
        self.log_visible = not self.log_visible
        if self.log_visible:
            self.log_frame.pack(fill="x", padx=18, pady=(0, 6))
            self.btn_log_toggle.configure(text="Hide Log")
        else:
            self.log_frame.pack_forget()
            self.btn_log_toggle.configure(text="Show Log")

    def _build_play_page(self, parent: ttk.Frame) -> ttk.Frame:
        page = ttk.Frame(parent)
        ttk.Label(page, text="Play Horizon Offline", style="Title.TLabel").pack(anchor="w", pady=(0, 12))

        # Profile card
        card = ttk.Frame(page, style="Card.TFrame", padding=16)
        card.pack(fill="x", pady=(0, 12))
        ttk.Label(card, text="Offline Profile & Build", style="Section.TLabel").grid(
            row=0, column=0, columnspan=3, sticky="w", pady=(0, 10)
        )

        ttk.Label(card, text="Offline Username", style="Card.TLabel").grid(row=1, column=0, sticky="w", pady=5)
        ttk.Entry(card, textvariable=self.var_username, width=28).grid(row=1, column=1, sticky="ew", padx=10, pady=5)
        ttk.Label(card, text="3–16 chars (letters, digits, _)", style="Muted.TLabel").grid(
            row=1, column=2, sticky="w"
        )

        ttk.Label(card, text="Horizon Build", style="Card.TLabel").grid(row=2, column=0, sticky="w", pady=5)
        self.combo_build = ttk.Combobox(card, textvariable=self.var_build, state="readonly")
        self.combo_build.grid(row=2, column=1, sticky="ew", padx=10, pady=5)
        ttk.Button(card, text="Refresh", style="Secondary.TButton", command=self.refresh_builds).grid(
            row=2, column=2, sticky="ew", pady=5
        )

        ttk.Label(card, text="Vanilla MC Version", style="Card.TLabel").grid(row=3, column=0, sticky="w", pady=5)
        ttk.Entry(card, textvariable=self.var_mc_version, width=16).grid(row=3, column=1, sticky="w", padx=10, pady=5)
        ttk.Label(card, text="Horizon currently pins 26.3", style="Muted.TLabel").grid(row=3, column=2, sticky="w")

        card.columnconfigure(1, weight=1)

        # Quick Actions card
        actions = ttk.Frame(page, style="Card.TFrame", padding=16)
        actions.pack(fill="x", pady=(0, 12))
        ttk.Label(actions, text="Vanilla Files & Launch", style="Section.TLabel").pack(anchor="w", pady=(0, 10))
        ttk.Label(
            actions,
            text=(
                "1) Pull official Minecraft files from Mojang's Piston Meta & Resources CDN.\n"
                "2) Prepare Horizon resources once with horizon-prepare.\n"
                "3) Launch Horizon directly in offline mode (no console window, no login required)."
            ),
            style="Muted.TLabel",
            justify="left",
        ).pack(anchor="w", pady=(0, 12))

        btn_row = ttk.Frame(actions, style="Card.TFrame")
        btn_row.pack(fill="x")
        self.btn_play = ttk.Button(btn_row, text="▶  Play Offline", style="Play.TButton", command=self.on_play)
        self.btn_play.pack(side="left")

        self.btn_dl_mc = ttk.Button(
            btn_row,
            text="Download Vanilla Files",
            style="Accent.TButton",
            command=lambda: self.on_download_version(self.var_mc_version.get().strip() or PINNED_MC_VERSION),
        )
        self.btn_dl_mc.pack(side="left", padx=(12, 8))

        self.btn_prepare = ttk.Button(
            btn_row, text="Prepare Resources", style="Secondary.TButton", command=self.on_prepare_resources
        )
        self.btn_prepare.pack(side="left")

        # Status summary card
        info = ttk.Frame(page, style="Card.TFrame", padding=14)
        info.pack(fill="both", expand=True)
        ttk.Label(info, text="Active Paths", style="Section.TLabel").pack(anchor="w", pady=(0, 6))
        self.lbl_paths = ttk.Label(info, text="", style="Muted.TLabel", justify="left")
        self.lbl_paths.pack(anchor="w", fill="x")
        self._update_path_summary()
        return page

    def _build_versions_page(self, parent: ttk.Frame) -> ttk.Frame:
        page = ttk.Frame(parent)
        top = ttk.Frame(page)
        top.pack(fill="x", pady=(0, 10))
        ttk.Label(top, text="Official Vanilla Minecraft Versions", style="Title.TLabel").pack(side="left")
        ttk.Button(
            top, text="Refresh Manifest", style="Secondary.TButton", command=lambda: self.refresh_manifest(False)
        ).pack(side="right")

        controls = ttk.Frame(page, style="Card.TFrame", padding=10)
        controls.pack(fill="x", pady=(0, 8))
        ttk.Label(controls, text="Type:", style="Card.TLabel").pack(side="left")
        combo_type = ttk.Combobox(
            controls,
            textvariable=self.var_ver_filter,
            values=("release", "snapshot", "all"),
            state="readonly",
            width=10,
        )
        combo_type.pack(side="left", padx=(6, 12))
        combo_type.bind("<<ComboboxSelected>>", lambda _e: self._populate_versions_tree())

        ttk.Label(controls, text="Search:", style="Card.TLabel").pack(side="left")
        entry_search = ttk.Entry(controls, textvariable=self.var_ver_search, width=18)
        entry_search.pack(side="left", padx=(6, 12))
        self.var_ver_search.trace_add("write", lambda *_: self._populate_versions_tree())

        ttk.Checkbutton(controls, text="Server JAR", variable=self.var_include_server).pack(side="left", padx=6)
        ttk.Checkbutton(controls, text="Assets", variable=self.var_include_assets).pack(side="left", padx=6)

        self.btn_ver_download = ttk.Button(
            controls, text="Download Selected", style="Accent.TButton", command=self.on_download_selected_version
        )
        self.btn_ver_download.pack(side="right")

        tree_wrap = ttk.Frame(page, style="Card.TFrame", padding=4)
        tree_wrap.pack(fill="both", expand=True)
        cols = ("id", "type", "released", "status")
        self.tree_versions = ttk.Treeview(tree_wrap, columns=cols, show="headings", selectmode="browse")
        self.tree_versions.heading("id", text="Version")
        self.tree_versions.heading("type", text="Type")
        self.tree_versions.heading("released", text="Released")
        self.tree_versions.heading("status", text="Local Status")
        self.tree_versions.column("id", width=150)
        self.tree_versions.column("type", width=110)
        self.tree_versions.column("released", width=190)
        self.tree_versions.column("status", width=140)
        scroll = ttk.Scrollbar(tree_wrap, orient="vertical", command=self.tree_versions.yview)
        self.tree_versions.configure(yscrollcommand=scroll.set)
        self.tree_versions.pack(side="left", fill="both", expand=True)
        scroll.pack(side="right", fill="y")
        return page

    def _build_mods_page(self, parent: ttk.Frame) -> ttk.Frame:
        page = ttk.Frame(parent)
        top = ttk.Frame(page)
        top.pack(fill="x", pady=(0, 10))
        ttk.Label(top, text="Installed Mods", style="Title.TLabel").pack(side="left")
        ttk.Button(top, text="Open Mods Folder", style="Secondary.TButton", command=self.on_open_mods_folder).pack(
            side="right", padx=(6, 0)
        )
        ttk.Button(top, text="Add .hmod", style="Accent.TButton", command=self.on_add_mod).pack(
            side="right", padx=(6, 0)
        )
        ttk.Button(top, text="Toggle Enabled", style="Secondary.TButton", command=self.on_toggle_mod).pack(
            side="right", padx=(6, 0)
        )
        ttk.Button(top, text="Refresh", style="Secondary.TButton", command=self.refresh_mods).pack(side="right")

        tree_wrap = ttk.Frame(page, style="Card.TFrame", padding=4)
        tree_wrap.pack(fill="both", expand=True)
        cols = ("enabled", "name", "id", "version", "kind")
        self.tree_mods = ttk.Treeview(tree_wrap, columns=cols, show="headings", selectmode="browse")
        self.tree_mods.heading("enabled", text="State")
        self.tree_mods.heading("name", text="Name")
        self.tree_mods.heading("id", text="Mod ID")
        self.tree_mods.heading("version", text="Version")
        self.tree_mods.heading("kind", text="Type")
        self.tree_mods.column("enabled", width=80)
        self.tree_mods.column("name", width=210)
        self.tree_mods.column("id", width=140)
        self.tree_mods.column("version", width=80)
        self.tree_mods.column("kind", width=80)
        self.tree_mods.bind("<Double-1>", lambda _e: self.on_toggle_mod())
        self.tree_mods.pack(fill="both", expand=True)
        return page

    def _build_settings_page(self, parent: ttk.Frame) -> ttk.Frame:
        page = ttk.Frame(parent)
        ttk.Label(page, text="Launcher Settings", style="Title.TLabel").pack(anchor="w", pady=(0, 12))

        card = ttk.Frame(page, style="Card.TFrame", padding=16)
        card.pack(fill="x")

        rows = [
            ("Game Directory", self.var_game_dir, True),
            ("Minecraft Download Dir", self.var_mc_dir, True),
            ("Custom Horizon Folder", self.var_horizon_dir, True),
            ("Prepared Resources Dir", self.var_resources_dir, True),
            ("Extra Launch Args", self.var_extra_args, False),
        ]
        for idx, (label, var, browse) in enumerate(rows):
            ttk.Label(card, text=label, style="Card.TLabel").grid(row=idx, column=0, sticky="w", pady=6)
            ttk.Entry(card, textvariable=var).grid(row=idx, column=1, sticky="ew", padx=10, pady=6)
            if browse:
                ttk.Button(
                    card,
                    text="Browse",
                    style="Secondary.TButton",
                    command=lambda v=var: self._browse_dir(v),
                ).grid(row=idx, column=2, pady=6)

        opt_row = ttk.Frame(card, style="Card.TFrame")
        opt_row.grid(row=len(rows), column=0, columnspan=3, sticky="w", pady=(10, 8))
        ttk.Checkbutton(opt_row, text="Launch Fullscreen", variable=self.var_fullscreen).pack(side="left", padx=(0, 16))
        ttk.Label(opt_row, text="Parallel Downloads:", style="Card.TLabel").pack(side="left")
        tk.Spinbox(
            opt_row,
            from_=1,
            to=24,
            textvariable=self.var_jobs,
            width=4,
            bg=SURFACE,
            fg=TEXT,
            buttonbackground=BORDER,
            relief="flat",
        ).pack(side="left", padx=8)

        ttk.Button(card, text="Save Settings", style="Accent.TButton", command=self.on_save_settings).grid(
            row=len(rows) + 1, column=0, sticky="w", pady=(10, 0)
        )
        card.columnconfigure(1, weight=1)
        return page

    def _browse_dir(self, var: tk.StringVar) -> None:
        chosen = filedialog.askdirectory(initialdir=var.get() or str(Path.home()))
        if chosen:
            var.set(chosen)

    def _append_log(self, line: str) -> None:
        def _do() -> None:
            self.log_text.configure(state="normal")
            self.log_text.insert("end", line + "\n")
            self.log_text.see("end")
            self.log_text.configure(state="disabled")

        self.root.after(0, _do)

    def _set_status(self, text: str, pct: float | None = None) -> None:
        def _do() -> None:
            self.var_status.set(text)
            if pct is not None:
                self.var_progress.set(max(0.0, min(100.0, pct)))

        self.root.after(0, _do)

    def _set_busy(self, busy: bool) -> None:
        self.worker_busy = busy

        def _do() -> None:
            state = ["disabled"] if busy else ["!disabled"]
            for btn in (self.btn_play, self.btn_dl_mc, self.btn_prepare, self.btn_ver_download):
                btn.state(state)
            if busy:
                self.btn_cancel.state(["!disabled"])
            else:
                self.btn_cancel.state(["disabled"])

        self.root.after(0, _do)

    def _cancel_worker(self) -> None:
        self.cancel_event.set()
        self._set_status("Cancelling...")

    def _persist_settings(self) -> None:
        self.settings.update(
            {
                "username": self.var_username.get().strip() or "Player",
                "mc_version": self.var_mc_version.get().strip() or PINNED_MC_VERSION,
                "game_dir": self.var_game_dir.get().strip(),
                "minecraft_dir": self.var_mc_dir.get().strip(),
                "horizon_dir": self.var_horizon_dir.get().strip(),
                "resources_dir": self.var_resources_dir.get().strip(),
                "fullscreen": bool(self.var_fullscreen.get()),
                "extra_args": self.var_extra_args.get().strip(),
                "include_server": bool(self.var_include_server.get()),
                "include_assets": bool(self.var_include_assets.get()),
                "download_jobs": max(1, min(24, int(self.var_jobs.get() or 12))),
            }
        )
        save_settings(self.settings)
        self._update_path_summary()

    def _update_path_summary(self) -> None:
        b = self._selected_build()
        res = self._effective_resources_dir(b)
        mc_dir = Path(self.var_mc_dir.get().strip() or ".")
        ver = self.var_mc_version.get().strip() or PINNED_MC_VERSION
        has_mc = (mc_dir / "versions" / ver / f"{ver}.jar").is_file()
        lines = [
            f"Game Folder     : {self.var_game_dir.get()}",
            f"Minecraft Files : {mc_dir}  ({'Found ' + ver if has_mc else 'Not downloaded yet'})",
            f"Horizon Client  : {b.client_exe if b else 'Not detected — set Custom Horizon Folder in Settings'}",
            f"Prepared Assets : {res if res and res.is_dir() else 'Not prepared yet — click Prepare Resources'}",
        ]
        self.lbl_paths.configure(text="\n".join(lines))

    def _selected_build(self) -> HorizonBuild | None:
        label = self.var_build.get()
        for b in self.builds:
            if b.label == label:
                return b
        return self.builds[0] if self.builds else None

    def _effective_resources_dir(self, build: HorizonBuild | None) -> Path | None:
        override = self.var_resources_dir.get().strip()
        if override:
            return Path(override)
        if build and build.resources_dir and build.resources_dir.is_dir():
            return build.resources_dir
        default = default_resources_dir(self.var_mc_version.get().strip() or PINNED_MC_VERSION)
        return default if default.is_dir() else None

    def refresh_builds(self) -> None:
        self.builds = discover_horizon_builds(
            custom_dir=self.var_horizon_dir.get().strip(),
            app_dir=_app_base_dir(),
        )
        labels = [b.label for b in self.builds]
        self.combo_build["values"] = labels
        if labels:
            if self.var_build.get() not in labels:
                self.var_build.set(labels[0])
        else:
            self.var_build.set("No Horizon build detected")
        self._update_path_summary()

    def refresh_manifest(self, silent: bool = False) -> None:
        def _work() -> None:
            try:
                if not silent:
                    self._set_status("Fetching Mojang Piston Meta manifest...", 20.0)
                self.manifest = fetch_manifest()
                self.root.after(0, self._populate_versions_tree)
                if not silent:
                    latest = self.manifest.get("latest", {}).get("release", "?")
                    self._set_status(f"Manifest loaded (latest release: {latest}).", 100.0)
            except Exception as exc:
                self._append_log(f"[WARN] Failed to load Mojang manifest: {exc}")
                if not silent:
                    self._set_status(f"Manifest fetch failed: {exc}", 0.0)

        threading.Thread(target=_work, daemon=True).start()

    def _populate_versions_tree(self) -> None:
        if not self.manifest:
            return
        for row in self.tree_versions.get_children():
            self.tree_versions.delete(row)
        kind = self.var_ver_filter.get()
        query = self.var_ver_search.get().strip().lower()
        mc_dir = Path(self.var_mc_dir.get().strip() or ".")

        for v in self.manifest.get("versions", []):
            vtype = v.get("type", "")
            vid = v.get("id", "")
            if kind != "all" and vtype != kind:
                continue
            if query and query not in vid.lower():
                continue
            installed = (mc_dir / "versions" / vid / f"{vid}.jar").is_file()
            released = (v.get("releaseTime") or "")[:10]
            self.tree_versions.insert(
                "",
                "end",
                iid=vid,
                values=(vid, vtype, released, "Installed" if installed else "Available"),
            )

    def on_download_selected_version(self) -> None:
        sel = self.tree_versions.selection()
        if not sel:
            messagebox.showinfo("Select Version", "Select a Minecraft version from the list first.")
            return
        self.on_download_version(sel[0])

    def on_download_version(self, version_id: str) -> None:
        if self.worker_busy:
            return
        self._persist_settings()
        self.cancel_event.clear()
        self._set_busy(True)
        mc_dir = Path(self.var_mc_dir.get().strip())
        include_server = bool(self.var_include_server.get())
        include_assets = bool(self.var_include_assets.get())
        jobs = max(1, min(24, int(self.var_jobs.get() or 12)))

        def _progress(stage: str, done: int, total: int) -> None:
            pct = (done / total * 100.0) if total > 0 else 0.0
            self._set_status(f"Downloading {version_id} — {stage}", pct)

        def _work() -> None:
            try:
                download_minecraft_version(
                    version_id,
                    mc_dir,
                    manifest=self.manifest,
                    include_server=include_server,
                    include_assets=include_assets,
                    jobs=jobs,
                    progress=_progress,
                    log=self._append_log,
                    cancel=self.cancel_event,
                )
                self._set_status(f"Downloaded official Minecraft {version_id}.", 100.0)
                self.root.after(0, self._populate_versions_tree)
                self.root.after(0, self._update_path_summary)
            except InterruptedError:
                self._set_status("Download cancelled.", 0.0)
                self._append_log("[INFO] Download cancelled by user.")
            except Exception as exc:
                self._set_status(f"Download failed: {exc}", 0.0)
                self._append_log(f"[ERROR] {exc}")
                self.root.after(0, lambda: messagebox.showerror("Download Failed", str(exc)))
            finally:
                self._set_busy(False)

        threading.Thread(target=_work, daemon=True).start()

    def on_prepare_resources(self) -> None:
        if self.worker_busy:
            return
        self._persist_settings()
        build = self._selected_build()
        if build is None or build.prepare_exe is None:
            messagebox.showerror(
                "Horizon Prepare Missing",
                "Select a Horizon build containing horizon-prepare.exe in Settings first.",
            )
            return

        ver = self.var_mc_version.get().strip() or PINNED_MC_VERSION
        mc_dir = Path(self.var_mc_dir.get().strip())
        if not (mc_dir / "versions" / ver / f"{ver}.jar").is_file():
            messagebox.showwarning(
                "Minecraft Files Missing",
                f"Vanilla Minecraft {ver} was not found in:\n{mc_dir}\n\nClick 'Download Vanilla Files' first.",
            )
            return

        out_dir = Path(self.var_resources_dir.get().strip() or str(default_resources_dir(ver)))
        server_jar = mc_dir / "versions" / ver / "server.jar"
        self.cancel_event.clear()
        self._set_busy(True)
        self._set_status("Preparing Horizon resources from vanilla Minecraft files...", 15.0)
        if not self.log_visible:
            self._toggle_log()

        def _work() -> None:
            try:
                rc = run_horizon_prepare(
                    build,
                    minecraft_dir=mc_dir,
                    output_dir=out_dir,
                    server_jar=server_jar if server_jar.is_file() else None,
                    log=self._append_log,
                )
                if rc != 0:
                    raise RuntimeError(f"horizon-prepare exited with code {rc}")
                self.var_resources_dir.set(str(out_dir))
                self.root.after(0, self._persist_settings)
                self._set_status("Horizon resources prepared and ready!", 100.0)
            except Exception as exc:
                self._set_status(f"Prepare failed: {exc}", 0.0)
                self._append_log(f"[ERROR] {exc}")
                self.root.after(0, lambda: messagebox.showerror("Prepare Failed", str(exc)))
            finally:
                self._set_busy(False)

        threading.Thread(target=_work, daemon=True).start()

    def on_play(self) -> None:
        self._persist_settings()
        build = self._selected_build()
        if build is None:
            messagebox.showerror(
                "No Horizon Build Found",
                "No horizon-client.exe was found.\nSet 'Custom Horizon Folder' in Settings or install Horizon.",
            )
            return
        res = self._effective_resources_dir(build)
        if res is None or not res.is_dir():
            messagebox.showwarning(
                "Resources Not Prepared",
                "Prepared Horizon resources were not found.\nDownload Vanilla Files and click 'Prepare Resources' first.",
            )
            return
        try:
            game_dir = Path(self.var_game_dir.get().strip())
            launch_horizon_client(
                build,
                game_dir=game_dir,
                resources_dir=res,
                username=self.var_username.get(),
                fullscreen=bool(self.var_fullscreen.get()),
                extra_args=self.var_extra_args.get(),
            )
            self._append_log(f"[LAUNCH] Started {build.client_exe} as {self.var_username.get().strip() or 'Player'}")
            self._set_status(f"Launched Horizon ({build.label}) offline as {self.var_username.get().strip() or 'Player'}.")
        except Exception as exc:
            messagebox.showerror("Launch Failed", str(exc))

    def refresh_mods(self) -> None:
        for row in self.tree_mods.get_children():
            self.tree_mods.delete(row)
        game_dir = Path(self.var_game_dir.get().strip() or ".")
        self.mods_list = scan_installed_mods(game_dir)
        for mod in self.mods_list:
            self.tree_mods.insert(
                "",
                "end",
                iid=mod.mod_id,
                values=("ON" if mod.enabled else "OFF", mod.name, mod.mod_id, mod.version, mod.kind),
            )

    def on_toggle_mod(self) -> None:
        sel = self.tree_mods.selection()
        if not sel:
            return
        mod_id = sel[0]
        mod = next((m for m in getattr(self, "mods_list", []) if m.mod_id == mod_id), None)
        if mod is None:
            return
        set_mod_enabled(Path(self.var_game_dir.get().strip()), mod.mod_id, not mod.enabled)
        self.refresh_mods()

    def on_add_mod(self) -> None:
        chosen = filedialog.askopenfilename(
            title="Select Horizon Mod (.hmod)",
            filetypes=[("Horizon Mod", "*.hmod"), ("All files", "*.*")],
        )
        if not chosen:
            return
        src = Path(chosen)
        game_dir = Path(self.var_game_dir.get().strip())
        dest_dir = game_dir / "horizon-mods"
        dest_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dest_dir / src.name)
        self.refresh_mods()
        self._set_status(f"Added {src.name} to {dest_dir}")

    def on_open_mods_folder(self) -> None:
        folder = Path(self.var_game_dir.get().strip()) / "horizon-mods"
        folder.mkdir(parents=True, exist_ok=True)
        if sys.platform == "win32":
            os.startfile(str(folder))

    def on_save_settings(self) -> None:
        self._persist_settings()
        self.refresh_builds()
        self.refresh_mods()
        self._set_status("Settings saved.")


def main() -> int:
    root = tk.Tk()
    HorizonOfflineApp(root)
    root.mainloop()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
