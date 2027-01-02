use super::{resolve_auth_header, resolve_graphql_url};
use crate::db::AppSettings;
use anyhow::{bail, ensure, Context, Result};
use reqwest::{Client, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Duration};
use tokio::sync::RwLock;
use url::Url;

const SESSION_FILE: &str = "suwayomi-session.json";
const SIGN_IN: &str = "Sign in to Suwayomi under Settings → Engine & Storage → Remote Server.";

// Keep the endpoint and credentials together even if settings change during a request.
pub(crate) struct Connection {
    pub url: String,
    http: Client,
    static_auth: Option<String>,
    media_scope: Option<String>,
    ui_user: Option<String>,
    tokens: RwLock<Tokens>,
}

#[derive(Default)]
struct Tokens {
    access: Option<String>,
    refresh: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SavedSession {
    url: String,
    username: String,
    refresh: String,
}

fn ui_user(settings: &AppSettings) -> Option<String> {
    (settings.engine_mode == "remote" && settings.remote_suwayomi_auth_mode == "ui_login")
        .then(|| settings.remote_suwayomi_username.trim().to_owned())
}

fn validate_url(url: &str) -> Result<()> {
    let url = Url::parse(url).context("Enter a valid Suwayomi server URL.")?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Use an HTTP or HTTPS server URL without credentials, query parameters or fragments."
    );
    Ok(())
}

