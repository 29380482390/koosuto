#[cfg(feature = "desktop-sidecar")]
pub mod bootstrap;
#[cfg(feature = "desktop-sidecar")]
pub mod config;
mod connection;

use crate::db::{AppSettings, Database};
use crate::events::{CoreEvent, EventBus};
use crate::paths::AppPaths;
#[cfg(feature = "desktop-sidecar")]
use anyhow::Context;
use anyhow::{bail, Result};
pub(crate) use connection::Connection;
use serde::Serialize;
#[cfg(feature = "desktop-sidecar")]
use std::collections::VecDeque;
#[cfg(feature = "desktop-sidecar")]
use std::process::Stdio;
use std::sync::Arc;
#[cfg(feature = "desktop-sidecar")]
use tokio::io::{AsyncBufReadExt, BufReader};
#[cfg(feature = "desktop-sidecar")]
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(feature = "desktop-sidecar")]
const MAX_LOG_LINES: usize = 250;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub state: String, // "stopped" | "bootstrapping" | "starting" | "running" | "remote" | "error"
    pub mode: String,  // "sidecar" | "remote"
    pub graphql_url: String,
    pub server_version: Option<String>,
    pub last_error: Option<String>,
    #[cfg(feature = "desktop-sidecar")]
    pub assets: bootstrap::EngineAssetsStatus,
}

struct EngineInner {
    #[cfg(feature = "desktop-sidecar")]
    child: Option<Child>,
    state: String,
    mode: String,
    connection: Arc<Connection>,
    server_version: Option<String>,
    last_error: Option<String>,
    #[cfg(feature = "desktop-sidecar")]
    logs: VecDeque<String>,
}

impl EngineInner {
    fn running(&self) -> bool {
        #[cfg(feature = "desktop-sidecar")]
        {
            self.child.is_some()
        }
        #[cfg(not(feature = "desktop-sidecar"))]
        {
            false
        }
    }
}

#[derive(Clone)]
pub struct EngineManager {
    paths: AppPaths,
    inner: Arc<Mutex<EngineInner>>,
    pub(crate) library_sync: Arc<Mutex<()>>,
}

impl EngineManager {
    pub fn new(paths: AppPaths, settings: &AppSettings) -> Self {
        let mut connection = Connection::new(settings);
        connection.restore(&paths.root);
        let initial_state = if settings.engine_mode == "remote" && !connection.requires_login() {
            "remote".to_string()
        } else {
            "stopped".to_string()
        };

        Self {
            paths,
            library_sync: Arc::default(),
            inner: Arc::new(Mutex::new(EngineInner {
                #[cfg(feature = "desktop-sidecar")]
                child: None,
                state: initial_state,
                mode: settings.engine_mode.clone(),
                connection: Arc::new(connection),
                server_version: None,
                last_error: None,
                #[cfg(feature = "desktop-sidecar")]
                logs: VecDeque::with_capacity(MAX_LOG_LINES),
            })),
        }
    }

