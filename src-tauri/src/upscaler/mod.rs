use crate::db::Database;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use rusqlite::params;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex, Notify, Semaphore};

pub const REALCUGAN_VERSION: &str = "20220728";
pub const REALCUGAN_DOWNLOAD_MB: u32 = 46;

#[cfg(target_os = "windows")]
const REALCUGAN_ASSET_URL: &str = "https://github.com/nihui/realcugan-ncnn-vulkan/releases/download/20220728/realcugan-ncnn-vulkan-20220728-windows.zip";
#[cfg(target_os = "linux")]
const REALCUGAN_ASSET_URL: &str = "https://github.com/nihui/realcugan-ncnn-vulkan/releases/download/20220728/realcugan-ncnn-vulkan-20220728-ubuntu.zip";
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
const REALCUGAN_ASSET_URL: &str = "";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpscalerStatus {
    pub installed: bool,
    pub binary_path: String,
    pub models_dir: String,
    pub version: String,
    pub platform_supported: bool,
    pub download_size_mb: u32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpscalerProgressEvent {
    pub stage: String,
    pub message: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<f32>,
}

pub struct UpscaleOutput {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub status_header: &'static str,
}

#[derive(Clone)]
pub struct UpscalerManager {
    upscaler_dir: PathBuf,
    cache_dir: PathBuf,
    db: Database,
    gpu_semaphore: Arc<Semaphore>,
    inflight: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
    installing: Arc<Mutex<bool>>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl UpscalerManager {
    pub fn new(upscaler_dir: PathBuf, cache_dir: PathBuf, db: Database) -> Self {
        Self {
            upscaler_dir,
            cache_dir,
            db,
            // One Vulkan job at a time keeps VRAM flat and scrolling responsive.
            gpu_semaphore: Arc::new(Semaphore::new(1)),
            inflight: Arc::new(Mutex::new(HashMap::new())),
            installing: Arc::new(Mutex::new(false)),
            last_error: Arc::new(Mutex::new(None)),
        }
    }

    pub fn binary_path(&self) -> PathBuf {
        #[cfg(target_os = "windows")]
        let name = "realcugan-ncnn-vulkan.exe";
        #[cfg(not(target_os = "windows"))]
        let name = "realcugan-ncnn-vulkan";
        self.upscaler_dir.join(name)
    }

    pub fn is_installed(&self) -> bool {
        let bin = self.binary_path();
        if !bin.is_file() {
            return false;
        }
        let pro = self.upscaler_dir.join("models-pro").join("up2x-conservative.param");
        let se = self.upscaler_dir.join("models-se").join("up2x-conservative.param");
        pro.is_file() || se.is_file()
    }

    pub async fn status(&self) -> UpscalerStatus {
        let err = self.last_error.lock().await.clone();
        UpscalerStatus {
            installed: self.is_installed(),
            binary_path: self.binary_path().to_string_lossy().to_string(),
            models_dir: self.upscaler_dir.join("models-pro").to_string_lossy().to_string(),
            version: REALCUGAN_VERSION.to_string(),
            platform_supported: cfg!(any(target_os = "linux", target_os = "windows")),
            download_size_mb: REALCUGAN_DOWNLOAD_MB,
            last_error: err,
        }
    }

    /// 1-click portable download & extraction of Real-CUGAN Vulkan into `./data/engine/upscaler/`.
    pub async fn install(&self, app: &AppHandle) -> Result<UpscalerStatus> {
        if REALCUGAN_ASSET_URL.is_empty() {
            bail!("Prebuilt Real-CUGAN binaries are only packaged for Linux and Windows.");
        }

        {
            let mut guard = self.installing.lock().await;
            if *guard {
                bail!("Real-CUGAN AI upscaler download is already in progress.");
            }
            *guard = true;
        }

        let res = self.install_inner(app).await;
        {
            let mut guard = self.installing.lock().await;
            *guard = false;
        }
        match res {
            Ok(st) => {
                *self.last_error.lock().await = None;
                Ok(st)
            }
            Err(e) => {
                *self.last_error.lock().await = Some(e.to_string());
                Err(e)
            }
        }
    }

    async fn install_inner(&self, app: &AppHandle) -> Result<UpscalerStatus> {
        fs::create_dir_all(&self.upscaler_dir).with_context(|| {
            format!("Failed to create upscaler directory {}", self.upscaler_dir.display())
        })?;

        let emit = |stage: &str, msg: String, dl: u64, total: Option<u64>| {
            let percent = total.and_then(|t| {
                if t > 0 {
                    Some(((dl as f64 / t as f64) * 100.0).min(100.0) as f32)
                } else {
                    None
                }
            });
            let _ = app.emit(
                "upscaler://progress",
                UpscalerProgressEvent {
                    stage: stage.to_string(),
                    message: msg,
                    downloaded_bytes: dl,
                    total_bytes: total,
                    percent,
                },
            );
        };

        emit(
            "downloading",
            format!("Downloading Real-CUGAN Vulkan v{REALCUGAN_VERSION}..."),
            0,
            None,
        );

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .user_agent("Koosuto-MangaReader")
            .build()?;

        let resp = client
            .get(REALCUGAN_ASSET_URL)
            .send()
            .await
            .context("Failed to download Real-CUGAN release archive")?
            .error_for_status()
            .context("GitHub returned an error while downloading Real-CUGAN")?;

        let total = resp.content_length();
        let tmp_zip = self.upscaler_dir.join("realcugan-download.zip.part");
        let mut out_file = fs::File::create(&tmp_zip)?;
        let mut stream = resp.bytes_stream();
        let mut downloaded: u64 = 0;
        let mut last_emit = std::time::Instant::now();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.context("Network error during Real-CUGAN download")?;
            out_file.write_all(&chunk)?;
            downloaded += chunk.len() as u64;
            if last_emit.elapsed().as_millis() >= 180 {
                let mb = downloaded as f64 / (1024.0 * 1024.0);
                let msg = match total {
                    Some(t) => format!(
                        "Downloading Real-CUGAN ({:.1} / {:.1} MB)...",
                        mb,
                        t as f64 / (1024.0 * 1024.0)
                    ),
                    None => format!("Downloading Real-CUGAN ({mb:.1} MB)..."),
                };
                emit("downloading", msg, downloaded, total);
                last_emit = std::time::Instant::now();
            }
        }
        out_file.flush()?;
        drop(out_file);

        emit(
            "extracting",
            "Extracting Real-CUGAN binary & manga models...".to_string(),
            downloaded,
            total,
        );

        let dest_dir = self.upscaler_dir.clone();
        let zip_path = tmp_zip.clone();
        tokio::task::spawn_blocking(move || extract_realcugan_zip(&zip_path, &dest_dir))
            .await
            .context("Extraction task panicked")??;

        let _ = fs::remove_file(&tmp_zip);

        if !self.is_installed() {
            bail!("Real-CUGAN archive extracted, but binary or models were not found.");
        }

        emit(
            "done",
            "Real-CUGAN AI 2x upscaler installed!".to_string(),
            downloaded,
            total,
        );

        Ok(self.status().await)
    }

    pub async fn remove(&self) -> Result<UpscalerStatus> {
        if self.upscaler_dir.exists() {
            fs::remove_dir_all(&self.upscaler_dir).with_context(|| {
                format!("Failed to remove {}", self.upscaler_dir.display())
            })?;
            let _ = fs::create_dir_all(&self.upscaler_dir);
        }
        *self.last_error.lock().await = None;
        Ok(self.status().await)
    }

    /// Upscale raw page bytes via Real-CUGAN Vulkan if eligible, with transparent disk caching
    /// inside `./data/cache/up/` and automatic fallback on HD pages or missing Vulkan.
    pub async fn upscale_page_bytes(
        &self,
        bytes: Vec<u8>,
        orig_mime: &'static str,
        denoise: &str,
        max_input_width: u32,
        library_entry_id: Option<i64>,
        chapter_id: Option<&str>,
    ) -> UpscaleOutput {
        // 1. Auto-skip already-HD pages or tiny/extreme images via zero-copy header inspection.
        if let Some((w, h)) = read_image_dimensions(&bytes) {
            if w < 64 || h < 64 || w > 4096 || h > 16384 {
                return UpscaleOutput {
                    bytes,
                    mime: orig_mime,
                    status_header: "skipped-bounds",
                };
            }
            if max_input_width > 0 && w >= max_input_width {
                return UpscaleOutput {
                    bytes,
                    mime: orig_mime,
                    status_header: "skipped-hd",
                };
            }
        }

        // 2. Check if Real-CUGAN binary is installed.
        if !self.is_installed() {
            return UpscaleOutput {
                bytes,
                mime: orig_mime,
                status_header: "not-installed",
            };
        }

        let (model_folder, denoise_flag) = resolve_model_and_denoise(&self.upscaler_dir, denoise);
        let hash = sha256_hex_with_salt(&bytes, model_folder, denoise_flag);
        let cache_key = format!("up:{hash}");
        let rel_path = format!("up/{}/{}.webp", &hash[..2], hash);
        let cached_path = self.cache_dir.join(&rel_path);

        // 3. Fast disk-cache hit path.
        if cached_path.is_file() {
            if let Ok(out_bytes) = fs::read(&cached_path) {
                if !out_bytes.is_empty() {
                    let now = chrono::Utc::now().to_rfc3339();
                    let _ = self.db.with_conn(|conn| {
                        conn.execute(
                            "UPDATE cache_entries SET last_accessed_at = ?1 WHERE cache_key = ?2",
                            params![now, cache_key],
                        )?;
                        Ok(())
                    });
                    return UpscaleOutput {
                        bytes: out_bytes,
                        mime: "image/webp",
                        status_header: "ai-cached",
                    };
                }
            }
        }

        // 4. Coalesce duplicate concurrent upscale requests for the exact same page.
        let (is_leader, notify) = {
            let mut map = self.inflight.lock().await;
            if let Some(existing) = map.get(&cache_key) {
                (false, existing.clone())
            } else {
                let n = Arc::new(Notify::new());
                map.insert(cache_key.clone(), n.clone());
                (true, n)
            }
        };

        if !is_leader {
            notify.notified().await;
            if cached_path.is_file() {
                if let Ok(out_bytes) = fs::read(&cached_path) {
                    if !out_bytes.is_empty() {
                        return UpscaleOutput {
                            bytes: out_bytes,
                            mime: "image/webp",
                            status_header: "ai-cached",
                        };
                    }
                }
            }
            return UpscaleOutput {
                bytes,
                mime: orig_mime,
                status_header: "fallback",
            };
        }

        let run_result = self
            .run_vulkan_upscale(
                &bytes,
                orig_mime,
                model_folder,
                denoise_flag,
                &cache_key,
                &rel_path,
                &cached_path,
                library_entry_id,
                chapter_id,
            )
            .await;

        {
            let mut map = self.inflight.lock().await;
            map.remove(&cache_key);
        }
        notify.notify_waiters();

        match run_result {
            Ok(upscaled) => UpscaleOutput {
                bytes: upscaled,
                mime: "image/webp",
                status_header: "ai",
            },
            Err(err) => {
                *self.last_error.lock().await = Some(err.to_string());
                UpscaleOutput {
                    bytes,
                    mime: orig_mime,
                    status_header: "fallback",
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_vulkan_upscale(
        &self,
        bytes: &[u8],
        orig_mime: &'static str,
        model_folder: &str,
        denoise_flag: &str,
        cache_key: &str,
        rel_path: &str,
        cached_path: &Path,
        library_entry_id: Option<i64>,
        chapter_id: Option<&str>,
    ) -> Result<Vec<u8>> {
        let _permit = self
            .gpu_semaphore
            .acquire()
            .await
            .context("Upscaler semaphore closed")?;

        // Re-check cache after acquiring GPU slot.
        if cached_path.is_file() {
            if let Ok(existing) = fs::read(cached_path) {
                if !existing.is_empty() {
                    return Ok(existing);
                }
            }
        }

        let tmp_dir = self.cache_dir.join("up").join("_tmp");
        fs::create_dir_all(&tmp_dir)?;
        let ext = match orig_mime {
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "jpg",
        };
        let unique = format!(
            "{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let in_path = tmp_dir.join(format!("in-{unique}.{ext}"));
        let out_path = tmp_dir.join(format!("out-{unique}.webp"));

        fs::write(&in_path, bytes)?;

        let bin = self.binary_path();
        let model_path = self.upscaler_dir.join(model_folder);

        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg("-i")
            .arg(&in_path)
            .arg("-o")
            .arg(&out_path)
            .arg("-s")
            .arg("2")
            .arg("-n")
            .arg(denoise_flag)
            .arg("-m")
            .arg(&model_path)
            .arg("-f")
            .arg("webp")
            .current_dir(&self.upscaler_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let output_res = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            cmd.output(),
        )
        .await;

        let _ = fs::remove_file(&in_path);

        let output = match output_res {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                let _ = fs::remove_file(&out_path);
                bail!("Failed to launch Real-CUGAN: {e}");
            }
            Err(_) => {
                let _ = fs::remove_file(&out_path);
                bail!("Real-CUGAN timed out after 30s");
            }
        };

        if !output.status.success() || !out_path.is_file() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let _ = fs::remove_file(&out_path);
            bail!(
                "Real-CUGAN exited with status {}: {}",
                output.status,
                if stderr.is_empty() {
                    "no Vulkan GPU available or unsupported image"
                } else {
                    &stderr
                }
            );
        }

        let upscaled_bytes = fs::read(&out_path)?;
        let _ = fs::remove_file(&out_path);
        if upscaled_bytes.is_empty() {
            bail!("Real-CUGAN produced an empty output image");
        }

        // Persist into portable cache and register in cache_entries for automatic TTL/size pruning.
        if let Some(parent) = cached_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::write(cached_path, &upscaled_bytes).is_ok() {
            let now = chrono::Utc::now().to_rfc3339();
            let size = upscaled_bytes.len() as i64;
            let _ = self.db.with_conn(|conn| {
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
                    params![cache_key, library_entry_id, chapter_id, rel_path, size, now],
                )?;
                Ok(())
            });
        }

        Ok(upscaled_bytes)
    }
}

pub fn normalize_upscale_mode(mode: &str) -> &'static str {
    match mode.trim().to_lowercase().as_str() {
        "crisp" | "shader" => "crisp",
        "ai" | "neural" | "realcugan" => "ai",
        _ => "off",
    }
}

/// Maps user-friendly denoise presets to Real-CUGAN model folder + `-n` flag.
/// Real-CUGAN Pro (`models-pro`) has `-1` (conservative), `0` (no-denoise), `3` (denoise3x),
/// while `models-se` adds `1` (denoise1x) and `2` (denoise2x).
pub fn resolve_model_and_denoise(upscaler_dir: &Path, preset: &str) -> (&'static str, &'static str) {
    let has_pro = upscaler_dir
        .join("models-pro")
        .join("up2x-conservative.param")
        .is_file();
    let has_se = upscaler_dir
        .join("models-se")
        .join("up2x-conservative.param")
        .is_file();

    match preset.trim().to_lowercase().as_str() {
        "no-denoise" => (if has_pro { "models-pro" } else { "models-se" }, "0"),
        "denoise1x" => (if has_se { "models-se" } else { "models-pro" }, if has_se { "1" } else { "-1" }),
        "denoise2x" => (if has_se { "models-se" } else { "models-pro" }, if has_se { "2" } else { "3" }),
        "denoise3x" => (if has_pro { "models-pro" } else { "models-se" }, "3"),
        _ => (if has_pro { "models-pro" } else { "models-se" }, "-1"),
    }
}

fn sha256_hex_with_salt(bytes: &[u8], model_folder: &str, denoise_flag: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"koosuto-up-v1:");
    h.update(model_folder.as_bytes());
    h.update(b":");
    h.update(denoise_flag.as_bytes());
    h.update(b":");
    h.update(bytes);
    let digest = h.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Safely extract `realcugan-ncnn-vulkan` binary + `models-pro/` + `models-se/` from the official zip.
fn extract_realcugan_zip(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };

        // Strip top-level folder (e.g. `realcugan-ncnn-vulkan-20220728-ubuntu/...`)
        let components: Vec<_> = enclosed.components().collect();
        if components.len() < 2 {
            continue;
        }
        let rel: PathBuf = components[1..].iter().collect();
        let rel_str = rel.to_string_lossy();

        // Keep only the executable, shared libs (e.g. vcomp140.dll on Windows), and manga models.
        let keep = rel_str.starts_with("models-pro/")
            || rel_str.starts_with("models-se/")
            || rel_str == "realcugan-ncnn-vulkan"
            || rel_str == "realcugan-ncnn-vulkan.exe"
            || rel_str.ends_with(".dll");

        if !keep || entry.is_dir() {
            continue;
        }

        let target = dest_dir.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut out)?;

        #[cfg(unix)]
        if rel_str == "realcugan-ncnn-vulkan" {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
        }
    }

    Ok(())
}

