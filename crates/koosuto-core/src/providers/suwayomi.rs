use crate::db::AppSettings;
use crate::engine::EngineManager;
use crate::flaresolverr::normalize_base_url;
use crate::providers::{PagedMangaList, RemoteChapter, RemoteManga, SourceInfo, SourceProvider};
use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadQueueItem {
    pub chapter_id: String,
    pub chapter_name: String,
    pub chapter_number: Option<f64>,
    pub manga_title: String,
    pub state: String,
    pub progress: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadQueueStatus {
    pub state: String,
    pub queue: Vec<DownloadQueueItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFlareSolverrStatus {
    pub enabled: bool,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInfo {
    pub pkg_name: String,
    pub name: String,
    pub lang: String,
    pub version_name: String,
    pub icon_url: Option<String>,
    pub is_nsfw: bool,
    pub is_installed: bool,
    pub has_update: bool,
    pub is_obsolete: bool,
    pub repo: Option<String>,
}

#[derive(Clone)]
pub struct SuwayomiProvider {
    engine: EngineManager,
}

impl SuwayomiProvider {
    pub fn new(engine: EngineManager) -> Self {
        Self { engine }
    }

    async fn base_origin(&self) -> String {
        self.engine
            .connection()
            .await
            .url
            .trim_end_matches("/api/graphql")
            .to_string()
    }

    async fn graphql<T: for<'de> Deserialize<'de>>(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T> {
        self.graphql_with_timeout(query, variables, Duration::from_secs(45))
            .await
    }

    async fn graphql_with_timeout<T: for<'de> Deserialize<'de>>(
        &self,
        query: &str,
        variables: serde_json::Value,
        timeout: Duration,
    ) -> Result<T> {
        self.engine
            .connection()
            .await
            .graphql(query, variables, timeout)
            .await
    }

    pub async fn get_extension_repos(&self) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Resp {
            settings: SettingsNode,
        }
        #[derive(Deserialize)]
        struct SettingsNode {
            #[serde(rename = "extensionRepos")]
            extension_repos: Vec<String>,
        }

        let resp: Resp = self
            .graphql(
                r#"query { settings { extensionRepos } }"#,
                serde_json::json!({}),
            )
            .await?;
        Ok(resp.settings.extension_repos)
    }

    /// Configures Mihon/Keiyoushi extension repo URLs (`index.pb` or `index.min.json`) in Suwayomi.
    pub async fn set_extension_repos(&self, repos: &[String]) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "setSettings")]
            set_settings: SetSettingsPayload,
        }
        #[derive(Deserialize)]
        struct SetSettingsPayload {
            settings: SettingsNode,
        }
        #[derive(Deserialize)]
        struct SettingsNode {
            #[serde(rename = "extensionRepos")]
            extension_repos: Vec<String>,
        }

        let clean_repos: Vec<String> = repos
            .iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();

        let resp: Resp = self
            .graphql(
                r#"
                mutation ($repos: [String!]!) {
                  setSettings(input: { settings: { extensionRepos: $repos } }) {
                    settings { extensionRepos }
                  }
                }
                "#,
                serde_json::json!({ "repos": clean_repos }),
            )
            .await?;

        Ok(resp.set_settings.settings.extension_repos)
    }

    /// Read-only inspection of the remote Suwayomi server's FlareSolverr configuration.
    /// Never mutates remote server settings and returns `Ok(None)` in sidecar mode.
    pub async fn get_remote_flaresolverr_status(&self) -> Result<Option<RemoteFlareSolverrStatus>> {
        if self.engine.status().await.mode != "remote" {
            return Ok(None);
        }

        #[derive(Deserialize)]
        struct Resp {
            settings: SettingsNode,
        }
        #[derive(Deserialize)]
        struct SettingsNode {
            #[serde(rename = "flareSolverrEnabled")]
            flare_solverr_enabled: bool,
            #[serde(rename = "flareSolverrUrl", default)]
            flare_solverr_url: Option<String>,
        }

        let resp: Resp = self
            .graphql_with_timeout(
                r#"query { settings { flareSolverrEnabled flareSolverrUrl } }"#,
                serde_json::json!({}),
                Duration::from_secs(5),
            )
            .await?;

        Ok(Some(RemoteFlareSolverrStatus {
            enabled: resp.settings.flare_solverr_enabled,
            url: resp
                .settings
                .flare_solverr_url
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty()),
        }))
    }

    /// Push FlareSolverr Cloudflare bypass settings to the LOCAL sidecar Suwayomi server live.
    /// Hard-guarded to sidecar mode so Koosuto NEVER modifies a remote Suwayomi server's
    /// FlareSolverr status or URL.
    pub async fn apply_flaresolverr_settings(&self, settings: &AppSettings) -> Result<()> {
        if settings.engine_mode != "sidecar" || self.engine.status().await.mode != "sidecar" {
            return Ok(());
        }
        let timeout_secs = settings.flaresolverr_timeout_secs.clamp(5, 300);
        let _: serde_json::Value = self
            .graphql_with_timeout(
                r#"
                mutation ($enabled: Boolean!, $url: String!, $timeout: Int!) {
                  setSettings(input: { settings: {
                    flareSolverrEnabled: $enabled,
                    flareSolverrUrl: $url,
                    flareSolverrTimeout: $timeout
                  } }) {
                    settings { flareSolverrEnabled flareSolverrUrl flareSolverrTimeout }
                  }
                }
                "#,
                serde_json::json!({
                    "enabled": settings.flaresolverr_enabled,
                    "url": normalize_base_url(&settings.flaresolverr_url),
                    "timeout": timeout_secs,
                }),
                Duration::from_secs(5),
            )
            .await?;
        Ok(())
    }

    /// Triggers Suwayomi to fetch/refresh extension catalogs from all configured `index.pb` / JSON repos.
    pub async fn fetch_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "fetchExtensions")]
            fetch_extensions: Payload,
        }
        #[derive(Deserialize)]
        struct Payload {
            extensions: Vec<RawExtension>,
        }

        let resp: Resp = self
            .graphql(
                r#"
                mutation {
                  fetchExtensions(input: {}) {
                    extensions {
                      pkgName
                      name
                      lang
                      versionName
                      iconUrl
                      isNsfw
                      isInstalled
                      hasUpdate
                      isObsolete
                      repo
                    }
                  }
                }
                "#,
                serde_json::json!({}),
            )
            .await?;

        self.map_extensions(resp.fetch_extensions.extensions).await
    }

    pub async fn list_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        #[derive(Deserialize)]
        struct Resp {
            extensions: Nodes,
        }
        #[derive(Deserialize)]
        struct Nodes {
            nodes: Vec<RawExtension>,
        }

        let resp: Resp = self
            .graphql(
                r#"
                query {
                  extensions {
                    nodes {
                      pkgName
                      name
                      lang
                      versionName
                      iconUrl
                      isNsfw
                      isInstalled
                      hasUpdate
                      isObsolete
                      repo
                    }
                  }
                }
                "#,
                serde_json::json!({}),
            )
            .await?;

        self.map_extensions(resp.extensions.nodes).await
    }

    pub async fn mutate_extension(
        &self,
        pkg_name: &str,
        install: Option<bool>,
        update: Option<bool>,
        uninstall: Option<bool>,
    ) -> Result<()> {
        let mut patch = serde_json::Map::new();
        if let Some(v) = install {
            patch.insert("install".into(), serde_json::json!(v));
        }
        if let Some(v) = update {
            patch.insert("update".into(), serde_json::json!(v));
        }
        if let Some(v) = uninstall {
            patch.insert("uninstall".into(), serde_json::json!(v));
        }

        let _: serde_json::Value = self
            .graphql(
                r#"
                mutation ($id: String!, $patch: UpdateExtensionPatchInput!) {
                  updateExtension(input: { id: $id, patch: $patch }) {
                    extension { pkgName isInstalled hasUpdate }
                  }
                }
                "#,
                serde_json::json!({
                    "id": pkg_name,
                    "patch": serde_json::Value::Object(patch),
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn enqueue_chapter_download(&self, chapter_id: &str) -> Result<()> {
        let numeric_id: i64 = chapter_id
            .parse()
            .with_context(|| format!("Invalid Suwayomi chapterId: {chapter_id}"))?;
        let _: serde_json::Value = self
            .graphql(
                r#"
                mutation ($id: Int!) {
                  enqueueChapterDownload(input: { id: $id }) {
                    downloadStatus { state }
                  }
                }
                "#,
                serde_json::json!({ "id": numeric_id }),
            )
            .await?;
        Ok(())
    }

    pub async fn get_download_status(&self) -> Result<DownloadQueueStatus> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "downloadStatus")]
            download_status: StatusNode,
        }
        #[derive(Deserialize)]
        struct StatusNode {
            state: String,
            queue: Vec<QueueNode>,
        }
        #[derive(Deserialize)]
        struct QueueNode {
            state: String,
            progress: f64,
            chapter: ChapterNode,
            manga: MangaNode,
        }
        #[derive(Deserialize)]
        struct ChapterNode {
            id: i64,
            name: String,
            #[serde(rename = "chapterNumber")]
            chapter_number: Option<f64>,
        }
        #[derive(Deserialize)]
        struct MangaNode {
            title: String,
        }

        let resp: Resp = self
            .graphql_with_timeout(
                r#"
                query {
                  downloadStatus {
                    state
                    queue {
                      state
                      progress
                      chapter { id name chapterNumber }
                      manga { title }
                    }
                  }
                }
                "#,
                serde_json::json!({}),
                Duration::from_secs(6),
            )
            .await?;

        Ok(DownloadQueueStatus {
            state: resp.download_status.state,
            queue: resp
                .download_status
                .queue
                .into_iter()
                .map(|q| DownloadQueueItem {
                    chapter_id: q.chapter.id.to_string(),
                    chapter_name: q.chapter.name,
                    chapter_number: q.chapter.chapter_number.filter(|n| *n >= 0.0),
                    manga_title: q.manga.title,
                    state: q.state,
                    progress: q.progress,
                })
                .collect(),
        })
    }

    pub async fn clear_download_queue(&self) -> Result<()> {
        let _: serde_json::Value = self
            .graphql(
                r#"mutation { clearDownloader(input: {}) { downloadStatus { state } } }"#,
                serde_json::json!({}),
            )
            .await?;
        Ok(())
    }

    async fn map_extensions(&self, raw: Vec<RawExtension>) -> Result<Vec<ExtensionInfo>> {
        let connection = self.engine.connection().await;
        let mut out = Vec::with_capacity(raw.len());
        for ext in raw {
            let icon = ext
                .icon_url
                .as_deref()
                .and_then(|u| connection.asset_url(u));
            out.push(ExtensionInfo {
                pkg_name: ext.pkg_name,
                name: ext.name,
                lang: ext.lang,
                version_name: ext.version_name,
                icon_url: icon,
                is_nsfw: ext.is_nsfw,
                is_installed: ext.is_installed,
                has_update: ext.has_update,
                is_obsolete: ext.is_obsolete,
                repo: ext.repo,
            });
        }
        Ok(out)
    }

    async fn fetch_source_manga(
        &self,
        fetch_type: &str,
        source_id: &str,
        page: u32,
        query: Option<&str>,
    ) -> Result<PagedMangaList> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "fetchSourceManga")]
            result: Payload,
        }
        #[derive(Deserialize)]
        struct Payload {
            #[serde(rename = "hasNextPage")]
            has_next_page: bool,
            mangas: Vec<RawManga>,
        }
        #[derive(Deserialize)]
        struct RawManga {
            id: i64,
            #[serde(rename = "sourceId")]
            source_id: String,
            title: String,
            url: String,
            #[serde(rename = "thumbnailUrl")]
            thumbnail_url: Option<String>,
            author: Option<String>,
            description: Option<String>,
        }

        let mut input = serde_json::Map::new();
        input.insert("type".into(), serde_json::json!(fetch_type));
        input.insert("source".into(), serde_json::json!(source_id));
        input.insert("page".into(), serde_json::json!(page));
        if let Some(q) = query {
            input.insert("query".into(), serde_json::json!(q));
        }

        let resp: Resp = self
            .graphql(
                r#"
                mutation ($input: FetchSourceMangaInput!) {
                  fetchSourceManga(input: $input) {
                    hasNextPage
                    mangas {
                      id
                      sourceId
                      title
                      url
                      thumbnailUrl
                      author
                      description
                    }
                  }
                }
                "#,
                serde_json::json!({ "input": serde_json::Value::Object(input) }),
            )
            .await?;

        let connection = self.engine.connection().await;
        let mut items = Vec::with_capacity(resp.result.mangas.len());
        for m in resp.result.mangas {
            let thumb = m
                .thumbnail_url
                .as_deref()
                .and_then(|u| connection.asset_url(u));
            items.push(RemoteManga {
                id: m.id.to_string(),
                source_id: m.source_id,
                title: m.title,
                url: m.url,
                thumbnail_url: thumb,
                author: m.author,
                description: m.description,
            });
        }

        Ok(PagedMangaList {
            items,
            has_next_page: resp.result.has_next_page,
        })
    }
}

