use crate::db::{AppSettings, Database};
use crate::engine::EngineManager;
use crate::flaresolverr::{
    is_valid_image_response, looks_like_cloudflare_challenge, Clearance, FlareSolverrClient,
    BROWSER_USER_AGENT,
};
use anyhow::{bail, Context, Result};
use reqwest::header::{HeaderMap, ACCEPT, ACCEPT_LANGUAGE, COOKIE, USER_AGENT};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub total_bytes: u64,
    pub pinned_bytes: u64,
    pub unpinned_bytes: u64,
    pub entry_count: usize,
    pub pinned_count: usize,
    pub downloaded_cbz_count: usize,
    pub downloaded_cbz_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedCbzItem {
    pub path: String,
    pub series_name: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneReport {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

#[derive(Clone)]
pub struct CacheManager {
    cache_dir: PathBuf,
    downloads_dir: PathBuf,
    db: Database,
    http: reqwest::Client,
    flaresolverr: FlareSolverrClient,
    engine: Option<EngineManager>,
    /// Throttles SQLite `last_accessed_at` writes on hot cache hits (avoids write-lock contention when 30+ thumbnails load in parallel)
    access_touch_throttle: Arc<Mutex<HashMap<String, Instant>>>,
}

impl CacheManager {
    pub fn new(
        cache_dir: PathBuf,
        downloads_dir: PathBuf,
        db: Database,
        flaresolverr: FlareSolverrClient,
        engine: Option<EngineManager>,
    ) -> Self {
        Self {
            cache_dir,
            downloads_dir,
            db,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .user_agent(BROWSER_USER_AGENT)
                .build()
                .expect("Failed to create cache HTTP client"),
            flaresolverr,
            engine,
            access_touch_throttle: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn should_touch_access(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut guard = match self.access_touch_throttle.lock() {
            Ok(g) => g,
            Err(_) => return true,
        };
        if let Some(prev) = guard.get(key) {
            if now.duration_since(*prev) < Duration::from_secs(1800) {
                return false;
            }
        }
        if guard.len() > 2048 {
            guard.retain(|_, ts| now.duration_since(*ts) < Duration::from_secs(1800));
        }
        guard.insert(key.to_string(), now);
        true
    }

    fn thumb_path(&self, key: &str, width: u32) -> (u32, PathBuf) {
        let width = width.clamp(120, 640);
        (
            width,
            self.cache_dir
                .join("thumbs")
                .join(&key[..2])
                .join(format!("{key}_{width}.jpg")),
        )
    }

    /// Disk-only lookup matching `remote_path`'s cache key without performing network I/O.
    pub(crate) async fn cached_remote_path(
        &self,
        url: &str,
        thumb_width: Option<u32>,
    ) -> Option<PathBuf> {
        let parsed = Url::parse(url).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let connection = match &self.engine {
            Some(engine) => Some(engine.connection().await),
            None => None,
        };
        let protected = connection
            .as_ref()
            .and_then(|c| c.media_scope(&parsed).map(|scope| (c, scope)));
        let key = match protected {
            Some((connection, _)) if connection.requires_login() => return None,
            Some((_, scope)) => hash_key(&format!("{scope}\0{url}")),
            None => hash_key(url),
        };
        if let Some((_, path)) = thumb_width.map(|w| self.thumb_path(&key, w)) {
            if nonempty(&path) {
                return Some(path);
            }
        }
        self.cached_page(&key)
    }

    /// Resolve both the original and its thumbnail under the same authenticated scope.
    pub(crate) async fn remote_path(
        &self,
        url: &str,
        library_entry_id: Option<i64>,
        chapter_id: Option<&str>,
        thumb_width: Option<u32>,
    ) -> Result<PathBuf> {
        let parsed = Url::parse(url).context("Invalid page image URL")?;
        anyhow::ensure!(
            matches!(parsed.scheme(), "http" | "https"),
            "Expected HTTP(S) media"
        );
        let connection = match &self.engine {
            Some(engine) => Some(engine.connection().await),
            None => None,
        };
        let protected = connection
            .as_ref()
            .and_then(|c| c.media_scope(&parsed).map(|scope| (c, scope)));
        let key = match protected {
            Some((connection, _)) if connection.requires_login() => {
                bail!("Sign in to Suwayomi to access this image.");
            }
            Some((_, scope)) => hash_key(&format!("{scope}\0{url}")),
            None => hash_key(url),
        };
        let thumb = thumb_width.map(|w| self.thumb_path(&key, w));
        if let Some((_, path)) = &thumb {
            if nonempty(path) {
                return Ok(path.clone());
            }
        }
        let original = if let Some(hit) = self.cached_page(&key) {
            hit
        } else {
            let bytes = if let Some((connection, _)) = protected {
                let resp = connection.media(&parsed).await?.error_for_status()?;
                let status = resp.status().as_u16();
                let headers = resp.headers().clone();
                let bytes = resp.bytes().await?.to_vec();
                if !is_valid_image_response(status, &headers, &bytes) {
                    bail!("Expected a Suwayomi image (HTTP {status})");
                }
                bytes
            } else {
                self.fetch_remote_page(url, &parsed).await?
            };
            self.store_page(&key, library_entry_id, chapter_id, &bytes)?
        };
        let Some((width, path)) = thumb else {
            return Ok(original);
        };
        tokio::task::spawn_blocking(move || {
            let bytes = fs::read(&original)?;
            downscale_thumbnail_bytes(&bytes, sniff_image_mime(&bytes), width, &path);
            Ok(if nonempty(&path) { path } else { original })
        })
        .await?
    }

    fn cached_page(&self, key: &str) -> Option<PathBuf> {
        let path = self.cache_dir.join(&key[..2]).join(format!("{key}.bin"));
        if !nonempty(&path) {
            return None;
        }
        if self.should_touch_access(key) {
            let _ = self.db.with_conn(|conn| {
                conn.execute(
                    "UPDATE cache_entries SET last_accessed_at = ?1 WHERE cache_key = ?2",
                    params![chrono::Utc::now().to_rfc3339(), key],
                )?;
                Ok(())
            });
        }
        Some(path)
    }

    fn store_page(
        &self,
        key: &str,
        library_entry_id: Option<i64>,
        chapter_id: Option<&str>,
        bytes: &[u8],
    ) -> Result<PathBuf> {
        let rel_path = format!("{}/{}.bin", &key[..2], key);
        let full_path = self.cache_dir.join(&rel_path);
        atomic_write(&full_path, bytes)?;
        let now = chrono::Utc::now().to_rfc3339();
        let size = bytes.len() as i64;
        self.db.with_conn(|conn| {
            conn.execute(
                r#"
                    INSERT INTO cache_entries (
                        cache_key, kind, library_entry_id, chapter_id, rel_path,
                        size_bytes, pinned, last_accessed_at, created_at
                    ) VALUES (?1, 'page', ?2, ?3, ?4, ?5, 0, ?6, ?6)
                    ON CONFLICT(cache_key) DO UPDATE SET
                        size_bytes = excluded.size_bytes,
                        last_accessed_at = excluded.last_accessed_at
                    "#,
                params![key, library_entry_id, chapter_id, rel_path, size, now],
            )?;
            Ok(())
        })?;
        Ok(full_path)
    }

    pub(crate) fn cbz_path(&self, archive: &Path, entry: &str) -> Result<PathBuf> {
        let meta = archive.metadata()?;
        let key = hash_key(&format!(
            "cbz\0{archive:?}\0{:?}\0{}\0{entry}",
            meta.modified()?,
            meta.len()
        ));
        if let Some(hit) = self.cached_page(&key) {
            return Ok(hit);
        }
        let (bytes, _) = crate::providers::local_cbz::read_cbz_entry(archive, entry)?;
        self.store_page(&key, None, None, &bytes)
    }

    /// Fetch a remote page image, transparently solving Cloudflare challenges with FlareSolverr
    /// when enabled. Direct requests are always attempted first so non-protected hosts stay fast.
    async fn fetch_remote_page(&self, url: &str, parsed: &Url) -> Result<Vec<u8>> {
        let cf_enabled = self.flaresolverr.is_enabled().await;

        // Fast path: reuse a cached FlareSolverr clearance for this host if we already solved it.
        if cf_enabled {
            if let Some(clearance) = self.flaresolverr.cached_clearance(url).await {
                if let Ok((status, headers, body)) =
                    self.http_get_with_clearance(url, parsed, &clearance).await
                {
                    if is_valid_image_response(status, &headers, &body) {
                        return Ok(body);
                    }
                }
                self.flaresolverr.invalidate_clearance(url).await;
            }
        }

        // Plain direct request first (fast, works for all non-Cloudflare hosts).
        let (status, headers, body) = self.http_get_plain(url).await?;
        if is_valid_image_response(status, &headers, &body) {
            return Ok(body);
        }

        let blocked = looks_like_cloudflare_challenge(status, &headers, &body)
            || matches!(status, 403 | 429 | 503);
        if !blocked {
            bail!("Failed to fetch page image (HTTP {status}) from {url}");
        }

        if !cf_enabled {
            bail!(
                "Cloudflare blocked this page image (HTTP {status}). Start FlareSolverr and enable \
                 it in Settings → Engine & Storage to bypass the challenge."
            );
        }

        // Ask FlareSolverr to solve the challenge and return clearance cookies + browser UA.
        let clearance = self.flaresolverr.ensure_clearance(url).await?;
        let (status, headers, body) = self
            .http_get_with_clearance(url, parsed, &clearance)
            .await?;
        if is_valid_image_response(status, &headers, &body) {
            return Ok(body);
        }

        // Clearance may have been stale/rejected: force one fresh solve and retry.
        self.flaresolverr.invalidate_clearance(url).await;
        let fresh = self.flaresolverr.ensure_clearance(url).await?;
        let (status, headers, body) = self.http_get_with_clearance(url, parsed, &fresh).await?;
        if is_valid_image_response(status, &headers, &body) {
            return Ok(body);
        }

        bail!("Cloudflare challenge still blocked {url} after FlareSolverr bypass (HTTP {status})");
    }

    async fn http_get_plain(&self, url: &str) -> Result<(u16, HeaderMap, Vec<u8>)> {
        let resp = self
            .http
            .get(url)
            .header(
                ACCEPT,
                "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8",
            )
            .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .send()
            .await
            .with_context(|| format!("Failed to fetch page image: {url}"))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = resp.bytes().await?.to_vec();
        Ok((status, headers, body))
    }

    async fn http_get_with_clearance(
        &self,
        url: &str,
        parsed: &Url,
        clearance: &Clearance,
    ) -> Result<(u16, HeaderMap, Vec<u8>)> {
        let mut req = self
            .http
            .get(url)
            .header(
                ACCEPT,
                "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8",
            )
            .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9")
            .header(USER_AGENT, &clearance.user_agent);

        if let Some(cookie_header) = clearance.cookie_header_for(parsed) {
            req = req.header(COOKIE, cookie_header);
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("Failed to fetch page image: {url}"))?;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let body = resp.bytes().await?.to_vec();
        Ok((status, headers, body))
    }

    pub fn mark_chapter_read(&self, library_entry_id: i64, chapter_id: &str) -> Result<()> {
        let now = chrono::Utc::now().to_rfc3339();
        self.db.with_conn(|conn| {
            conn.execute(
                "UPDATE cache_entries SET marked_read_at = ?1 WHERE library_entry_id = ?2 AND chapter_id = ?3",
                params![now, library_entry_id, chapter_id],
            )?;
            Ok(())
        })
    }

    pub fn set_pin_for_path(&self, abs_path: &str, pinned: bool) -> Result<()> {
        let key = format!("dl:{}", hash_key(abs_path));
        let now = chrono::Utc::now().to_rfc3339();
        let size = fs::metadata(abs_path).map(|m| m.len() as i64).unwrap_or(0);
        self.db.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO cache_entries (
                    cache_key, kind, rel_path, size_bytes, pinned, last_accessed_at, created_at
                ) VALUES (?1, 'cbz', ?2, ?3, ?4, ?5, ?5)
                ON CONFLICT(cache_key) DO UPDATE SET
                    pinned = excluded.pinned,
                    last_accessed_at = excluded.last_accessed_at
                "#,
                params![key, abs_path, size, i32::from(pinned), now],
            )?;
            Ok(())
        })
    }

    pub fn list_downloaded_cbz(&self) -> Result<Vec<DownloadedCbzItem>> {
        let mut items = Vec::new();
        if !self.downloads_dir.exists() {
            return Ok(items);
        }
        collect_cbz_recursive(
            &self.downloads_dir,
            &self.downloads_dir,
            &self.db,
            &mut items,
        )?;
        items.sort_by(|a, b| {
            a.series_name
                .to_lowercase()
                .cmp(&b.series_name.to_lowercase())
                .then_with(|| a.file_name.cmp(&b.file_name))
        });
        Ok(items)
    }

    pub fn delete_downloaded_cbz(&self, abs_path: &str) -> Result<()> {
        let p = Path::new(abs_path);
        // Safety check: only delete inside our portable downloads_dir
        let canon_dl =
            fs::canonicalize(&self.downloads_dir).unwrap_or_else(|_| self.downloads_dir.clone());
        let canon_target = fs::canonicalize(p)?;
        if !canon_target.starts_with(&canon_dl) {
            anyhow::bail!("Refusing to delete file outside portable downloads directory");
        }
        fs::remove_file(&canon_target)?;
        let key = format!("dl:{}", hash_key(abs_path));
        let _ = self.db.with_conn(|conn| {
            conn.execute(
                "DELETE FROM cache_entries WHERE cache_key = ?1",
                params![key],
            )?;
            Ok(())
        });
        Ok(())
    }

    /// Enforce TTL (days since last access & days since marked read) and max cache GB cap,
    /// always sparing pinned entries.
    pub fn prune(&self, settings: &AppSettings) -> Result<PruneReport> {
        let now = chrono::Utc::now();
        let ttl_cutoff =
            (now - chrono::Duration::days(settings.cache_ttl_days as i64)).to_rfc3339();
        let read_cutoff =
            (now - chrono::Duration::days(settings.cache_read_ttl_days as i64)).to_rfc3339();
        let max_bytes = (settings.cache_max_gb * 1024.0 * 1024.0 * 1024.0) as u64;

        let mut removed_files = 0usize;
        let mut freed_bytes = 0u64;

        // 1. Prune expired unpinned cache entries
        let expired: Vec<(i64, String, u64)> = self.db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, rel_path, size_bytes FROM cache_entries
                WHERE kind = 'page' AND pinned = 0
                  AND (
                    last_accessed_at < ?1
                    OR (marked_read_at IS NOT NULL AND marked_read_at < ?2)
                  )
                "#,
            )?;
            let rows = stmt.query_map(params![ttl_cutoff, read_cutoff], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64))
            })?;
            Ok(rows.filter_map(Result::ok).collect())
        })?;

        for (id, rel_path, size) in expired {
            let _ = fs::remove_file(self.cache_dir.join(&rel_path));
            let _ = self.db.with_conn(|conn| {
                conn.execute("DELETE FROM cache_entries WHERE id = ?1", params![id])?;
                Ok(())
            });
            removed_files += 1;
            freed_bytes += size;
        }

        // 2. Enforce max size budget (evict LRU unpinned pages)
        let remaining: Vec<(i64, String, u64)> = self.db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, rel_path, size_bytes FROM cache_entries
                WHERE kind = 'page' AND pinned = 0
                ORDER BY last_accessed_at ASC
                "#,
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64))
            })?;
            Ok(rows.filter_map(Result::ok).collect())
        })?;

        let mut total_unpinned: u64 = remaining.iter().map(|(_, _, s)| *s).sum();
        for (id, rel_path, size) in remaining {
            if total_unpinned <= max_bytes {
                break;
            }
            let _ = fs::remove_file(self.cache_dir.join(&rel_path));
            let _ = self.db.with_conn(|conn| {
                conn.execute("DELETE FROM cache_entries WHERE id = ?1", params![id])?;
                Ok(())
            });
            total_unpinned = total_unpinned.saturating_sub(size);
            removed_files += 1;
            freed_bytes += size;
        }

        Ok(PruneReport {
            removed_files,
            freed_bytes,
        })
    }

    pub fn clear_unpinned_cache(&self) -> Result<PruneReport> {
        let rows: Vec<(i64, String, u64)> = self.db.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, rel_path, size_bytes FROM cache_entries WHERE kind = 'page' AND pinned = 0",
            )?;
            let r = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? as u64))
            })?;
            Ok(r.filter_map(Result::ok).collect())
        })?;

        let mut removed = 0;
        let mut freed = 0;
        for (id, rel_path, size) in rows {
            let _ = fs::remove_file(self.cache_dir.join(&rel_path));
            let _ = self.db.with_conn(|conn| {
                conn.execute("DELETE FROM cache_entries WHERE id = ?1", params![id])?;
                Ok(())
            });
            removed += 1;
            freed += size;
        }
        Ok(PruneReport {
            removed_files: removed,
            freed_bytes: freed,
        })
    }

    pub fn stats(&self) -> Result<CacheStats> {
        let (total_bytes, pinned_bytes, unpinned_bytes, entry_count, pinned_count) =
            self.db.with_conn(|conn| {
                let total: i64 = conn.query_row(
                    "SELECT COALESCE(SUM(size_bytes), 0) FROM cache_entries WHERE kind = 'page'",
                    [],
                    |r| r.get(0),
                )?;
                let pinned: i64 = conn.query_row(
                    "SELECT COALESCE(SUM(size_bytes), 0) FROM cache_entries WHERE kind = 'page' AND pinned = 1",
                    [],
                    |r| r.get(0),
                )?;
                let count: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM cache_entries WHERE kind = 'page'",
                    [],
                    |r| r.get(0),
                )?;
                let p_count: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM cache_entries WHERE kind = 'page' AND pinned = 1",
                    [],
                    |r| r.get(0),
                )?;
                Ok((
                    total as u64,
                    pinned as u64,
                    (total - pinned).max(0) as u64,
                    count as usize,
                    p_count as usize,
                ))
            })?;

        let downloads = self.list_downloaded_cbz().unwrap_or_default();
        let downloaded_cbz_bytes: u64 = downloads.iter().map(|d| d.size_bytes).sum();

        Ok(CacheStats {
            total_bytes,
            pinned_bytes,
            unpinned_bytes,
            entry_count,
            pinned_count,
            downloaded_cbz_count: downloads.len(),
            downloaded_cbz_bytes,
        })
    }
}

