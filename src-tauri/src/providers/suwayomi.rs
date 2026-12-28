use crate::db::AppSettings;
use crate::engine::EngineManager;
use crate::flaresolverr::normalize_base_url;
use crate::providers::{PagedMangaList, RemoteChapter, RemoteManga, SourceInfo, SourceProvider};
use anyhow::{bail, Context, Result};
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
    http: reqwest::Client,
}

impl SuwayomiProvider {
    pub fn new(engine: EngineManager) -> Self {
        Self {
            engine,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(45))
                .build()
                .expect("Failed to create Suwayomi HTTP client"),
        }
    }

    async fn base_origin(&self) -> String {
        let gql = self.engine.graphql_url().await;
        gql.trim_end_matches("/api/graphql").to_string()
    }

    async fn resolve_asset_url(&self, maybe_rel: Option<String>) -> Option<String> {
        let raw = maybe_rel?;
        if raw.starts_with("http://") || raw.starts_with("https://") {
            Some(raw)
        } else {
            let origin = self.base_origin().await;
            if raw.starts_with('/') {
                Some(format!("{origin}{raw}"))
            } else {
                Some(format!("{origin}/{raw}"))
            }
        }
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
        let url = self.engine.graphql_url().await;
        let mut req = self
            .http
            .post(&url)
            .timeout(timeout)
            .json(&serde_json::json!({
                "query": query,
                "variables": variables,
            }));
        if let Some(auth) = self.engine.auth_header().await {
            req = req.header("Authorization", auth);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("Could not reach Suwayomi GraphQL at {url}"))?;

        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .context("Failed to decode Suwayomi GraphQL JSON")?;

        if let Some(errors) = body.get("errors").and_then(|e| e.as_array()) {
            if !errors.is_empty() {
                let msg = errors
                    .iter()
                    .filter_map(|e| e.get("message").and_then(|m| m.as_str()))
                    .collect::<Vec<_>>()
                    .join("; ");
                bail!("Suwayomi GraphQL error ({status}): {msg}");
            }
        }

        if !status.is_success() {
            bail!("Suwayomi GraphQL returned HTTP {status}");
        }

        let data = body
            .get("data")
            .cloned()
            .context("Suwayomi GraphQL response missing 'data'")?;
        serde_json::from_value(data).context("Failed to deserialize Suwayomi GraphQL response")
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

    /// Push FlareSolverr Cloudflare bypass settings to a running Suwayomi server live.
    /// Best-effort: server.conf is also written before engine start so restarts persist it.
    pub async fn apply_flaresolverr_settings(&self, settings: &AppSettings) -> Result<()> {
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
        let mut out = Vec::with_capacity(raw.len());
        for ext in raw {
            let icon = self.resolve_asset_url(ext.icon_url).await;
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

        let mut items = Vec::with_capacity(resp.result.mangas.len());
        for m in resp.result.mangas {
            let thumb = self.resolve_asset_url(m.thumbnail_url).await;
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

        let mut out = Vec::with_capacity(resp.sources.nodes.len());
        for s in resp.sources.nodes {
            let icon = self.resolve_asset_url(s.icon_url).await;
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

    async fn fetch_chapters(&self, manga_id: &str, _force_refresh: bool) -> Result<Vec<RemoteChapter>> {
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
        }

        let numeric_id: i64 = manga_id
            .parse()
            .with_context(|| format!("Invalid Suwayomi mangaId: {manga_id}"))?;

        let resp: Resp = self
            .graphql(
                r#"
                mutation ($mangaId: Int!) {
                  fetchChapters(input: { mangaId: $mangaId }) {
                    chapters {
                      id
                      mangaId
                      name
                      chapterNumber
                      scanlator
                      uploadDate
                      url
                      pageCount
                      isDownloaded
                    }
                  }
                }
                "#,
                serde_json::json!({ "mangaId": numeric_id }),
            )
            .await?;

        Ok(resp
            .result
            .chapters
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
            })
            .collect())
    }

    async fn fetch_page_urls(&self, chapter_id: &str) -> Result<Vec<String>> {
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
