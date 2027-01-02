use anyhow::{ensure, Context};
use koosuto_core::{
    db,
    media::MediaSource,
    trackers::{sync_queue, LibraryEntry},
    KoosutoCore,
};
use std::{path::PathBuf, sync::Arc};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum MobileError {
    #[error("{0:#}")]
    Core(#[from] anyhow::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Task(#[from] tokio::task::JoinError),
}

type Result<T> = std::result::Result<T, MobileError>;

#[derive(uniffi::Record)]
pub struct MobileLibraryEntry {
    pub id: i64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub cover_url: Option<String>,
    pub status: String,
    pub progress: i32,
    pub total_chapters: Option<i32>,
    pub unread_count: Option<u64>,
    pub pinned: bool,
    pub private_mode: bool,
    pub source_id: Option<String>,
}

#[derive(uniffi::Record)]
pub struct MobileContinueItem {
    pub entry_id: i64,
    pub title: String,
    pub cover_url: Option<String>,
    pub chapter_id: String,
    pub chapter_title: String,
    pub page_index: i32,
    pub total_pages: i32,
    pub next_up: bool,
}

#[derive(uniffi::Record)]
pub struct MobileChapter {
    pub id: String,
    pub title: String,
    pub number: Option<f64>,
    pub scanlator: Option<String>,
    pub is_read: bool,
    pub is_outlier: bool,
    pub last_page_read: i32,
}

#[derive(uniffi::Record)]
pub struct MobileReadProgress {
    pub entry_id: i64,
    pub chapter_id: String,
    pub chapter_number: Option<f64>,
    pub chapter_title: String,
    pub scanlator: Option<String>,
    pub page_index: i32,
    pub total_pages: i32,
    pub completed: bool,
    pub last_page_url: Option<String>,
}

#[derive(uniffi::Record)]
pub struct MobileLocalSeries {
    pub title: String,
    pub path: String,
    pub chapter_count: u64,
}

#[derive(uniffi::Record)]
pub struct MobileQueueReport {
    pub flushed: u64,
    pub remaining: u64,
    pub errors: Vec<String>,
}

#[derive(uniffi::Object)]
pub struct KoosutoMobileCore {
    core: Arc<KoosutoCore>,
}

impl KoosutoMobileCore {
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&KoosutoCore) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<T> {
        let core = self.core.clone();
        Ok(tokio::task::spawn_blocking(move || work(&core)).await??)
    }

    async fn entry(&self, id: i64) -> Result<LibraryEntry> {
        self.blocking(move |core| {
            sync_queue::get_entry_by_id(&core.db, id)?.context("Library entry not found")
        })
        .await
    }

    async fn path(&self, source: MediaSource) -> Result<String> {
        let path = self.core.media.resolve_path(&source).await?;
        Ok(path
            .into_os_string()
            .into_string()
            .ok()
            .context("Non-UTF-8 media path")?)
    }
}

// UniFFI enters its shared Tokio runtime when Kotlin polls a suspend function.
#[uniffi::export(async_runtime = "tokio")]
impl KoosutoMobileCore {
    #[uniffi::constructor]
    pub fn open(data_dir: String) -> Result<Arc<Self>> {
        let root = PathBuf::from(data_dir);
        if !root.is_absolute() {
            return Err(
                anyhow::anyhow!("An absolute application data directory is required").into(),
            );
        }
        Ok(Arc::new(Self {
            core: Arc::new(KoosutoCore::open_at(root, false)?),
        }))
    }

    pub async fn get_library_entries(&self) -> Result<Vec<MobileLibraryEntry>> {
        self.blocking(|core| {
            Ok(core
                .get_library_entries()?
                .into_iter()
                .map(|row| {
                    let e = row.entry;
                    MobileLibraryEntry {
                        id: e.id,
                        title_romaji: e.title_romaji,
                        title_english: e.title_english,
                        title_native: e.title_native,
                        cover_url: e.cover_url,
                        status: e.status,
                        progress: e.progress,
                        total_chapters: e.total_chapters,
                        unread_count: row.unread_count.map(|v| v as u64),
                        pinned: e.pinned,
                        private_mode: e.private_mode,
                        source_id: e.binding.map(|b| b.source_id),
                    }
                })
                .collect())
        })
        .await
    }

    pub async fn get_continue_reading(&self, limit: u32) -> Result<Vec<MobileContinueItem>> {
        self.blocking(move |core| {
            Ok(core
                .get_continue_reading(Some(limit as usize))?
                .into_iter()
                .map(|i| MobileContinueItem {
                    entry_id: i.entry_id,
                    title: i.title_english.unwrap_or(i.title_romaji),
                    cover_url: i.cover_url,
                    chapter_id: i.chapter_id,
                    chapter_title: i.chapter_title,
                    page_index: i.page_index,
                    total_pages: i.total_pages,
                    next_up: i.next_up,
                })
                .collect())
        })
        .await
    }

    pub async fn get_settings_json(&self) -> Result<String> {
        Ok(serde_json::to_string(&self.core.db.get_settings()?)?)
    }

    pub async fn update_settings_json(&self, patch_json: String) -> Result<String> {
        let patch: serde_json::Value = serde_json::from_str(&patch_json)?;
        patch
            .as_object()
            .context("Settings patch must be a JSON object")?;
        let mut current = serde_json::to_value(self.core.db.get_settings()?)?;
        db::merge_json(&mut current, patch);
        let updated = self
            .core
            .update_settings(serde_json::from_value(current)?)
            .await?;
        Ok(serde_json::to_string(&updated)?)
    }

