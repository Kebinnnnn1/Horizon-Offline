"""Official Mojang Piston Meta & Resources CDN downloader with SHA-1 verification.

Uses only Mojang's official vanilla endpoints:
  - Master manifest : https://piston-meta.mojang.com/mc/game/version_manifest_v2.json
  - Version JSON    : <entry.url> (SHA-1 verified)
  - Client/Server   : downloads.client / downloads.server (SHA-1 verified)
  - Libraries       : OS-filtered Windows x64 libraries & natives (SHA-1 verified)
  - Assets          : https://resources.download.minecraft.net/<first2>/<sha1> (SHA-1 verified)
"""

from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import threading
import time
from typing import Callable
import urllib.request

MANIFEST_URL = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
RESOURCES_BASE_URL = "https://resources.download.minecraft.net"
USER_AGENT = "Horizon-Offline/1.0"

ProgressCallback = Callable[[str, int, int], None]
LogCallback = Callable[[str], None]


@dataclass(frozen=True)
class DownloadItem:
    url: str
    dest: Path
    sha1: str = ""
    size: int = -1


def sha1_file(path: Path) -> str:
    digest = hashlib.sha1()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest().lower()


def is_file_verified(path: Path, expected_sha1: str = "", expected_size: int = -1) -> bool:
    if not path.is_file():
        return False
    if expected_size >= 0 and path.stat().st_size != expected_size:
        return False
    if not expected_sha1:
        return True
    return sha1_file(path) == expected_sha1.lower()


def fetch_json(url: str, timeout: float = 30.0) -> dict:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def fetch_manifest(timeout: float = 30.0) -> dict:
    """Fetch Mojang's official version_manifest_v2.json."""
    return fetch_json(MANIFEST_URL, timeout=timeout)


def download_verified_file(
    item: DownloadItem,
    retries: int = 3,
    timeout: float = 45.0,
    cancel: threading.Event | None = None,
) -> bool:
    """Download `item` unless already valid on disk. Returns True if downloaded, False if cached."""
    if cancel and cancel.is_set():
        raise InterruptedError("Download cancelled.")
    if is_file_verified(item.dest, item.sha1, item.size):
        return False

    item.dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = item.dest.with_name(f"{item.dest.name}.tmp.{os.getpid()}.{threading.get_ident()}")
    expected = item.sha1.lower()

    for attempt in range(1, retries + 1):
        if cancel and cancel.is_set():
            raise InterruptedError("Download cancelled.")
        try:
            req = urllib.request.Request(item.url, headers={"User-Agent": USER_AGENT})
            digest = hashlib.sha1()
            with urllib.request.urlopen(req, timeout=timeout) as resp, tmp.open("wb") as out:
                while True:
                    if cancel and cancel.is_set():
                        raise InterruptedError("Download cancelled.")
                    buf = resp.read(1 << 16)
                    if not buf:
                        break
                    out.write(buf)
                    if expected:
                        digest.update(buf)

            if expected and digest.hexdigest().lower() != expected:
                raise ValueError(
                    f"SHA-1 mismatch for {item.url}: expected {expected}, got {digest.hexdigest().lower()}"
                )
            os.replace(tmp, item.dest)
            return True
        except InterruptedError:
            tmp.unlink(missing_ok=True)
            raise
        except Exception:
            tmp.unlink(missing_ok=True)
            if attempt == retries:
                raise
            time.sleep(0.35 * attempt)
    return False


def library_allowed_for_os(library: dict, os_name: str = "windows", arch: str = "x64") -> bool:
    """Evaluate Mojang version.json library `rules` for the target OS and architecture."""
    rules = library.get("rules")
    if not rules:
        return True
    allowed = False
    arch_aliases = {"x64", "x86_64", "amd64"} if arch.lower() in {"x64", "x86_64", "amd64"} else {arch.lower()}
    for rule in rules:
        if rule.get("features"):
            continue
        os_rule = rule.get("os")
        matches = True
        if os_rule:
            rule_name = os_rule.get("name")
            if rule_name and rule_name.lower() != os_name.lower():
                matches = False
            rule_arch = os_rule.get("arch")
            if rule_arch and rule_arch.lower() not in arch_aliases:
                matches = False
        if matches:
            allowed = rule.get("action") == "allow"
    return allowed


