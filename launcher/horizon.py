"""Horizon client discovery, offline settings, resource preparation, and mod management."""

from __future__ import annotations

from dataclasses import dataclass
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tomllib
from typing import Callable
import zipfile

CREATE_NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
PINNED_MC_VERSION = "26.3"


@dataclass(frozen=True)
class HorizonBuild:
    label: str
    root: Path
    client_exe: Path
    prepare_exe: Path | None
    resources_dir: Path | None
    kind: str  # "bundled" | "native" | "developer" | "release" | "checkout" | "custom"


@dataclass(frozen=True)
class ModInfo:
    mod_id: str
    name: str
    version: str
    kind: str  # "wasm" | "content" | "native"
    path: Path
    enabled: bool


def app_data_dir() -> Path:
    base = os.environ.get("APPDATA")
    if base:
        return Path(base) / "horizon-offline"
    return Path.home() / ".horizon-offline"


def default_game_dir() -> Path:
    base = os.environ.get("APPDATA")
    if base:
        roaming = Path(base) / "horizon"
        if roaming.is_dir():
            return roaming
    legacy = Path.home() / "horizon-game"
    if legacy.is_dir():
        return legacy
    return (Path(base) / "horizon") if base else legacy


def default_minecraft_dir() -> Path:
    return app_data_dir() / "minecraft"


def default_resources_dir(version: str = PINNED_MC_VERSION) -> Path:
    return app_data_dir() / "resources" / version


def settings_file() -> Path:
    return app_data_dir() / "launcher-settings.json"


def load_settings() -> dict:
    defaults = {
        "username": "Player",
        "mc_version": PINNED_MC_VERSION,
        "game_dir": str(default_game_dir()),
        "minecraft_dir": str(default_minecraft_dir()),
        "horizon_dir": "",
        "resources_dir": "",
        "fullscreen": False,
        "extra_args": "",
        "include_server": True,
        "include_assets": True,
        "download_jobs": 12,
    }
    path = settings_file()
    if path.is_file():
        try:
            loaded = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                defaults.update(loaded)
        except Exception:
            pass
    return defaults


def save_settings(data: dict) -> None:
    path = settings_file()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def _resolve_build_resources(build_root: Path, versions_parent: Path | None = None) -> Path | None:
    direct = build_root / ".local" / "horizon-client" / PINNED_MC_VERSION
    if (direct / "client_resources.json").is_file() or direct.is_dir():
        return direct
    # Native builds share prepared resources with their base version recorded in native-mods.json.
    native_meta = build_root / "native-mods.json"
    if native_meta.is_file() and versions_parent is not None:
        try:
            base_tag = json.loads(native_meta.read_text(encoding="utf-8")).get("base")
            if base_tag:
                base_res = versions_parent / base_tag / ".local" / "horizon-client" / PINNED_MC_VERSION
                if base_res.is_dir():
                    return base_res
        except Exception:
            pass
    fallback = default_resources_dir()
    if fallback.is_dir():
        return fallback
    return None


def _inspect_build_folder(
    folder: Path,
    kind: str,
    versions_parent: Path | None = None,
    label_prefix: str = "",
) -> HorizonBuild | None:
    exe_name = "horizon-client.exe" if sys.platform == "win32" else "horizon-client"
    prep_name = "horizon-prepare.exe" if sys.platform == "win32" else "horizon-prepare"

    client = folder / exe_name
    if not client.is_file():
        for prof in ("target/fast", "target/release", "target/debug"):
            cand = folder / prof / exe_name
            if cand.is_file():
                client = cand
                break
        else:
            return None

    prepare = client.parent / prep_name
    if not prepare.is_file():
        alt = folder / prep_name
        prepare = alt if alt.is_file() else None

    resources = _resolve_build_resources(folder, versions_parent=versions_parent)
    name = folder.name if not label_prefix else f"{label_prefix}: {folder.name}"
    if (folder / "native-mods.json").is_file():
        try:
            mods = json.loads((folder / "native-mods.json").read_text(encoding="utf-8")).get("mods", [])
            if mods:
                mod_names = ", ".join(m.get("id", "?") for m in mods)
                name = f"{folder.name} [{mod_names}]"
        except Exception:
            pass

    return HorizonBuild(
        label=name,
        root=folder,
        client_exe=client,
        prepare_exe=prepare,
        resources_dir=resources,
        kind=kind,
    )


