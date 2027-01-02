use crate::trackers::{
    AniListSearchHit, TrackerAccount, TrackerMediaEntry, TrackerProgressMutation, TrackerProvider,
};
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListGenreStat {
    pub genre: String,
    pub count: i32,
    pub mean_score: f64,
    pub chapters_read: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListStatusStat {
    pub status: String,
    pub count: i32,
    pub chapters_read: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListCountryStat {
    pub country: String,
    pub count: i32,
    pub chapters_read: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListRelationItem {
    pub anilist_id: i64,
    pub relation_type: String,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub cover_url: Option<String>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub chapters: Option<i32>,
    pub is_adult: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListRecommendationItem {
    pub anilist_id: i64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub cover_url: Option<String>,
    pub average_score: Option<i32>,
    pub chapters: Option<i32>,
    pub status: Option<String>,
    pub is_adult: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListMediaDetails {
    pub anilist_id: i64,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub format: Option<String>,
    pub publication_status: Option<String>,
    pub average_score: Option<i32>,
    pub start_year: Option<i32>,
    pub chapters: Option<i32>,
    pub relations: Vec<AniListRelationItem>,
    pub recommendations: Vec<AniListRecommendationItem>,
    pub fetched_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListMangaStats {
    pub username: String,
    pub count: i32,
    pub chapters_read: i32,
    pub volumes_read: i32,
    pub mean_score: f64,
    pub genres: Vec<AniListGenreStat>,
    pub statuses: Vec<AniListStatusStat>,
    pub countries: Vec<AniListCountryStat>,
    pub fetched_at: String,
}

pub const ANILIST_GRAPHQL_URL: &str = "https://graphql.anilist.co";
pub const ANILIST_OAUTH_AUTHORIZE_URL: &str = "https://anilist.co/api/v2/oauth/authorize";
/// Public AniList OAuth client registered by Suwayomi-Server (redirects through
/// `https://suwayomi.org/tracker-oauth` back to our localhost callback via `state.redirectUrl`).
pub const SUWAYOMI_ANILIST_CLIENT_ID: &str = "16186";
pub const ANILIST_OAUTH_CALLBACK_PORT: u16 = 45781;
pub const ANILIST_OAUTH_REDIRECT_URI: &str = "http://127.0.0.1:45781/callback";

#[derive(Clone)]
pub struct AniListClient {
    http: reqwest::Client,
    graphql_url: String,
}

impl Default for AniListClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AniListClient {
    pub fn new() -> Self {
        Self::with_graphql_url(ANILIST_GRAPHQL_URL)
    }

    pub fn with_graphql_url(graphql_url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .user_agent(format!("Koosuto/{}", env!("CARGO_PKG_VERSION")))
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .expect("Failed to create AniList HTTP client"),
            graphql_url: graphql_url.into(),
        }
    }

    /// Build a Suwayomi-compatible AniList OAuth URL using Suwayomi's registered client
    /// (`client_id=16186`). AniList redirects to `suwayomi.org/tracker-oauth`, which parses
    /// `state.redirectUrl` and forwards the token back to our localhost callback listener.
    pub fn build_suwayomi_oauth_url(redirect_url: &str, nonce: &str) -> String {
        let state = serde_json::json!({
            "redirectUrl": redirect_url,
            "clientName": "Koosuto",
            "nonce": nonce,
        })
        .to_string();
        let mut url = Url::parse(ANILIST_OAUTH_AUTHORIZE_URL).expect("valid AniList authorize URL");
        url.query_pairs_mut()
            .append_pair("client_id", SUWAYOMI_ANILIST_CLIENT_ID)
            .append_pair("response_type", "token")
            .append_pair("state", &state);
        url.to_string()
    }

    /// Build an Implicit Grant URL for a user-supplied custom AniList Developer Client ID
    /// registered with `http://127.0.0.1:45781/callback`.
    pub fn build_custom_oauth_url(client_id: &str, nonce: &str) -> String {
        let mut url = Url::parse(ANILIST_OAUTH_AUTHORIZE_URL).expect("valid AniList authorize URL");
        url.query_pairs_mut()
            .append_pair("client_id", client_id.trim())
            .append_pair("response_type", "token")
            .append_pair("state", nonce);
        url.to_string()
    }

    async fn post_graphql<T: for<'de> Deserialize<'de>>(
        &self,
        token: Option<&str>,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T> {
        let mut req = self.http.post(&self.graphql_url).json(&serde_json::json!({
            "query": query,
            "variables": variables,
        }));

        if let Some(t) = token {
            if !t.trim().is_empty() {
                req = req.bearer_auth(t.trim());
            }
        }

        let resp = req
            .send()
            .await
            .context("Failed to contact AniList GraphQL API")?;

        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .context("Failed to parse AniList GraphQL JSON response")?;

        if let Some(errors) = body.get("errors").and_then(|e| e.as_array()) {
            if !errors.is_empty() {
                let msg = errors
                    .iter()
                    .filter_map(|e| e.get("message").and_then(|m| m.as_str()))
                    .collect::<Vec<_>>()
                    .join("; ");
                bail!("AniList API error ({status}): {msg}");
            }
        }

        if !status.is_success() {
            bail!("AniList API returned HTTP {status}");
        }

        let data = body
            .get("data")
            .cloned()
            .context("AniList GraphQL response missing 'data' field")?;

        serde_json::from_value(data).context("Failed to deserialize AniList GraphQL payload")
    }

    /// Fetch the signed-in user's cloud-synced AniList Manga Statistics (follows you across devices!).
    pub async fn fetch_manga_statistics(&self, token: &str) -> Result<AniListMangaStats> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Viewer")]
            viewer: RawStatsUserNode,
        }

        let query = r#"
        query {
          Viewer {
            name
            statistics {
              manga {
                count
                chaptersRead
                volumesRead
                meanScore
                genres(limit: 10, sort: [COUNT_DESC]) {
                  genre
                  count
                  meanScore
                  chaptersRead
                }
                statuses {
                  status
                  count
                  chaptersRead
                }
                countries {
                  country
                  count
                  chaptersRead
                }
              }
            }
          }
        }
        "#;

        let resp: Resp = self
            .post_graphql(Some(token), query, serde_json::json!({}))
            .await?;

        Ok(resp.viewer.into_stats())
    }

    /// Fetch public AniList Manga Statistics for a user ID without requiring a direct OAuth token
    /// (used when AniList is linked through a remote Suwayomi server).
    pub async fn fetch_manga_statistics_by_user_id(
        &self,
        user_id: i64,
    ) -> Result<AniListMangaStats> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "User")]
            user: RawStatsUserNode,
        }

        let query = r#"
        query ($id: Int!) {
          User(id: $id) {
            name
            statistics {
              manga {
                count
                chaptersRead
                volumesRead
                meanScore
                genres(limit: 10, sort: [COUNT_DESC]) {
                  genre
                  count
                  meanScore
                  chaptersRead
                }
                statuses {
                  status
                  count
                  chaptersRead
                }
                countries {
                  country
                  count
                  chaptersRead
                }
              }
            }
          }
        }
        "#;

        let resp: Resp = self
            .post_graphql(None, query, serde_json::json!({ "id": user_id }))
            .await?;

        Ok(resp.user.into_stats())
    }

    /// Resolve a public AniList user profile from one of their AniList `MediaList` entry IDs
    /// (exposed as `libraryId` on Suwayomi's AniList track records). Returns `Ok(None)` when
    /// the entry is private or no longer exists.
    pub async fn fetch_user_by_media_list_id(
        &self,
        media_list_id: i64,
    ) -> Result<Option<TrackerAccount>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "MediaList")]
            media_list: Option<MediaListNode>,
        }
        #[derive(Deserialize)]
        struct MediaListNode {
            user: Option<RawPublicUserNode>,
        }

        let query = r#"
        query ($id: Int!) {
          MediaList(id: $id) {
            user {
              id
              name
              avatar { large medium }
            }
          }
        }
        "#;

        match self
            .post_graphql::<Resp>(None, query, serde_json::json!({ "id": media_list_id }))
            .await
        {
            Ok(resp) => Ok(resp
                .media_list
                .and_then(|m| m.user)
                .map(|u| u.into_account("suwayomi"))),
            Err(err)
                if err.to_string().contains("Not Found") || err.to_string().contains("Private") =>
            {
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }

    /// Fetch a public AniList profile by numeric user ID (no OAuth token required).
    pub async fn fetch_public_user_by_id(&self, user_id: i64) -> Result<Option<TrackerAccount>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "User")]
            user: Option<RawPublicUserNode>,
        }

        let query = r#"
        query ($id: Int!) {
          User(id: $id) {
            id
            name
            avatar { large medium }
          }
        }
        "#;

        match self
            .post_graphql::<Resp>(None, query, serde_json::json!({ "id": user_id }))
            .await
        {
            Ok(resp) => Ok(resp.user.map(|u| u.into_account("suwayomi"))),
            Err(err) if err.to_string().contains("Not Found") => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Fetch a manga's canonical titles by AniList ID without requiring auth
    /// (used when a user pastes an AniList URL or ID to bind a title with a different name).
    pub async fn fetch_media_titles_by_id(
        &self,
        anilist_id: i64,
    ) -> Result<Option<(String, Option<String>)>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Media")]
            media: Option<MediaTitleNode>,
        }
        #[derive(Deserialize)]
        struct MediaTitleNode {
            title: RawMediaTitles,
        }
        #[derive(Deserialize)]
        struct RawMediaTitles {
            romaji: Option<String>,
            english: Option<String>,
            native: Option<String>,
        }

        let query = r#"
        query ($id: Int!) {
          Media(id: $id, type: MANGA) {
            title { romaji english native }
          }
        }
        "#;

        match self
            .post_graphql::<Resp>(None, query, serde_json::json!({ "id": anilist_id }))
            .await
        {
            Ok(resp) => Ok(resp.media.and_then(|m| {
                let primary = m
                    .title
                    .romaji
                    .or_else(|| m.title.english.clone())
                    .or(m.title.native)?;
                Some((primary, m.title.english))
            })),
            Err(err) if err.to_string().contains("Not Found") => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Fetch a public AniList profile by username (no OAuth token required).
    pub async fn fetch_public_user_by_name(&self, username: &str) -> Result<TrackerAccount> {
        let name = username.trim();
        if name.is_empty() {
            bail!("AniList username cannot be empty.");
        }
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "User")]
            user: Option<RawPublicUserNode>,
        }

        let query = r#"
        query ($name: String!) {
          User(name: $name) {
            id
            name
            avatar { large medium }
          }
        }
        "#;

        let resp: Resp = self
            .post_graphql(None, query, serde_json::json!({ "name": name }))
            .await?;

        resp.user
            .map(|u| u.into_account("suwayomi"))
            .with_context(|| format!("AniList user '{name}' not found"))
    }

    /// Fetch rich editorial metadata (synopsis, genres, publication status, relations & recommendations)
    /// for a single AniList manga ID.
    pub async fn fetch_media_details(
        &self,
        token: Option<&str>,
        anilist_id: i64,
    ) -> Result<AniListMediaDetails> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Media")]
            media: MediaNode,
        }
        #[derive(Deserialize)]
        struct MediaNode {
            id: i64,
            description: Option<String>,
            genres: Option<Vec<String>>,
            format: Option<String>,
            status: Option<String>,
            #[serde(rename = "averageScore")]
            average_score: Option<i32>,
            #[serde(rename = "startDate")]
            start_date: Option<StartDateNode>,
            chapters: Option<i32>,
            relations: Option<RelationsEdgeList>,
            recommendations: Option<RecNodes>,
        }
        #[derive(Deserialize)]
        struct StartDateNode {
            year: Option<i32>,
        }
        #[derive(Deserialize)]
        struct RelationsEdgeList {
            edges: Option<Vec<RelationEdge>>,
        }
        #[derive(Deserialize)]
        struct RelationEdge {
            #[serde(rename = "relationType")]
            relation_type: Option<String>,
            node: Option<BriefMediaNode>,
        }
        #[derive(Deserialize)]
        struct RecNodes {
            nodes: Option<Vec<RecNode>>,
        }
        #[derive(Deserialize)]
        struct RecNode {
            #[serde(rename = "mediaRecommendation")]
            media_recommendation: Option<BriefMediaNode>,
        }
        #[derive(Deserialize)]
        struct BriefMediaNode {
            id: i64,
            #[serde(rename = "type")]
            media_type: Option<String>,
            format: Option<String>,
            status: Option<String>,
            chapters: Option<i32>,
            #[serde(rename = "averageScore")]
            average_score: Option<i32>,
            #[serde(rename = "isAdult")]
            is_adult: Option<bool>,
            title: BriefTitle,
            #[serde(rename = "coverImage")]
            cover_image: Option<BriefCover>,
        }
        #[derive(Deserialize)]
        struct BriefTitle {
            romaji: Option<String>,
            english: Option<String>,
        }
        #[derive(Deserialize)]
        struct BriefCover {
            large: Option<String>,
            medium: Option<String>,
        }

        let query = r#"
        query ($id: Int!) {
          Media(id: $id, type: MANGA) {
            id
            description(asHtml: false)
            genres
            format
            status
            averageScore
            startDate { year }
            chapters
            relations {
              edges {
                relationType
                node {
                  id
                  type
                  format
                  status
                  chapters
                  averageScore
                  isAdult
                  title { romaji english }
                  coverImage { large medium }
                }
              }
            }
            recommendations(page: 1, perPage: 8, sort: [RATING_DESC]) {
              nodes {
                mediaRecommendation {
                  id
                  type
                  format
                  status
                  chapters
                  averageScore
                  isAdult
                  title { romaji english }
                  coverImage { large medium }
                }
              }
            }
          }
        }
        "#;

        let resp: Resp = self
            .post_graphql(token, query, serde_json::json!({ "id": anilist_id }))
            .await?;

        let m = resp.media;
        let description = m
            .description
            .map(|d| strip_anilist_html(&d))
            .filter(|s| !s.is_empty());

        let relations = m
            .relations
            .and_then(|r| r.edges)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|edge| {
                let node = edge.node?;
                if node.media_type.as_deref() != Some("MANGA") {
                    return None;
                }
                let romaji = node
                    .title
                    .romaji
                    .or_else(|| node.title.english.clone())
                    .unwrap_or_else(|| format!("AniList #{}", node.id));
                Some(AniListRelationItem {
                    anilist_id: node.id,
                    relation_type: edge.relation_type.unwrap_or_else(|| "RELATED".to_string()),
                    title_romaji: romaji,
                    title_english: node.title.english,
                    cover_url: node.cover_image.and_then(|c| c.large.or(c.medium)),
                    format: node.format,
                    status: node.status,
                    chapters: node.chapters,
                    is_adult: node.is_adult.unwrap_or(false),
                })
            })
            .take(8)
            .collect();

        let recommendations = m
            .recommendations
            .and_then(|r| r.nodes)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| {
                let node = n.media_recommendation?;
                if node.media_type.as_deref() != Some("MANGA") {
                    return None;
                }
                let romaji = node
                    .title
                    .romaji
                    .or_else(|| node.title.english.clone())
                    .unwrap_or_else(|| format!("AniList #{}", node.id));
                Some(AniListRecommendationItem {
                    anilist_id: node.id,
                    title_romaji: romaji,
                    title_english: node.title.english,
                    cover_url: node.cover_image.and_then(|c| c.large.or(c.medium)),
                    average_score: node.average_score,
                    chapters: node.chapters,
                    status: node.status,
                    is_adult: node.is_adult.unwrap_or(false),
                })
            })
            .take(6)
            .collect();

        Ok(AniListMediaDetails {
            anilist_id: m.id,
            description,
            genres: m.genres.unwrap_or_default(),
            format: m.format,
            publication_status: m.status,
            average_score: m.average_score,
            start_year: m.start_date.and_then(|d| d.year),
            chapters: m.chapters,
            relations,
            recommendations,
            fetched_at: chrono::Utc::now().to_rfc3339(),
        })
    }

    /// Fetch the signed-in user's configured AniList custom manga list names.
    pub async fn fetch_custom_list_names(&self, token: &str) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Viewer")]
            viewer: ViewerNode,
        }
        #[derive(Deserialize)]
        struct ViewerNode {
            #[serde(rename = "mediaListOptions")]
            media_list_options: Option<OptionsNode>,
        }
        #[derive(Deserialize)]
        struct OptionsNode {
            #[serde(rename = "mangaList")]
            manga_list: Option<MangaListNode>,
        }
        #[derive(Deserialize)]
        struct MangaListNode {
            #[serde(rename = "customLists")]
            custom_lists: Option<Vec<String>>,
        }

        let resp: Resp = self
            .post_graphql(
                Some(token),
                r#"query { Viewer { mediaListOptions { mangaList { customLists } } } }"#,
                serde_json::json!({}),
            )
            .await?;

        Ok(resp
            .viewer
            .media_list_options
            .and_then(|o| o.manga_list)
            .and_then(|m| m.custom_lists)
            .unwrap_or_default())
    }

    /// Assign custom AniList lists on a manga entry.
    pub async fn save_custom_lists(
        &self,
        token: &str,
        media_id: i64,
        custom_lists: &[String],
    ) -> Result<()> {
        let query = r#"
        mutation ($mediaId: Int!, $customLists: [String]) {
          SaveMediaListEntry(mediaId: $mediaId, customLists: $customLists) {
            id
          }
        }
        "#;

        let _: serde_json::Value = self
            .post_graphql(
                Some(token),
                query,
                serde_json::json!({
                    "mediaId": media_id,
                    "customLists": custom_lists,
                }),
            )
            .await?;
        Ok(())
    }
}

