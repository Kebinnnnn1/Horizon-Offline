# Horizon Offline

Native **Rust** offline launcher and all-in-one Windows **Inno Setup 6** installer for **Horizon** (`horizon-client.exe`).

- **100% Native Rust Launcher (`HorizonOffline.exe`)** — built with `eframe`/`egui` (`windows_subsystem = "windows"`, zero Python runtime, zero console popups).
- **Official Mojang Vanilla Endpoints** — downloads Minecraft versions, client/server JARs, OS-filtered Windows x64 libraries, and asset objects directly from `piston-meta.mojang.com` and `resources.download.minecraft.net` with SHA-1 verification and parallel resumable downloads.
- **Offline Play** — launches `horizon-client.exe` directly with custom offline `--name` / `horizon-player.txt` and no Microsoft sign-in requirement.
- **All-in-One Engine Packaging** — supports bundling the compiled Horizon Rust engine (`horizon-client.exe`, `horizon-prepare.exe`, `horizon-ctl.exe`, `horizon-server.exe`, `horizon-wasm-std.wasm`, `exporters/`, and LGPL licenses) directly inside `Horizon-Offline-Setup-<version>.exe` so fresh PCs work out of the box.
- **Built-in Mod Manager** — toggle `.hmod` mods (`horizon-mods.txt`), add `.hmod` files, and open your mods folder.
- **No copyrighted Mojang/Minecraft files are bundled or hosted.**

---

## Install (Windows)

1. Download `Horizon-Offline-Setup-<version>.exe` from [Releases](https://github.com/Kebinnnnn1/Horizon-Offline/releases) and run it.
2. Open **Horizon Offline**.
3. On the **Play** tab:
   - Enter your **Offline Username**.
   - Click **Download Vanilla Files** to pull official Minecraft `26.3` from Mojang (or pick any version in **Minecraft Versions**).
   - Click **Prepare Resources** once to run `horizon-prepare`.
   - Click **Play Offline**.

---

## Building Locally & Bundling `horizon-client.exe`

```powershell
# Run tests, compile native Rust HorizonOffline.exe, stage your local Horizon engine
# into dist\horizon-engine-windows-x64.zip, and build the Inno Setup installer (if ISCC is installed)
powershell -ExecutionPolicy Bypass -File .\package-installer.ps1 -Version 0.1.0
```

Pass `-HorizonEngineDir "C:\path\to\horizon-version"` if your Horizon binaries are in a custom directory.

### Automated All-in-One GitHub Releases
1. Upload `dist\horizon-engine-windows-x64.zip` (Horizon's LGPL-3.0 binaries + exporters — zero Mojang files) to a GitHub Release asset or Azure Blob Storage URL.
2. In your repository **Settings → Secrets and variables → Actions → Variables**, add `HORIZON_ENGINE_URL` pointing to that `.zip` URL.
3. Push a version tag to build `HorizonOffline.exe` + the all-in-one bundled `Horizon-Offline-Setup-<version>.exe` + `SHA256SUMS.txt` automatically:

```sh
git tag v0.1.0
git push origin v0.1.0
```

---

## Repository Layout

```text
src/main.rs                     # Native Rust egui dark launcher GUI
src/mojang.rs                   # Official Mojang Piston Meta & Resources CDN downloader
src/horizon.rs                  # Horizon engine discovery, offline launch, prepare & mod manager
installer/Horizon-Offline.iss   # Inno Setup 6 Windows installer (supports /DPayloadDir)
package-installer.ps1           # Local build + Horizon engine bundler + zip exporter
.github/workflows/release.yml   # Rust test/build + optional engine bundle + Inno Setup release CI
scripts/                        # Standalone PowerShell CLI helpers (fetch, setup, SDK, launch)
```

## License

Launcher code and scripts are MIT — see [LICENSE](LICENSE). Bundled Horizon engine binaries are subject to Horizon's LGPL-3.0-or-later license (shipped in `horizon/LICENSE` and `horizon/LICENSES/`). Minecraft is a trademark of Mojang AB / Microsoft Corporation; this project never distributes Mojang game files or assets.
