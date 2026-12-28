use crate::trackers::{
    AniListSearchHit, TrackerAccount, TrackerMediaEntry, TrackerProgressMutation, TrackerProvider,
};
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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
pub const ANILIST_OAUTH_CALLBACK_PORT: u16 = 45781;
pub const ANILIST_OAUTH_REDIRECT_URI: &str = "http://127.0.0.1:45781/callback";
pub const ANILIST_PIN_REDIRECT_URI: &str = "https://anilist.co/api/v2/oauth/pin";

#[derive(Clone)]
pub struct AniListClient {
    http: reqwest::Client,
}

impl Default for AniListClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AniListClient {
    pub fn new() -> Self {
        Self {
            http: reqwest::Client::builder()
                .user_agent("Koosuto/0.1.0")
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .expect("Failed to create AniList HTTP client"),
        }
    }

    pub fn build_implicit_oauth_url(client_id: &str) -> String {
        format!(
            "https://anilist.co/api/v2/oauth/authorize?client_id={}&response_type=token",
            client_id.trim()
        )
    }

    async fn post_graphql<T: for<'de> Deserialize<'de>>(
        &self,
        token: Option<&str>,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T> {
        let mut req = self.http.post(ANILIST_GRAPHQL_URL).json(&serde_json::json!({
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
            viewer: ViewerNode,
        }
        #[derive(Deserialize)]
        struct ViewerNode {
            name: String,
            statistics: StatisticsNode,
        }
        #[derive(Deserialize)]
        struct StatisticsNode {
            manga: MangaStatsNode,
        }
        #[derive(Deserialize)]
        struct MangaStatsNode {
            count: i32,
            #[serde(rename = "chaptersRead")]
            chapters_read: i32,
            #[serde(rename = "volumesRead")]
            volumes_read: i32,
            #[serde(rename = "meanScore")]
            mean_score: f64,
            genres: Option<Vec<RawGenre>>,
            statuses: Option<Vec<RawStatus>>,
            countries: Option<Vec<RawCountry>>,
        }
        #[derive(Deserialize)]
        struct RawGenre {
            genre: String,
            count: i32,
            #[serde(rename = "meanScore")]
            mean_score: f64,
            #[serde(rename = "chaptersRead")]
            chapters_read: i32,
        }
        #[derive(Deserialize)]
        struct RawStatus {
            status: String,
            count: i32,
            #[serde(rename = "chaptersRead")]
            chapters_read: i32,
        }
        #[derive(Deserialize)]
        struct RawCountry {
            country: String,
            count: i32,
            #[serde(rename = "chaptersRead")]
            chapters_read: i32,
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

        let m = resp.viewer.statistics.manga;
        Ok(AniListMangaStats {
            username: resp.viewer.name,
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
        })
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
                    relation_type: edge
                        .relation_type
                        .unwrap_or_else(|| "RELATED".to_string()),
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
            viewer: ViewerNode,
        }
        #[derive(Deserialize)]
        struct ViewerNode {
            id: i64,
            name: String,
            avatar: Option<AvatarNode>,
        }
        #[derive(Deserialize)]
        struct AvatarNode {
            medium: Option<String>,
        }

        let resp: Resp = self
            .post_graphql(
                Some(token),
                r#"query { Viewer { id name avatar { medium } } }"#,
                serde_json::json!({}),
            )
            .await?;

        Ok(TrackerAccount {
            viewer_id: resp.viewer.id,
            username: resp.viewer.name,
            avatar_url: resp.viewer.avatar.and_then(|a| a.medium),
            updated_at: chrono::Utc::now().to_rfc3339(),
        })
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

    async fn search_manga(&self, token: Option<&str>, query_str: &str) -> Result<Vec<AniListSearchHit>> {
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

/// Starts a one-shot localhost HTTP server on `127.0.0.1:45781` to receive an AniList
/// Implicit Grant `#access_token=...` redirect cleanly without needing any client secret.
pub async fn await_localhost_oauth_token() -> Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", ANILIST_OAUTH_CALLBACK_PORT))
        .await
        .with_context(|| {
            format!(
                "Could not bind localhost OAuth port {ANILIST_OAUTH_CALLBACK_PORT}. Close any other login flow or use the PIN / Token paste option."
            )
        })?;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            bail!("Timed out waiting for AniList browser sign-in (5 minutes).");
        }

        let accept_res = tokio::time::timeout(remaining, listener.accept()).await;
        let Ok(Ok((mut socket, _))) = accept_res else {
            bail!("Timed out waiting for AniList OAuth redirect.");
        };

        let mut buf = vec![0u8; 16 * 1024];
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            continue;
        }
        let req_text = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_text.lines().next().unwrap_or("");

        if first_line.starts_with("GET /callback") {
            let html = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Koosuto — AniList Sign-In</title>
<style>body{font-family:system-ui,sans-serif;background:#16181d;color:#eef1f6;display:flex;align-items:center;justify-content:center;height:100vh;margin:0}
.card{background:#1f232b;border:1px solid #2e3440;border-radius:10px;padding:24px 28px;max-width:420px;text-align:center}</style>
</head>
<body>
<div class="card">
  <h2 id="title">Completing AniList sign-in…</h2>
  <p id="msg">Sending token securely to Koosuto on localhost.</p>
</div>
<script>
(async () => {
  const hash = new URLSearchParams(window.location.hash.replace(/^#/, ''));
  const token = hash.get('access_token');
  if (!token) {
    document.getElementById('title').textContent = 'No access token found';
    document.getElementById('msg').textContent = 'Check that your AniList OAuth Redirect URI is set to http://127.0.0.1:45781/callback.';
    return;
  }
  const resp = await fetch('/token', { method: 'POST', headers: {'Content-Type':'text/plain'}, body: token });
  if (resp.ok) {
    document.getElementById('title').textContent = 'Signed in to Koosuto!';
    document.getElementById('msg').textContent = 'You can close this browser tab and return to Koosuto.';
  } else {
    document.getElementById('title').textContent = 'Sign-in failed';
    document.getElementById('msg').textContent = 'Could not deliver token to Koosuto.';
  }
})();
</script>
</body>
</html>"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            continue;
        }

        if first_line.starts_with("POST /token") {
            let body = req_text
                .split("\r\n\r\n")
                .nth(1)
                .unwrap_or("")
                .trim()
                .to_string();

            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;

            if !body.is_empty() {
                return Ok(body);
            }
        }

        let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = socket.write_all(not_found.as_bytes()).await;
    }
}
