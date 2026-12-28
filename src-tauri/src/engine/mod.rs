pub mod bootstrap;
pub mod config;

use crate::db::AppSettings;
use crate::paths::AppPaths;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::Arc;
use tauri::Emitter;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

const MAX_LOG_LINES: usize = 250;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub state: String, // "stopped" | "bootstrapping" | "starting" | "running" | "remote" | "error"
    pub mode: String,  // "sidecar" | "remote"
    pub graphql_url: String,
    pub server_version: Option<String>,
    pub last_error: Option<String>,
    pub assets: bootstrap::EngineAssetsStatus,
}

struct EngineInner {
    child: Option<Child>,
    state: String,
    mode: String,
    graphql_url: String,
    auth_header: Option<String>,
    server_version: Option<String>,
    last_error: Option<String>,
    logs: VecDeque<String>,
}

#[derive(Clone)]
pub struct EngineManager {
    paths: AppPaths,
    inner: Arc<Mutex<EngineInner>>,
    http: reqwest::Client,
}

impl EngineManager {
    pub fn new(paths: AppPaths, settings: &AppSettings) -> Self {
        let graphql_url = resolve_graphql_url(settings);
        let auth_header = resolve_auth_header(settings);
        let initial_state = if settings.engine_mode == "remote" {
            "remote".to_string()
        } else {
            "stopped".to_string()
        };

        Self {
            paths,
            inner: Arc::new(Mutex::new(EngineInner {
                child: None,
                state: initial_state,
                mode: settings.engine_mode.clone(),
                graphql_url,
                auth_header,
                server_version: None,
                last_error: None,
                logs: VecDeque::with_capacity(MAX_LOG_LINES),
            })),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .build()
                .expect("Failed to build HTTP client"),
        }
    }

    pub async fn status(&self) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        // Reap exited child if it terminated unexpectedly
        if let Some(child) = inner.child.as_mut() {
            if let Ok(Some(exit)) = child.try_wait() {
                inner.child = None;
                inner.state = "error".to_string();
                inner.last_error = Some(format!("Suwayomi exited unexpectedly ({exit})"));
            }
        }

