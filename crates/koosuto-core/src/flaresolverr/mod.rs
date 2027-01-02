#[cfg(feature = "desktop-sidecar")]
pub mod sidecar;

use crate::db::AppSettings;
use anyhow::{bail, Context, Result};
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, RwLock};
use url::Url;

pub const DEFAULT_FLARESOLVERR_URL: &str = "http://127.0.0.1:8191";
pub const DEFAULT_FLARESOLVERR_TIMEOUT_SECS: u32 = 60;
/// Cloudflare clearance cookies are typically valid for ~30 minutes; refresh proactively.
const CLEARANCE_TTL: Duration = Duration::from_secs(15 * 60);
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlareSolverrConfig {
    pub enabled: bool,
    pub url: String,
    pub timeout_secs: u64,
}

impl FlareSolverrConfig {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            enabled: settings.flaresolverr_enabled,
            url: normalize_base_url(&settings.flaresolverr_url),
            timeout_secs: settings.flaresolverr_timeout_secs.clamp(5, 300) as u64,
        }
    }

    pub fn v1_url(&self) -> String {
        format!("{}/v1", self.url)
    }
}

/// Accepts URLs entered with or without a scheme / trailing slash / `/v1` suffix.
pub fn normalize_base_url(raw: &str) -> String {
    let mut trimmed = raw.trim().trim_end_matches('/').to_string();
    if trimmed.is_empty() {
        return DEFAULT_FLARESOLVERR_URL.to_string();
    }
    if let Some(stripped) = trimmed.strip_suffix("/v1") {
        trimmed = stripped.trim_end_matches('/').to_string();
    }
    if trimmed.is_empty() {
        return DEFAULT_FLARESOLVERR_URL.to_string();
    }
    if !trimmed.contains("://") {
        trimmed = format!("http://{trimmed}");
    }
    trimmed
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlareCookie {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub path: String,
    #[serde(default, alias = "expiry")]
    pub expires: Option<f64>,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
}

#[derive(Debug, Clone)]
pub struct Clearance {
    pub cookies: Vec<FlareCookie>,
    pub user_agent: String,
    obtained_at: Instant,
}

impl Clearance {
    fn is_fresh(&self) -> bool {
        self.obtained_at.elapsed() < CLEARANCE_TTL
    }

    /// Build a `Cookie` request header containing only cookies applicable to `url`.
    pub fn cookie_header_for(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?.to_ascii_lowercase();
        let req_path = url.path();
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);

        let mut pairs = Vec::new();
        for cookie in &self.cookies {
            if cookie.name.is_empty() {
                continue;
            }
            if let Some(expires) = cookie.expires {
                if expires > 0.0 && expires < now_secs {
                    continue;
                }
            }
            if !domain_matches(&host, &cookie.domain) {
                continue;
            }
            if !cookie.path.is_empty() && cookie.path != "/" && !req_path.starts_with(&cookie.path)
            {
                continue;
            }
            pairs.push(format!("{}={}", cookie.name, cookie.value));
        }

        if pairs.is_empty() {
            None
        } else {
            Some(pairs.join("; "))
        }
    }
}

