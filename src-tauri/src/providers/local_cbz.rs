use crate::matching::normalize::parse_chapter_number;
use crate::providers::{PagedMangaList, RemoteChapter, RemoteManga, SourceInfo, SourceProvider};
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const LOCAL_SOURCE_ID: &str = "koosuto-local";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSeriesSummary {
    pub id: String,
    pub title: String,
    pub path: String,
    pub chapter_count: usize,
    pub is_single_archive: bool,
}

/// Built-in zero-dependency Local `.cbz` / Image Folder reader implemented directly in Rust.
#[derive(Clone)]
pub struct LocalCbzProvider {
    local_root: PathBuf,
}

impl LocalCbzProvider {
    pub fn new(local_root: PathBuf) -> Self {
        Self { local_root }
    }

    pub fn scan_series(&self) -> Result<Vec<LocalSeriesSummary>> {
        if !self.local_root.exists() {
            return Ok(Vec::new());
        }

        let mut list = Vec::new();
        for entry in fs::read_dir(&self.local_root)? {
            let entry = entry?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }

            if path.is_dir() {
                let chapters = Self::scan_chapters_in_dir(&path, false)?;
                if !chapters.is_empty() {
                    list.push(LocalSeriesSummary {
                        id: path.to_string_lossy().to_string(),
                        title: name.to_string(),
                        path: path.to_string_lossy().to_string(),
                        chapter_count: chapters.len(),
                        is_single_archive: false,
                    });
                }
            } else if is_cbz_archive(&path) {
                let title = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(name)
                    .to_string();
                list.push(LocalSeriesSummary {
                    id: path.to_string_lossy().to_string(),
                    title,
                    path: path.to_string_lossy().to_string(),
                    chapter_count: 1,
                    is_single_archive: true,
                });
            }
        }

        list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        Ok(list)
    }

    // A library refresh only needs filenames; avoid opening every CBZ.
    pub fn chapter_index(path: &Path) -> Result<Vec<RemoteChapter>> {
        if path.is_dir() {
            Self::scan_chapters_in_dir(path, false)
        } else if path.is_file() && is_cbz_archive(path) {
            Ok(vec![Self::single_archive(path, None)])
        } else {
            Ok(Vec::new())
        }
    }

    fn single_archive(path: &Path, page_count: Option<i32>) -> RemoteChapter {
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Chapter 1");
        let id = path.to_string_lossy().to_string();
        RemoteChapter {
            id: id.clone(),
            manga_id: id.clone(),
            name: name.into(),
            chapter_number: parse_chapter_number(name, None).or(Some(1.0)),
            scanlator: Some("Local CBZ".into()),
            upload_date: None,
            url: id,
            page_count,
            is_downloaded: true,
            is_read: false,
            last_page_read: 0,
        }
    }

    fn scan_chapters_in_dir(series_dir: &Path, count_pages: bool) -> Result<Vec<RemoteChapter>> {
        let mut chapters = Vec::new();
        let mut direct_images = Vec::new();

        for entry in fs::read_dir(series_dir)? {
            let entry = entry?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }

            if is_cbz_archive(&path) {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(name)
                    .to_string();
                let ch_num = parse_chapter_number(&stem, None);
                let page_count = if count_pages {
                    count_cbz_images(&path).ok().map(|c| c as i32)
                } else {
                    None
                };
                chapters.push(RemoteChapter {
                    id: path.to_string_lossy().to_string(),
                    manga_id: series_dir.to_string_lossy().to_string(),
                    name: stem,
                    chapter_number: ch_num,
                    scanlator: Some("Local CBZ".to_string()),
                    upload_date: None,
                    url: path.to_string_lossy().to_string(),
                    page_count,
                    is_downloaded: true,
                    is_read: false,
                    last_page_read: 0,
                });
            } else if path.is_dir() {
                let imgs = list_dir_images(&path)?;
                if !imgs.is_empty() {
                    let ch_num = parse_chapter_number(name, None);
                    chapters.push(RemoteChapter {
                        id: path.to_string_lossy().to_string(),
                        manga_id: series_dir.to_string_lossy().to_string(),
                        name: name.to_string(),
                        chapter_number: ch_num,
                        scanlator: Some("Local Folder".to_string()),
                        upload_date: None,
                        url: path.to_string_lossy().to_string(),
                        page_count: Some(imgs.len() as i32),
                        is_downloaded: true,
                        is_read: false,
                        last_page_read: 0,
                    });
                }
            } else if is_image_file(&path) {
                direct_images.push(path);
            }
        }

        // If the series directory itself directly contains images, treat it as Chapter 1
        if chapters.is_empty() && !direct_images.is_empty() {
            let title = series_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Chapter 1")
                .to_string();
            chapters.push(RemoteChapter {
                id: series_dir.to_string_lossy().to_string(),
                manga_id: series_dir.to_string_lossy().to_string(),
                name: title,
                chapter_number: Some(1.0),
                scanlator: Some("Local Folder".to_string()),
                upload_date: None,
                url: series_dir.to_string_lossy().to_string(),
                page_count: Some(direct_images.len() as i32),
                is_downloaded: true,
                is_read: false,
                last_page_read: 0,
            });
        }

        chapters.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        Ok(chapters)
    }

    /// Return ordered internal page references for a local `.cbz` archive or image folder.
    /// Encodes references as `local-cbz://<archive_path>|<entry_name>` or `local-file://<file_path>`.
    pub fn list_chapter_pages(&self, chapter_path: &Path) -> Result<Vec<String>> {
        if chapter_path.is_dir() {
            let imgs = list_dir_images(chapter_path)?;
            Ok(imgs
                .into_iter()
                .map(|p| format!("local-file://{}", p.to_string_lossy()))
                .collect())
        } else if is_cbz_archive(chapter_path) {
            let entries = list_cbz_image_entries(chapter_path)?;
            let archive_str = chapter_path.to_string_lossy();
            Ok(entries
                .into_iter()
                .map(|entry| format!("local-cbz://{archive_str}|{entry}"))
                .collect())
        } else {
            bail!(
                "Unsupported local chapter path: {}",
                chapter_path.display()
            )
        }
    }
}