def discover_horizon_builds(
    custom_dir: str = "",
    app_dir: Path | None = None,
) -> list[HorizonBuild]:
    """Find usable Horizon client builds across bundled, official launcher, and custom folders."""
    builds: list[HorizonBuild] = []
    seen: set[str] = set()

    def add(b: HorizonBuild | None) -> None:
        if b is None:
            return
        key = str(b.client_exe.resolve()).lower()
        if key not in seen:
            seen.add(key)
            builds.append(b)

    if custom_dir:
        p = Path(custom_dir)
        if p.is_file() and p.name.lower().startswith("horizon-client"):
            p = p.parent
        if p.is_dir():
            add(_inspect_build_folder(p, kind="custom", label_prefix="Custom"))

    if app_dir is not None:
        for rel in ("horizon", "."):
            cand = app_dir / rel
            if cand.is_dir():
                add(_inspect_build_folder(cand, kind="bundled", label_prefix="Bundled"))

    # Official Horizon Launcher version store (%APPDATA%\horizon-launcher\versions)
    roaming = os.environ.get("APPDATA")
    if roaming:
        versions_dir = Path(roaming) / "horizon-launcher" / "versions"
        if versions_dir.is_dir():
            entries = sorted(
                (p for p in versions_dir.iterdir() if p.is_dir() and not p.name.startswith(".")),
                key=lambda p: (
                    0 if p.name.startswith("native-") else 1 if p.name.startswith("developer-") else 2,
                    -p.stat().st_mtime,
                ),
            )
            for entry in entries:
                kind = (
                    "native"
                    if entry.name.startswith("native-")
                    else "developer"
                    if entry.name.startswith("developer-")
                    else "release"
                )
                add(_inspect_build_folder(entry, kind=kind, versions_parent=versions_dir))

    # Common local checkout path
    desktop_checkout = Path.home() / "Desktop" / "Horizon"
    if desktop_checkout.is_dir():
        add(_inspect_build_folder(desktop_checkout, kind="checkout", label_prefix="Checkout"))

    return builds


def read_mods_txt(game_dir: Path) -> tuple[dict[str, bool], list[str]]:
    """Parse `horizon-mods.txt`, returning ({mod_id: enabled}, raw_other_lines)."""
    path = game_dir / "horizon-mods.txt"
    states: dict[str, bool] = {}
    other_lines: list[str] = []
    if not path.is_file():
        return states, other_lines
    for raw in path.read_text(encoding="utf-8", errors="replace").splitlines():
        line = raw.strip()
        if line.startswith("mod.") and ":" in line:
            key, val = line.split(":", 1)
            mod_id = key[len("mod.") :].strip()
            states[mod_id] = val.strip().lower() == "true"
        elif line:
            other_lines.append(raw)
    return states, other_lines