def collect_library_downloads(
    version_meta: dict,
    out_dir: Path,
    os_name: str = "windows",
    arch: str = "x64",
) -> list[DownloadItem]:
    """Collect deduplicated OS-filtered library & native downloads from a Mojang version JSON."""
    libs_root = out_dir / "libraries"
    items: list[DownloadItem] = []
    seen: set[str] = set()
    classifier_keys = (
        ("natives-windows", "natives-windows-64")
        if os_name == "windows"
        else (f"natives-{os_name}",)
    )

    for lib in version_meta.get("libraries", []):
        if not library_allowed_for_os(lib, os_name=os_name, arch=arch):
            continue
        downloads = lib.get("downloads") or {}
        artifact = downloads.get("artifact")
        if artifact and artifact.get("url") and artifact.get("path"):
            dest = libs_root / Path(artifact["path"])
            key = str(dest).lower()
            if key not in seen:
                seen.add(key)
                items.append(
                    DownloadItem(
                        url=artifact["url"],
                        dest=dest,
                        sha1=(artifact.get("sha1") or "").lower(),
                        size=int(artifact.get("size", -1)),
                    )
                )
        classifiers = downloads.get("classifiers") or {}
        for cls_key in classifier_keys:
            nat = classifiers.get(cls_key)
            if nat and nat.get("url") and nat.get("path"):
                dest = libs_root / Path(nat["path"])
                key = str(dest).lower()
                if key not in seen:
                    seen.add(key)
                    items.append(
                        DownloadItem(
                            url=nat["url"],
                            dest=dest,
                            sha1=(nat.get("sha1") or "").lower(),
                            size=int(nat.get("size", -1)),
                        )
                    )
    return items


def collect_asset_downloads(asset_index: dict, out_dir: Path) -> list[DownloadItem]:
    """Collect deduplicated asset object downloads from an asset index JSON."""
    objects_root = out_dir / "assets" / "objects"
    items: list[DownloadItem] = []
    seen: set[str] = set()
    for obj in (asset_index.get("objects") or {}).values():
        sha = (obj.get("hash") or "").lower()
        if len(sha) < 2 or sha in seen:
            continue
        seen.add(sha)
        prefix = sha[:2]
        items.append(
            DownloadItem(
                url=f"{RESOURCES_BASE_URL}/{prefix}/{sha}",
                dest=objects_root / prefix / sha,
                sha1=sha,
                size=int(obj.get("size", -1)),
            )
        )
    return items


def _run_batch(
    items: list[DownloadItem],
    label: str,
    jobs: int,
    progress: ProgressCallback | None,
    log: LogCallback | None,
    cancel: threading.Event | None,
) -> tuple[int, int]:
    if not items:
        return 0, 0

    pending: list[DownloadItem] = []
    skipped = 0
    for item in items:
        if cancel and cancel.is_set():
            raise InterruptedError("Download cancelled.")
        if is_file_verified(item.dest, item.sha1, item.size):
            skipped += 1
        else:
            pending.append(item)

    total = len(items)
    if progress:
        progress(f"{label}: {skipped}/{total} ready", skipped, total)
    if not pending:
        if log:
            log(f"[OK] {label}: all {total} files already verified.")
        return 0, skipped

    if log:
        log(f"Downloading {len(pending)} {label} file(s) ({skipped} cached)...")

    completed = skipped
    downloaded = 0
    errors: list[str] = []

    with ThreadPoolExecutor(max_workers=max(1, min(jobs, 24))) as pool:
        futures = {
            pool.submit(download_verified_file, item, 3, 45.0, cancel): item for item in pending
        }
        for fut in as_completed(futures):
            item = futures[fut]
            try:
                if fut.result():
                    downloaded += 1
            except InterruptedError:
                raise
            except Exception as exc:
                errors.append(f"{item.url}: {exc}")
            completed += 1
            if progress:
                progress(f"{label}: {completed}/{total}", completed, total)

    if errors:
        sample = "\n  ".join(errors[:5])
        raise RuntimeError(f"{len(errors)} {label} download(s) failed:\n  {sample}")

    if log:
        log(f"[OK] {label}: downloaded {downloaded}, cached {skipped}.")
    return downloaded, skipped


