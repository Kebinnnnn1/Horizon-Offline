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
                running: false,
                claim_url: None,
                tunnel_address: None,
                logs: Vec::new(),
            })),
        }
    }

    pub fn snapshot(&self, paths: &RustCraftPaths) -> PlayitState {
        let mut st = self.state.lock().unwrap().clone();
        st.installed = paths.playit_exe().exists();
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
            st.logs.push("Starting Playit.gg tunnel agent...".to_string());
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

    pub fn stop(&self) -> Result<(), String> {
        let mut guard = self.child.lock().unwrap();
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let mut st = self.state.lock().unwrap();
        st.running = false;
        st.logs.push("Playit.gg tunnel stopped.".to_string());
        Ok(())
    }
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

        // Extract claim URL like https://playit.gg/claim/xxxxxxxx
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