    pub async fn status(&self) -> EngineStatus {
        let (state, mode, graphql_url, server_version, last_error) = {
            let inner = self.inner.lock().await;
            #[cfg(feature = "desktop-sidecar")]
            let mut inner = inner;
            // Reap exited child if it terminated unexpectedly
            #[cfg(feature = "desktop-sidecar")]
            if let Some(child) = inner.child.as_mut() {
                if let Ok(Some(exit)) = child.try_wait() {
                    inner.child = None;
                    inner.state = "error".to_string();
                    inner.last_error = Some(format!("Suwayomi exited unexpectedly ({exit})"));
                }
            }
            (
                inner.state.clone(),
                inner.mode.clone(),
                inner.connection.url.clone(),
                inner.server_version.clone(),
                inner.last_error.clone(),
            )
        };

        EngineStatus {
            state,
            mode,
            graphql_url,
            server_version,
            last_error,
            #[cfg(feature = "desktop-sidecar")]
            assets: bootstrap::inspect_assets(&self.paths),
        }
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn logs(&self) -> Vec<String> {
        self.inner.lock().await.logs.iter().cloned().collect()
    }

    pub(crate) async fn connection(&self) -> Arc<Connection> {
        self.inner.lock().await.connection.clone()
    }

    pub async fn login(
        &self,
        db: &Database,
        url: &str,
        username: &str,
        password: &str,
        remember: bool,
    ) -> Result<AppSettings> {
        if url.trim().is_empty() {
            bail!("Enter your Suwayomi server URL.");
        }
        let configure = |mut settings: AppSettings| {
            settings.engine_mode = "remote".into();
            settings.remote_suwayomi_url = url.trim().into();
            settings.remote_suwayomi_auth_mode = "ui_login".into();
            settings.remote_suwayomi_username = username.trim().into();
            settings.remote_suwayomi_password.clear();
            settings
        };
        // Verify a candidate before replacing the working connection or saving anything.
        let original = self.connection().await;
        let mut connection = Connection::new(&configure(AppSettings::default()));
        connection.login(password).await?;
        let version = connection.about().await?;
        let mut inner = self.inner.lock().await;
        if inner.mode != "remote" || !Arc::ptr_eq(&original, &inner.connection) {
            bail!("Remote server settings changed. Please sign in again.");
        }
        let settings = configure(db.get_settings()?);
        connection.save(&self.paths.root, remember)?;
        db.save_settings(&settings)?;
        inner.connection = Arc::new(connection);
        inner.server_version = Some(version);
        inner.last_error = None;
        inner.state = "remote".into();
        Ok(settings)
    }

    pub async fn logout(&self, settings: &AppSettings) -> Result<()> {
        let mut inner = self.inner.lock().await;
        connection::forget_session(&self.paths.root)?;
        if settings.engine_mode == "remote" && settings.remote_suwayomi_auth_mode == "ui_login" {
            inner.connection = Arc::new(Connection::new(settings));
            inner.state = "stopped".into();
            inner.server_version = None;
            inner.last_error = None;
        }
        Ok(())
    }

    /// Return whether the active server or credentials changed.
    pub async fn sync_settings(&self, settings: &AppSettings) -> Result<bool> {
        let mut inner = self.inner.lock().await;
        let changed = inner.mode != settings.engine_mode || !inner.connection.matches(settings);
        if !changed {
            return Ok(false);
        }
        connection::forget_session(&self.paths.root)?;
        inner.mode = settings.engine_mode.clone();
        inner.connection = Arc::new(Connection::new(settings));
        inner.server_version = None;
        inner.last_error = None;
        if inner.connection.requires_login() {
            inner.state = "stopped".into();
        } else if settings.engine_mode == "remote" {
            inner.state = "remote".to_string();
        } else {
            inner.state = if inner.running() {
                "running"
            } else {
                "stopped"
            }
            .into();
        }
        Ok(true)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn bootstrap(&self, events: &EventBus) -> Result<EngineStatus> {
        {
            let mut inner = self.inner.lock().await;
            inner.state = "bootstrapping".to_string();
            inner.last_error = None;
        }
        self.emit_status(events).await;

        match bootstrap::bootstrap_all(&self.paths, events).await {
            Ok(_) => {
                let mut inner = self.inner.lock().await;
                inner.state = "stopped".to_string();
            }
            Err(err) => {
                let mut inner = self.inner.lock().await;
                inner.state = "error".to_string();
                inner.last_error = Some(err.to_string());
                drop(inner);
                self.emit_status(events).await;
                return Err(err);
            }
        }

        let st = self.status().await;
        self.emit_status(events).await;
        Ok(st)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn start(&self, settings: &AppSettings, events: &EventBus) -> Result<EngineStatus> {
        self.sync_settings(settings).await?;

        if settings.engine_mode == "remote" {
            return self.health_check(events).await;
        }

        let assets = bootstrap::inspect_assets(&self.paths);
        if !assets.jre_installed || !assets.suwayomi_installed {
            bail!("Portable JRE or Suwayomi-Server JAR is not installed yet. Run Bootstrap first.");
        }

        {
            let inner = self.inner.lock().await;
            if inner.child.is_some() && inner.state == "running" {
                drop(inner);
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
        self.emit_status(events).await;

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
        let connection = self.connection().await;
        for _ in 0..120 {
            {
                let mut inner = self.inner.lock().await;
                if let Some(child) = inner.child.as_mut() {
                    if let Ok(Some(exit)) = child.try_wait() {
                        inner.child = None;
                        inner.state = "error".to_string();
                        inner.last_error = Some(format!("Suwayomi exited during startup ({exit})"));
                        drop(inner);
                        self.emit_status(events).await;
                        bail!("Suwayomi-Server exited during startup ({exit})");
                    }
                }
            }

            if let Ok(version) = connection.about().await {
                let mut inner = self.inner.lock().await;
                inner.state = "running".to_string();
                inner.server_version = Some(version);
                inner.last_error = None;
                push_log(
                    &mut inner.logs,
                    "[koosuto] Suwayomi-Server is healthy and ready.".to_string(),
                );
                drop(inner);
                self.emit_status(events).await;
                return Ok(self.status().await);
            }

            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }

        let mut inner = self.inner.lock().await;
        inner.state = "error".to_string();
        inner.last_error = Some("Timed out waiting for Suwayomi GraphQL endpoint".to_string());
        drop(inner);
        self.emit_status(events).await;
        bail!("Timed out waiting for Suwayomi-Server to become healthy")
    }

    pub async fn health_check(&self, events: &EventBus) -> Result<EngineStatus> {
        let connection = self.connection().await;
        let result = connection.about().await;
        let mut inner = self.inner.lock().await;
        if !Arc::ptr_eq(&connection, &inner.connection) {
            drop(inner);
            return Ok(self.status().await);
        }
        match result {
            Ok(version) => {
                inner.server_version = Some(version);
                inner.last_error = None;
                inner.state = if inner.mode == "remote" {
                    "remote".to_string()
                } else {
                    "running".to_string()
                };
            }
            Err(err) => {
                inner.server_version = None;
                inner.last_error = Some(err.to_string());
                if inner.mode == "remote" || !inner.running() {
                    inner.state = if inner.mode == "remote" {
                        "error".to_string()
                    } else {
                        "stopped".to_string()
                    };
                }
            }
        }
        drop(inner);
        let st = self.status().await;
        self.emit_status(events).await;
        Ok(st)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn stop(&self, events: Option<&EventBus>) -> Result<EngineStatus> {
        {
            let mut inner = self.inner.lock().await;
            if let Some(mut child) = inner.child.take() {
                push_log(
                    &mut inner.logs,
                    "[koosuto] Stopping Suwayomi-Server...".to_string(),
                );
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            inner.state = if inner.mode == "remote" {
                "remote".to_string()
            } else {
                "stopped".to_string()
            };
        }
        if let Some(app) = events {
            self.emit_status(app).await;
        }
        Ok(self.status().await)
    }

    async fn emit_status(&self, events: &EventBus) {
        let st = self.status().await;
        let _ = events.send(CoreEvent::EngineStatus(st));
    }
}

pub(crate) fn resolve_graphql_url(settings: &AppSettings) -> String {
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
            Some(format!(
                "Basic {}",
                encode_base64(format!("{user}:{pass}").as_bytes())
            ))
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

#[cfg(feature = "desktop-sidecar")]
fn push_log(logs: &mut VecDeque<String>, line: String) {
    if logs.len() >= MAX_LOG_LINES {
        logs.pop_front();
    }
    logs.push_back(line);
}
