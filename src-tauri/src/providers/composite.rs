use crate::providers::local_cbz::{LocalCbzProvider, LOCAL_SOURCE_ID};
use crate::providers::suwayomi::SuwayomiProvider;
use crate::providers::{PagedMangaList, RemoteChapter, SourceInfo, SourceProvider};
use anyhow::Result;
use async_trait::async_trait;

/// Unified source router combining the Suwayomi-Server extension engine with
/// the built-in zero-dependency Local CBZ/Folder provider.
#[derive(Clone)]
pub struct CompositeProvider {
    pub suwayomi: SuwayomiProvider,
    pub local_cbz: LocalCbzProvider,
}

impl CompositeProvider {
    pub fn new(suwayomi: SuwayomiProvider, local_cbz: LocalCbzProvider) -> Self {
        Self {
            suwayomi,
            local_cbz,
        }
    }

    pub fn provider_type_for_source(source_id: &str) -> &'static str {
        if source_id == LOCAL_SOURCE_ID {
            "local"
        } else {
            "suwayomi"
        }
    }

    pub async fn fetch_chapters_for_provider(
        &self,
        provider_type: &str,
        manga_id: &str,
        force_refresh: bool,
    ) -> Result<Vec<RemoteChapter>> {
        match provider_type {
            "local" => self.local_cbz.fetch_chapters(manga_id, force_refresh).await,
            _ => self.suwayomi.fetch_chapters(manga_id, force_refresh).await,
        }
    }

    pub async fn fetch_page_urls_for_provider(
        &self,
        provider_type: &str,
        chapter_id: &str,
    ) -> Result<Vec<String>> {
        match provider_type {
            "local" => self.local_cbz.fetch_page_urls(chapter_id).await,
            _ => self.suwayomi.fetch_page_urls(chapter_id).await,
        }
    }
}

#[async_trait]
impl SourceProvider for CompositeProvider {
    fn provider_type(&self) -> &'static str {
        "composite"
    }

    async fn list_sources(&self) -> Result<Vec<SourceInfo>> {
        let mut all = self.suwayomi.list_sources().await.unwrap_or_default();

        if self
            .local_cbz
            .scan_series()
            .map(|v| !v.is_empty())
            .unwrap_or(false)
        {
            if let Ok(local_sources) = self.local_cbz.list_sources().await {
                all.extend(local_sources);
            }
        }

        Ok(all)
    }

    async fn search(&self, source_id: &str, query: &str, page: u32) -> Result<PagedMangaList> {
        match Self::provider_type_for_source(source_id) {
            "local" => self.local_cbz.search(source_id, query, page).await,
            _ => self.suwayomi.search(source_id, query, page).await,
        }
    }

    async fn popular(&self, source_id: &str, page: u32) -> Result<PagedMangaList> {
        match Self::provider_type_for_source(source_id) {
            "local" => self.local_cbz.popular(source_id, page).await,
            _ => self.suwayomi.popular(source_id, page).await,
        }
    }

    async fn latest(&self, source_id: &str, page: u32) -> Result<PagedMangaList> {
        match Self::provider_type_for_source(source_id) {
            "local" => self.local_cbz.latest(source_id, page).await,
            _ => self.suwayomi.latest(source_id, page).await,
        }
    }

    async fn fetch_chapters(&self, manga_id: &str, force_refresh: bool) -> Result<Vec<RemoteChapter>> {
        if manga_id.chars().all(|c| c.is_ascii_digit()) && !manga_id.is_empty() {
            self.suwayomi.fetch_chapters(manga_id, force_refresh).await
        } else {
            self.local_cbz.fetch_chapters(manga_id, force_refresh).await
        }
    }

    async fn fetch_page_urls(&self, chapter_id: &str) -> Result<Vec<String>> {
        if chapter_id.chars().all(|c| c.is_ascii_digit()) && !chapter_id.is_empty() {
            self.suwayomi.fetch_page_urls(chapter_id).await
        } else {
            self.local_cbz.fetch_page_urls(chapter_id).await
        }
    }
}