fn strip_anilist_html(raw: &str) -> String {
    let with_newlines = raw
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</p>", "\n\n");
    let mut out = String::with_capacity(with_newlines.len());
    let mut in_tag = false;
    for ch in with_newlines.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&apos;", "'");

    // Collapse excessive blank lines
    let mut lines = Vec::new();
    let mut empty_run = 0;
    for line in decoded.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            empty_run += 1;
            if empty_run <= 1 && !lines.is_empty() {
                lines.push("");
            }
        } else {
            empty_run = 0;
            lines.push(trimmed);
        }
    }
    lines.join("\n").trim().to_string()
}

#[async_trait]
impl TrackerProvider for AniListClient {
    fn tracker_name(&self) -> &'static str {
        "AniList"
    }

    async fn fetch_viewer(&self, token: &str) -> Result<TrackerAccount> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Viewer")]
            viewer: RawPublicUserNode,
        }

        let resp: Resp = self
            .post_graphql(
                Some(token),
                r#"query { Viewer { id name avatar { large medium } } }"#,
                serde_json::json!({}),
            )
            .await?;

        Ok(resp.viewer.into_account("direct"))
    }

    async fn fetch_manga_lists(&self, token: &str, user_id: i64) -> Result<Vec<TrackerMediaEntry>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "MediaListCollection")]
            collection: MediaListCollection,
        }
        #[derive(Deserialize)]
        struct MediaListCollection {
            lists: Vec<MediaListGroup>,
        }
        #[derive(Deserialize)]
        struct MediaListGroup {
            name: String,
            #[serde(rename = "isCustomList")]
            is_custom_list: Option<bool>,
            entries: Vec<MediaListItem>,
        }
        #[derive(Deserialize)]
        struct MediaListItem {
            status: Option<String>,
            progress: Option<i32>,
            score: Option<f64>,
            #[serde(rename = "updatedAt")]
            updated_at: Option<i64>,
            media: MediaNode,
        }
        #[derive(Deserialize)]
        struct MediaNode {
            id: i64,
            title: TitleNode,
            synonyms: Option<Vec<String>>,
            #[serde(rename = "coverImage")]
            cover_image: Option<CoverNode>,
            chapters: Option<i32>,
            #[serde(rename = "countryOfOrigin")]
            country_of_origin: Option<String>,
            #[serde(rename = "isAdult")]
            is_adult: Option<bool>,
        }
        #[derive(Deserialize)]
        struct TitleNode {
            romaji: Option<String>,
            english: Option<String>,
            native: Option<String>,
        }
        #[derive(Deserialize)]
        struct CoverNode {
            large: Option<String>,
            #[serde(rename = "extraLarge")]
            extra_large: Option<String>,
        }

        let query = r#"
        query ($userId: Int!) {
          MediaListCollection(userId: $userId, type: MANGA) {
            lists {
              name
              isCustomList
              entries {
                status
                progress
                score(format: POINT_10_DECIMAL)
                updatedAt
                media {
                  id
                  title { romaji english native }
                  synonyms
                  coverImage { large extraLarge }
                  chapters
                  countryOfOrigin
                  isAdult
                }
              }
            }
          }
        }
        "#;

        let resp: Resp = self
            .post_graphql(Some(token), query, serde_json::json!({ "userId": user_id }))
            .await?;

        // Deduplicate entries that appear in both a standard list and one or more custom lists
        let mut by_id: HashMap<i64, TrackerMediaEntry> = HashMap::new();

        for group in resp.collection.lists {
            let is_custom = group.is_custom_list.unwrap_or(false);
            for item in group.entries {
                let media_id = item.media.id;
                if let Some(existing) = by_id.get_mut(&media_id) {
                    if is_custom && !existing.custom_lists.contains(&group.name) {
                        existing.custom_lists.push(group.name.clone());
                    }
                    continue;
                }

                let romaji = item
                    .media
                    .title
                    .romaji
                    .or_else(|| item.media.title.english.clone())
                    .or_else(|| item.media.title.native.clone())
                    .unwrap_or_else(|| format!("AniList #{media_id}"));

                let cover = item
                    .media
                    .cover_image
                    .and_then(|c| c.large.or(c.extra_large));

                let mut custom_lists = Vec::new();
                if is_custom {
                    custom_lists.push(group.name.clone());
                }

                by_id.insert(
                    media_id,
                    TrackerMediaEntry {
                        anilist_id: media_id,
                        title_romaji: romaji,
                        title_english: item.media.title.english,
                        title_native: item.media.title.native,
                        synonyms: item.media.synonyms.unwrap_or_default(),
                        cover_url: cover,
                        status: item.status.unwrap_or_else(|| "PLANNING".to_string()),
                        progress: item.progress.unwrap_or(0),
                        total_chapters: item.media.chapters,
                        score: item.score.filter(|s| *s > 0.0),
                        country_of_origin: item.media.country_of_origin,
                        is_adult: item.media.is_adult.unwrap_or(false),
                        custom_lists,
                        updated_at: item.updated_at,
                    },
                );
            }
        }

        Ok(by_id.into_values().collect())
    }

    async fn save_progress(&self, token: &str, mutation: &TrackerProgressMutation) -> Result<()> {
        let query = r#"
        mutation (
          $mediaId: Int!,
          $status: MediaListStatus,
          $progress: Int,
          $score: Float,
          $startedAt: FuzzyDateInput,
          $completedAt: FuzzyDateInput
        ) {
          SaveMediaListEntry(
            mediaId: $mediaId,
            status: $status,
            progress: $progress,
            score: $score,
            startedAt: $startedAt,
            completedAt: $completedAt
          ) {
            id
            status
            progress
          }
        }
        "#;

        let mut vars = serde_json::Map::new();
        vars.insert("mediaId".into(), serde_json::json!(mutation.media_id));
        vars.insert("progress".into(), serde_json::json!(mutation.progress));
        if let Some(status) = &mutation.status {
            vars.insert("status".into(), serde_json::json!(status));
        }
        if let Some(score) = mutation.score {
            vars.insert("score".into(), serde_json::json!(score));
        }
        if let Some(started) = &mutation.started_at {
            vars.insert("startedAt".into(), serde_json::json!(started));
        }
        if let Some(completed) = &mutation.completed_at {
            vars.insert("completedAt".into(), serde_json::json!(completed));
        }

        let _: serde_json::Value = self
            .post_graphql(Some(token), query, serde_json::Value::Object(vars))
            .await?;
        Ok(())
    }

    async fn fetch_remote_progress(
        &self,
        token: &str,
        user_id: i64,
        media_id: i64,
    ) -> Result<Option<i32>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "MediaList")]
            media_list: Option<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            progress: Option<i32>,
        }

        let query = r#"
        query ($userId: Int!, $mediaId: Int!) {
          MediaList(userId: $userId, mediaId: $mediaId) {
            progress
          }
        }
        "#;

        match self
            .post_graphql::<Resp>(
                Some(token),
                query,
                serde_json::json!({ "userId": user_id, "mediaId": media_id }),
            )
            .await
        {
            Ok(resp) => Ok(resp.media_list.and_then(|m| m.progress)),
            Err(err) if err.to_string().contains("Not Found") => Ok(None),
            Err(err) => Err(err),
        }
    }

    async fn search_manga(
        &self,
        token: Option<&str>,
        query_str: &str,
    ) -> Result<Vec<AniListSearchHit>> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Page")]
            page: PageNode,
        }
        #[derive(Deserialize)]
        struct PageNode {
            media: Vec<MediaNode>,
        }
        #[derive(Deserialize)]
        struct MediaNode {
            id: i64,
            title: TitleNode,
            synonyms: Option<Vec<String>>,
            #[serde(rename = "coverImage")]
            cover_image: Option<CoverNode>,
            chapters: Option<i32>,
            status: Option<String>,
            #[serde(rename = "countryOfOrigin")]
            country_of_origin: Option<String>,
            #[serde(rename = "isAdult")]
            is_adult: Option<bool>,
            #[serde(rename = "averageScore")]
            average_score: Option<i32>,
        }
        #[derive(Deserialize)]
        struct TitleNode {
            romaji: Option<String>,
            english: Option<String>,
            native: Option<String>,
        }
        #[derive(Deserialize)]
        struct CoverNode {
            large: Option<String>,
            medium: Option<String>,
        }

        let query = r#"
        query ($search: String!) {
          Page(page: 1, perPage: 15) {
            media(search: $search, type: MANGA, sort: SEARCH_MATCH) {
              id
              title { romaji english native }
              synonyms
              coverImage { large medium }
              chapters
              status
              countryOfOrigin
              isAdult
              averageScore
            }
          }
        }
        "#;

        let resp: Resp = self
            .post_graphql(token, query, serde_json::json!({ "search": query_str }))
            .await?;

        Ok(resp
            .page
            .media
            .into_iter()
            .map(|m| AniListSearchHit {
                anilist_id: m.id,
                title_romaji: m
                    .title
                    .romaji
                    .or_else(|| m.title.english.clone())
                    .unwrap_or_else(|| format!("AniList #{}", m.id)),
                title_english: m.title.english,
                title_native: m.title.native,
                synonyms: m.synonyms.unwrap_or_default(),
                cover_url: m.cover_image.and_then(|c| c.large.or(c.medium)),
                chapters: m.chapters,
                status: m.status,
                country_of_origin: m.country_of_origin,
                is_adult: m.is_adult.unwrap_or(false),
                average_score: m.average_score,
            })
            .collect())
    }
}

