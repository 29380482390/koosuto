use super::{normalize_base_url, FlareSolverrClient, FlareSolverrConfig};
use crate::db::AppSettings;
use crate::paths::AppPaths;
use serde::Serialize;
use std::collections::VecDeque;
use std::net::TcpListener;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use url::{Host, Url};

const MAX_LOG_LINES: usize = 200;
const READY_TIMEOUT: Duration = Duration::from_secs(45);
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const DEFAULT_LOCAL_PORT: u16 = 8191;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlareSolverrRuntimeStatus {
    /// "disabled" | "stopped" | "starting" | "running" | "missing" | "error"
    pub state: String,
    /// Effective URL Koosuto uses (bundled fallback port when applicable).
    pub url: String,
    /// URL configured in Settings.
    pub configured_url: String,
    /// True when Koosuto spawned and manages the bundled FlareSolverr process.
    pub managed: bool,
    pub bundled_available: bool,
    pub binary_path: String,
    pub version: Option<String>,
    pub last_error: Option<String>,
}

impl FlareSolverrRuntimeStatus {
    /// Clone settings with `flaresolverr_url` pointed at the effective runtime URL
    /// (for example a bundled fallback port) when the sidecar is running.
    pub fn effective_settings(&self, settings: &AppSettings) -> AppSettings {
        let mut next = settings.clone();
        if self.state == "running" || self.state == "starting" {
            next.flaresolverr_url = self.url.clone();
        }
        next
    }
}

