pub mod composite;
pub mod local_cbz;
pub mod suwayomi;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub provider_type: String, // "suwayomi" | "local"
    pub name: String,
    pub lang: String,
    pub icon_url: Option<String>,
    pub supports_latest: bool,
    pub is_nsfw: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteManga {
    pub id: String,
    pub source_id: String,
    pub title: String,
    pub url: String,
    pub thumbnail_url: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteChapter {
    pub id: String,
    pub manga_id: String,
    pub name: String,
    pub chapter_number: Option<f64>,
    pub scanlator: Option<String>,
    pub upload_date: Option<i64>,
    pub url: String,
    pub page_count: Option<i32>,
    pub is_downloaded: bool,
    #[serde(default)]
    pub is_read: bool,
    #[serde(default)]
    pub last_page_read: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PagedMangaList {
    pub items: Vec<RemoteManga>,
    pub has_next_page: bool,
}

/// Unified source abstraction so UI, AniList sync, and the Reader never depend directly
/// on Suwayomi-Server specifics. Supports Suwayomi Sidecar/Remote and Local CBZ/Folder providers.
#[async_trait]
pub trait SourceProvider: Send + Sync {
    fn provider_type(&self) -> &'static str;
    async fn list_sources(&self) -> Result<Vec<SourceInfo>>;
    async fn search(&self, source_id: &str, query: &str, page: u32) -> Result<PagedMangaList>;
    async fn popular(&self, source_id: &str, page: u32) -> Result<PagedMangaList>;
    async fn latest(&self, source_id: &str, page: u32) -> Result<PagedMangaList>;
    async fn fetch_chapters(&self, manga_id: &str, force_refresh: bool) -> Result<Vec<RemoteChapter>>;
    async fn fetch_page_urls(&self, chapter_id: &str) -> Result<Vec<String>>;
}
