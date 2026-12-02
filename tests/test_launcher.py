"""Unit tests for Horizon Offline Launcher backend modules."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

from launcher.horizon import (
    HorizonBuild,
    build_launch_command,
    discover_horizon_builds,
    ensure_offline_player_name,
    read_mods_txt,
    scan_installed_mods,
    set_mod_enabled,
)
from launcher.mojang import (
    RESOURCES_BASE_URL,
    collect_asset_downloads,
    collect_library_downloads,
    is_file_verified,
    library_allowed_for_os,
)


class TestMojangHelpers(unittest.TestCase):
    def test_library_rules_windows_x64(self) -> None:
        self.assertTrue(library_allowed_for_os({"name": "plain:lib:1.0"}))
        self.assertTrue(
            library_allowed_for_os(
                {"rules": [{"action": "allow", "os": {"name": "windows"}}]},
                os_name="windows",
            )
        )
        self.assertFalse(
            library_allowed_for_os(
                {"rules": [{"action": "allow", "os": {"name": "osx"}}]},
                os_name="windows",
            )
        )
        self.assertFalse(
            library_allowed_for_os(
                {
                    "rules": [
                        {"action": "allow"},
                        {"action": "disallow", "os": {"name": "windows"}},
                    ]
                },
                os_name="windows",
            )
        )
        self.assertFalse(
            library_allowed_for_os(
                {"rules": [{"action": "allow", "features": {"is_demo_user": True}}]},
                os_name="windows",
            )
        )

    def test_collect_libraries_and_assets(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            meta = {
                "libraries": [
                    {
                        "downloads": {
                            "artifact": {
                                "path": "org/example/a.jar",
                                "url": "https://libraries.minecraft.net/org/example/a.jar",
                                "sha1": "ABCDEF01",
                                "size": 123,
                            },
                            "classifiers": {
                                "natives-windows": {
                                    "path": "org/example/a-win.jar",
                                    "url": "https://libraries.minecraft.net/org/example/a-win.jar",
                                    "sha1": "12345678",
                                    "size": 456,
                                }
                            },
                        }
                    },
                    {
                        "rules": [{"action": "allow", "os": {"name": "linux"}}],
                        "downloads": {
                            "artifact": {
                                "path": "org/example/linux-only.jar",
                                "url": "https://libraries.minecraft.net/org/example/linux-only.jar",
                                "sha1": "99999999",
                                "size": 10,
                            }
                        },
                    },
                ]
            }
            libs = collect_library_downloads(meta, root)
            self.assertEqual(len(libs), 2)
            self.assertEqual(libs[0].sha1, "abcdef01")
            self.assertTrue(str(libs[1].dest).endswith("a-win.jar"))

            assets = collect_asset_downloads(
                {
                    "objects": {
                        "icons/icon.png": {"hash": "ab1234567890", "size": 42},
                        "icons/dup.png": {"hash": "AB1234567890", "size": 42},
                    }
                },
                root,
            )
            self.assertEqual(len(assets), 1)
            self.assertEqual(assets[0].url, f"{RESOURCES_BASE_URL}/ab/ab1234567890")
            self.assertEqual(assets[0].dest, root / "assets" / "objects" / "ab" / "ab1234567890")

    def test_sha1_verification(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            sample = Path(tmp) / "test.bin"
            payload = b"horizon-offline"
            sample.write_bytes(payload)
            digest = hashlib.sha1(payload).hexdigest()
            self.assertTrue(is_file_verified(sample, digest, len(payload)))
            self.assertFalse(is_file_verified(sample, "0" * 40, len(payload)))
            self.assertFalse(is_file_verified(sample, digest, len(payload) + 1))


class TestHorizonHelpers(unittest.TestCase):
    def test_offline_username_sanitization_and_launch_cmd(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            game_dir = Path(tmp) / "game"
            res_dir = Path(tmp) / "res"
            res_dir.mkdir()
            build = HorizonBuild(
                label="Test",
                root=Path(tmp),
                client_exe=Path(tmp) / "horizon-client.exe",
                prepare_exe=None,
                resources_dir=res_dir,
                kind="custom",
            )
            name = ensure_offline_player_name(game_dir, "  Kebin!!_99  ")
            self.assertEqual(name, "Kebin_99")
            self.assertEqual((game_dir / "horizon-player.txt").read_text(encoding="utf-8"), "name:Kebin_99\n")

            cmd = build_launch_command(
                build,
                game_dir=game_dir,
                resources_dir=res_dir,
                username="a",
                fullscreen=True,
                extra_args="--render-distance 16",
            )
            self.assertIn("--name", cmd)
            self.assertIn("Player", cmd)
            self.assertIn("--fullscreen", cmd)
            self.assertIn("--render-distance", cmd)

    def test_mod_scan_and_toggle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            game_dir = Path(tmp)
            mods_dir = game_dir / "horizon-mods"
            mods_dir.mkdir()
            hmod = mods_dir / "demo.hmod"
            with zipfile.ZipFile(hmod, "w") as zf:
                zf.writestr("horizon-mod.toml", 'id = "demo"\nname = "Demo Mod"\nversion = "1.2.3"\n')
                zf.writestr("mod.wasm", b"\x00asm")

            mods = scan_installed_mods(game_dir)
            self.assertEqual(len(mods), 1)
            self.assertEqual(mods[0].mod_id, "demo")
            self.assertEqual(mods[0].kind, "wasm")
            self.assertFalse(mods[0].enabled)

            set_mod_enabled(game_dir, "demo", True)
            states, _ = read_mods_txt(game_dir)
            self.assertTrue(states["demo"])

    def test_discover_custom_build(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "horizon-client.exe").write_bytes(b"")
            (root / "horizon-prepare.exe").write_bytes(b"")
            (root / ".local" / "horizon-client" / "26.3").mkdir(parents=True)
            builds = discover_horizon_builds(custom_dir=str(root))
            self.assertTrue(any(b.root == root and b.prepare_exe is not None for b in builds))


if __name__ == "__main__":
    unittest.main()