        EngineStatus {
            state: inner.state.clone(),
            mode: inner.mode.clone(),
            graphql_url: inner.graphql_url.clone(),
            server_version: inner.server_version.clone(),
            last_error: inner.last_error.clone(),
            assets: bootstrap::inspect_assets(&self.paths),
        }
    }

    pub async fn logs(&self) -> Vec<String> {
        self.inner.lock().await.logs.iter().cloned().collect()
    }

    pub async fn graphql_url(&self) -> String {
        self.inner.lock().await.graphql_url.clone()
    }

    pub async fn auth_header(&self) -> Option<String> {
        self.inner.lock().await.auth_header.clone()
    }

    pub async fn sync_settings(&self, settings: &AppSettings) {
        let mut inner = self.inner.lock().await;
        inner.mode = settings.engine_mode.clone();
        inner.graphql_url = resolve_graphql_url(settings);
        inner.auth_header = resolve_auth_header(settings);
        if settings.engine_mode == "remote" && inner.child.is_none() {
            inner.state = "remote".to_string();
        } else if settings.engine_mode == "sidecar" && inner.state == "remote" {
            inner.state = "stopped".to_string();
        }
    }

    pub async fn bootstrap(&self, app_handle: &tauri::AppHandle) -> Result<EngineStatus> {
        {
            let mut inner = self.inner.lock().await;
            inner.state = "bootstrapping".to_string();
            inner.last_error = None;
        }
        self.emit_status(app_handle).await;

        match bootstrap::bootstrap_all(&self.paths, app_handle).await {
            Ok(_) => {
                let mut inner = self.inner.lock().await;
                inner.state = "stopped".to_string();
            }
            Err(err) => {
                let mut inner = self.inner.lock().await;
                inner.state = "error".to_string();
                inner.last_error = Some(err.to_string());
                self.emit_status(app_handle).await;
                return Err(err);
            }
        }

        let st = self.status().await;
        self.emit_status(app_handle).await;
        Ok(st)
    }

    pub async fn start(
        &self,
        settings: &AppSettings,
        app_handle: &tauri::AppHandle,
    ) -> Result<EngineStatus> {
        self.sync_settings(settings).await;

        if settings.engine_mode == "remote" {
            return self.health_check(app_handle).await;
        }

        let assets = bootstrap::inspect_assets(&self.paths);
        if !assets.jre_installed || !assets.suwayomi_installed {
            bail!("Portable JRE or Suwayomi-Server JAR is not installed yet. Run Bootstrap first.");
        }

        {
            let inner = self.inner.lock().await;
            if inner.child.is_some() && inner.state == "running" {
                return Ok(self.status().await);
            }
        }

        config::ensure_server_conf(
            &self.paths.suwayomi_conf,
            settings,
            &self.paths.downloads_dir,
        )?;

        let java_bin = self.paths.java_binary();
        let jar_path = self.paths.suwayomi_jar();
        let root_dir_arg = format!(
            "-Dsuwayomi.tachidesk.config.server.rootDir={}",
            self.paths.suwayomi_data_dir.display()
        );

        let mut cmd = Command::new(&java_bin);
        cmd.arg("-Xmx768m")
            .arg(&root_dir_arg)
            .arg("-jar")
            .arg(&jar_path)
            .current_dir(&self.paths.suwayomi_data_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(target_os = "windows")]
        {
            // CREATE_NO_WINDOW prevents flashing a console window on Windows
            cmd.creation_flags(0x08000000);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn portable JVM: {}", java_bin.display()))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        {
            let mut inner = self.inner.lock().await;
            inner.child = Some(child);
            inner.state = "starting".to_string();
            inner.last_error = None;
            inner.logs.clear();
            push_log(
                &mut inner.logs,
                format!(
                    "[koosuto] Starting Suwayomi-Server on port {} (downloadAsCbz=true)...",
                    settings.engine_port
                ),
            );
        }
        self.emit_status(app_handle).await;

        if let Some(out) = stdout {
            let inner_ref = self.inner.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let mut guard = inner_ref.lock().await;
                    push_log(&mut guard.logs, line);
                }
            });
        }
        if let Some(err) = stderr {
            let inner_ref = self.inner.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let mut guard = inner_ref.lock().await;
                    push_log(&mut guard.logs, format!("[stderr] {line}"));
                }
            });
        }

        // Poll GraphQL health endpoint until Suwayomi is accepting requests (up to 60s)
        let url = self.graphql_url().await;
        for _ in 0..120 {
            {
                let mut inner = self.inner.lock().await;
                if let Some(child) = inner.child.as_mut() {
                    if let Ok(Some(exit)) = child.try_wait() {
                        inner.child = None;
                        inner.state = "error".to_string();
                        inner.last_error =
                            Some(format!("Suwayomi exited during startup ({exit})"));
                        drop(inner);
                        self.emit_status(app_handle).await;
                        bail!("Suwayomi-Server exited during startup ({exit})");
                    }
                }
            }

            if let Ok(version) = self.query_about_server(&url).await {
                let mut inner = self.inner.lock().await;
                inner.state = "running".to_string();
                inner.server_version = Some(version);
                inner.last_error = None;
                push_log(&mut inner.logs, "[koosuto] Suwayomi-Server is healthy and ready.".to_string());
                drop(inner);
                self.emit_status(app_handle).await;
                return Ok(self.status().await);
            }

            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }

        let mut inner = self.inner.lock().await;
        inner.state = "error".to_string();
        inner.last_error = Some("Timed out waiting for Suwayomi GraphQL endpoint".to_string());
        drop(inner);
        self.emit_status(app_handle).await;
        bail!("Timed out waiting for Suwayomi-Server to become healthy")
    }

    pub async fn health_check(&self, app_handle: &tauri::AppHandle) -> Result<EngineStatus> {
        let url = self.graphql_url().await;
        match self.query_about_server(&url).await {
            Ok(version) => {
                let mut inner = self.inner.lock().await;
                inner.server_version = Some(version);
                inner.last_error = None;
                inner.state = if inner.mode == "remote" {
                    "remote".to_string()
                } else {
                    "running".to_string()
                };
            }
            Err(err) => {
                let mut inner = self.inner.lock().await;
                inner.last_error = Some(err.to_string());
                if inner.child.is_none() {
                    inner.state = if inner.mode == "remote" {
                        "error".to_string()
                    } else {
                        "stopped".to_string()
                    };
                }
            }
        }
        let st = self.status().await;
        self.emit_status(app_handle).await;
        Ok(st)
    }

    pub async fn stop(&self, app_handle: Option<&tauri::AppHandle>) -> Result<EngineStatus> {
        {
            let mut inner = self.inner.lock().await;
            if let Some(mut child) = inner.child.take() {
                push_log(&mut inner.logs, "[koosuto] Stopping Suwayomi-Server...".to_string());
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            inner.state = if inner.mode == "remote" {
                "remote".to_string()
            } else {
                "stopped".to_string()
            };
        }
        if let Some(app) = app_handle {
            self.emit_status(app).await;
        }
        Ok(self.status().await)
    }

    async fn query_about_server(&self, url: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct GqlResp {
            data: Option<AboutData>,
        }
        #[derive(Deserialize)]
        struct AboutData {
            #[serde(rename = "aboutServer")]
            about_server: AboutServer,
        }
        #[derive(Deserialize)]
        struct AboutServer {
            name: String,
            version: String,
        }

        let mut req = self.http.post(url).json(&serde_json::json!({
            "query": "{ aboutServer { name version } }"
        }));
        if let Some(auth) = self.auth_header().await {
            req = req.header("Authorization", auth);
        }
        let resp = req.send().await?.error_for_status()?;

        let parsed: GqlResp = resp.json().await?;
        if let Some(data) = parsed.data {
            Ok(format!("{} {}", data.about_server.name, data.about_server.version))
        } else {
            bail!("Unexpected GraphQL response from Suwayomi")
        }
    }

    async fn emit_status(&self, app_handle: &tauri::AppHandle) {
        let st = self.status().await;
        let _ = app_handle.emit("engine://status", st);
    }
}

