"""Standalone entry point for Horizon Offline Launcher (PyInstaller target)."""

from launcher.app import main

if __name__ == "__main__":
    raise SystemExit(main())