fn collect_cbz_recursive(
    root: &Path,
    dir: &Path,
    db: &Database,
    out: &mut Vec<DownloadedCbzItem>,
) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            collect_cbz_recursive(root, &p, db, out)?;
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("cbz"))
            .unwrap_or(false)
        {
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let file_name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("chapter.cbz")
                .to_string();
            let series_name = p
                .parent()
                .and_then(|par| par.strip_prefix(root).ok())
                .and_then(|rel| rel.components().next_back())
                .and_then(|c| c.as_os_str().to_str())
                .unwrap_or("Downloads")
                .to_string();
            let abs_str = p.to_string_lossy().to_string();
            let key = format!("dl:{}", hash_key(&abs_str));
            let pinned = db
                .with_conn(|conn| {
                    let v: Option<i32> = conn
                        .query_row(
                            "SELECT pinned FROM cache_entries WHERE cache_key = ?1",
                            params![key],
                            |r| r.get(0),
                        )
                        .optional()?;
                    Ok(v.unwrap_or(0) != 0)
                })
                .unwrap_or(false);

            out.push(DownloadedCbzItem {
                path: abs_str,
                series_name,
                file_name,
                size_bytes,
                pinned,
            });
        }
    }
    Ok(())
}

fn nonempty(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path.parent().context("Missing cache directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)?;
    Ok(())
}

fn hash_key(input: &str) -> String {
    let mut h1 = DefaultHasher::new();
    input.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    "koosuto".hash(&mut h2);
    input.len().hash(&mut h2);
    input.hash(&mut h2);
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

fn downscale_thumbnail_bytes(
    orig_bytes: &[u8],
    orig_mime: &'static str,
    max_width: u32,
    out_path: &Path,
) -> (Vec<u8>, &'static str) {
    use image::codecs::jpeg::JpegEncoder;
    use image::imageops::FilterType;
    use image::ImageReader;
    use std::io::Cursor;

    let Ok(reader) = ImageReader::new(Cursor::new(orig_bytes)).with_guessed_format() else {
        return (orig_bytes.to_vec(), orig_mime);
    };
    let max_height = max_width.saturating_mul(2);
    if let Ok((w, h)) = reader.into_dimensions() {
        if w <= max_width && h <= max_height {
            return (orig_bytes.to_vec(), orig_mime);
        }
    }

    let Ok(reader) = ImageReader::new(Cursor::new(orig_bytes)).with_guessed_format() else {
        return (orig_bytes.to_vec(), orig_mime);
    };
    let Ok(img) = reader.decode() else {
        return (orig_bytes.to_vec(), orig_mime);
    };
    let resized = img.resize(max_width, max_height, FilterType::Triangle);
    let rgb = resized.to_rgb8();

    let mut out = Vec::with_capacity(24 * 1024);
    let mut enc = JpegEncoder::new_with_quality(&mut out, 82);
    if enc
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .is_err()
    {
        return (orig_bytes.to_vec(), orig_mime);
    }

    let _ = atomic_write(out_path, &out);
    (out, "image/jpeg")
}

pub fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        "image/avif"
    } else {
        "image/jpeg"
    }
}

