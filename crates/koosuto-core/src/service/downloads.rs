use super::KoosutoCore;
use crate::{
    cache::{CacheStats, DownloadedCbzItem, PruneReport},
    providers::suwayomi::DownloadQueueStatus,
};
use anyhow::Result;

impl KoosutoCore {
    pub async fn enqueue_chapter_download(&self, chapter_id: String) -> Result<()> {
        self.suwayomi.enqueue_chapter_download(&chapter_id).await
    }

    pub async fn get_download_queue_status(&self) -> Result<DownloadQueueStatus> {
        let status = self.suwayomi.get_download_status().await?;
        let _ = self
            .events
            .send(crate::events::CoreEvent::DownloadQueueUpdated(
                status.clone(),
            ));
        Ok(status)
    }

    pub async fn clear_download_queue(&self) -> Result<()> {
        self.suwayomi.clear_download_queue().await
    }

    pub fn get_cache_stats(&self) -> Result<CacheStats> {
        self.cache.stats()
    }

    pub fn prune_cache_now(&self) -> Result<PruneReport> {
        let settings = self.db.get_settings()?;
        self.cache.prune(&settings)
    }

    pub fn clear_unpinned_cache(&self) -> Result<PruneReport> {
        self.cache.clear_unpinned_cache()
    }

    pub fn list_downloaded_cbz(&self) -> Result<Vec<DownloadedCbzItem>> {
        self.cache.list_downloaded_cbz()
    }

    pub fn set_download_pinned(&self, path: String, pinned: bool) -> Result<()> {
        self.cache.set_pin_for_path(&path, pinned)
    }

    pub fn delete_downloaded_cbz(&self, path: String) -> Result<()> {
        self.cache.delete_downloaded_cbz(&path)
    }

    pub fn list_downloaded_entry_ids(&self) -> Result<Vec<i64>> {
        self.db.with_conn(|conn| {
            let mut ids = std::collections::BTreeSet::<i64>::new();
            // Entries with cached/downloaded files or local CBZ bindings
            let mut s1 = conn.prepare(
                "SELECT DISTINCT library_entry_id FROM cache_entries WHERE library_entry_id IS NOT NULL AND kind = 'download'",
            )?;
            for id in s1.query_map([], |r| r.get::<_, i64>(0))?.flatten() {
                ids.insert(id);
            }
            let mut s2 = conn.prepare(
                "SELECT DISTINCT library_entry_id FROM source_bindings WHERE provider_type = 'local'",
            )?;
            for id in s2.query_map([], |r| r.get::<_, i64>(0))?.flatten() {
                ids.insert(id);
            }
            Ok(ids.into_iter().collect())
        })
    }
}