/// Read an image entry directly out of a `.cbz` (ZIP) archive into memory with its MIME type.
pub fn read_cbz_entry(archive_path: &Path, entry_name: &str) -> Result<(Vec<u8>, &'static str)> {
    let file = fs::File::open(archive_path)
        .with_context(|| format!("Failed to open CBZ archive: {}", archive_path.display()))?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut entry = zip
        .by_name(entry_name)
        .with_context(|| format!("Entry '{entry_name}' not found in CBZ"))?;
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut bytes)?;
    Ok((bytes, mime_from_path(Path::new(entry_name))))
}

pub fn read_local_image(file_path: &Path) -> Result<(Vec<u8>, &'static str)> {
    let bytes = fs::read(file_path)
        .with_context(|| format!("Failed to read local image: {}", file_path.display()))?;
    Ok((bytes, mime_from_path(file_path)))
}

pub fn list_cbz_image_entries(archive_path: &Path) -> Result<Vec<String>> {
    let file = fs::File::open(archive_path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut names = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if !name.starts_with("__MACOSX/") && is_image_path_str(&name) {
            names.push(name);
        }
    }
    names.sort_by(|a, b| natural_cmp(a, b));
    Ok(names)
}

fn count_cbz_images(archive_path: &Path) -> Result<usize> {
    Ok(list_cbz_image_entries(archive_path)?.len())
}

fn list_dir_images(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut imgs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_file() && is_image_file(&p) {
            imgs.push(p);
        }
    }
    imgs.sort_by(|a, b| {
        let sa = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let sb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        natural_cmp(sa, sb)
    });
    Ok(imgs)
}

pub fn is_cbz_archive(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "cbz" | "zip"))
            .unwrap_or(false)
}

fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "avif" | "gif" | "bmp"
            )
        })
        .unwrap_or(false)
}

fn is_image_path_str(name: &str) -> bool {
    is_image_file(Path::new(name))
}

pub fn mime_from_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        _ => "image/jpeg",
    }
}