/// Zero-dependency, instant image header dimension reader (PNG, JPEG, WebP, GIF).
pub fn read_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + length(4) + "IHDR"(4) + width(4 BE) + height(4 BE)
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((w, h));
    }

    // GIF: "GIF87a" / "GIF89a" + width(2 LE) + height(2 LE)
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some((w, h));
    }

    // WebP: "RIFF" + size(4) + "WEBP" + chunk ("VP8 ", "VP8L", "VP8X")
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" if bytes.len() >= 30 => {
                let w = 1 + (bytes[24] as u32 | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
                let h = 1 + (bytes[27] as u32 | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
                return Some((w, h));
            }
            b"VP8L" if bytes.len() >= 25 && bytes[20] == 0x2f => {
                let b0 = bytes[21] as u32;
                let b1 = bytes[22] as u32;
                let b2 = bytes[23] as u32;
                let b3 = bytes[24] as u32;
                let w = 1 + (b0 | ((b1 & 0x3f) << 8));
                let h = 1 + ((b1 >> 6) | (b2 << 2) | ((b3 & 0x0f) << 10));
                return Some((w, h));
            }
            b"VP8 " if bytes.len() >= 30 && &bytes[23..26] == b"\x9d\x01\x2a" => {
                let w = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3fff) as u32;
                let h = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3fff) as u32;
                return Some((w, h));
            }
            _ => {}
        }
    }

    // JPEG: scan SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15 markers
    if bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        let mut i = 2usize;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xff {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xff {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            // Standalone markers without length
            if marker == 0xd9 || marker == 0xda {
                break;
            }
            if (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
            );
            if is_sof && seg_len >= 7 {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                if w > 0 && h > 0 {
                    return Some((w, h));
                }
            }
            i += seg_len;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_jpeg_webp_and_gif_dimensions() {
        // Minimal PNG header 920x1340
        let mut png = vec![0u8; 24];
        png[0..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png[12..16].copy_from_slice(b"IHDR");
        png[16..20].copy_from_slice(&920u32.to_be_bytes());
        png[20..24].copy_from_slice(&1340u32.to_be_bytes());
        assert_eq!(read_image_dimensions(&png), Some((920, 1340)));

        // Minimal JPEG SOI + SOF0 800x1200
        let jpeg: Vec<u8> = vec![
            0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x04, 0xb0, 0x03, 0x20, 0x01, 0x01, 0x11,
            0x00,
        ];
        assert_eq!(read_image_dimensions(&jpeg), Some((800, 1200)));

        // Minimal WebP VP8X 1080x1620
        let mut webp = vec![0u8; 30];
        webp[0..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        webp[12..16].copy_from_slice(b"VP8X");
        let w_m1 = 1079u32;
        let h_m1 = 1619u32;
        webp[24] = (w_m1 & 0xff) as u8;
        webp[25] = ((w_m1 >> 8) & 0xff) as u8;
        webp[26] = ((w_m1 >> 16) & 0xff) as u8;
        webp[27] = (h_m1 & 0xff) as u8;
        webp[28] = ((h_m1 >> 8) & 0xff) as u8;
        webp[29] = ((h_m1 >> 16) & 0xff) as u8;
        assert_eq!(read_image_dimensions(&webp), Some((1080, 1620)));

        // Minimal GIF 640x480
        let mut gif = vec![0u8; 10];
        gif[0..6].copy_from_slice(b"GIF89a");
        gif[6..8].copy_from_slice(&640u16.to_le_bytes());
        gif[8..10].copy_from_slice(&480u16.to_le_bytes());
        assert_eq!(read_image_dimensions(&gif), Some((640, 480)));
    }

    #[test]
    fn normalizes_modes_and_skips_hd_pages() {
        assert_eq!(normalize_upscale_mode("crisp"), "crisp");
        assert_eq!(normalize_upscale_mode("AI"), "ai");
        assert_eq!(normalize_upscale_mode("garbage"), "off");

        let tmp = std::env::temp_dir().join(format!("koosuto-up-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = Database::open(&tmp.join("app.db")).unwrap();
        let mgr = UpscalerManager::new(tmp.join("upscaler"), tmp.join("cache"), db);

        // 1920x2700 PNG should auto-skip when max_input_width = 1600
        let mut hd_png = vec![0u8; 24];
        hd_png[0..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        hd_png[12..16].copy_from_slice(b"IHDR");
        hd_png[16..20].copy_from_slice(&1920u32.to_be_bytes());
        hd_png[20..24].copy_from_slice(&2700u32.to_be_bytes());

        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = rt.block_on(mgr.upscale_page_bytes(
            hd_png.clone(),
            "image/png",
            "conservative",
            1600,
            None,
            None,
        ));
        assert_eq!(out.status_header, "skipped-hd");
        assert_eq!(out.bytes, hd_png);

        let _ = fs::remove_dir_all(&tmp);
    }
}