impl AniListClient {
    /// Browse AniList manga discovery feeds (`trending` | `popular` | `top`) without requiring login.
    pub async fn discover_manga(
        &self,
        token: Option<&str>,
        mode: &str,
        page: u32,
    ) -> Result<(Vec<AniListSearchHit>, bool)> {
        #[derive(Deserialize)]
        struct Resp {
            #[serde(rename = "Page")]
            page: PageNode,
        }
        #[derive(Deserialize)]
        struct PageNode {
            #[serde(rename = "pageInfo")]
            page_info: PageInfo,
            media: Vec<MediaNode>,
        }
        #[derive(Deserialize)]
        struct PageInfo {
            #[serde(rename = "hasNextPage")]
            has_next_page: bool,
        }
        #[derive(Deserialize)]
        struct MediaNode {
            id: i64,
            title: TitleNode,
            synonyms: Option<Vec<String>>,
            #[serde(rename = "coverImage")]
            cover_image: Option<CoverNode>,
            chapters: Option<i32>,
            status: Option<String>,
            #[serde(rename = "countryOfOrigin")]
            country_of_origin: Option<String>,
            #[serde(rename = "isAdult")]
            is_adult: Option<bool>,
            #[serde(rename = "averageScore")]
            average_score: Option<i32>,
        }
        #[derive(Deserialize)]
        struct TitleNode {
            romaji: Option<String>,
            english: Option<String>,
            native: Option<String>,
        }
        #[derive(Deserialize)]
        struct CoverNode {
            large: Option<String>,
            medium: Option<String>,
        }

        let sort = match mode {
            "popular" => "POPULARITY_DESC",
            "top" => "SCORE_DESC",
            _ => "TRENDING_DESC",
        };
        let query = r#"
        query ($page: Int!, $sort: [MediaSort!]) {
          Page(page: $page, perPage: 24) {
            pageInfo { hasNextPage }
            media(type: MANGA, sort: $sort, isAdult: false) {
              id
              title { romaji english native }
              synonyms
              coverImage { large medium }
              chapters
              status
              countryOfOrigin
              isAdult
              averageScore
            }
          }
        }
        "#;
        let resp: Resp = self
            .post_graphql(
                token,
                query,
                serde_json::json!({ "page": page.max(1), "sort": [sort] }),
            )
            .await?;
        let hits = resp
            .page
            .media
            .into_iter()
            .map(|m| AniListSearchHit {
                anilist_id: m.id,
                title_romaji: m
                    .title
                    .romaji
                    .or_else(|| m.title.english.clone())
                    .unwrap_or_else(|| format!("AniList #{}", m.id)),
                title_english: m.title.english,
                title_native: m.title.native,
                synonyms: m.synonyms.unwrap_or_default(),
                cover_url: m.cover_image.and_then(|c| c.large.or(c.medium)),
                chapters: m.chapters,
                status: m.status,
                country_of_origin: m.country_of_origin,
                is_adult: m.is_adult.unwrap_or(false),
                average_score: m.average_score,
            })
            .collect();
        Ok((hits, resp.page.page_info.has_next_page))
    }
}