    pub async fn resolve_cover_file(
        &self,
        entry_id: i64,
        remote_url: String,
        max_width: u32,
    ) -> Result<String> {
        self.path(MediaSource::cover(entry_id, remote_url, max_width)?)
            .await
    }

    pub async fn fetch_manga_chapters(
        &self,
        entry_id: i64,
        force_refresh: bool,
    ) -> Result<Vec<MobileChapter>> {
        let entry = self.entry(entry_id).await?;
        let binding = entry.binding.context("No source bound to this entry")?;
        let chapters = self
            .core
            .fetch_manga_chapters(
                binding.manga_id,
                Some(binding.provider_type),
                entry.total_chapters,
                entry.scanlator_preference,
                Some(force_refresh),
            )
            .await?;
        Ok(chapters
            .into_iter()
            .map(|c| MobileChapter {
                id: c.id,
                title: c.raw_name,
                number: c.chapter_number,
                scanlator: c.scanlator,
                is_read: c.is_read,
                is_outlier: c.is_outlier,
                last_page_read: c.last_page_read,
            })
            .collect())
    }

    /// Opaque page descriptors can be passed directly to resolve_page_file.
    pub async fn fetch_chapter_pages(
        &self,
        entry_id: i64,
        chapter_id: String,
    ) -> Result<Vec<String>> {
        let binding = self
            .entry(entry_id)
            .await?
            .binding
            .context("No source bound to this entry")?;
        let pages = self
            .core
            .fetch_chapter_pages(binding.provider_type, chapter_id, Some(entry_id))
            .await?;
        Ok(pages
            .iter()
            .map(serde_json::to_string)
            .collect::<serde_json::Result<_>>()?)
    }

    pub async fn resolve_page_file(&self, source_json: String) -> Result<String> {
        self.path(serde_json::from_str(&source_json)?).await
    }

    pub async fn record_chapter_read_progress(&self, progress: MobileReadProgress) -> Result<()> {
        let p = progress;
        let binding = self
            .entry(p.entry_id)
            .await?
            .binding
            .context("No source bound to this entry")?;
        self.core
            .record_chapter_read_progress(
                p.entry_id,
                binding.source_id,
                p.chapter_id,
                p.chapter_number,
                p.chapter_title,
                p.scanlator,
                p.page_index,
                p.total_pages,
                p.completed,
                p.last_page_url,
            )
            .await?;
        Ok(())
    }

    pub async fn sync_suwayomi_library(&self, retry: bool) -> Result<u64> {
        Ok(self.core.sync_suwayomi_library(retry).await?.total as u64)
    }

    pub async fn anilist_pull_library(&self) -> Result<u64> {
        Ok(self.core.anilist_pull_library().await? as u64)
    }

    pub async fn flush_anilist_sync_queue(&self) -> Result<MobileQueueReport> {
        let report = self.core.flush_anilist_sync_queue().await?;
        Ok(MobileQueueReport {
            flushed: report.flushed as u64,
            remaining: report.remaining as u64,
            errors: report.errors,
        })
    }

    pub async fn scan_local_library(&self) -> Result<Vec<MobileLocalSeries>> {
        self.blocking(|core| {
            Ok(core
                .scan_local_library()?
                .into_iter()
                .map(|s| MobileLocalSeries {
                    title: s.title,
                    path: s.path,
                    chapter_count: s.chapter_count as u64,
                })
                .collect())
        })
        .await
    }

    pub async fn import_tachibk_backup(&self, path: String) -> Result<u64> {
        self.blocking(move |core| {
            Ok(core.import_tachibk_backup(std::fs::read(path)?)?.imported as u64)
        })
        .await
    }

    pub async fn export_portable_backup(&self, path: String) -> Result<()> {
        self.blocking(move |core| {
            let path = PathBuf::from(path);
            ensure!(
                path.extension().is_some_and(|ext| ext == "json"),
                "Expected a .json backup filename"
            );
            std::fs::write(path, core.export_portable_backup()?)?;
            Ok(())
        })
        .await
    }

    pub async fn shutdown(&self) -> Result<()> {
        Ok(self.core.shutdown().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn patches_settings_and_reopens_a_portable_library() -> Result<()> {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().to_str().unwrap().to_owned();
        let core = KoosutoMobileCore::open(path.clone())?;
        let id = core
            .core
            .add_local_library_entry("Example".into(), None, false)?;
        assert_eq!(core.get_library_entries().await?[0].id, id);
        assert!(core.get_continue_reading(6).await?.is_empty());
        assert!(core.update_settings_json("[]".into()).await.is_err());
        core.update_settings_json(r#"{"themeOverride":"amoled"}"#.into())
            .await?;
        core.update_settings_json(r#"{"incognitoMode":true}"#.into())
            .await?;
        let backup = temp.path().join("backup.json");
        core.export_portable_backup(backup.to_str().unwrap().into())
            .await?;
        assert!(std::fs::read_to_string(backup).unwrap().contains("Example"));
        core.shutdown().await?;
        drop(core);
        let reopened = KoosutoMobileCore::open(path)?;
        let settings: serde_json::Value =
            serde_json::from_str(&reopened.get_settings_json().await?)?;
        assert_eq!(settings["themeOverride"], "amoled");
        assert_eq!(settings["incognitoMode"], true);
        assert!(reopened.flush_anilist_sync_queue().await.is_err());
        reopened.shutdown().await
    }
}