#[derive(Deserialize)]
struct RawExtension {
    #[serde(rename = "pkgName")]
    pkg_name: String,
    name: String,
    lang: String,
    #[serde(rename = "versionName")]
    version_name: String,
    #[serde(rename = "iconUrl")]
    icon_url: Option<String>,
    #[serde(rename = "isNsfw")]
    is_nsfw: bool,
    #[serde(rename = "isInstalled")]
    is_installed: bool,
    #[serde(rename = "hasUpdate")]
    has_update: bool,
    #[serde(rename = "isObsolete")]
    is_obsolete: bool,
    repo: Option<String>,
}

#[async_trait]
impl SourceProvider for SuwayomiProvider {
    fn provider_type(&self) -> &'static str {
        "suwayomi"
    }

    async fn list_sources(&self) -> Result<Vec<SourceInfo>> {
        #[derive(Deserialize)]
        struct Resp {
            sources: Nodes,
        }
        #[derive(Deserialize)]
        struct Nodes {
            nodes: Vec<RawSource>,
        }
        #[derive(Deserialize)]
        struct RawSource {
            id: String,
            name: String,
            lang: String,
            #[serde(rename = "iconUrl")]
            icon_url: Option<String>,
            #[serde(rename = "supportsLatest")]
            supports_latest: bool,
            #[serde(rename = "isNsfw")]
            is_nsfw: bool,
        }

        let resp: Resp = self
            .graphql(
                r#"
                query {
                  sources {
                    nodes {
                      id
                      name
                      lang
                      iconUrl
                      supportsLatest
                      isNsfw
                    }
                  }
                }
                "#,
                serde_json::json!({}),
            )
            .await?;

        let connection = self.engine.connection().await;
        let mut out = Vec::with_capacity(resp.sources.nodes.len());
        for s in resp.sources.nodes {
            let icon = s.icon_url.as_deref().and_then(|u| connection.asset_url(u));
            out.push(SourceInfo {
                id: s.id,
                provider_type: "suwayomi".to_string(),
                name: s.name,
                lang: s.lang,
                icon_url: icon,
                supports_latest: s.supports_latest,
                is_nsfw: s.is_nsfw,
            });
        }
        Ok(out)
    }

    async fn search(&self, source_id: &str, query: &str, page: u32) -> Result<PagedMangaList> {
        self.fetch_source_manga("SEARCH", source_id, page, Some(query))
            .await
    }

    async fn popular(&self, source_id: &str, page: u32) -> Result<PagedMangaList> {
        self.fetch_source_manga("POPULAR", source_id, page, None)
            .await
    }

    async fn latest(&self, source_id: &str, page: u32) -> Result<PagedMangaList> {
        self.fetch_source_manga("LATEST", source_id, page, None)
            .await
    }

    async fn fetch_chapters(
        &self,
        manga_id: &str,
        force_refresh: bool,
    ) -> Result<Vec<RemoteChapter>> {
        #[derive(Deserialize)]
        struct Cached {
            manga: Manga,
        }
        #[derive(Deserialize)]
        struct Manga {
            chapters: Chapters,
        }
        #[derive(Deserialize)]
        struct Chapters {
            nodes: Vec<RawChapter>,
        }
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "fetchChapters")]
            result: Payload,
        }
        #[derive(Deserialize)]
        struct Payload {
            chapters: Vec<RawChapter>,
        }
        #[derive(Deserialize)]
        struct RawChapter {
            id: i64,
            #[serde(rename = "mangaId")]
            manga_id: i64,
            name: String,
            #[serde(rename = "chapterNumber")]
            chapter_number: Option<f64>,
            scanlator: Option<String>,
            #[serde(rename = "uploadDate")]
            upload_date: Option<String>,
            url: String,
            #[serde(rename = "pageCount")]
            page_count: Option<i32>,
            #[serde(rename = "isDownloaded")]
            is_downloaded: bool,
            #[serde(rename = "isRead")]
            is_read: bool,
            #[serde(rename = "lastPageRead")]
            last_page_read: i32,
        }

        let numeric_id: i64 = manga_id
            .parse()
            .with_context(|| format!("Invalid Suwayomi mangaId: {manga_id}"))?;

        let variables = serde_json::json!({ "mangaId": numeric_id });
        let mut chapters = Vec::new();
        if !force_refresh {
            let cached: Cached = self.graphql(
                "query ($mangaId: Int!) { manga(id:$mangaId) { chapters { nodes {
                    id mangaId name chapterNumber scanlator uploadDate url pageCount isDownloaded isRead lastPageRead
                } } } }", variables.clone()
            ).await?;
            chapters = cached.manga.chapters.nodes;
        }
        if chapters.is_empty() {
            let resp: Resp = self.graphql(
                "mutation ($mangaId: Int!) { fetchChapters(input:{mangaId:$mangaId}) { chapters {
                    id mangaId name chapterNumber scanlator uploadDate url pageCount isDownloaded isRead lastPageRead
                } } }", variables
            ).await?;
            chapters = resp.result.chapters;
        }
        Ok(chapters
            .into_iter()
            .map(|c| RemoteChapter {
                id: c.id.to_string(),
                manga_id: c.manga_id.to_string(),
                name: c.name,
                chapter_number: c.chapter_number.filter(|n| *n >= 0.0),
                scanlator: c.scanlator.filter(|s| !s.trim().is_empty()),
                upload_date: c.upload_date.and_then(|s| s.parse::<i64>().ok()),
                url: c.url,
                page_count: c.page_count,
                is_downloaded: c.is_downloaded,
                is_read: c.is_read,
                last_page_read: c.last_page_read,
            })
            .collect())
    }
}