#[derive(Deserialize)]
struct RawPublicUserNode {
    id: i64,
    name: String,
    avatar: Option<RawAvatarNode>,
}

#[derive(Deserialize)]
struct RawAvatarNode {
    large: Option<String>,
    medium: Option<String>,
}

impl RawPublicUserNode {
    fn into_account(self, source: &str) -> TrackerAccount {
        TrackerAccount {
            viewer_id: self.id,
            username: self.name,
            avatar_url: self.avatar.and_then(|a| a.large.or(a.medium)),
            updated_at: chrono::Utc::now().to_rfc3339(),
            source: source.to_string(),
        }
    }
}

#[derive(Deserialize)]
struct RawStatsUserNode {
    name: String,
    statistics: RawStatisticsNode,
}

#[derive(Deserialize)]
struct RawStatisticsNode {
    manga: RawMangaStatsNode,
}

#[derive(Deserialize)]
struct RawMangaStatsNode {
    count: i32,
    #[serde(rename = "chaptersRead")]
    chapters_read: i32,
    #[serde(rename = "volumesRead")]
    volumes_read: i32,
    #[serde(rename = "meanScore")]
    mean_score: f64,
    genres: Option<Vec<RawGenreStat>>,
    statuses: Option<Vec<RawStatusStat>>,
    countries: Option<Vec<RawCountryStat>>,
}