def download_minecraft_version(
    version_id: str,
    out_dir: Path,
    *,
    manifest: dict | None = None,
    include_server: bool = True,
    include_assets: bool = True,
    jobs: int = 12,
    progress: ProgressCallback | None = None,
    log: LogCallback | None = None,
    cancel: threading.Event | None = None,
) -> dict[str, Path | None]:
    """Download a complete vanilla Minecraft version into `out_dir` from Mojang's official endpoints."""
    out_dir.mkdir(parents=True, exist_ok=True)
    if manifest is None:
        if log:
            log(f"Fetching Mojang manifest ({MANIFEST_URL})...")
        manifest = fetch_manifest()

    entry = next((v for v in manifest.get("versions", []) if v.get("id") == version_id), None)
    if entry is None:
        raise ValueError(f"Minecraft version '{version_id}' not found in Mojang manifest.")

    version_dir = out_dir / "versions" / version_id
    version_json_path = version_dir / f"{version_id}.json"

    if progress:
        progress(f"Fetching {version_id}.json", 0, 1)
    download_verified_file(
        DownloadItem(url=entry["url"], dest=version_json_path, sha1=entry.get("sha1", "")),
        cancel=cancel,
    )
    meta = json.loads(version_json_path.read_text(encoding="utf-8"))
    if log:
        log(f"[OK] Version metadata ready: {version_json_path}")

    # Client JAR
    client_info = (meta.get("downloads") or {}).get("client")
    if not client_info:
        raise RuntimeError(f"Version {version_id} metadata has no downloads.client entry.")
    client_jar = version_dir / f"{version_id}.jar"
    if progress:
        progress(f"Downloading {version_id}.jar", 0, 1)
    dl_c = download_verified_file(
        DownloadItem(
            url=client_info["url"],
            dest=client_jar,
            sha1=client_info.get("sha1", ""),
            size=int(client_info.get("size", -1)),
        ),
        cancel=cancel,
    )
    if log:
        log(f"[OK] Client JAR {'downloaded' if dl_c else 'verified'}: {client_jar}")

    # Server JAR (used by horizon-prepare)
    server_jar: Path | None = None
    if include_server:
        server_info = (meta.get("downloads") or {}).get("server")
        if server_info:
            server_jar = version_dir / "server.jar"
            if progress:
                progress(f"Downloading {version_id} server.jar", 0, 1)
            dl_s = download_verified_file(
                DownloadItem(
                    url=server_info["url"],
                    dest=server_jar,
                    sha1=server_info.get("sha1", ""),
                    size=int(server_info.get("size", -1)),
                ),
                cancel=cancel,
            )
            if log:
                log(f"[OK] Server JAR {'downloaded' if dl_s else 'verified'}: {server_jar}")
        elif log:
            log(f"[INFO] Version {version_id} has no server.jar entry.")

    # Windows x64 Libraries
    lib_items = collect_library_downloads(meta, out_dir)
    _run_batch(lib_items, "Libraries", jobs, progress, log, cancel)

    # Asset Index & Objects
    if include_assets:
        asset_index_info = meta.get("assetIndex")
        if not asset_index_info:
            raise RuntimeError(f"Version {version_id} metadata has no assetIndex.")
        index_id = asset_index_info["id"]
        index_path = out_dir / "assets" / "indexes" / f"{index_id}.json"
        download_verified_file(
            DownloadItem(
                url=asset_index_info["url"],
                dest=index_path,
                sha1=asset_index_info.get("sha1", ""),
                size=int(asset_index_info.get("size", -1)),
            ),
            cancel=cancel,
        )
        asset_index = json.loads(index_path.read_text(encoding="utf-8"))
        asset_items = collect_asset_downloads(asset_index, out_dir)
        _run_batch(asset_items, "Assets", jobs, progress, log, cancel)

    if log:
        log(f"[DONE] Vanilla Minecraft {version_id} ready in {out_dir}")
    return {
        "version_json": version_json_path,
        "client_jar": client_jar,
        "server_jar": server_jar,
    }