impl SuwayomiProvider {
    pub async fn fetch_page_urls(&self, chapter_id: &str) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "fetchChapterPages")]
            result: Payload,
        }
        #[derive(Deserialize)]
        struct Payload {
            pages: Vec<String>,
        }

        let numeric_id: i64 = chapter_id
            .parse()
            .with_context(|| format!("Invalid Suwayomi chapterId: {chapter_id}"))?;

        let resp: Resp = self
            .graphql(
                r#"
                mutation ($chapterId: Int!) {
                  fetchChapterPages(input: { chapterId: $chapterId }) {
                    pages
                  }
                }
                "#,
                serde_json::json!({ "chapterId": numeric_id }),
            )
            .await?;

        let origin = self.base_origin().await;
        Ok(resp
            .result
            .pages
            .into_iter()
            .map(|p| {
                if p.starts_with("http://") || p.starts_with("https://") {
                    p
                } else if p.starts_with('/') {
                    format!("{origin}{p}")
                } else {
                    format!("{origin}/{p}")
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::test_http::{read_request, write_response};
    use crate::paths::AppPaths;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn remote_mode_never_writes_flaresolverr_settings_and_reads_status_only() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cfg = AppSettings {
            engine_mode: "remote".into(),
            remote_suwayomi_url: format!("http://{addr}"),
            remote_suwayomi_auth_mode: "none".into(),
            flaresolverr_enabled: false,
            flaresolverr_url: "http://127.0.0.1:8191".into(),
            ..AppSettings::default()
        };
        let root = std::env::temp_dir().join(format!(
            "koosuto-remote-flare-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let paths = AppPaths::from_root(root.clone(), true).unwrap();
        let engine = EngineManager::new(paths, &cfg);
        let provider = SuwayomiProvider::new(engine);

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (_, _, body) = read_request(&mut stream).await;
            let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let query = doc["query"].as_str().unwrap();
            assert!(
                !query.contains("mutation") && !query.contains("setSettings"),
                "remote server must NEVER receive FlareSolverr mutations: {query}"
            );
            let reply = serde_json::json!({
                "data": {
                    "settings": {
                        "flareSolverrEnabled": true,
                        "flareSolverrUrl": "http://flaresolverr:8191"
                    }
                }
            });
            write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
        });

        // Must be a total no-op in remote mode (does not even connect to the server)
        provider.apply_flaresolverr_settings(&cfg).await.unwrap();

        // Read-only query should inspect remote FlareSolverr cleanly
        let remote = provider
            .get_remote_flaresolverr_status()
            .await
            .unwrap()
            .expect("remote FlareSolverr status");
        assert!(remote.enabled);
        assert_eq!(remote.url.as_deref(), Some("http://flaresolverr:8191"));

        server.await.unwrap();
        let _ = std::fs::remove_dir_all(root);
    }
}
