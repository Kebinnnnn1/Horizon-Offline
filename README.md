# Horizon Offline

Native **Rust** offline launcher and all-in-one Windows **Inno Setup 6** installer for **Horizon** (`horizon-client.exe`).

- **100% Native Rust Launcher (`HorizonOffline.exe`)** — built with `eframe`/`egui` (`windows_subsystem = "windows"`, zero Python runtime, zero console popups).
- **Automatic Vanilla Sync & Prepare** — verifies and syncs official vanilla Minecraft `26.3` files and Java 25 automatically with SHA-1 verification and parallel resumable downloads.
- **Offline Play & LAN Multiplayer** — launches `horizon-client.exe` directly with custom offline usernames (no sign-in required), one-click Windows Firewall setup for LAN hosting/discovery (`UDP 4445` + `TCP`), and a local IP copy helper for Direct Connection.
- **Custom Skins** — upload `64×64`, `64×32`, or HD `128×128` PNG skins (HD skins auto-convert cleanly for Horizon), preview Front & Back sprites, toggle Classic/Slim arms, and switch saved skins anytime.
- **Shaders, Resource Packs & Mods** — manage `.zip`/`.hshader` shader packs, `.zip`/folder resource packs, and `.hmod` mods right from the launcher.
- **No copyrighted Mojang/Minecraft files are bundled or hosted.**

---

## Install (Windows)

1. Download `Horizon-Offline-Setup-<version>.exe` from [Releases](https://github.com/Kebinnnnn1/Horizon-Offline/releases) and run it.
2. Open **Horizon Offline**.
3. On the **Play** tab:
   - Enter your **Username**.
   - Click **Setup & Prepare** once (syncs official Minecraft `26.3`, Java 25, and builds Horizon resources).
   - Click **Play Offline**.

---

## Building Locally

```powershell
# Run tests, compile native Rust HorizonOffline.exe, stage your local Horizon engine
# into dist\horizon-engine-windows-x64.zip, and build the Inno Setup installer (if ISCC is installed)
powershell -ExecutionPolicy Bypass -File .\package-installer.ps1 -Version 0.8.0
```

Pass `-HorizonEngineDir "C:\path\to\horizon-version"` if your Horizon binaries are in a custom directory.

---

## Repository Layout

```text
src/main.rs                     # Native Rust egui launcher GUI
src/ui_kit.rs                   # Midnight Navy UI kit, spring physics & skin preview
src/horizon.rs                  # Engine discovery, offline launch, skins, packs, mods & LAN firewall
src/mojang.rs                   # Official vanilla version, library, asset & Java runtime sync
build.rs                        # Windows executable icon & version metadata embedding
installer/Horizon-Offline.iss   # Inno Setup 6 Windows installer (supports /DPayloadDir)
package-installer.ps1           # Local build + engine packager
.github/workflows/release.yml   # Automated test, build & Inno Setup release workflow
scripts/                        # Standalone PowerShell helpers (fetch, setup, SDK, launch, LAN firewall)
```

## License

Launcher code and scripts are MIT — see [LICENSE](LICENSE). Bundled Horizon engine binaries are subject to Horizon's LGPL-3.0-or-later license (shipped in `horizon/LICENSE` and `horizon/LICENSES/`). Minecraft is a trademark of Mojang AB / Microsoft Corporation; this project never distributes Mojang game files or assets.