#[cfg(test)]
pub(crate) mod test_http {
    use std::collections::HashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    fn find_header_end(buf: &[u8]) -> Option<usize> {
        buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
    }

    pub async fn read_request(
        stream: &mut TcpStream,
    ) -> (String, HashMap<String, String>, Vec<u8>) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 2048];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break buf.len();
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = find_header_end(&buf) {
                break pos;
            }
        };
        let head_text = String::from_utf8_lossy(&buf[..header_end.saturating_sub(4)]).to_string();
        let mut lines = head_text.split("\r\n");
        let request_line = lines.next().unwrap_or_default().to_string();
        let mut headers = HashMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        let content_length = headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = buf.get(header_end..).unwrap_or_default().to_vec();
        while body.len() < content_length {
            let n = stream.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        (request_line, headers, body)
    }

    pub async fn write_response(
        stream: &mut TcpStream,
        status_line: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) {
        let mut resp = format!(
            "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (k, v) in headers {
            resp.push_str(&format!("{k}: {v}\r\n"));
        }
        resp.push_str("\r\n");
        let _ = stream.write_all(resp.as_bytes()).await;
        let _ = stream.write_all(body).await;
        let _ = stream.flush().await;
    }
}

#[cfg(test)]
mod tests {
    use super::test_http::{read_request, write_response};
    use super::*;
    use crate::flaresolverr::{FlareSolverrClient, FlareSolverrConfig};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn bypasses_cloudflare_via_flaresolverr_and_reuses_clearance() {
        let image_bytes: &[u8] = b"\x89PNG\r\n\x1a\nfake-image-payload";
        let cf_hits = Arc::new(AtomicUsize::new(0));
        let image_hits = Arc::new(AtomicUsize::new(0));
        let flare_hits = Arc::new(AtomicUsize::new(0));

        // Mock Cloudflare-protected image host: requires cf_clearance cookie + matching UA.
        let image_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let image_addr = image_listener.local_addr().unwrap();
        {
            let cf_hits = cf_hits.clone();
            let image_hits = image_hits.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = image_listener.accept().await else {
                        break;
                    };
                    let cf_hits = cf_hits.clone();
                    let image_hits = image_hits.clone();
                    tokio::spawn(async move {
                        let (line, headers, _) = read_request(&mut stream).await;
                        let cookie = headers.get("cookie").cloned().unwrap_or_default();
                        let ua = headers.get("user-agent").cloned().unwrap_or_default();
                        let cleared =
                            cookie.contains("cf_clearance=good") && ua == "MockChrome/1.0";
                        if line.starts_with("GET /page") && cleared {
                            image_hits.fetch_add(1, Ordering::SeqCst);
                            write_response(
                                &mut stream,
                                "200 OK",
                                &[("Content-Type", "image/png")],
                                image_bytes,
                            )
                            .await;
                        } else {
                            cf_hits.fetch_add(1, Ordering::SeqCst);
                            write_response(
                                &mut stream,
                                "403 Forbidden",
                                &[
                                    ("CF-Mitigated", "challenge"),
                                    ("Server", "cloudflare"),
                                    ("Content-Type", "text/html"),
                                ],
                                b"<html><title>Just a moment...</title></html>",
                            )
                            .await;
                        }
                    });
                }
            });
        }

        // Mock FlareSolverr HTTP API.
        let flare_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let flare_addr = flare_listener.local_addr().unwrap();
        {
            let flare_hits = flare_hits.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = flare_listener.accept().await else {
                        break;
                    };
                    let flare_hits = flare_hits.clone();
                    tokio::spawn(async move {
                        let (line, _, _) = read_request(&mut stream).await;
                        if line.starts_with("GET / ") {
                            write_response(
                                &mut stream,
                                "200 OK",
                                &[("Content-Type", "application/json")],
                                br#"{"msg":"FlareSolverr is ready!","version":"3.3.21","userAgent":"MockChrome/1.0"}"#,
                            )
                            .await;
                        } else if line.starts_with("POST /v1 ") {
                            flare_hits.fetch_add(1, Ordering::SeqCst);
                            let body = br#"{
                                "status": "ok",
                                "message": "Challenge solved!",
                                "solution": {
                                    "url": "http://127.0.0.1/page1.png",
                                    "status": 200,
                                    "cookies": [
                                        {"name":"cf_clearance","value":"good","domain":"127.0.0.1","path":"/","httpOnly":true,"secure":false}
                                    ],
                                    "userAgent": "MockChrome/1.0"
                                },
                                "version": "3.3.21"
                            }"#;
                            write_response(
                                &mut stream,
                                "200 OK",
                                &[("Content-Type", "application/json")],
                                body,
                            )
                            .await;
                        } else {
                            write_response(&mut stream, "404 Not Found", &[], b"not found").await;
                        }
                    });
                }
            });
        }

        let unique = format!(
            "koosuto_cf_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        let db = Database::open(&dir.join("app.db")).expect("open db");
        let flare = FlareSolverrClient::new(FlareSolverrConfig {
            enabled: true,
            url: format!("http://127.0.0.1:{}", flare_addr.port()),
            timeout_secs: 10,
        });
        let test_result = flare.test_connection(None).await;
        assert!(
            test_result.ok,
            "health check failed: {}",
            test_result.message
        );
        assert_eq!(test_result.version.as_deref(), Some("3.3.21"));

        let cache = CacheManager::new(dir.join("cache"), dir.join("downloads"), db, flare, None);

        let url1 = format!("http://127.0.0.1:{}/page1.png", image_addr.port());
        let path = cache
            .remote_path(&url1, None, Some("ch1"), None)
            .await
            .expect("bypass cloudflare and fetch page 1");
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, image_bytes);
        assert_eq!(sniff_image_mime(&bytes), "image/png");
        assert_eq!(
            cache
                .remote_path(&url1, None, Some("ch1"), None)
                .await
                .unwrap(),
            path
        );
        assert_eq!(flare_hits.load(Ordering::SeqCst), 1);
        assert_eq!(image_hits.load(Ordering::SeqCst), 1);
        // One blocked plain request triggered FlareSolverr.
        assert_eq!(cf_hits.load(Ordering::SeqCst), 1);

        // Next page on the same host reuses cached clearance cookies: no new FlareSolverr solve.
        let url2 = format!("http://127.0.0.1:{}/page2.png", image_addr.port());
        let path2 = cache
            .remote_path(&url2, None, Some("ch1"), None)
            .await
            .expect("reuse clearance for page 2");
        assert_eq!(fs::read(path2).unwrap(), image_bytes);
        assert_eq!(flare_hits.load(Ordering::SeqCst), 1);
        assert_eq!(image_hits.load(Ordering::SeqCst), 2);
        assert_eq!(cf_hits.load(Ordering::SeqCst), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn downscales_oversized_thumbnails_and_caches_result() {
        use image::{ImageBuffer, ImageFormat, Rgb};
        use std::io::Cursor;

        let dir = std::env::temp_dir().join(format!("koosuto_thumb_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let out_path = dir.join("thumb_360.jpg");
        let _ = fs::remove_file(&out_path);

        // Create a 1200x1800 PNG (simulating an oversized Suwayomi cover)
        let img = ImageBuffer::from_pixel(1200, 1800, Rgb([180u8, 120u8, 90u8]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .expect("encode png");

        let (thumb_bytes, mime) =
            downscale_thumbnail_bytes(&png_bytes, "image/png", 360, &out_path);
        assert_eq!(mime, "image/jpeg");
        assert!(out_path.is_file());

        let dims = image::ImageReader::new(Cursor::new(&thumb_bytes))
            .with_guessed_format()
            .expect("guess format")
            .into_dimensions()
            .expect("read dimensions");
        assert_eq!(dims, (360, 540));

        // Already-small covers are returned untouched without re-encoding
        let small = ImageBuffer::from_pixel(230, 326, Rgb([40u8, 50u8, 60u8]));
        let mut small_png = Vec::new();
        small
            .write_to(&mut Cursor::new(&mut small_png), ImageFormat::Png)
            .expect("encode small png");
        let out_small = dir.join("small.jpg");
        let (same_bytes, same_mime) =
            downscale_thumbnail_bytes(&small_png, "image/png", 360, &out_small);
        assert_eq!(same_mime, "image/png");
        assert_eq!(same_bytes, small_png);
        assert!(!out_small.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