def write_mods_txt(game_dir: Path, states: dict[str, bool], other_lines: list[str] | None = None) -> None:
    if other_lines is None:
        _, other_lines = read_mods_txt(game_dir)
    game_dir.mkdir(parents=True, exist_ok=True)
    lines = [f"mod.{mod_id}:{'true' if on else 'false'}" for mod_id, on in sorted(states.items())]
    lines.extend(other_lines)
    (game_dir / "horizon-mods.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def inspect_hmod_manifest(path: Path) -> tuple[str, str, str, str] | None:
    """Read (id, name, version, kind) from a `.hmod` archive or unpacked mod folder."""
    raw_toml: bytes | None = None
    has_wasm = False
    try:
        if path.is_file() and path.suffix.lower() == ".hmod":
            with zipfile.ZipFile(path, "r") as zf:
                names = set(zf.namelist())
                if "horizon-mod.toml" not in names:
                    return None
                raw_toml = zf.read("horizon-mod.toml")
                has_wasm = "mod.wasm" in names
        elif path.is_dir() and (path / "horizon-mod.toml").is_file():
            raw_toml = (path / "horizon-mod.toml").read_bytes()
            has_wasm = (path / "mod.wasm").is_file()
        else:
            return None
        parsed = tomllib.loads(raw_toml.decode("utf-8"))
        mod_id = str(parsed.get("id") or path.stem)
        name = str(parsed.get("name") or mod_id)
        version = str(parsed.get("version") or "0.0.0")
        if "native" in parsed:
            kind = "native"
        elif has_wasm:
            kind = "wasm"
        else:
            kind = "content"
        return mod_id, name, version, kind
    except Exception:
        return None


def scan_installed_mods(game_dir: Path) -> list[ModInfo]:
    """List installed WASM, content, and native mods in `game_dir` with their enabled state."""
    states, _ = read_mods_txt(game_dir)
    found: list[ModInfo] = []
    for sub in ("horizon-mods", "horizon-native-mods"):
        folder = game_dir / sub
        if not folder.is_dir():
            continue
        for entry in sorted(folder.iterdir(), key=lambda p: p.name.lower()):
            if entry.name.startswith("."):
                continue
            info = inspect_hmod_manifest(entry)
            if info is None:
                continue
            mod_id, name, version, kind = info
            found.append(
                ModInfo(
                    mod_id=mod_id,
                    name=name,
                    version=version,
                    kind=kind,
                    path=entry,
                    enabled=states.get(mod_id, False),
                )
            )
    return found


def set_mod_enabled(game_dir: Path, mod_id: str, enabled: bool) -> None:
    states, other = read_mods_txt(game_dir)
    states[mod_id] = enabled
    write_mods_txt(game_dir, states, other)


def ensure_offline_player_name(game_dir: Path, username: str) -> str:
    clean = "".join(ch for ch in username.strip() if ch.isalnum() or ch == "_")[:16]
    if len(clean) < 3:
        clean = "Player"
    game_dir.mkdir(parents=True, exist_ok=True)
    (game_dir / "horizon-player.txt").write_text(f"name:{clean}\n", encoding="utf-8")
    return clean


def build_launch_command(
    build: HorizonBuild,
    *,
    game_dir: Path,
    resources_dir: Path | None,
    username: str,
    fullscreen: bool = False,
    extra_args: str = "",
) -> list[str]:
    clean_name = ensure_offline_player_name(game_dir, username)
    cmd = [
        str(build.client_exe),
        "--game-dir",
        str(game_dir),
        "--name",
        clean_name,
    ]
    res = resources_dir or build.resources_dir
    if res is not None:
        cmd.extend(["--resources", str(res)])
    if fullscreen:
        cmd.append("--fullscreen")
    if extra_args.strip():
        cmd.extend(shlex.split(extra_args, posix=False))
    return cmd


def launch_horizon_client(
    build: HorizonBuild,
    *,
    game_dir: Path,
    resources_dir: Path | None,
    username: str,
    fullscreen: bool = False,
    extra_args: str = "",
) -> subprocess.Popen:
    cmd = build_launch_command(
        build,
        game_dir=game_dir,
        resources_dir=resources_dir,
        username=username,
        fullscreen=fullscreen,
        extra_args=extra_args,
    )
    game_dir.mkdir(parents=True, exist_ok=True)
    return subprocess.Popen(
        cmd,
        cwd=str(build.client_exe.parent),
        creationflags=CREATE_NO_WINDOW if sys.platform == "win32" else 0,
    )


def run_horizon_prepare(
    build: HorizonBuild,
    *,
    minecraft_dir: Path,
    output_dir: Path,
    server_jar: Path | None = None,
    no_sounds: bool = False,
    log: Callable[[str], None] | None = None,
) -> int:
    if build.prepare_exe is None or not build.prepare_exe.is_file():
        raise FileNotFoundError("horizon-prepare.exe was not found next to the selected Horizon build.")
    output_dir.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(build.prepare_exe),
        "--prepare",
        "--root",
        str(build.root),
        "--minecraft-dir",
        str(minecraft_dir),
        "--output",
        str(output_dir),
    ]
    if server_jar and server_jar.is_file():
        cmd.extend(["--server-jar", str(server_jar)])
    if no_sounds:
        cmd.append("--no-sounds")

    if log:
        log(f"Running: {' '.join(cmd)}")
    proc = subprocess.Popen(
        cmd,
        cwd=str(build.root),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        creationflags=CREATE_NO_WINDOW if sys.platform == "win32" else 0,
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        if log:
            log(line.rstrip())
    return proc.wait()