#[derive(Deserialize)]
struct RawGenreStat {
    genre: String,
    count: i32,
    #[serde(rename = "meanScore")]
    mean_score: f64,
    #[serde(rename = "chaptersRead")]
    chapters_read: i32,
}

#[derive(Deserialize)]
struct RawStatusStat {
    status: String,
    count: i32,
    #[serde(rename = "chaptersRead")]
    chapters_read: i32,
}

#[derive(Deserialize)]
struct RawCountryStat {
    country: String,
    count: i32,
    #[serde(rename = "chaptersRead")]
    chapters_read: i32,
}

impl RawStatsUserNode {
    fn into_stats(self) -> AniListMangaStats {
        let m = self.statistics.manga;
        AniListMangaStats {
            username: self.name,
            count: m.count,
            chapters_read: m.chapters_read,
            volumes_read: m.volumes_read,
            mean_score: m.mean_score,
            genres: m
                .genres
                .unwrap_or_default()
                .into_iter()
                .map(|g| AniListGenreStat {
                    genre: g.genre,
                    count: g.count,
                    mean_score: g.mean_score,
                    chapters_read: g.chapters_read,
                })
                .collect(),
            statuses: m
                .statuses
                .unwrap_or_default()
                .into_iter()
                .map(|s| AniListStatusStat {
                    status: s.status,
                    count: s.count,
                    chapters_read: s.chapters_read,
                })
                .collect(),
            countries: m
                .countries
                .unwrap_or_default()
                .into_iter()
                .map(|c| AniListCountryStat {
                    country: c.country,
                    count: c.count,
                    chapters_read: c.chapters_read,
                })
                .collect(),
            fetched_at: chrono::Utc::now().to_rfc3339(),
        }
    }
}

