# Horizon Offline Launcher

Standalone Windows GUI launcher for **Horizon** with **offline play**, built-in **official Mojang vanilla downloader**, **mod manager**, and an **Inno Setup 6** release installer.

- **Offline Play** — launch Horizon directly with a custom username (`--name` + `horizon-player.txt`), no Microsoft login required, and no console window popup.
- **Official Vanilla Endpoints** — pulls Minecraft versions, client/server JARs, OS-filtered Windows libraries, and asset objects directly from Mojang's official endpoints (`piston-meta.mojang.com` and `resources.download.minecraft.net`) with SHA-1 verification and parallel resumable downloads.
- **Horizon Integration** — auto-detects installed Horizon builds (bundled `horizon/`, official Horizon Launcher versions including `native-*` / `developer-*` builds, or local checkouts) and runs `horizon-prepare` directly from the UI.
- **Mod Manager** — toggle `.hmod` mods (`horizon-mods.txt`), add `.hmod` files, and open your mods folder.
- **Zero copyrighted Minecraft files are bundled or redistributed.**

---

## Install (Windows)

1. Download `Horizon-Offline-Setup-<version>.exe` (installer) or `HorizonOffline.exe` (portable) from [Releases](https://github.com/Kebinnnnn1/Horizon-Offline/releases).
2. Run **Horizon Offline Launcher**.
3. On the **Play** tab:
   - Enter your **Offline Username** and select your **Horizon Build** (or set a custom Horizon folder in **Settings**).
   - Click **Download Vanilla Files** to pull official Minecraft `26.3` directly from Mojang (or pick any version in the **Minecraft Versions** tab).
   - Click **Prepare Resources** once to extract Horizon's `26.3` data with `horizon-prepare`.
   - Click **Play Offline**.

---

## Build From Source

Requires Python 3.11+ and PyInstaller (uses only the Python standard library — no extra runtime dependencies).

```powershell
# Run unit tests and build dist\HorizonOffline.exe
powershell -ExecutionPolicy Bypass -File .\build-launcher.ps1

# Build the Windows Inno Setup installer (requires Inno Setup 6)
"C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DAppVersion=0.1.0 installer\Horizon-Offline.iss
```

To bundle a local Horizon binary folder (`horizon-client.exe`, `horizon-prepare.exe`, `horizon-wasm-std.wasm`) into a custom installer build:

```powershell
"C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DAppVersion=0.1.0 /DPayloadDir=installer\payload installer\Horizon-Offline.iss
```

### Automated GitHub Releases
Push a `v*` tag to automatically test, build `HorizonOffline.exe`, compile `Horizon-Offline-Setup-<version>.exe`, generate `SHA256SUMS.txt`, and publish a GitHub Release:

```sh
git tag v0.1.0
git push origin v0.1.0
```

---

## CLI Utilities (`scripts/`)

| Script | Purpose |
| --- | --- |
| `scripts/fetch-minecraft.ps1` | CLI downloader for official Mojang Piston Meta versions, libraries & assets |
| `scripts/setup-offline.ps1` | Configures `dev_offline: true`, offline username & SDK env var |
| `scripts/build-local-sdk.ps1` | Builds a local offline developer SDK (`tools/prebuilt_game.py`) for native mods |
| `scripts/launch-offline.ps1` | Launches Horizon in offline mode from CLI |

## License

MIT — see [LICENSE](LICENSE). Minecraft is a trademark of Mojang AB / Microsoft Corporation; this project does not ship or host any Mojang game files or assets.
