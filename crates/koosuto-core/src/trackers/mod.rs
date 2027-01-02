pub mod anilist;
pub mod secondary;
pub mod suwayomi;
pub mod sync_queue;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

fn default_account_source() -> String {
    "direct".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerAccount {
    pub viewer_id: i64,
    pub username: String,
    pub avatar_url: Option<String>,
    pub updated_at: String,
    #[serde(default = "default_account_source")]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceBindingInfo {
    pub provider_type: String,
    pub source_id: String,
    pub source_name: String,
    pub manga_id: String,
    pub manga_url: String,
    pub manga_title: String,
    pub bound_at: String,
}

fn default_upscale_mode() -> String {
    "off".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub id: i64,
    pub anilist_id: Option<i64>,
    pub local_only: bool,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub synonyms: Vec<String>,
    pub cover_url: Option<String>,
    pub has_custom_cover: bool,
    /// AniList statuses: CURRENT, PLANNING, PAUSED, COMPLETED, DROPPED, REPEATING
    pub status: String,
    pub progress: i32,
    pub total_chapters: Option<i32>,
    pub score: Option<f64>,
    pub country_of_origin: Option<String>,
    pub is_adult: bool,
    pub private_mode: bool,
    pub pinned: bool,
    pub custom_lists: Vec<String>,
    pub reader_mode_override: Option<String>,
    #[serde(default = "default_upscale_mode")]
    pub upscale_mode: String,
    pub scanlator_preference: Option<String>,
    pub anilist_updated_at: Option<i64>,
    pub local_updated_at: String,
    pub binding: Option<SourceBindingInfo>,
    #[serde(default)]
    pub suwayomi: Option<suwayomi::Membership>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerMediaEntry {
    pub anilist_id: i64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub synonyms: Vec<String>,
    pub cover_url: Option<String>,
    pub status: String,
    pub progress: i32,
    pub total_chapters: Option<i32>,
    pub score: Option<f64>,
    pub country_of_origin: Option<String>,
    pub is_adult: bool,
    pub custom_lists: Vec<String>,
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AniListSearchHit {
    pub anilist_id: i64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub synonyms: Vec<String>,
    pub cover_url: Option<String>,
    pub chapters: Option<i32>,
    pub status: Option<String>,
    pub country_of_origin: Option<String>,
    pub is_adult: bool,
    pub average_score: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerProgressMutation {
    pub media_id: i64,
    pub status: Option<String>,
    pub progress: i32,
    pub score: Option<f64>,
    pub started_at: Option<FuzzyDate>,
    pub completed_at: Option<FuzzyDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FuzzyDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    pub synced_remote: bool,
    pub queued_offline: bool,
    pub skipped_reason: Option<String>,
    pub applied_status: String,
    pub applied_progress: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueFlushReport {
    pub flushed: usize,
    pub remaining: usize,
    pub errors: Vec<String>,
}

/// Modular tracker interface so MyAnimeList / Kitsu / MangaUpdates can be added later.
#[async_trait]
pub trait TrackerProvider: Send + Sync {
    fn tracker_name(&self) -> &'static str;
    async fn fetch_viewer(&self, token: &str) -> Result<TrackerAccount>;
    async fn fetch_manga_lists(&self, token: &str, user_id: i64) -> Result<Vec<TrackerMediaEntry>>;
    async fn save_progress(&self, token: &str, mutation: &TrackerProgressMutation) -> Result<()>;
    async fn fetch_remote_progress(
        &self,
        token: &str,
        user_id: i64,
        media_id: i64,
    ) -> Result<Option<i32>>;
    async fn search_manga(&self, token: Option<&str>, query: &str)
        -> Result<Vec<AniListSearchHit>>;
}