/// Natural alphanumeric comparator so `page_2.jpg` sorts before `page_10.jpg`.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();

    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(&ca), Some(&cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(&c) = ia.peek() {
                    if c.is_ascii_digit() {
                        na.push(c);
                        ia.next();
                    } else {
                        break;
                    }
                }
                let mut nb = String::new();
                while let Some(&c) = ib.peek() {
                    if c.is_ascii_digit() {
                        nb.push(c);
                        ib.next();
                    } else {
                        break;
                    }
                }
                let va = na.parse::<u128>().unwrap_or(0);
                let vb = nb.parse::<u128>().unwrap_or(0);
                match va.cmp(&vb) {
                    std::cmp::Ordering::Equal => continue,
                    ord => return ord,
                }
            }
            (Some(&ca), Some(&cb)) => {
                ia.next();
                ib.next();
                match ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase()) {
                    std::cmp::Ordering::Equal => continue,
                    ord => return ord,
                }
            }
        }
    }
}

#[async_trait]
impl SourceProvider for LocalCbzProvider {
    fn provider_type(&self) -> &'static str {
        "local"
    }

    async fn list_sources(&self) -> Result<Vec<SourceInfo>> {
        Ok(vec![SourceInfo {
            id: LOCAL_SOURCE_ID.to_string(),
            provider_type: "local".to_string(),
            name: "Local CBZ / Folders".to_string(),
            lang: "local".to_string(),
            icon_url: None,
            supports_latest: false,
            is_nsfw: false,
        }])
    }

    async fn search(&self, _source_id: &str, query: &str, _page: u32) -> Result<PagedMangaList> {
        let q = query.trim().to_lowercase();
        let items = self
            .scan_series()?
            .into_iter()
            .filter(|s| q.is_empty() || s.title.to_lowercase().contains(&q))
            .map(|s| RemoteManga {
                id: s.id,
                source_id: LOCAL_SOURCE_ID.to_string(),
                title: s.title,
                url: s.path,
                thumbnail_url: None,
                author: None,
                description: None,
            })
            .collect();
        Ok(PagedMangaList {
            items,
            has_next_page: false,
        })
    }

    async fn popular(&self, source_id: &str, page: u32) -> Result<PagedMangaList> {
        self.search(source_id, "", page).await
    }

    async fn latest(&self, source_id: &str, page: u32) -> Result<PagedMangaList> {
        self.search(source_id, "", page).await
    }

    async fn fetch_chapters(&self, manga_id: &str, _force_refresh: bool) -> Result<Vec<RemoteChapter>> {
        let path = Path::new(manga_id);
        if path.is_dir() {
            Self::scan_chapters_in_dir(path, true)
        } else if is_cbz_archive(path) {
            let page_count = count_cbz_images(path).ok().map(|c| c as i32);
            Ok(vec![Self::single_archive(path, page_count)])
        } else {
            Ok(Vec::new())
        }
    }

    async fn fetch_page_urls(&self, chapter_id: &str) -> Result<Vec<String>> {
        self.list_chapter_pages(Path::new(chapter_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_and_naturally_sorts_cbz_archive_pages() {
        let dir = std::env::temp_dir().join(format!("koosuto_cbz_test_{}", std::process::id()));
        let series = dir.join("TestManga");
        let _ = fs::create_dir_all(&series);
        let cbz_path = series.join("Vol. 1 Ch. 02.cbz");

        {
            let f = fs::File::create(&cbz_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("page_10.jpg", opts).unwrap();
            zw.write_all(b"img10").unwrap();
            zw.start_file("page_2.jpg", opts).unwrap();
            zw.write_all(b"img2").unwrap();
            zw.finish().unwrap();
        }

        let provider = LocalCbzProvider::new(dir.clone());
        let found = provider.scan_series().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "TestManga");

        let entries = list_cbz_image_entries(&cbz_path).unwrap();
        assert_eq!(entries, vec!["page_2.jpg", "page_10.jpg"]);

        let (bytes, mime) = read_cbz_entry(&cbz_path, "page_2.jpg").unwrap();
        assert_eq!(bytes, b"img2");
        assert_eq!(mime, "image/jpeg");

        let _ = fs::remove_dir_all(&dir);
    }
}
