use super::KoosutoCore;
use crate::{
    matching::matcher::{
        self, ChapterFallbackHit, CoverCandidate, GlobalSearchHit, SourceMatchCandidate,
    },
    providers::{suwayomi::ExtensionInfo, PagedMangaList, SourceInfo, SourceProvider},
    trackers::{sync_queue, SourceBindingInfo},
    updates::{self, ExtensionHealthItem, UpdateFeedItem},
};
use anyhow::Context;
use anyhow::Result;

impl KoosutoCore {
    pub async fn fetch_cover_candidates(&self, entry_id: i64) -> Result<Vec<CoverCandidate>> {
        let entries = sync_queue::list_library_entries(&self.db)?;
        let entry = entries
            .into_iter()
            .find(|e| e.id == entry_id)
            .context("Library entry not found")?;

        matcher::fetch_cover_candidates(&self.composite, &self.db, &entry).await
    }

    pub async fn search_all_extensions(&self, query: String) -> Result<Vec<GlobalSearchHit>> {
        matcher::search_all_extensions(&self.composite, &self.db, &query).await
    }

    pub async fn get_extension_repos(&self) -> Result<Vec<String>> {
        match self.suwayomi.get_extension_repos().await {
            Ok(repos) => Ok(repos),
            Err(_) => self.db.get_settings().map(|s| s.extension_repos),
        }
    }

    pub async fn set_extension_repos(&self, repos: Vec<String>) -> Result<Vec<String>> {
        let clean: Vec<String> = repos
            .into_iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();

        if let Ok(mut cfg) = self.db.get_settings() {
            cfg.extension_repos = clean.clone();
            let _ = self.db.save_settings(&cfg);
        }

        self.suwayomi.set_extension_repos(&clean).await
    }

    pub async fn fetch_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        self.suwayomi.fetch_extensions().await
    }

    pub async fn list_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        self.suwayomi.list_extensions().await
    }

    pub async fn install_extension(&self, pkg_name: String) -> Result<()> {
        self.suwayomi
            .mutate_extension(&pkg_name, Some(true), None, None)
            .await
    }

    pub async fn update_extension(&self, pkg_name: String) -> Result<()> {
        self.suwayomi
            .mutate_extension(&pkg_name, None, Some(true), None)
            .await
    }

    pub async fn uninstall_extension(&self, pkg_name: String) -> Result<()> {
        self.suwayomi
            .mutate_extension(&pkg_name, None, None, Some(true))
            .await
    }

    pub async fn list_installed_sources(&self) -> Result<Vec<SourceInfo>> {
        self.composite.list_sources().await
    }

    pub async fn search_sources_for_entry(
        &self,
        entry_id: i64,
        custom_query: Option<String>,
    ) -> Result<Vec<SourceMatchCandidate>> {
        let entries = sync_queue::list_library_entries(&self.db)?;
        let entry = entries
            .into_iter()
            .find(|e| e.id == entry_id)
            .context("Library entry not found")?;

        matcher::search_sources_for_entry(
            &self.composite,
            &self.db,
            &entry,
            custom_query.as_deref(),
        )
        .await
    }

    pub fn bind_manga_source(&self, entry_id: i64, binding: SourceBindingInfo) -> Result<()> {
        matcher::bind_source(&self.db, entry_id, &binding)?;
        let _ = self.events.send(crate::events::CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub fn unbind_manga_source(&self, entry_id: i64) -> Result<()> {
        matcher::unbind_source(&self.db, entry_id)?;
        let _ = self.events.send(crate::events::CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub fn set_scanlator_preference(
        &self,
        entry_id: i64,
        preference: Option<String>,
    ) -> Result<()> {
        matcher::set_scanlator_preference(&self.db, entry_id, preference.as_deref())?;
        let _ = self.events.send(crate::events::CoreEvent::LibraryUpdated);
        Ok(())
    }

    pub async fn resolve_manga_url(
        &self,
        entry_id: i64,
        raw_url: String,
    ) -> Result<Vec<SourceMatchCandidate>> {
        let entries = sync_queue::list_library_entries(&self.db)?;
        let entry = entries
            .into_iter()
            .find(|e| e.id == entry_id)
            .context("Library entry not found")?;

        matcher::resolve_manga_url(&self.composite, &self.db, &entry, &raw_url).await
    }

    pub async fn find_chapter_fallback(
        &self,
        entry_id: i64,
        target_chapter: f64,
    ) -> Result<Vec<ChapterFallbackHit>> {
        let entries = sync_queue::list_library_entries(&self.db)?;
        let entry = entries
            .into_iter()
            .find(|e| e.id == entry_id)
            .context("Library entry not found")?;

        matcher::find_chapter_fallback(&self.composite, &self.db, &entry, target_chapter).await
    }

    pub async fn browse_source_manga(
        &self,
        source_id: String,
        mode: String,
        query: Option<String>,
        page: u32,
    ) -> Result<PagedMangaList> {
        let res = match mode.as_str() {
            "latest" => self.composite.latest(&source_id, page).await,
            "search" => {
                let q = query.unwrap_or_default();
                self.composite.search(&source_id, &q, page).await
            }
            _ => self.composite.popular(&source_id, page).await,
        };
        res
    }

    pub async fn check_reading_updates(
        &self,
        check_better_sources: bool,
    ) -> Result<Vec<UpdateFeedItem>> {
        updates::check_reading_updates(&self.composite, &self.db, check_better_sources).await
    }

    pub fn list_extension_health(&self) -> Result<Vec<ExtensionHealthItem>> {
        updates::list_extension_health(&self.db)
    }
}