fn resolve_graphql_url(settings: &AppSettings) -> String {
    if settings.engine_mode == "remote" && !settings.remote_suwayomi_url.trim().is_empty() {
        let base = settings.remote_suwayomi_url.trim().trim_end_matches('/');
        if base.ends_with("/api/graphql") {
            base.to_string()
        } else {
            format!("{base}/api/graphql")
        }
    } else {
        format!("http://127.0.0.1:{}/api/graphql", settings.engine_port)
    }
}

fn resolve_auth_header(settings: &AppSettings) -> Option<String> {
    if settings.engine_mode != "remote" {
        return None;
    }
    match settings.remote_suwayomi_auth_mode.as_str() {
        "basic" => {
            let user = settings.remote_suwayomi_username.trim();
            let pass = settings.remote_suwayomi_password.as_str();
            if user.is_empty() && pass.is_empty() {
                return None;
            }
            Some(format!("Basic {}", encode_base64(format!("{user}:{pass}").as_bytes())))
        }
        "bearer" => {
            let tok = settings.remote_suwayomi_password.trim();
            if tok.is_empty() {
                return None;
            }
            Some(format!("Bearer {tok}"))
        }
        _ => None,
    }
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn push_log(logs: &mut VecDeque<String>, line: String) {
    if logs.len() >= MAX_LOG_LINES {
        logs.pop_front();
    }
    logs.push_back(line);
}
