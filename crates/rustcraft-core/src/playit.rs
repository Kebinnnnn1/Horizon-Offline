use crate::paths::RustCraftPaths;
use crate::PLAYIT_WIN_URL;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlayitState {
    pub installed: bool,
    pub running: bool,
    pub service_mode: bool,
    pub secret_configured: bool,
    pub version: Option<String>,
    pub status_summary: String,
    pub claim_url: Option<String>,
    pub tunnel_address: Option<String>,
    pub logs: Vec<String>,
}

pub struct PlayitManager {
    child: Mutex<Option<Child>>,
    pub state: Arc<Mutex<PlayitState>>,
}

impl PlayitManager {
    pub fn new(paths: &RustCraftPaths) -> Self {
        let installed = paths.playit_exe().exists();
        Self {
            child: Mutex::new(None),
            state: Arc::new(Mutex::new(PlayitState {
                installed,
                status_summary: if installed {
                    "Playit.gg agent installed".to_string()
                } else {
                    "Not installed".to_string()
                },
                ..Default::default()
            })),
        }
    }

    /// Queries `playit.exe status` (Playit 2.1.x service IPC) and merges with standalone child state.
    pub fn snapshot(&self, paths: &RustCraftPaths) -> PlayitState {
        let exe = paths.playit_exe();
        let installed = exe.exists();
        let mut st = self.state.lock().unwrap().clone();
        st.installed = installed;

        if !installed {
            st.running = false;
            st.status_summary = "Not installed".to_string();
            return st;
        }

        // Check Playit 2.1.x service status via `playit.exe status`
        if let Some(svc) = query_playit_service_status(&exe) {
            st.service_mode = true;
            st.running = svc.running;
            st.secret_configured = svc.secret_configured;
            st.version = svc.version;
            st.status_summary = svc.summary;
            if let Ok(mut guard) = self.state.lock() {
                guard.service_mode = st.service_mode;
                guard.running = st.running;
                guard.secret_configured = st.secret_configured;
                guard.version = st.version.clone();
                guard.status_summary = st.status_summary.clone();
            }
        } else {
            st.service_mode = false;
            if st.running {
                st.status_summary = "Standalone Playit agent running".to_string();
            } else {
                st.status_summary = "Stopped (click Start Tunnel)".to_string();
            }
        }

        st
    }

    pub fn download_playit<F>(&self, paths: &RustCraftPaths, mut on_progress: F) -> Result<(), String>
    where
        F: FnMut(f32, String),
    {
        fs::create_dir_all(paths.playit_dir()).map_err(|e| e.to_string())?;
        on_progress(0.05, "Downloading Playit.gg Windows agent...".to_string());

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| e.to_string())?;

        let mut resp = client
            .get(PLAYIT_WIN_URL)
            .send()
            .map_err(|e| format!("Playit.gg download failed: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("Playit.gg server returned HTTP {}", resp.status()));
        }

        let total = resp.content_length().unwrap_or(15_000_000);
        let dest = paths.playit_exe();
        let tmp = paths.playit_dir().join("playit.exe.tmp");
        let mut file = File::create(&tmp).map_err(|e| e.to_string())?;

        let mut downloaded = 0u64;
        let mut buf = [0u8; 32768];
        while let Ok(n) = resp.read(&mut buf) {
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            downloaded += n as u64;
            let frac = (downloaded as f32 / total as f32).min(0.98);
            on_progress(
                frac,
                format!(
                    "Downloading playit.exe ({:.1} MB)...",
                    downloaded as f64 / 1_048_576.0
                ),
            );
        }
        drop(file);

        fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
        if let Ok(mut st) = self.state.lock() {
            st.installed = true;
            st.logs.push("Playit.gg agent installed successfully.".to_string());
        }
        on_progress(1.0, "Playit.gg agent ready!".to_string());
        Ok(())
    }