#[cfg(target_os = "windows")]
struct WinJob(windows::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
unsafe impl Send for WinJob {}

#[cfg(target_os = "windows")]
impl WinJob {
    fn attach_pid(pid: u32) -> Option<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_err()
            {
                let _ = CloseHandle(job);
                return None;
            }
            let proc = match OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) {
                Ok(h) => h,
                Err(_) => {
                    let _ = CloseHandle(job);
                    return None;
                }
            };
            let assigned = AssignProcessToJobObject(job, proc).is_ok();
            let _ = CloseHandle(proc);
            if !assigned {
                let _ = CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }

    fn terminate(&self) {
        unsafe {
            let _ = windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1);
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for WinJob {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

struct SidecarInner {
    child: Option<Child>,
    #[cfg(target_os = "windows")]
    job: Option<WinJob>,
    managed_url: Option<String>,
    requested_url: Option<String>,
    active_url: Option<String>,
    state: String,
    version: Option<String>,
    last_error: Option<String>,
    logs: VecDeque<String>,
}

#[derive(serde::Deserialize)]
struct IndexReply {
    #[serde(default)]
    version: Option<String>,
}

struct ProbeInfo {
    version: Option<String>,
}

/// Manages the lifecycle of a bundled FlareSolverr sidecar. When enabled and pointed at a
/// local URL, Koosuto reuses any FlareSolverr already listening there; otherwise it starts
/// the bundled executable on that port (or a free fallback port) and mirrors the effective
/// URL into the shared `FlareSolverrClient` used for page-image bypass.
#[derive(Clone)]
pub struct FlareSolverrManager {
    paths: AppPaths,
    client: FlareSolverrClient,
    http: reqwest::Client,
    inner: Arc<Mutex<SidecarInner>>,
    start_lock: Arc<Mutex<()>>,
}

impl FlareSolverrManager {
    pub fn new(paths: AppPaths, client: FlareSolverrClient) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(1200))
            .timeout(Duration::from_millis(2500))
            .user_agent("Koosuto/0.1.0")
            .build()
            .expect("Failed to create FlareSolverr manager HTTP client");

        Self {
            paths,
            client,
            http,
            inner: Arc::new(Mutex::new(SidecarInner {
                child: None,
                #[cfg(target_os = "windows")]
                job: None,
                managed_url: None,
                requested_url: None,
                active_url: None,
                state: "stopped".to_string(),
                version: None,
                last_error: None,
                logs: VecDeque::with_capacity(MAX_LOG_LINES),
            })),
            start_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn client(&self) -> FlareSolverrClient {
        self.client.clone()
    }

    /// Inspect the current runtime state without performing network calls or spawning anything.
    pub async fn cached_status(&self, settings: &AppSettings) -> FlareSolverrRuntimeStatus {
        let mut inner = self.inner.lock().await;
        let exit = match inner.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status),
                _ => None,
            },
            None => None,
        };
        if let Some(exit) = exit {
            let recent = recent_logs(&inner.logs);
            inner.child = None;
            inner.managed_url = None;
            inner.requested_url = None;
            inner.active_url = None;
            inner.state = "error".to_string();
            inner.last_error = Some(format!(
                "Bundled FlareSolverr exited unexpectedly ({exit}){}",
                format_recent(&recent)
            ));
        }
        self.build_status(&inner, settings)
    }

    /// Ensure FlareSolverr is available for the current settings, starting the bundled copy
    /// when needed. Safe to call repeatedly; concurrent callers are serialized.
    pub async fn ensure_started(&self, settings: &AppSettings) -> FlareSolverrRuntimeStatus {
        let _start_guard = self.start_lock.lock().await;
        let configured_url = normalize_base_url(&settings.flaresolverr_url);
        let timeout_secs = settings.flaresolverr_timeout_secs.clamp(5, 300) as u64;

        if !settings.flaresolverr_enabled {
            self.stop_child().await;
            self.client
                .update_config(FlareSolverrConfig {
                    enabled: false,
                    url: configured_url,
                    timeout_secs,
                })
                .await;
            let mut inner = self.inner.lock().await;
            inner.state = "disabled".to_string();
            inner.last_error = None;
            inner.version = None;
            inner.active_url = None;
            return self.build_status(&inner, settings);
        }

        // Reap a child that exited since the previous check.
        {
            let mut inner = self.inner.lock().await;
            let exit = match inner.child.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => Some(status),
                    _ => None,
                },
                None => None,
            };
            if let Some(exit) = exit {
                let recent = recent_logs(&inner.logs);
                inner.child = None;
                inner.managed_url = None;
                inner.requested_url = None;
                inner.active_url = None;
                inner.state = "error".to_string();
                inner.last_error = Some(format!(
                    "Bundled FlareSolverr exited unexpectedly ({exit}){}",
                    format_recent(&recent)
                ));
            }
        }

        // 1. Reuse a healthy bundled process previously started for the same configured URL.
        let managed_snapshot: Option<(String, String)> = {
            let inner = self.inner.lock().await;
            if inner.child.is_some() {
                match (inner.managed_url.clone(), inner.requested_url.clone()) {
                    (Some(url), Some(requested)) => Some((url, requested)),
                    _ => None,
                }
            } else {
                None
            }
        };
        if let Some((managed_url, requested_url)) = managed_snapshot {
            if requested_url == configured_url {
                if let Some(info) = self.probe(&managed_url).await {
                    let mut inner = self.inner.lock().await;
                    inner.state = "running".to_string();
                    inner.version = info.version;
                    inner.last_error = None;
                    inner.active_url = Some(managed_url.clone());
                    let status = self.build_status(&inner, settings);
                    drop(inner);
                    self.client
                        .update_config(FlareSolverrConfig {
                            enabled: true,
                            url: managed_url,
                            timeout_secs,
                        })
                        .await;
                    return status;
                }
                // Managed process is unresponsive: stop it and start fresh below.
                self.stop_child().await;
            } else {
                // Settings URL changed: stop the old managed instance and evaluate the new URL.
                self.stop_child().await;
            }
        }

        // 2. Prefer an already-running service at the configured URL (Docker, remote host, etc.).
        if let Some(info) = self.probe(&configured_url).await {
            self.client
                .update_config(FlareSolverrConfig {
                    enabled: true,
                    url: configured_url.clone(),
                    timeout_secs,
                })
                .await;
            let mut inner = self.inner.lock().await;
            inner.state = "running".to_string();
            inner.version = info.version;
            inner.last_error = None;
            inner.active_url = Some(configured_url.clone());
            inner.requested_url = None;
            inner.managed_url = None;
            return self.build_status(&inner, settings);
        }

        // 3. Not reachable: start the bundled copy only for local URLs.
        let parsed = Url::parse(&configured_url).ok();
        let is_local = parsed.as_ref().map(is_loopback_url).unwrap_or(false);
        let binary = self.paths.flaresolverr_binary();
        let bundled_available = is_executable_file(&binary);

        if !is_local || !bundled_available {
            let err = if !is_local {
                format!(
                    "FlareSolverr is not reachable at {configured_url}. Start it, or point the URL at a local FlareSolverr server."
                )
            } else if !binary.is_file() {
                if crate::engine::bootstrap::flaresolverr_supported() {
                    "Bundled FlareSolverr is not installed yet. Click Bootstrap in Engine & Storage (or rerun Setup) to download it.".to_string()
                } else {
                    "Bundled FlareSolverr is not available for this platform. Install FlareSolverr and set its URL in Settings.".to_string()
                }
            } else {
                format!(
                    "Bundled FlareSolverr at {} is not executable. Re-run Bootstrap to repair it.",
                    binary.display()
                )
            };
            self.client
                .update_config(FlareSolverrConfig {
                    enabled: true,
                    url: configured_url.clone(),
                    timeout_secs,
                })
                .await;
            let mut inner = self.inner.lock().await;
            inner.state = if is_local && !binary.is_file() {
                "missing".to_string()
            } else {
                "error".to_string()
            };
            inner.active_url = None;
            inner.version = None;
            inner.last_error = Some(err);
            return self.build_status(&inner, settings);
        }

        // Make sure no stale managed instance remains before spawning a fresh one.
        self.stop_child().await;

        let preferred_port = parsed
            .as_ref()
            .and_then(|u| u.port())
            .unwrap_or(DEFAULT_LOCAL_PORT);
        let port = choose_local_port(preferred_port);
        let effective_url = format!("http://127.0.0.1:{port}");

        let mut cmd = match self.build_command(&binary, port) {
            Ok(cmd) => cmd,
            Err(err) => {
                return self.fail_start(settings, format!("Failed to prepare bundled FlareSolverr: {err}")).await;
            }
        };

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                return self
                    .fail_start(
                        settings,
                        format!(
                            "Failed to start bundled FlareSolverr at {}: {err}",
                            binary.display()
                        ),
                    )
                    .await;
            }
        };

        #[cfg(target_os = "windows")]
        let job = child.id().and_then(WinJob::attach_pid);

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        {
            let mut inner = self.inner.lock().await;
            inner.child = Some(child);
            #[cfg(target_os = "windows")]
            {
                inner.job = job;
            }
            inner.managed_url = Some(effective_url.clone());
            inner.requested_url = Some(configured_url.clone());
            inner.active_url = Some(effective_url.clone());
            inner.state = "starting".to_string();
            inner.version = None;
            inner.last_error = None;
            inner.logs.clear();
            push_log(
                &mut inner.logs,
                format!("[koosuto] Started bundled FlareSolverr on {effective_url}"),
            );
        }

        if let Some(out) = stdout {
            let inner_ref = self.inner.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    push_log(&mut inner_ref.lock().await.logs, line);
                }
            });
        }
        if let Some(err) = stderr {
            let inner_ref = self.inner.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    push_log(&mut inner_ref.lock().await.logs, format!("[stderr] {line}"));
                }
            });
        }

        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            {
                let mut inner = self.inner.lock().await;
                let exit = match inner.child.as_mut() {
                    Some(child) => match child.try_wait() {
                        Ok(Some(status)) => Some(status),
                        _ => None,
                    },
                    None => None,
                };
                if let Some(exit) = exit {
                    let recent = recent_logs(&inner.logs);
                    inner.child = None;
                    inner.managed_url = None;
                    inner.requested_url = None;
                    inner.active_url = None;
                    inner.state = "error".to_string();
                    inner.last_error = Some(format!(
                        "Bundled FlareSolverr exited during startup ({exit}){}",
                        format_recent(&recent)
                    ));
                    drop(inner);
                    self.client
                        .update_config(FlareSolverrConfig {
                            enabled: true,
                            url: configured_url,
                            timeout_secs,
                        })
                        .await;
                    let inner = self.inner.lock().await;
                    return self.build_status(&inner, settings);
                }
            }

            if let Some(info) = self.probe(&effective_url).await {
                let mut inner = self.inner.lock().await;
                inner.state = "running".to_string();
                inner.version = info.version;
                inner.last_error = None;
                inner.active_url = Some(effective_url.clone());
                let status = self.build_status(&inner, settings);
                drop(inner);
                self.client
                    .update_config(FlareSolverrConfig {
                        enabled: true,
                        url: effective_url,
                        timeout_secs,
                    })
                    .await;
                return status;
            }

            if Instant::now() >= deadline {
                let recent = {
                    let inner = self.inner.lock().await;
                    recent_logs(&inner.logs)
                };
                self.stop_child().await;
                let mut inner = self.inner.lock().await;
                inner.state = "error".to_string();
                inner.active_url = None;
                inner.version = None;
                inner.last_error = Some(format!(
                    "Timed out waiting for bundled FlareSolverr to start{}",
                    format_recent(&recent)
                ));
                let status = self.build_status(&inner, settings);
                drop(inner);
                self.client
                    .update_config(FlareSolverrConfig {
                        enabled: true,
                        url: configured_url,
                        timeout_secs,
                    })
                    .await;
                return status;
            }

            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn fail_start(&self, settings: &AppSettings, message: String) -> FlareSolverrRuntimeStatus {
        self.client
            .update_config(FlareSolverrConfig {
                enabled: true,
                url: normalize_base_url(&settings.flaresolverr_url),
                timeout_secs: settings.flaresolverr_timeout_secs.clamp(5, 300) as u64,
            })
            .await;
        let mut inner = self.inner.lock().await;
        inner.state = "error".to_string();
        inner.active_url = None;
        inner.version = None;
        inner.last_error = Some(message);
        self.build_status(&inner, settings)
    }

    /// Stop the bundled process (if any) and clear runtime status. External servers are untouched.
    pub async fn stop(&self) {
        let _start_guard = self.start_lock.lock().await;
        self.stop_child().await;
        let mut inner = self.inner.lock().await;
        inner.state = "stopped".to_string();
        inner.active_url = None;
        inner.version = None;
        inner.last_error = None;
    }

    async fn stop_child(&self) {
        #[cfg(target_os = "windows")]
        let job = {
            let mut inner = self.inner.lock().await;
            inner.job.take()
        };

        let child = {
            let mut inner = self.inner.lock().await;
            inner.managed_url = None;
            inner.requested_url = None;
            inner.active_url = None;
            inner.child.take()
        };
        let Some(mut child) = child else {
            #[cfg(target_os = "windows")]
            if let Some(job) = job {
                job.terminate();
            }
            return;
        };
        #[cfg(unix)]
        let pid = child.id();

        #[cfg(unix)]
        if let Some(pid) = pid {
            // The sidecar is spawned in its own process group; signal the whole group so
            // Chrome, chromedriver and Xvfb children are cleaned up too.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGTERM);
            }
        }

        #[cfg(target_os = "windows")]
        if let Some(job) = job {
            job.terminate();
        } else {
            let _ = child.start_kill();
        }

        let exited = tokio::time::timeout(Duration::from_millis(1500), child.wait())
            .await
            .is_ok();
        if !exited {
            #[cfg(unix)]
            if let Some(pid) = pid {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    async fn probe(&self, base_url: &str) -> Option<ProbeInfo> {
        let base = base_url.trim_end_matches('/');
        let resp = self
            .http
            .get(format!("{base}/"))
            .timeout(PROBE_TIMEOUT)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let reply: IndexReply = resp.json().await.ok()?;
        Some(ProbeInfo {
            version: reply.version,
        })
    }

    fn build_command(&self, binary: &Path, port: u16) -> Result<Command, String> {
        let mut cmd = Command::new(binary);
        cmd.current_dir(&self.paths.flaresolverr_dir)
            .env("HOST", "127.0.0.1")
            .env("PORT", port.to_string())
            .env("LOG_LEVEL", "info")
            .env("HEADLESS", "true")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(unix)]
        {
            cmd.process_group(0);

            #[cfg(target_os = "linux")]
            {
                let xvfb_bin = self.paths.flaresolverr_xvfb_bin_dir();
                if xvfb_bin.join("Xvfb").is_file() {
                    let current = std::env::var_os("PATH").unwrap_or_default();
                    let mut entries = vec![xvfb_bin];
                    entries.extend(std::env::split_paths(&current));
                    if let Ok(joined) = std::env::join_paths(entries) {
                        cmd.env("PATH", joined);
                    }
                }
            }
        }

        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(0x08000000);
        }

        Ok(cmd)
    }

    fn build_status(
        &self,
        inner: &SidecarInner,
        settings: &AppSettings,
    ) -> FlareSolverrRuntimeStatus {
        let configured_url = normalize_base_url(&settings.flaresolverr_url);
        let binary = self.paths.flaresolverr_binary();
        let enabled = settings.flaresolverr_enabled;
        let state = if enabled {
            inner.state.clone()
        } else {
            "disabled".to_string()
        };
        let url = if enabled {
            inner
                .active_url
                .clone()
                .unwrap_or_else(|| configured_url.clone())
        } else {
            configured_url.clone()
        };
        FlareSolverrRuntimeStatus {
            state,
            url,
            configured_url,
            managed: inner.child.is_some() && enabled,
            bundled_available: is_executable_file(&binary),
            binary_path: binary.to_string_lossy().to_string(),
            version: inner.version.clone(),
            last_error: inner.last_error.clone(),
        }
    }
}