fn domain_matches(host: &str, cookie_domain: &str) -> bool {
    if cookie_domain.trim().is_empty() {
        return true;
    }
    let domain = cookie_domain.trim_start_matches('.').to_ascii_lowercase();
    if domain.is_empty() {
        return true;
    }
    host == domain || host.ends_with(&format!(".{domain}"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlareSolverrTestResult {
    pub ok: bool,
    pub version: Option<String>,
    pub user_agent: Option<String>,
    pub message: String,
    /// True when Koosuto started the bundled FlareSolverr copy for this connection.
    pub managed: bool,
    /// Effective URL that was tested (may differ from the setting if a fallback local port was used).
    pub effective_url: String,
}

impl FlareSolverrTestResult {
    fn new(ok: bool, version: Option<String>, user_agent: Option<String>, message: String) -> Self {
        Self {
            ok,
            version,
            user_agent,
            message,
            managed: false,
            effective_url: String::new(),
        }
    }
}

#[derive(Deserialize)]
struct IndexResponse {
    #[serde(default)]
    msg: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default, rename = "userAgent")]
    user_agent: Option<String>,
}

#[derive(Deserialize)]
struct V1Response {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    solution: Option<V1Solution>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct V1Solution {
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    cookies: Vec<FlareCookie>,
    #[serde(default)]
    user_agent: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct V1Request<'a> {
    cmd: &'a str,
    url: &'a str,
    max_timeout: u64,
    return_only_cookies: bool,
}

#[derive(Clone)]
pub struct FlareSolverrClient {
    http: reqwest::Client,
    config: Arc<RwLock<FlareSolverrConfig>>,
    clearances: Arc<Mutex<HashMap<String, Clearance>>>,
    host_locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl FlareSolverrClient {
    pub fn new(config: FlareSolverrConfig) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .user_agent("Koosuto/0.1.0")
            .build()
            .expect("Failed to create FlareSolverr HTTP client");

        Self {
            http,
            config: Arc::new(RwLock::new(config)),
            clearances: Arc::new(Mutex::new(HashMap::new())),
            host_locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn config(&self) -> FlareSolverrConfig {
        self.config.read().await.clone()
    }

    pub async fn is_enabled(&self) -> bool {
        self.config.read().await.enabled
    }

    pub async fn update_config(&self, new_config: FlareSolverrConfig) {
        let mut cfg = self.config.write().await;
        let invalidate = cfg.url != new_config.url || cfg.enabled != new_config.enabled;
        *cfg = new_config;
        drop(cfg);
        if invalidate {
            self.clearances.lock().await.clear();
        }
    }

    /// Ping FlareSolverr's index endpoint to verify connectivity and read its version.
    pub async fn test_connection(&self, url_override: Option<&str>) -> FlareSolverrTestResult {
        let base = match url_override {
            Some(raw) => normalize_base_url(raw),
            None => self.config.read().await.url.clone(),
        };

        let client = match reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(8))
            .build()
        {
            Ok(c) => c,
            Err(err) => {
                return FlareSolverrTestResult::new(
                    false,
                    None,
                    None,
                    format!("Failed to create HTTP client: {err}"),
                );
            }
        };

        let resp = match client.get(format!("{base}/")).send().await {
            Ok(r) => r,
            Err(err) => {
                return FlareSolverrTestResult::new(
                    false,
                    None,
                    None,
                    format!("Could not reach FlareSolverr at {base}. Is it running? ({err})"),
                );
            }
        };

        let status = resp.status();
        if !status.is_success() {
            return FlareSolverrTestResult::new(
                false,
                None,
                None,
                format!("FlareSolverr at {base} returned HTTP {status}"),
            );
        }

        match resp.json::<IndexResponse>().await {
            Ok(info) => FlareSolverrTestResult::new(
                true,
                info.version,
                info.user_agent,
                info.msg
                    .unwrap_or_else(|| "FlareSolverr is ready!".to_string()),
            ),
            Err(err) => FlareSolverrTestResult::new(
                false,
                None,
                None,
                format!("FlareSolverr returned an unexpected response: {err}"),
            ),
        }
    }

    async fn request_get(&self, target_url: &str, cfg: &FlareSolverrConfig) -> Result<V1Solution> {
        let payload = V1Request {
            cmd: "request.get",
            url: target_url,
            max_timeout: cfg.timeout_secs * 1000,
            return_only_cookies: true,
        };

        let resp = self
            .http
            .post(cfg.v1_url())
            .timeout(Duration::from_secs(cfg.timeout_secs + 20))
            .json(&payload)
            .send()
            .await
            .with_context(|| {
                format!(
                    "Could not reach FlareSolverr at {} (is it running? Koosuto starts the bundled copy automatically when available)",
                    cfg.url
                )
            })?;

        let http_status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let parsed: V1Response = serde_json::from_str(&text).with_context(|| {
            format!(
                "FlareSolverr returned invalid JSON (HTTP {http_status}): {}",
                truncate_text(&text, 240)
            )
        })?;

        if parsed.status.as_deref() != Some("ok") {
            let msg = parsed
                .message
                .unwrap_or_else(|| format!("FlareSolverr request failed (HTTP {http_status})"));
            bail!("{msg}");
        }

        parsed
            .solution
            .context("FlareSolverr response did not include a solution")
    }

    pub async fn cached_clearance(&self, url: &str) -> Option<Clearance> {
        let host = Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
        let mut map = self.clearances.lock().await;
        match map.get(&host) {
            Some(c) if c.is_fresh() => Some(c.clone()),
            Some(_) => {
                map.remove(&host);
                None
            }
            None => None,
        }
    }

    pub async fn invalidate_clearance(&self, url: &str) {
        if let Some(host) = Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
        {
            self.clearances
                .lock()
                .await
                .remove(&host.to_ascii_lowercase());
        }
    }

    /// Solve a Cloudflare challenge for the URL's host via FlareSolverr.
    /// Concurrent callers for the same host share one browser solve and clearance cookies
    /// are cached in memory until they expire or become invalid.
    pub async fn ensure_clearance(&self, url: &str) -> Result<Clearance> {
        let cfg = self.config().await;
        if !cfg.enabled {
            bail!("FlareSolverr is disabled in Settings");
        }

        let parsed =
            Url::parse(url).with_context(|| format!("Invalid URL for FlareSolverr: {url}"))?;
        let host = parsed
            .host_str()
            .context("URL has no host")?
            .to_ascii_lowercase();

        let host_lock = {
            let mut locks = self.host_locks.lock().await;
            locks
                .entry(host.clone())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let _guard = host_lock.lock().await;

        if let Some(existing) = self.clearances.lock().await.get(&host).cloned() {
            if existing.is_fresh() {
                return Ok(existing);
            }
        }

        let mut solution = self
            .request_get(url, &cfg)
            .await
            .with_context(|| format!("FlareSolverr failed to solve Cloudflare for {host}"))?;

        // Some sites only issue clearance cookies on an HTML page; fall back to the origin.
        if solution.cookies.is_empty() {
            let origin = format!("{}/", parsed.origin().ascii_serialization());
            if origin != url {
                if let Ok(origin_solution) = self.request_get(&origin, &cfg).await {
                    if !origin_solution.cookies.is_empty() || origin_solution.user_agent.is_some() {
                        solution = origin_solution;
                    }
                }
            }
        }

        let user_agent = solution
            .user_agent
            .filter(|ua| !ua.trim().is_empty())
            .unwrap_or_else(|| BROWSER_USER_AGENT.to_string());

        if solution.cookies.is_empty() && solution.status.is_none() {
            bail!("FlareSolverr did not return Cloudflare clearance cookies for {host}");
        }

        let clearance = Clearance {
            cookies: solution.cookies,
            user_agent,
            obtained_at: Instant::now(),
        };

        self.clearances.lock().await.insert(host, clearance.clone());
        Ok(clearance)
    }
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn header_lower(headers: &HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Detect Cloudflare / DDoS-Guard challenge or block pages from status, headers and body.
/// Image payloads are never misclassified even if the URL contains challenge-like words.
pub fn looks_like_cloudflare_challenge(status: u16, headers: &HeaderMap, body: &[u8]) -> bool {
    let cf_mitigated = header_lower(headers, "cf-mitigated") == "challenge";
    if cf_mitigated {
        return true;
    }
    if bytes_have_image_magic(body) {
        return false;
    }
    let content_type = header_lower(headers, "content-type");
    if content_type.starts_with("image/") {
        return false;
    }

    let server = header_lower(headers, "server");
    let cloudflare_server = server.contains("cloudflare") || server.contains("ddos-guard");

    let snippet = String::from_utf8_lossy(&body[..body.len().min(16 * 1024)]).to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "just a moment...",
        "just a moment",
        "cf-chl",
        "challenge-platform",
        "_cf_chl_opt",
        "cf-browser-verification",
        "attention required! | cloudflare",
        "enable javascript and cookies to continue",
        "checking your browser before accessing",
        "ddos-guard",
        "cf-turnstile",
        "cf-error-details",
        "window._cf_chl_",
    ];
    if MARKERS.iter().any(|m| snippet.contains(m)) {
        return true;
    }

    (status == 403 || status == 429 || status == 503)
        && (cloudflare_server || content_type.contains("text/html"))
}

pub fn bytes_have_image_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || (bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF)
        || bytes.starts_with(b"GIF8")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || (bytes.len() >= 12 && &bytes[4..8] == b"ftyp")
        || bytes.starts_with(b"BM")
        || bytes.starts_with(b"\x00\x00\x01\x00")
}

pub fn is_valid_image_response(status: u16, headers: &HeaderMap, body: &[u8]) -> bool {
    if !(200..300).contains(&status) || body.is_empty() {
        return false;
    }
    if looks_like_cloudflare_challenge(status, headers, body) {
        return false;
    }
    let content_type = header_lower(headers, "content-type");
    content_type.starts_with("image/")
        || bytes_have_image_magic(body)
        || content_type.contains("application/octet-stream")
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{HeaderValue, CONTENT_TYPE, SERVER};

    #[test]
    fn normalizes_flaresolverr_urls() {
        assert_eq!(
            normalize_base_url("http://127.0.0.1:8191/"),
            "http://127.0.0.1:8191"
        );
        assert_eq!(
            normalize_base_url("127.0.0.1:8191/v1"),
            "http://127.0.0.1:8191"
        );
        assert_eq!(normalize_base_url("  "), DEFAULT_FLARESOLVERR_URL);
    }

    #[test]
    fn cookie_header_filters_domains_and_expiry() {
        let url = Url::parse("https://img.example.com/ch/1.jpg").unwrap();
        let clearance = Clearance {
            cookies: vec![
                FlareCookie {
                    name: "cf_clearance".into(),
                    value: "abc".into(),
                    domain: ".example.com".into(),
                    path: "/".into(),
                    expires: None,
                    http_only: true,
                    secure: true,
                },
                FlareCookie {
                    name: "other".into(),
                    value: "nope".into(),
                    domain: ".other.com".into(),
                    path: "/".into(),
                    expires: None,
                    http_only: false,
                    secure: false,
                },
            ],
            user_agent: "UA".into(),
            obtained_at: Instant::now(),
        };
        assert_eq!(
            clearance.cookie_header_for(&url).as_deref(),
            Some("cf_clearance=abc")
        );
    }

    #[test]
    fn detects_cloudflare_challenge_but_not_png() {
        let mut headers = HeaderMap::new();
        headers.insert(SERVER, HeaderValue::from_static("cloudflare"));
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
        assert!(looks_like_cloudflare_challenge(
            403,
            &headers,
            b"<html><title>Just a moment...</title></html>"
        ));
        assert!(!looks_like_cloudflare_challenge(
            200,
            &headers,
            b"\x89PNG\r\n\x1a\nrest"
        ));

        let mut img_headers = HeaderMap::new();
        img_headers.insert(CONTENT_TYPE, HeaderValue::from_static("image/png"));
        assert!(is_valid_image_response(
            200,
            &img_headers,
            b"\x89PNG\r\n\x1a\nrest"
        ));
        // A Cloudflare HTML challenge served with status 200 must not be cached as an image.
        assert!(!is_valid_image_response(
            200,
            &headers,
            b"<html><title>Just a moment...</title></html>"
        ));
    }
}