    pub fn start(&self, paths: &RustCraftPaths) -> Result<(), String> {
        let exe = paths.playit_exe();
        if !exe.exists() {
            return Err("Playit.gg agent not installed. Click 'Install Playit.gg' first.".to_string());
        }

        // 1. If Playit 2.1.x playitd service is present, use `playit.exe start`
        if let Some(svc) = query_playit_service_status(&exe) {
            if svc.running {
                if let Ok(mut st) = self.state.lock() {
                    st.running = true;
                    st.logs.push("Playit.gg service (playitd) is already running.".to_string());
                }
                return Ok(());
            }
            let mut cmd = Command::new(&exe);
            cmd.arg("start").stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            if let Ok(out) = cmd.output() {
                let msg = format!(
                    "{} {}",
                    String::from_utf8_lossy(&out.stdout).trim(),
                    String::from_utf8_lossy(&out.stderr).trim()
                )
                .trim()
                .to_string();
                if let Ok(mut st) = self.state.lock() {
                    if !msg.is_empty() {
                        st.logs.push(msg);
                    }
                    st.logs.push("Started Playit.gg service (playitd).".to_string());
                }
                if out.status.success() {
                    return Ok(());
                }
            }
        }

        // 2. Otherwise spawn standalone playit.exe --stdout
        let mut guard = self.child.lock().unwrap();
        if guard.is_some() {
            return Ok(());
        }

        let mut cmd = Command::new(&exe);
        cmd.current_dir(paths.playit_dir())
            .arg("--stdout")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start playit.exe: {}", e))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        *guard = Some(child);

        {
            let mut st = self.state.lock().unwrap();
            st.running = true;
            st.logs.push("Started standalone Playit.gg tunnel agent.".to_string());
        }

        if let Some(out) = stdout {
            let state_arc = Arc::clone(&self.state);
            thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().flatten() {
                    ingest_playit_line(&state_arc, &line);
                }
                if let Ok(mut st) = state_arc.lock() {
                    st.running = false;
                }
            });
        }

        if let Some(err) = stderr {
            let state_arc = Arc::clone(&self.state);
            thread::spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().flatten() {
                    ingest_playit_line(&state_arc, &line);
                }
            });
        }

        Ok(())
    }

    pub fn stop(&self, paths: &RustCraftPaths) -> Result<(), String> {
        let mut guard = self.child.lock().unwrap();
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        drop(guard);

        let exe = paths.playit_exe();
        if exe.exists() {
            if let Some(svc) = query_playit_service_status(&exe) {
                if svc.running {
                    let mut cmd = Command::new(&exe);
                    cmd.arg("stop").stdout(Stdio::piped()).stderr(Stdio::piped());
                    #[cfg(windows)]
                    cmd.creation_flags(CREATE_NO_WINDOW);
                    let _ = cmd.output();
                }
            }
        }

        let mut st = self.state.lock().unwrap();
        st.running = false;
        st.logs.push("Playit.gg tunnel stopped.".to_string());
        Ok(())
    }

    /// Generates a fresh Playit.gg claim URL via `playit.exe claim generate` + `claim url`.
    pub fn generate_claim_url(&self, paths: &RustCraftPaths) -> Result<String, String> {
        let exe = paths.playit_exe();
        if !exe.exists() {
            return Err("Install Playit.gg first.".to_string());
        }
        let mut gen_cmd = Command::new(&exe);
        gen_cmd.args(["claim", "generate"]).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        gen_cmd.creation_flags(CREATE_NO_WINDOW);
        let gen_out = gen_cmd.output().map_err(|e| e.to_string())?;
        let code = String::from_utf8_lossy(&gen_out.stdout).trim().to_string();
        if code.is_empty() {
            return Err("Could not generate claim code.".to_string());
        }

        let mut url_cmd = Command::new(&exe);
        url_cmd.args(["claim", "url", &code]).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        url_cmd.creation_flags(CREATE_NO_WINDOW);
        let url_out = url_cmd.output().map_err(|e| e.to_string())?;
        let url = String::from_utf8_lossy(&url_out.stdout).trim().to_string();
        if url.starts_with("http") {
            if let Ok(mut st) = self.state.lock() {
                st.claim_url = Some(url.clone());
                st.logs.push(format!("Generated claim URL: {}", url));
            }
            Ok(url)
        } else {
            Err("Could not construct claim URL.".to_string())
        }
    }
}

struct ServiceStatus {
    running: bool,
    secret_configured: bool,
    version: Option<String>,
    summary: String,
}

fn query_playit_service_status(exe: &std::path::Path) -> Option<ServiceStatus> {
    let mut cmd = Command::new(exe);
    cmd.arg("status").stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !text.contains("playit service status") && !text.contains("Phase:") {
        return None;
    }

    let mut running = false;
    let mut secret_configured = false;
    let mut version = None;
    let mut uptime_secs: Option<u64> = None;

    for line in text.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Phase:") {
            running = v.trim().eq_ignore_ascii_case("running");
        } else if let Some(v) = t.strip_prefix("Secret configured:") {
            secret_configured = v.trim().eq_ignore_ascii_case("true");
        } else if let Some(v) = t.strip_prefix("Version:") {
            version = Some(v.trim().to_string());
        } else if let Some(v) = t.strip_prefix("Uptime:") {
            uptime_secs = v.split_whitespace().next().and_then(|n| n.parse::<u64>().ok());
        }
    }

    let summary = if running {
        let up = uptime_secs
            .map(|s| format!(" • up {}m", (s / 60).max(1)))
            .unwrap_or_default();
        let ver = version.as_deref().map(|v| format!("v{}", v)).unwrap_or_default();
        let linked = if secret_configured { "Linked" } else { "Needs Claim" };
        format!("Playit {} • {}{}", ver, linked, up).trim().to_string()
    } else {
        "Playit service stopped".to_string()
    };

    Some(ServiceStatus {
        running,
        secret_configured,
        version,
        summary,
    })
}

fn ingest_playit_line(state_arc: &Arc<Mutex<PlayitState>>, line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut st) = state_arc.lock() {
        if st.logs.len() > 80 {
            st.logs.remove(0);
        }
        st.logs.push(trimmed.to_string());

        for token in trimmed.split_whitespace() {
            let clean = token.trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c == ')' || c == '(');
            if clean.starts_with("https://playit.gg/claim/") {
                st.claim_url = Some(clean.to_string());
            } else if clean.contains(".gl.joinmc.link")
                || clean.contains(".gl.at.ply.gg")
                || clean.contains(".playit.gg:")
            {
                st.tunnel_address = Some(clean.to_string());
            }
        }
    }
}
