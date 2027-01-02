use crate::{
    cache::{sniff_image_mime, CacheManager},
    providers::local_cbz,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MediaSource {
    Remote {
        url: String,
        thumb_max_width: Option<u32>,
        entry_id: Option<i64>,
        chapter_id: Option<String>,
    },
    CbzEntry {
        archive_path: PathBuf,
        entry_name: String,
    },
    LocalFile {
        path: PathBuf,
        #[serde(default)]
        thumb_max_width: Option<u32>,
    },
}

impl MediaSource {
    pub fn cover(entry_id: i64, mut url: String, max_width: u32) -> Result<Self> {
        // v1 saved some authenticated Suwayomi covers as WebView URLs in SQLite.
        // Unwrap those on read only; authentication still belongs to the engine.
        let legacy = url.starts_with("koosuto-media://localhost/remote?")
            || url.starts_with("http://koosuto-media.localhost/remote?");
        if legacy {
            url = Url::parse(&url)?
                .query_pairs()
                .find(|(k, _)| k == "url")
                .context("Missing v1 cover URL")?
                .1
                .into_owned();
        } else if !url.starts_with("http://") && !url.starts_with("https://") {
            let local = PathBuf::from(&url);
            if local.is_file() {
                return Ok(Self::LocalFile {
                    path: local,
                    thumb_max_width: Some(max_width),
                });
            }
        }
        ensure!(
            matches!(Url::parse(&url)?.scheme(), "http" | "https"),
            "Expected a remote cover"
        );
        Ok(Self::Remote {
            url,
            thumb_max_width: Some(max_width),
            entry_id: Some(entry_id),
            chapter_id: None,
        })
    }
}

pub struct MediaService {
    cache: CacheManager,
}

impl MediaService {
    pub(crate) fn new(cache: CacheManager) -> Self {
        Self { cache }
    }

    pub async fn cached_path(&self, source: &MediaSource) -> Option<PathBuf> {
        match source {
            MediaSource::Remote {
                url,
                thumb_max_width,
                ..
            } => self.cache.cached_remote_path(url, *thumb_max_width).await,
            MediaSource::LocalFile {
                path,
                thumb_max_width: Some(width),
            } => self.cache.cached_local_thumb_path(path, *width),
            MediaSource::LocalFile {
                path,
                thumb_max_width: None,
            } => path.is_file().then(|| path.clone()),
            MediaSource::CbzEntry { .. } => None,
        }
    }

    pub async fn resolve_path(&self, source: &MediaSource) -> Result<PathBuf> {
        match source {
            MediaSource::Remote {
                url,
                entry_id,
                chapter_id,
                thumb_max_width,
            } => {
                self.cache
                    .remote_path(url, *entry_id, chapter_id.as_deref(), *thumb_max_width)
                    .await
            }
            MediaSource::LocalFile {
                path,
                thumb_max_width: Some(width),
            } => {
                let cache = self.cache.clone();
                let path = path.clone();
                let width = *width;
                tokio::task::spawn_blocking(move || cache.local_thumb_path(&path, width)).await?
            }
            MediaSource::LocalFile {
                path,
                thumb_max_width: None,
            } => {
                ensure!(path.is_file(), "Local page not found: {}", path.display());
                Ok(path.clone())
            }
            MediaSource::CbzEntry {
                archive_path,
                entry_name,
            } => {
                let cache = self.cache.clone();
                let archive = archive_path.clone();
                let entry = entry_name.clone();
                tokio::task::spawn_blocking(move || cache.cbz_path(&archive, &entry)).await?
            }
        }
    }

    /// Direct CBZ reads skip extraction to disk when the caller can decode bytes.
    pub async fn read(&self, source: &MediaSource) -> Result<(Vec<u8>, &'static str)> {
        if let MediaSource::CbzEntry {
            archive_path,
            entry_name,
        } = source
        {
            let archive = archive_path.clone();
            let entry = entry_name.clone();
            return tokio::task::spawn_blocking(move || {
                local_cbz::read_cbz_entry(&archive, &entry)
            })
            .await?;
        }
        let bytes = tokio::fs::read(self.resolve_path(source).await?).await?;
        let mime = sniff_image_mime(&bytes);
        Ok((bytes, mime))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_media_resolves_without_rewriting_the_database() {
        for base in [
            "koosuto-media://localhost",
            "http://koosuto-media.localhost",
        ] {
            let source = MediaSource::cover(
                42,
                format!("{base}/remote?url=https%3A%2F%2Fexample.org%2Fcover%3Fa%3D1%26b%3D2"),
                240,
            )
            .unwrap();
            assert_eq!(
                source,
                MediaSource::cover(42, "https://example.org/cover?a=1&b=2".into(), 240).unwrap()
            );
        }
        assert!(MediaSource::cover(
            1,
            "koosuto-media://localhost/remote?url=file:///local".into(),
            360
        )
        .is_err());
    }

    #[tokio::test]
    async fn thumbnail_hit_needs_neither_original_nor_network() -> Result<()> {
        use crate::cache::test_http::{read_request, write_response};
        use image::{ImageFormat, RgbImage};
        use std::{fs, io::Cursor};
        let root = tempfile::tempdir()?;
        let core = crate::KoosutoCore::open_at(root.path().into(), true)?;
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/cover", server.local_addr()?);
        let mut bytes = Cursor::new(Vec::new());
        RgbImage::new(360, 480).write_to(&mut bytes, ImageFormat::Png)?;
        let serve = tokio::spawn(async move {
            let (mut client, _) = server.accept().await.unwrap();
            read_request(&mut client).await;
            write_response(
                &mut client,
                "200 OK",
                &[("Content-Type", "image/png")],
                bytes.get_ref(),
            )
            .await;
        });
        let entry_id = core.add_local_library_entry("Fixture".into(), None, false)?;
        let source = MediaSource::cover(entry_id, url, 180)?;
        assert_eq!(core.media.cached_path(&source).await, None);
        let path = core.media.resolve_path(&source).await?;
        serve.await?;
        assert_eq!(core.media.cached_path(&source).await, Some(path.clone()));
        assert_eq!(image::image_dimensions(&path)?, (180, 240));
        let original: String = core.db.with_conn(|c| {
            Ok(c.query_row("SELECT rel_path FROM cache_entries", [], |row| row.get(0))?)
        })?;
        fs::remove_file(core.paths.cache_dir.join(original))?;
        assert_eq!(core.media.resolve_path(&source).await?, path);
        core.shutdown().await
    }

    #[tokio::test]
    async fn local_paths_and_cbz_pages_round_trip() -> Result<()> {
        use std::{fs, io::Write};
        let root = tempfile::tempdir()?;
        let core = crate::KoosutoCore::open_at(root.path().into(), false)?;
        let png = b"\x89PNG\r\n\x1a\n";
        let path = root.path().join("page.png");
        fs::write(&path, png)?;
        let local = MediaSource::LocalFile {
            path: path.clone(),
            thumb_max_width: None,
        };
        assert_eq!(core.media.resolve_path(&local).await?, path);
        assert_eq!(core.media.read(&local).await?.1, "image/png");
        let archive = root.path().join("series.cbz");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive)?);
        zip.start_file("nested/01.png", zip::write::SimpleFileOptions::default())?;
        zip.write_all(png)?;
        zip.finish()?;
        let pages = core
            .fetch_chapter_pages("local".into(), archive.to_string_lossy().into(), None)
            .await?;
        let source = &pages[0];
        assert_eq!(core.media.read(source).await?.0, png);
        let cached = core.media.resolve_path(source).await?;
        assert!(cached.starts_with(&core.paths.cache_dir));
        assert_eq!(fs::read(&cached)?, png);
        assert_eq!(core.media.resolve_path(source).await?, cached);
        core.shutdown().await
    }
}