fn is_loopback_url(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn choose_local_port(preferred: u16) -> u16 {
    if preferred != 0 && TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .unwrap_or(preferred)
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn push_log(logs: &mut VecDeque<String>, line: String) {
    let line = if line.chars().count() > 400 {
        let mut truncated: String = line.chars().take(400).collect();
        truncated.push('…');
        truncated
    } else {
        line
    };
    if logs.len() >= MAX_LOG_LINES {
        logs.pop_front();
    }
    logs.push_back(line);
}

fn recent_logs(logs: &VecDeque<String>) -> String {
    logs.iter()
        .rev()
        .take(4)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

fn format_recent(recent: &str) -> String {
    if recent.is_empty() {
        String::new()
    } else {
        format!(": {recent}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener as TokioTcpListener;

    fn test_paths(root: &Path, flare_dir_name: &str) -> AppPaths {
        let engine_dir = root.join("engine");
        let suwayomi_data_dir = engine_dir.join("data");
        let flaresolverr_dir = engine_dir.join(flare_dir_name);
        for dir in [
            &engine_dir,
            &suwayomi_data_dir,
            &flaresolverr_dir,
            &root.join("cache"),
            &root.join("downloads"),
            &root.join("local"),
        ] {
            let _ = fs::create_dir_all(dir);
        }
        AppPaths {
            portable: true,
            root: root.to_path_buf(),
            db_file: root.join("app.db"),
            engine_dir: engine_dir.clone(),
            jre_dir: engine_dir.join("jre"),
            suwayomi_dir: engine_dir.join("suwayomi"),
            suwayomi_data_dir: suwayomi_data_dir.clone(),
            suwayomi_conf: suwayomi_data_dir.join("server.conf"),
            flaresolverr_dir,
            cache_dir: root.join("cache"),
            downloads_dir: root.join("downloads"),
            local_library_dir: root.join("local"),
        }
    }

    fn unique_root(label: &str) -> PathBuf {
        let unique = format!(
            "koosuto_sidecar_{label}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn settings_for(url: String) -> AppSettings {
        let mut settings = AppSettings::default();
        settings.flaresolverr_enabled = true;
        settings.flaresolverr_url = url;
        settings.flaresolverr_timeout_secs = 10;
        settings
    }

    fn free_port() -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    async fn start_index_mock(version: &'static str) -> u16 {
        let listener = TokioTcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = socket.read(&mut buf).await;
                    let body = format!(
                        "{{\"msg\":\"FlareSolverr is ready!\",\"version\":\"{version}\",\"userAgent\":\"MockUA\"}}"
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });
        port
    }

    #[test]
    fn identifies_loopback_urls() {
        assert!(is_loopback_url(&Url::parse("http://127.0.0.1:8191").unwrap()));
        assert!(is_loopback_url(&Url::parse("http://localhost:8191").unwrap()));
        assert!(is_loopback_url(&Url::parse("http://[::1]:8191").unwrap()));
        assert!(!is_loopback_url(&Url::parse("http://192.168.1.5:8191").unwrap()));
        assert!(!is_loopback_url(
            &Url::parse("https://flaresolverr.example.com").unwrap()
        ));
    }

    #[test]
    fn picks_requested_port_or_a_free_fallback() {
        let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let occupied = held.local_addr().unwrap().port();
        let picked = choose_local_port(occupied);
        assert_ne!(picked, occupied);
        drop(held);

        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let free = probe.local_addr().unwrap().port();
        drop(probe);
        assert_eq!(choose_local_port(free), free);
    }

    #[tokio::test]
    async fn reuses_an_existing_server_and_marks_it_unmanaged() {
        let port = start_index_mock("9.9.9").await;
        let root = unique_root("external");
        let paths = test_paths(&root, "flaresolverr-test");
        let settings = settings_for(format!("http://127.0.0.1:{port}"));
        let client = FlareSolverrClient::new(FlareSolverrConfig::from_settings(&settings));
        let manager = FlareSolverrManager::new(paths, client.clone());

        let status = manager.ensure_started(&settings).await;
        assert_eq!(status.state, "running");
        assert!(!status.managed);
        assert_eq!(status.version.as_deref(), Some("9.9.9"));
        assert_eq!(status.url, format!("http://127.0.0.1:{port}"));
        assert_eq!(client.config().await.url, status.url);

        manager.stop().await;
        // Stopping must never kill an external FlareSolverr instance.
        let after = manager.ensure_started(&settings).await;
        assert_eq!(after.state, "running");
        assert!(!after.managed);

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn reports_missing_bundled_binary_for_local_url() {
        let port = free_port();
        let root = unique_root("missing");
        let paths = test_paths(&root, "flaresolverr-test");
        let settings = settings_for(format!("http://127.0.0.1:{port}"));
        let client = FlareSolverrClient::new(FlareSolverrConfig::from_settings(&settings));
        let manager = FlareSolverrManager::new(paths, client);

        let status = manager.ensure_started(&settings).await;
        assert_eq!(status.state, "missing");
        assert!(!status.bundled_available);
        assert!(status
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("Bootstrap"));

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawns_and_stops_bundled_sidecar() {
        use std::os::unix::fs::PermissionsExt;

        if std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }

        let root = unique_root("spawn");
        let paths = test_paths(&root, "flaresolverr-test");
        let script_path = paths.flaresolverr_binary();
        let script = r#"#!/usr/bin/env python3
import http.server, json, os, subprocess
child = subprocess.Popen(["sleep", "300"])
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "child.pid"), "w") as f:
    f.write(str(child.pid))
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = json.dumps({"msg": "FlareSolverr is ready!", "version": "1.2.3-test", "userAgent": "MockUA"}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass
http.server.HTTPServer((os.environ["HOST"], int(os.environ["PORT"])), Handler).serve_forever()
"#;
        fs::write(&script_path, script).unwrap();
        let mut perms = fs::metadata(&script_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script_path, perms).unwrap();

        let port = free_port();
        let settings = settings_for(format!("http://127.0.0.1:{port}"));
        let client = FlareSolverrClient::new(FlareSolverrConfig::from_settings(&settings));
        let manager = FlareSolverrManager::new(paths, client.clone());

        let status = manager.ensure_started(&settings).await;

        let child_pid_path = root
            .join("engine")
            .join("flaresolverr-test")
            .join("child.pid");
        let mut child_pid: Option<i32> = None;
        for _ in 0..40 {
            if let Ok(text) = fs::read_to_string(&child_pid_path) {
                child_pid = text.trim().parse().ok();
                if child_pid.is_some() {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let effective_url = status.url.clone();
        manager.stop().await;
        let after = manager.cached_status(&settings).await;

        assert_eq!(status.state, "running", "last_error={:?}", status.last_error);
        assert!(status.managed);
        assert_eq!(status.version.as_deref(), Some("1.2.3-test"));
        assert_eq!(effective_url, format!("http://127.0.0.1:{port}"));
        assert_eq!(client.config().await.url, effective_url);
        assert_eq!(after.state, "stopped");
        assert!(!after.managed);

        if let Some(pid) = child_pid {
            let mut alive = true;
            for _ in 0..50 {
                alive = unsafe { libc::kill(pid, 0) } == 0;
                if !alive {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(!alive, "child process should be killed with sidecar process group");
        }

        let _ = fs::remove_dir_all(&root);
    }
}