/// Extract an AniList manga ID from a URL (`https://anilist.co/manga/30002/...`),
/// an explicit `#30002` / `id:30002` prefix, or a standalone 4+ digit numeric ID
/// (short numbers like "86" stay title searches).
pub fn parse_anilist_manga_id(input: &str) -> Option<i64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(parsed) = Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host == "anilist.co" || host.ends_with(".anilist.co") {
            let mut segs = parsed.path_segments()?;
            while let Some(seg) = segs.next() {
                if seg.eq_ignore_ascii_case("manga") {
                    if let Some(id_seg) = segs.next() {
                        return id_seg.parse::<i64>().ok().filter(|id| *id > 0);
                    }
                }
            }
        }
        return None;
    }

    let explicit = trimmed
        .strip_prefix("id:")
        .or_else(|| trimmed.strip_prefix("ID:"))
        .or_else(|| trimmed.strip_prefix('#'));
    if let Some(rest) = explicit {
        return rest.trim().parse::<i64>().ok().filter(|id| *id > 0);
    }

    if trimmed.len() >= 4 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return trimmed.parse::<i64>().ok().filter(|id| *id > 0);
    }

    None
}

/// Extract an AniList access token from either a raw JWT/token string or a pasted callback URL
/// (supporting both `?access_token=...` query parameters and `#access_token=...` fragments).
pub fn extract_access_token(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(parsed) = Url::parse(trimmed) {
        if let Some((_, tok)) = parsed
            .query_pairs()
            .find(|(k, v)| k == "access_token" && !v.trim().is_empty())
        {
            return Some(tok.trim().to_string());
        }
        if let Some(frag) = parsed.fragment() {
            for (k, v) in url::form_urlencoded::parse(frag.as_bytes()) {
                if k == "access_token" && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
        return None;
    }

    if trimmed.contains("access_token=") {
        let candidate = trimmed.trim_start_matches(['?', '#']);
        for (k, v) in url::form_urlencoded::parse(candidate.as_bytes()) {
            if k == "access_token" && !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
        return None;
    }

    Some(trimmed.to_string())
}

fn generate_oauth_nonce() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let mut hasher = Sha256::new();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    hasher.update(now.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    // Mix in OS random bytes when available, plus HashMap RandomState fallback.
    #[cfg(unix)]
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let mut buf = [0u8; 16];
        if std::io::Read::read_exact(&mut f, &mut buf).is_ok() {
            hasher.update(buf);
        }
    }
    use std::hash::{BuildHasher, Hasher};
    let rs = std::collections::hash_map::RandomState::new();
    let mut h = rs.build_hasher();
    h.write_u64(now as u64);
    hasher.update(h.finish().to_le_bytes());
    let digest = hasher.finalize();
    digest[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

fn verify_state_nonce(state: Option<&str>, expected_nonce: &str) -> bool {
    let Some(raw) = state.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if raw == expected_nonce {
        return true;
    }
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("nonce")?.as_str().map(|n| n == expected_nonce))
        .unwrap_or(false)
}

async fn read_http_request(socket: &mut TcpStream) -> Option<(String, String)> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;

    loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(5), socket.read(&mut chunk))
            .await
            .ok()?
            .ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 64 * 1024 {
            return None;
        }
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_length = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if buf.len() >= end + content_length {
                break;
            }
        }
    }

    let end = header_end?;
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let body_end = (end + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[end..body_end]).to_string();
    Some((head, body))
}

async fn write_html_response(socket: &mut TcpStream, status: &str, html: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = socket.write_all(resp.as_bytes()).await;
    let _ = socket.shutdown().await;
}