pub(super) fn forget_session(root: &Path) -> Result<()> {
    match fs::remove_file(root.join(SESSION_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

impl Connection {
    pub(super) fn new(settings: &AppSettings) -> Self {
        let ui_user = ui_user(settings);
        let static_auth = resolve_auth_header(settings);
        let media_scope = ui_user
            .as_ref()
            .map(|user| format!("ui_login:{user}"))
            .or_else(|| {
                static_auth
                    .as_ref()
                    .map(|header| format!("static:{:x}", Sha256::digest(header)))
            });
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(30))
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .pool_idle_timeout(Some(Duration::from_secs(45)))
            .pool_max_idle_per_host(12);
        if ui_user.is_some() {
            // A 307/308 redirect could otherwise forward the login or refresh body.
            builder = builder.redirect(reqwest::redirect::Policy::none());
        }
        Self {
            url: resolve_graphql_url(settings),
            http: builder
                .build()
                .expect("Failed to build Suwayomi HTTP client"),
            static_auth,
            media_scope,
            ui_user,
            tokens: RwLock::default(),
        }
    }

    pub(crate) fn matches(&self, settings: &AppSettings) -> bool {
        self.url == resolve_graphql_url(settings)
            && self.ui_user == ui_user(settings)
            && self.static_auth == resolve_auth_header(settings)
    }

    pub(crate) fn requires_login(&self) -> bool {
        self.ui_user.is_some() && self.tokens.try_read().is_ok_and(|t| t.refresh.is_none())
    }

    pub(super) fn restore(&mut self, root: &Path) {
        let Some(user) = &self.ui_user else { return };
        let Ok(file) = fs::File::open(root.join(SESSION_FILE)) else {
            return;
        };
        if let Ok(saved) = serde_json::from_reader::<_, SavedSession>(file) {
            if saved.url == self.url && saved.username == *user && validate_url(&self.url).is_ok() {
                self.tokens.get_mut().refresh = Some(saved.refresh);
            }
        }
    }

    pub(super) fn save(&mut self, root: &Path, remember: bool) -> Result<()> {
        forget_session(root)?;
        if remember {
            let session = SavedSession {
                url: self.url.clone(),
                username: self.ui_user.clone().context(SIGN_IN)?,
                refresh: self.tokens.get_mut().refresh.clone().context(SIGN_IN)?,
            };
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            serde_json::to_writer(options.open(root.join(SESSION_FILE))?, &session)?;
        }
        Ok(())
    }

    // Login and refresh are anonymous mutations. Never propagate response bodies
    // from these calls: they can contain credentials or server diagnostics.
    async fn exchange(&self, query: &str, variables: Value) -> Result<Value> {
        let response = self
            .http
            .post(&self.url)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await
            .context("Could not reach Suwayomi for UI Login.")?;
        let status = response.status();
        ensure!(
            !status.is_redirection(),
            "Suwayomi redirected UI Login. Enter the final server URL."
        );
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Ok(Value::Null);
        }
        ensure!(
            status.is_success(),
            "Suwayomi UI Login returned HTTP {status}."
        );
        let result: Value = response
            .json()
            .await
            .context("Expected a Suwayomi GraphQL response.")?;
        if result["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            return Ok(Value::Null);
        }
        Ok(result)
    }

    pub(super) async fn login(&mut self, password: &str) -> Result<()> {
        validate_url(&self.url)?;
        let user = self.ui_user.as_deref().context(SIGN_IN)?;
        ensure!(
            !user.is_empty() && !password.is_empty(),
            "Enter your Suwayomi username and password."
        );
        let result = self.exchange(
            "mutation Login($username: String!, $password: String!) {
                login(input: {username: $username, password: $password}) { accessToken refreshToken }
            }",
            json!({"username": user, "password": password}),
        ).await?;
        let login = &result["data"]["login"];
        let error =
            "Suwayomi login failed. Check your username, password and server auth mode (ui_login).";
        *self.tokens.get_mut() = Tokens {
            access: Some(token(&login["accessToken"]).context(error)?),
            refresh: Some(token(&login["refreshToken"]).context(error)?),
        };
        Ok(())
    }

    // Parallel page requests may all see the same expired access token. Only
    // the first needs to refresh it; the others reuse the replacement.
    async fn authorization(&self, rejected: Option<&str>) -> Result<Option<String>> {
        if self.ui_user.is_none() {
            return Ok(self.static_auth.clone());
        }
        // Fast lock-free concurrent read path so parallel Tailscale cover/page fetches never serialize.
        {
            let tokens = self.tokens.read().await;
            if let Some(access) = &tokens.access {
                let header = format!("Bearer {access}");
                if rejected != Some(&header) {
                    return Ok(Some(header));
                }
            }
        }
        let mut tokens = self.tokens.write().await;
        if let Some(access) = &tokens.access {
            let header = format!("Bearer {access}");
            if rejected != Some(&header) {
                return Ok(Some(header));
            }
        }
        let refresh = tokens.refresh.as_deref().context(SIGN_IN)?;
        let result = self
            .exchange(
                "mutation Refresh($refreshToken: String!) {
                refreshToken(input: {refreshToken: $refreshToken}) { accessToken }
            }",
                json!({"refreshToken": refresh}),
            )
            .await?;
        let Some(access) = token(&result["data"]["refreshToken"]["accessToken"]) else {
            *tokens = Tokens::default();
            bail!("Suwayomi session expired. {SIGN_IN}");
        };
        let header = format!("Bearer {access}");
        tokens.access = Some(access);
        Ok(Some(header))
    }

    pub(crate) async fn graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Value,
        timeout: Duration,
    ) -> Result<T> {
        let payload = json!({"query": query, "variables": variables});
        let mut auth = self.authorization(None).await?;
        let mut retried = false;
        loop {
            let mut req = self.http.post(&self.url).timeout(timeout).json(&payload);
            if let Some(header) = &auth {
                req = req.header("Authorization", header);
            }
            let resp = req
                .send()
                .await
                .context("Could not reach Suwayomi GraphQL.")?;
            let status = resp.status();
            let body: Value = if status == StatusCode::UNAUTHORIZED {
                Value::Null
            } else {
                resp.json()
                    .await
                    .with_context(|| format!("Invalid Suwayomi GraphQL response (HTTP {status})"))?
            };
            let errors = body["errors"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if self.ui_user.is_some()
                && (status == StatusCode::UNAUTHORIZED || errors.iter().any(unauthorized))
            {
                ensure!(!retried, "Suwayomi rejected your session. {SIGN_IN}");
                retried = true;
                auth = self.authorization(auth.as_deref()).await?;
                continue;
            }
            if !errors.is_empty() {
                let msg = errors
                    .iter()
                    .filter_map(|e| e["message"].as_str())
                    .collect::<Vec<_>>()
                    .join("; ");
                bail!("Suwayomi GraphQL error ({status}): {msg}");
            }
            ensure!(
                status.is_success(),
                "Suwayomi GraphQL returned HTTP {status}"
            );
            return serde_json::from_value(body["data"].clone())
                .context("Failed to deserialize Suwayomi GraphQL response");
        }
    }

    pub(super) async fn about(&self) -> Result<String> {
        // aboutServer alone is public, even when UI Login is required.
        let query = if self.ui_user.is_some() {
            "{ aboutServer { name version } sources { __typename } }"
        } else {
            "{ aboutServer { name version } }"
        };
        let data: Value = self
            .graphql(query, json!({}), Duration::from_secs(10))
            .await?;
        ensure!(
            self.ui_user.is_none() || data["sources"].is_object(),
            "Could not verify the Suwayomi session."
        );
        let about = &data["aboutServer"];
        let error = "Unexpected GraphQL response from Suwayomi";
        Ok(format!(
            "{} {}",
            about["name"].as_str().context(error)?,
            about["version"].as_str().context(error)?
        ))
    }

    // Only attach a session to this server's REST API, including its reverse
    // proxy prefix. Third-party image hosts must never receive it.
    pub(crate) fn media_scope(&self, url: &Url) -> Option<&str> {
        let scope = self.media_scope.as_deref()?;
        let endpoint = Url::parse(&self.url).ok()?;
        let prefix = endpoint.path().strip_suffix("/graphql")?;
        (url.origin() == endpoint.origin()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path().strip_prefix(prefix)?.starts_with("/v1/"))
        .then_some(scope)
    }

    pub(crate) fn asset_url(&self, raw: &str) -> Option<String> {
        let absolute = if raw.starts_with("http://") || raw.starts_with("https://") {
            raw.to_owned()
        } else {
            let origin = self.url.trim_end_matches("/api/graphql");
            format!("{origin}/{}", raw.trim_start_matches('/'))
        };
        Url::parse(&absolute).ok()?;
        Some(absolute)
    }

    pub(crate) async fn media(&self, url: &Url) -> Result<reqwest::Response> {
        ensure!(
            self.media_scope(url).is_some(),
            "Unexpected Suwayomi media URL"
        );
        let mut auth = self.authorization(None).await?.context(SIGN_IN)?;
        let request = || self.http.get(url.clone()).timeout(Duration::from_secs(30));
        let response = request().header("Authorization", &auth).send().await?;
        if response.status() != StatusCode::UNAUTHORIZED || self.ui_user.is_none() {
            return Ok(response);
        }
        auth = self.authorization(Some(&auth)).await?.context(SIGN_IN)?;
        Ok(request().header("Authorization", auth).send().await?)
    }
}

