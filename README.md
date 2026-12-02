# Horizon Offline

Offline setup toolkit and Windows Inno Setup installer for the official **Horizon Launcher**.

- Enables offline play (`dev_offline: true`) without requiring a Microsoft login to launch.
- Supports custom offline usernames, non-destructive migration from a legacy `horizon-game` folder, and building a local offline developer SDK (`HORIZON_LAUNCHER_DEVELOPER_SDK`) so native Horizon mods compile without GitHub SDK downloads.
- Includes an **Inno Setup 6** installer and automated **GitHub Actions** release pipeline.
- **No copyrighted Minecraft files are bundled or hosted.** Players prepare resources from their own local Minecraft `26.3` installation using `horizon-prepare`.

---

## Install (Windows)

1. Download `Horizon-Offline-Setup-<version>.exe` from [Releases](https://github.com/Kebinnnnn1/Horizon-Offline/releases).
2. Run the installer (per-user install to `%LOCALAPPDATA%\Programs\Horizon-Offline`, no admin required).
3. Ensure `horizon-launcher.exe` is installed in `%LOCALAPPDATA%\Programs\HorizonLauncher\` (or beside the installed scripts).
4. Launch **Horizon Offline** from the Start Menu or Desktop shortcut.

---

## Manual / CLI Usage

### Enable Offline Mode
```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup-offline.ps1
```

Optional flags:
- `-OfflineName PlayerName` — set a custom offline username (`3–16` letters, digits, or `_`).
- `-MigrateGameDir "$env:USERPROFILE\horizon-game"` — copy existing `saves`, `shaderpacks`, `options.txt`, and mods into `%APPDATA%\horizon` (keeps original folder intact).
- `-InstallRustToolchain` — install Horizon Launcher's pinned Rust `1.99.1-x86_64-pc-windows-gnu` toolchain.
- `-DeveloperSdk "C:\path\to\developer-sdk"` — set `HORIZON_LAUNCHER_DEVELOPER_SDK` for offline native-mod builds.

### Build an Offline Developer SDK (for Native Mods)
If you have a local Horizon source checkout and want native mods to compile completely offline:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-local-sdk.ps1 -HorizonCheckout "C:\path\to\Horizon" -AllowWarnings
```

This compiles the prebuilt SDK with Horizon Launcher's pinned Rust GNU toolchain and saves `HORIZON_LAUNCHER_DEVELOPER_SDK` automatically.

### Fetch Official Vanilla Minecraft Versions (Mojang Piston Meta)
Pull any official Minecraft release or snapshot directly from Mojang's official endpoints (`piston-meta.mojang.com` and `resources.download.minecraft.net`), with SHA-1 verification and parallel resumable downloads:

```powershell
# List recent releases (or -Type snapshot / -Type all)
powershell -ExecutionPolicy Bypass -File .\scripts\fetch-minecraft.ps1 -ListVersions

# Download a specific version (client JAR, optional server JAR, Windows libraries, and assets)
powershell -ExecutionPolicy Bypass -File .\scripts\fetch-minecraft.ps1 -Version 26.3 -IncludeServer -OutDir "$env:APPDATA\horizon-launcher\minecraft"
```

Useful flags: `-IncludeServer` (also downloads `server.jar`), `-NoAssets` (skip `assets/objects`), `-Jobs 12` (parallel download workers).

### Launch Offline
```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\launch-offline.ps1
```

---

## Building a Release Installer

### Automatic (GitHub Actions)
Push a version tag to build and attach `Horizon-Offline-Setup-<version>.exe` + `SHA256SUMS.txt` to GitHub Releases:

```sh
git tag v0.1.0
git push origin v0.1.0
```

You can also trigger a test build anytime from **Actions → Release Installer → Run workflow**.

### Local (Inno Setup 6)
```powershell
"C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DAppVersion=0.1.0 installer\Horizon-Offline.iss
```

To bundle a local payload folder (e.g., `horizon-launcher.exe`) into a private installer build:
```powershell
"C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DAppVersion=0.1.0 /DPayloadDir=installer\payload installer\Horizon-Offline.iss
```

---

## Repository Layout

```text
.github/workflows/release.yml   # CI workflow compiling the Inno Setup installer on tags
installer/Horizon-Offline.iss   # Inno Setup 6 installer definition
scripts/setup-offline.ps1       # Configures dev_offline, offline name, SDK env var, and migration
scripts/build-local-sdk.ps1     # Builds a local offline developer SDK from a Horizon checkout
scripts/fetch-minecraft.ps1     # Pulls official Minecraft versions & assets from Mojang Piston Meta
scripts/launch-offline.ps1      # Launches Horizon Launcher in offline mode
```

## License

MIT — see [LICENSE](LICENSE). Minecraft is a trademark of Mojang AB / Microsoft Corporation; this project does not distribute any Mojang game files or assets.