fn render_status_html(title: &str, message: &str, strip_url: bool) -> String {
    let cleanup = if strip_url {
        "<script>try{history.replaceState(null,'','/callback')}catch(e){}</script>"
    } else {
        ""
    };
    format!(
        r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Koosuto — AniList Sign-In</title>
<style>body{{font-family:system-ui,-apple-system,sans-serif;background:#16181d;color:#eef1f6;display:flex;align-items:center;justify-content:center;height:100vh;margin:0}}
.card{{background:#1f232b;border:1px solid #2e3440;border-radius:12px;padding:24px 28px;max-width:440px;text-align:center}}
h2{{margin:0 0 8px;font-size:18px}}p{{margin:0;color:#b4bcc9;font-size:14px;line-height:1.5}}</style>
</head>
<body>
<div class="card">
  <h2>{title}</h2>
  <p>{message}</p>
</div>
{cleanup}
</body>
</html>"#
    )
}

/// Active localhost OAuth listener bound before opening the browser.
pub struct LocalOAuthSession {
    listener: TcpListener,
    nonce: String,
    require_state: bool,
}

impl LocalOAuthSession {
    /// Bind an ephemeral localhost port (`127.0.0.1:0`) and build the Suwayomi-compatible
    /// 1-click AniList OAuth URL (no custom client ID or PIN page required).
    pub async fn bind_suwayomi() -> Result<(String, Self)> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("Could not bind localhost OAuth callback port.")?;
        let port = listener.local_addr()?.port();
        let redirect_url = format!("http://127.0.0.1:{port}/callback");
        let nonce = generate_oauth_nonce();
        let auth_url = AniListClient::build_suwayomi_oauth_url(&redirect_url, &nonce);
        Ok((
            auth_url,
            Self {
                listener,
                nonce,
                require_state: true,
            },
        ))
    }

    /// Bind the static localhost port (`127.0.0.1:45781`) for a custom AniList Developer Client ID.
    pub async fn bind_custom(client_id: &str) -> Result<(String, Self)> {
        let listener = TcpListener::bind(("127.0.0.1", ANILIST_OAUTH_CALLBACK_PORT))
            .await
            .with_context(|| {
                format!(
                    "Could not bind localhost OAuth port {ANILIST_OAUTH_CALLBACK_PORT}. Close any other login flow or use the default 1-click Sign in with AniList button."
                )
            })?;
        let nonce = generate_oauth_nonce();
        let auth_url = AniListClient::build_custom_oauth_url(client_id, &nonce);
        Ok((
            auth_url,
            Self {
                listener,
                nonce,
                // AniList preserves `state` on implicit grant, though older/custom redirects may omit it.
                require_state: false,
            },
        ))
    }

    /// Wait for the OAuth callback (supporting both `?access_token=...` query parameters from
    /// `suwayomi.org/tracker-oauth` and `#access_token=...` fragments from direct redirects).
    pub async fn await_token(self, mut cancel: oneshot::Receiver<()>) -> Result<String> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);

        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                bail!("Timed out waiting for AniList browser sign-in (5 minutes).");
            }

            let accepted = tokio::select! {
                _ = &mut cancel => bail!("Sign-in was superseded by a new login attempt."),
                res = tokio::time::timeout(remaining, self.listener.accept()) => res,
            };

            let Ok(Ok((mut socket, _))) = accepted else {
                bail!("Timed out waiting for AniList OAuth redirect.");
            };

            let Some((head, body)) = read_http_request(&mut socket).await else {
                continue;
            };
            let first_line = head.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("");
            let target = parts.next().unwrap_or("");

            if method == "GET" && target.starts_with("/callback") {
                if let Ok(parsed) = Url::parse(&format!("http://127.0.0.1{target}")) {
                    let params: HashMap<String, String> = parsed
                        .query_pairs()
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();

                    if let Some(err) = params.get("error") {
                        let desc = params
                            .get("error_description")
                            .map(String::as_str)
                            .unwrap_or(err.as_str());
                        let html = render_status_html(
                            "AniList sign-in cancelled",
                            "You can close this tab and try again from Koosuto.",
                            true,
                        );
                        write_html_response(&mut socket, "200 OK", &html).await;
                        bail!("AniList OAuth error: {desc}");
                    }

                    if let Some(token) = params
                        .get("access_token")
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        let state_ok = verify_state_nonce(
                            params.get("state").map(String::as_str),
                            &self.nonce,
                        );
                        if self.require_state && !state_ok {
                            let html = render_status_html(
                                "Sign-in session mismatch",
                                "This sign-in link is stale or invalid. Start sign-in again from Koosuto.",
                                true,
                            );
                            write_html_response(&mut socket, "400 Bad Request", &html).await;
                            continue;
                        }

                        let html = render_status_html(
                            "Signed in to Koosuto!",
                            "You can close this browser tab and return to Koosuto.",
                            true,
                        );
                        write_html_response(&mut socket, "200 OK", &html).await;
                        return Ok(token.to_string());
                    }
                }

                // Fragment-based Implicit Grant fallback (`#access_token=...` is never sent in HTTP GET)
                let html = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Koosuto — AniList Sign-In</title>
<style>body{font-family:system-ui,-apple-system,sans-serif;background:#16181d;color:#eef1f6;display:flex;align-items:center;justify-content:center;height:100vh;margin:0}
.card{background:#1f232b;border:1px solid #2e3440;border-radius:12px;padding:24px 28px;max-width:440px;text-align:center}
h2{margin:0 0 8px;font-size:18px}p{margin:0;color:#b4bcc9;font-size:14px;line-height:1.5}</style>
</head>
<body>
<div class="card">
  <h2 id="title">Completing AniList sign-in…</h2>
  <p id="msg">Sending token securely to Koosuto on localhost.</p>
</div>
<script>
(async () => {
  const raw = window.location.hash.replace(/^#/, '') || window.location.search.replace(/^\?/, '');
  const params = new URLSearchParams(raw);
  const token = params.get('access_token');
  const state = params.get('state');
  try { history.replaceState(null, '', '/callback'); } catch (_) {}
  if (!token) {
    document.getElementById('title').textContent = 'No access token found';
    document.getElementById('msg').textContent = 'AniList did not return an access token. Please try signing in again from Koosuto.';
    return;
  }
  const resp = await fetch('/token', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ accessToken: token, state }),
  });
  if (resp.ok) {
    document.getElementById('title').textContent = 'Signed in to Koosuto!';
    document.getElementById('msg').textContent = 'You can close this browser tab and return to Koosuto.';
  } else {
    document.getElementById('title').textContent = 'Sign-in failed';
    document.getElementById('msg').textContent = 'Could not verify or deliver token to Koosuto. Start sign-in again.';
  }
})();
</script>
</body>
</html>"#;
                write_html_response(&mut socket, "200 OK", html).await;
                continue;
            }

            if method == "POST" && target == "/token" {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct TokenPayload {
                    access_token: String,
                    state: Option<String>,
                }

                let (token, state) = match serde_json::from_str::<TokenPayload>(body.trim()) {
                    Ok(p) => (p.access_token.trim().to_string(), p.state),
                    Err(_) => (body.trim().to_string(), None),
                };

                let state_valid = match state.as_deref() {
                    Some(s) => verify_state_nonce(Some(s), &self.nonce),
                    None => !self.require_state,
                };

                if token.is_empty() || !state_valid {
                    let resp = "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nContent-Length: 7\r\nConnection: close\r\n\r\nInvalid";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                    continue;
                }

                let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
                return Ok(token);
            }

            let not_found =
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = socket.write_all(not_found.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::test_http::{read_request, write_response};

    #[test]
    fn extracts_tokens_from_raw_and_urls() {
        assert_eq!(
            extract_access_token("  eyJabc.def.ghi  ").as_deref(),
            Some("eyJabc.def.ghi")
        );
        assert_eq!(
            extract_access_token(
                "http://127.0.0.1:45781/callback?access_token=tok123&token_type=Bearer&state=%7B%7D"
            )
            .as_deref(),
            Some("tok123")
        );
        assert_eq!(
            extract_access_token(
                "http://127.0.0.1:45781/callback#access_token=frag456&expires_in=31536000"
            )
            .as_deref(),
            Some("frag456")
        );
        assert_eq!(
            extract_access_token("https://example.org/callback?foo=bar"),
            None
        );
        assert_eq!(extract_access_token("   "), None);
    }

    #[tokio::test]
    async fn suwayomi_oauth_session_verifies_nonce_and_receives_query_token() -> Result<()> {
        let (auth_url, session) = LocalOAuthSession::bind_suwayomi().await?;
        let parsed = Url::parse(&auth_url)?;
        let params: HashMap<String, String> = parsed
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            params.get("client_id").map(String::as_str),
            Some(SUWAYOMI_ANILIST_CLIENT_ID)
        );
        assert_eq!(
            params.get("response_type").map(String::as_str),
            Some("token")
        );
        let state_raw = params.get("state").unwrap().clone();
        let state_json: serde_json::Value = serde_json::from_str(&state_raw)?;
        let redirect_url = state_json["redirectUrl"].as_str().unwrap().to_string();
        assert!(redirect_url.starts_with("http://127.0.0.1:"));
        assert!(redirect_url.ends_with("/callback"));

        let (_cancel_tx, cancel_rx) = oneshot::channel();
        let waiter = tokio::spawn(session.await_token(cancel_rx));

        let client = reqwest::Client::new();
        // Wrong nonce must be rejected (400) while listener keeps waiting
        let bad_resp = client
            .get(&redirect_url)
            .query(&[
                ("access_token", "bad_tok"),
                (
                    "state",
                    r#"{"redirectUrl":"http://127.0.0.1/callback","nonce":"wrong"}"#,
                ),
            ])
            .send()
            .await?;
        assert_eq!(bad_resp.status(), 400);

        // Valid Suwayomi redirect with matching nonce succeeds
        let ok_resp = client
            .get(&redirect_url)
            .query(&[
                ("access_token", "good_suwayomi_tok"),
                ("token_type", "Bearer"),
                ("state", state_raw.as_str()),
            ])
            .send()
            .await?;
        assert_eq!(ok_resp.status(), 200);

        let token = waiter.await??;
        assert_eq!(token, "good_suwayomi_tok");
        Ok(())
    }

    #[tokio::test]
    async fn public_anilist_profile_and_stats_queries_work_without_token() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let server = tokio::spawn(async move {
            for step in 0..3 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (_, headers, body) = read_request(&mut stream).await;
                assert!(
                    !headers
                        .iter()
                        .any(|(k, _)| k.eq_ignore_ascii_case("authorization")),
                    "public query must not send bearer auth"
                );
                let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let reply = match step {
                    0 => {
                        assert_eq!(doc["variables"]["id"], 777);
                        serde_json::json!({
                            "data": {
                                "MediaList": {
                                    "user": {
                                        "id": 42,
                                        "name": "suwayomi_reader",
                                        "avatar": {
                                            "large": "https://cdn.example/large.png",
                                            "medium": "https://cdn.example/med.png"
                                        }
                                    }
                                }
                            }
                        })
                    }
                    1 => {
                        assert_eq!(doc["variables"]["id"], 888);
                        serde_json::json!({
                            "errors": [{ "message": "Not Found.", "status": 404 }]
                        })
                    }
                    _ => {
                        assert_eq!(doc["variables"]["id"], 42);
                        serde_json::json!({
                            "data": {
                                "User": {
                                    "name": "suwayomi_reader",
                                    "statistics": {
                                        "manga": {
                                            "count": 120,
                                            "chaptersRead": 3450,
                                            "volumesRead": 180,
                                            "meanScore": 81.5,
                                            "genres": [],
                                            "statuses": [],
                                            "countries": []
                                        }
                                    }
                                }
                            }
                        })
                    }
                };
                let status = if step == 1 { "404 Not Found" } else { "200 OK" };
                write_response(&mut stream, status, &[], reply.to_string().as_bytes()).await;
            }
        });

        let client = AniListClient::with_graphql_url(url);
        let acct = client.fetch_user_by_media_list_id(777).await?.unwrap();
        assert_eq!(acct.viewer_id, 42);
        assert_eq!(acct.username, "suwayomi_reader");
        assert_eq!(
            acct.avatar_url.as_deref(),
            Some("https://cdn.example/large.png")
        );
        assert_eq!(acct.source, "suwayomi");

        assert!(client.fetch_user_by_media_list_id(888).await?.is_none());

        let stats = client.fetch_manga_statistics_by_user_id(42).await?;
        assert_eq!(stats.username, "suwayomi_reader");
        assert_eq!(stats.count, 120);
        assert_eq!(stats.chapters_read, 3450);

        server.await?;
        Ok(())
    }

    #[tokio::test]
    async fn discover_manga_supports_trending_popular_and_pagination() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (_, _, body) = read_request(&mut stream).await;
            let text = String::from_utf8_lossy(&body);
            assert!(text.contains("TRENDING_DESC"));
            let reply = serde_json::json!({
                "data": {
                    "Page": {
                        "pageInfo": { "hasNextPage": true },
                        "media": [{
                            "id": 1001,
                            "title": { "romaji": "Sousou no Frieren", "english": "Frieren", "native": null },
                            "synonyms": [],
                            "coverImage": { "large": "https://cdn.example/frieren.jpg", "medium": null },
                            "chapters": 130,
                            "status": "RELEASING",
                            "countryOfOrigin": "JP",
                            "isAdult": false,
                            "averageScore": 88
                        }]
                    }
                }
            });
            write_response(&mut stream, "200 OK", &[], reply.to_string().as_bytes()).await;
        });

        let client = AniListClient::with_graphql_url(url);
        let (hits, has_next) = client.discover_manga(None, "trending", 1).await?;
        assert!(has_next);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].anilist_id, 1001);
        assert_eq!(hits[0].title_english.as_deref(), Some("Frieren"));
        server.await?;
        Ok(())
    }
}