fn token(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn unauthorized(error: &Value) -> bool {
    let msg = error["message"].as_str().unwrap_or_default();
    msg.contains("suwayomi.tachidesk.server.user.UnauthorizedException")
        || msg.eq_ignore_ascii_case("unauthorized")
        || matches!(
            error["extensions"]["code"].as_str(),
            Some("UNAUTHENTICATED" | "UNAUTHORIZED")
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::test_http::{read_request, write_response};
    use tokio::net::TcpListener;

    fn remote(url: &str) -> AppSettings {
        AppSettings {
            engine_mode: "remote".into(),
            remote_suwayomi_url: url.into(),
            remote_suwayomi_auth_mode: "ui_login".into(),
            remote_suwayomi_username: "reader".into(),
            ..AppSettings::default()
        }
    }

    #[test]
    fn scopes_media_to_the_configured_api() {
        let connection = Connection::new(&remote("https://example.org/books/api/graphql"));
        let allowed = |url| connection.media_scope(&Url::parse(url).unwrap()).is_some();
        assert!(allowed(
            "https://example.org/books/api/v1/manga/1/thumbnail"
        ));
        assert!(!allowed(
            "http://example.org/books/api/v1/manga/1/thumbnail"
        ));
        assert!(!allowed(
            "https://example.org:8443/books/api/v1/manga/1/thumbnail"
        ));
        assert!(!allowed(
            "https://example.org.other.org/books/api/v1/manga/1/thumbnail"
        ));
        assert!(!allowed(
            "https://example.org/other/api/v1/manga/1/thumbnail"
        ));
        assert!(!allowed("https://example.org/books/api/v1/../../other"));
    }

    #[tokio::test]
    async fn legacy_modes_and_sidecar_do_not_attempt_ui_login() {
        let mut cfg = remote("https://example.org");
        cfg.remote_suwayomi_password = "secret".into();
        for (mode, expected) in [
            ("basic", Some("Basic cmVhZGVyOnNlY3JldA==")),
            ("bearer", Some("Bearer secret")),
            ("none", None),
        ] {
            cfg.remote_suwayomi_auth_mode = mode.into();
            let conn = Connection::new(&cfg);
            assert_eq!(conn.authorization(None).await.unwrap().as_deref(), expected);
            let cover = conn.asset_url("/api/v1/manga/7/thumbnail").unwrap();
            assert_eq!(cover, "https://example.org/api/v1/manga/7/thumbnail");
            assert_eq!(
                conn.media_scope(&Url::parse(&cover).unwrap()).is_some(),
                expected.is_some()
            );
            assert!(!cover.contains("secret"));
            assert_eq!(
                conn.asset_url("https://cdn.example.org/cover").unwrap(),
                "https://cdn.example.org/cover"
            );
        }
        cfg.engine_mode = "sidecar".into();
        cfg.remote_suwayomi_auth_mode = "ui_login".into();
        let conn = Connection::new(&cfg);
        assert!(conn.authorization(None).await.unwrap().is_none());
    }

    #[test]
    fn remembered_session_only_restores_for_matching_account_and_server() {
        let root = std::env::temp_dir().join(format!("koosuto-session-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut cfg = remote("https://example.org");
        let mut conn = Connection::new(&cfg);
        conn.tokens.get_mut().access = Some("short-lived".into());
        conn.tokens.get_mut().refresh = Some("long-lived".into());
        conn.save(&root, true).unwrap();
        assert!(!fs::read_to_string(root.join(SESSION_FILE))
            .unwrap()
            .contains("short-lived"));
        let restored = |cfg: &AppSettings| {
            let mut c = Connection::new(cfg);
            c.restore(&root);
            !c.requires_login()
        };
        assert!(restored(&cfg));
        cfg.remote_suwayomi_username = "someone-else".into();
        assert!(!restored(&cfg));
        assert!(!restored(&remote("https://other.example.org")));
        conn.save(&root, false).unwrap();
        assert!(!root.join(SESSION_FILE).exists());
        fs::remove_dir(root).unwrap();
    }

    #[tokio::test]
    async fn concurrent_requests_share_one_refresh_and_rejection_requires_login() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for body in [
                json!({"data":{"refreshToken":{"accessToken":"new"}}}),
                json!({"errors":[{"message":"expired"}]}),
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (_, headers, _) = read_request(&mut stream).await;
                assert!(!headers.contains_key("authorization"));
                write_response(&mut stream, "200 OK", &[], body.to_string().as_bytes()).await;
            }
        });
        let mut conn = Connection::new(&remote(&url));
        conn.tokens.get_mut().refresh = Some("refresh".into());
        conn.tokens.get_mut().access = Some("old".into());
        let refresh = || conn.authorization(Some("Bearer old"));
        let (a, b) = tokio::try_join!(refresh(), refresh()).unwrap();
        assert_eq!(a.as_deref(), Some("Bearer new"));
        assert_eq!(a, b);
        assert!(conn.authorization(a.as_deref()).await.is_err());
        assert!(conn.requires_login());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn login_refresh_and_media_share_a_session() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/books", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for step in 0..8 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (line, headers, body) = read_request(&mut stream).await;
                let auth = headers.get("authorization").map(String::as_str);
                if step == 4 || step == 6 {
                    assert!(line.starts_with("GET /books/api/v1/manga/1/thumbnail "));
                    if step == 4 {
                        assert_eq!(auth, Some("Bearer second"));
                        write_response(&mut stream, "401 Unauthorized", &[], &[]).await;
                    } else {
                        assert_eq!(auth, Some("Bearer third"));
                        write_response(&mut stream, "200 OK", &[], b"image").await;
                    }
                    continue;
                }
                let response = {
                    assert!(line.starts_with("POST /books/api/graphql "));
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    let query = request["query"].as_str().unwrap();
                    match step {
                        0 => {
                            assert_eq!(auth, None);
                            assert!(query.contains("login(input:"));
                            assert_eq!(
                                request["variables"],
                                json!({"username":"reader", "password":" pass "})
                            );
                            json!({"data":{"login":{"accessToken":"first","refreshToken":"refresh"}}})
                        }
                        1 => {
                            assert_eq!(auth, Some("Bearer first"));
                            assert!(query.contains("sources"));
                            json!({"errors":[{"message":"suwayomi.tachidesk.server.user.UnauthorizedException: Unauthorized"}]})
                        }
                        2 | 5 => {
                            assert_eq!(auth, None);
                            assert!(query.contains("refreshToken(input:"));
                            assert_eq!(request["variables"], json!({"refreshToken":"refresh"}));
                            let next = if step == 2 { "second" } else { "third" };
                            json!({"data":{"refreshToken":{"accessToken":next}}})
                        }
                        _ => {
                            assert_eq!(
                                auth,
                                Some(if step == 3 {
                                    "Bearer second"
                                } else {
                                    "Bearer third"
                                })
                            );
                            json!({"data":{"aboutServer":{"name":"Suwayomi","version":"2"},"sources":{}}})
                        }
                    }
                };
                write_response(&mut stream, "200 OK", &[], response.to_string().as_bytes()).await;
            }
        });
        let mut conn = Connection::new(&remote(&base));
        conn.login(" pass ").await.unwrap();
        let image = Url::parse(&format!("{base}/api/v1/manga/1/thumbnail")).unwrap();
        assert_eq!(conn.about().await.unwrap(), "Suwayomi 2");
        assert_eq!(
            conn.media(&image).await.unwrap().text().await.unwrap(),
            "image"
        );
        assert_eq!(conn.about().await.unwrap(), "Suwayomi 2");
        server.await.unwrap();
    }
}
