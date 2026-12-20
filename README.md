<p align="center">
  <img src="assets/banner.png" alt="RustCraft — Horizon Engine 26.4" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/Kebinnnnn1/Horizon-Offline/releases/latest">
    <img src="https://img.shields.io/github/v/release/Kebinnnnn1/Horizon-Offline?style=flat-square&color=FF5A00&label=Release" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Horizon_Engine-26.4-FF5A00?style=flat-square" alt="Horizon Engine 26.4" />
  <img src="https://img.shields.io/badge/Built_With-Rust-0F0F10?style=flat-square&logo=rust&logoColor=FF5A00" alt="Built with Rust" />
  <img src="https://img.shields.io/badge/Platform-Windows_x64-2563EB?style=flat-square" alt="Windows x64" />
</p>

# RustCraft (Horizon Offline)

An offline-first, pure-Rust launcher, server host, auto-updater, and custom installer for **Horizon Engine 26.4** (Minecraft: Java Edition rewritten in Rust), styled after [rustify.rs](https://rustify.rs/).

Repository: [github.com/Kebinnnnn1/Horizon-Offline](https://github.com/Kebinnnnn1/Horizon-Offline)

## Features
- **Native Frameless Desktop App**: Custom draggable top bar, in-app Minimize/Maximize/Close controls, embedded `.ico` icon, `PerMonitorV2` HiDPI crisp typography, container-query responsive layout, and collapsible live **Console Log** sidebar.
- **Interactive 3D Minecraft Skin Preview**: Pure CSS3D voxel-proportioned character with drag-to-rotate (360°), auto-turntable, and custom `64×64` / `64×32` `.png` skin upload.
- **One-Click Horizon Engine 26.4 + Piston API + Portable Java 25**:
  - Downloads Horizon Engine 26.4 directly from Azure Blob Storage (`horizonofflinefiles.blob.core.windows.net`).
  - Queries Mojang's Piston Meta API strictly for `26.4`, downloads client/server/libraries/assets, and syncs the exact pinned manifest for `horizon-prepare`.
  - Automatically downloads and manages portable **Eclipse Temurin Java 25** inside `tools/java-25/`.
- **Content Manager**: Manage **Worlds** (Play, Create with seed/mode, Zip Backup, Delete), **Resource Packs**, and **Mods** (`.hmod` / `.wasm`).
- **Modrinth-Style Servers + LAN / Playit.gg Hosting**: Saved server browser with live TCP ping, plus local `horizon-server.exe` hosting with auto-detected LAN IP and built-in **Playit.gg** tunnel integration.
- **Built-in App Auto-Updater**: Checks **GitHub Releases** (`Kebinnnnn1/Horizon-Offline`) with automatic fallback to **Azure Blob Storage** (`latest.json`), downloads new binaries in-place, and restarts automatically.
- **Custom Installer & Zero-Trace Uninstaller (`rustcraft-installer.exe`)**:
  - **Install / Update**, **Clean Install**, **Full Clean Uninstall (Zero Traces)**, **Keep Worlds/Mods/Piston**, and **Custom Uninstall** with 8 individual checkboxes + **Allow Windows Firewall**.

## Releasing Updates (GitHub Actions + Azure for Students)
1. Bump `version` in `Cargo.toml` (e.g., `0.1.0` → `0.2.0`).
2. Commit and push a version tag:
   ```powershell
   git tag v0.2.0
   git push origin main --tags
   ```
3. `.github/workflows/release.yml` automatically builds `rustcraft.exe`, `rustcraft-installer.exe`, and `latest.json` on Windows and publishes a **GitHub Release** — every installed copy of RustCraft will immediately detect the update under **Settings → App Updates**.

### Using Your Azure for Students Credit
- **Azure Blob Storage** (already hosting `horizonofflinefiles.blob.core.windows.net/releases/`): Add a container SAS URL as a GitHub Repository Secret named `AZURE_STORAGE_SAS_URL` so GitHub Actions automatically mirrors `latest.json`, `rustcraft.exe`, and `rustcraft-installer.exe` to Azure Blob Storage as a fast backup CDN.
- **Azure Static Web Apps (Free Tier)**: Host a Rustify-styled download landing page pointing directly to your latest GitHub / Azure release binaries for `$0/month`.
- **Azure B-Series VM (Optional)**: If you ever want a 24/7 always-on Horizon Rust server instead of hosting on your PC, a Linux B2s VM runs `horizon-server` smoothly on Student credits.

## Building Locally
```powershell
cargo build --release
```
Outputs:
- `target\release\rustcraft.exe`
- `target\release\rustcraft-installer.exe`
