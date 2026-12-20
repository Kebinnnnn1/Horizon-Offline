pub mod config;
pub mod content;
pub mod engine;
pub mod local_http;
pub mod paths;
pub mod piston;
pub mod playit;
pub mod server;
pub mod updater;
pub mod windows_ops;

pub const HORIZON_ENGINE_URL: &str =
    "https://horizonofflinefiles.blob.core.windows.net/releases/horizon-engine-26.4-windows-x64.zip";
pub const HORIZON_VERSION: &str = "26.4";
pub const JAVA_25_WIN_URL: &str =
    "https://api.adoptium.net/v3/binary/latest/25/ga/windows/x64/jre/hotspot/normal/eclipse";
pub const PLAYIT_WIN_URL: &str =
    "https://github.com/playit-cloud/playit-agent/releases/latest/download/playit-windows-x86_64-signed.exe";
pub const APP_NAME: &str = "RustCraft";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
