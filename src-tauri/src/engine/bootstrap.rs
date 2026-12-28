use crate::paths::AppPaths;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use tauri::Emitter;

/// Pinned FlareSolverr release bundled with the portable app / downloaded by bootstrap.
pub const FLARESOLVERR_VERSION: &str = "3.5.2";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const FLARESOLVERR_LINUX_URL: &str =
    "https://github.com/FlareSolverr/FlareSolverr/releases/download/v3.5.2/flaresolverr_linux_x64.tar.gz";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const FLARESOLVERR_WINDOWS_URL: &str =
    "https://github.com/FlareSolverr/FlareSolverr/releases/download/v3.5.2/flaresolverr_windows_x64.zip";
/// Fully static Xvfb (no host X11/XKB/NSS dependencies) required by FlareSolverr on Linux.
#[cfg(target_os = "linux")]
const XVFB_STATIC_URL: &str =
    "https://github.com/shkolnik/xvfb-static/releases/download/v21.1.24-r3/xvfb-static-no-glx-linux-x86_64.tar.gz";

/// Bundled FlareSolverr binaries are published upstream only for Linux x64 and Windows x64.
pub fn flaresolverr_supported() -> bool {
    (cfg!(target_os = "linux") || cfg!(target_os = "windows")) && cfg!(target_arch = "x86_64")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineAssetsStatus {
    pub jre_installed: bool,
    pub jre_path: String,
    pub suwayomi_installed: bool,
    pub suwayomi_path: String,
    pub suwayomi_version: Option<String>,
    pub flaresolverr_installed: bool,
    pub flaresolverr_path: String,
    pub flaresolverr_version: Option<String>,
    pub flaresolverr_supported: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapProgress {
    pub stage: String,
    pub message: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<f32>,
}

pub fn inspect_assets(paths: &AppPaths) -> EngineAssetsStatus {
    let java_bin = paths.java_binary();
    let jar_path = paths.suwayomi_jar();
    let version = fs::read_to_string(paths.suwayomi_version_file())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let flare_bin = paths.flaresolverr_binary();
    let flare_version = fs::read_to_string(paths.flaresolverr_version_file())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // On Linux the bundled FlareSolverr also requires its static Xvfb display.
    let flare_installed = flare_bin.is_file()
        && (!cfg!(target_os = "linux")
            || paths.flaresolverr_xvfb_bin_dir().join("Xvfb").is_file());

    EngineAssetsStatus {
        jre_installed: java_bin.is_file(),
        jre_path: java_bin.to_string_lossy().to_string(),
        suwayomi_installed: jar_path.is_file(),
        suwayomi_path: jar_path.to_string_lossy().to_string(),
        suwayomi_version: version,
        flaresolverr_installed: flare_installed,
        flaresolverr_path: flare_bin.to_string_lossy().to_string(),
        flaresolverr_version: flare_version,
        flaresolverr_supported: flaresolverr_supported(),
    }
}

pub async fn bootstrap_all(
    paths: &AppPaths,
    app_handle: &tauri::AppHandle,
    include_flaresolverr: bool,
) -> Result<EngineAssetsStatus> {
    let client = reqwest::Client::builder()
        .user_agent("Koosuto/0.1.0 (https://github.com/koosuto)")
        .build()?;

    let status = inspect_assets(paths);

    if !status.jre_installed {
        download_and_install_jre(&client, paths, app_handle).await?;
    }

    if !status.suwayomi_installed {
        download_suwayomi_jar(&client, paths, app_handle).await?;
    }

    if include_flaresolverr && !status.flaresolverr_installed && flaresolverr_supported() {
        download_and_install_flaresolverr(&client, paths, app_handle).await?;
    }

    let done_message = if include_flaresolverr && flaresolverr_supported() {
        "Portable JRE 21, Suwayomi-Server, and FlareSolverr are ready."
    } else {
        "Portable JRE 21 and Suwayomi-Server are ready."
    };
    emit_progress(app_handle, "done", done_message, 0, None, Some(100.0));

    Ok(inspect_assets(paths))
}

async fn download_and_install_jre(
    client: &reqwest::Client,
    paths: &AppPaths,
    app_handle: &tauri::AppHandle,
) -> Result<()> {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };

    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x64"
    };

    let url = format!(
        "https://api.adoptium.net/v3/binary/latest/21/ga/{os}/{arch}/jre/hotspot/normal/eclipse"
    );

    let archive_ext = if cfg!(target_os = "windows") {
        "zip"
    } else {
        "tar.gz"
    };
    let tmp_archive = paths.engine_dir.join(format!("temurin-jre21.{archive_ext}"));

    emit_progress(
        app_handle,
        "jre-download",
        &format!("Downloading portable Eclipse Temurin JRE 21 ({os}/{arch})..."),
        0,
        None,
        Some(0.0),
    );

    download_file_with_progress(
        client,
        &url,
        &tmp_archive,
        "jre-download",
        "Downloading portable JRE 21...",
        app_handle,
    )
    .await?;

    emit_progress(
        app_handle,
        "jre-extract",
        "Extracting portable JRE 21...",
        0,
        None,
        None,
    );

    let jre_dir = paths.jre_dir.clone();
    let archive_clone = tmp_archive.clone();
    tokio::task::spawn_blocking(move || extract_jre_archive(&archive_clone, &jre_dir))
        .await
        .context("JRE extraction task panicked")??;

    let _ = fs::remove_file(&tmp_archive);

    if !paths.java_binary().is_file() {
        bail!(
            "JRE extracted but java binary not found at {}",
            paths.java_binary().display()
        );
    }

    Ok(())
}

fn extract_jre_archive(archive: &Path, target_dir: &Path) -> Result<()> {
    extract_archive(archive, target_dir, true)
}

/// Extract a tar.gz (Unix) or zip (Windows) archive into `target_dir`.
/// When `strip_first` is true the archive's top-level directory is removed.
fn extract_archive(archive: &Path, target_dir: &Path, strip_first: bool) -> Result<()> {
    if target_dir.exists() {
        fs::remove_dir_all(target_dir).ok();
    }
    fs::create_dir_all(target_dir)?;

    #[cfg(target_os = "windows")]
    {
        let file = fs::File::open(archive)?;
        let mut zip = zip::ZipArchive::new(file)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let raw = Path::new(entry.name()).to_path_buf();
            let rel = if strip_first {
                strip_first_component(&raw)
            } else {
                sanitize_relative_path(&raw)
            };
            let Some(rel) = rel else {
                continue;
            };
            let out_path = target_dir.join(rel);
            if entry.is_dir() {
                fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out_file = fs::File::create(&out_path)?;
                std::io::copy(&mut entry, &mut out_file)?;
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let file = fs::File::open(archive)?;
        let gz = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(gz);
        for entry_res in tar.entries()? {
            let mut entry = entry_res?;
            let path = entry.path()?.into_owned();
            let rel = if strip_first {
                strip_first_component(&path)
            } else {
                sanitize_relative_path(&path)
            };
            let Some(rel) = rel else {
                continue;
            };
            let out_path = target_dir.join(&rel);
            if entry.header().entry_type().is_dir() {
                fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                entry.unpack(&out_path)?;
            }
        }
    }

    Ok(())
}

fn strip_first_component(path: &Path) -> Option<PathBuf> {
    let mut comps = path.components();
    comps.next()?;
    let mut out = PathBuf::new();
    for c in comps {
        if matches!(c, Component::Normal(_)) {
            out.push(c.as_os_str());
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn sanitize_relative_path(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

async fn download_and_install_flaresolverr(
    client: &reqwest::Client,
    paths: &AppPaths,
    app_handle: &tauri::AppHandle,
) -> Result<()> {
    #[cfg(target_os = "windows")]
    let (archive_url, archive_ext) = (FLARESOLVERR_WINDOWS_URL, "zip");
    #[cfg(not(target_os = "windows"))]
    let (archive_url, archive_ext) = (FLARESOLVERR_LINUX_URL, "tar.gz");

    let tmp_archive = paths.engine_dir.join(format!(
        "flaresolverr-{FLARESOLVERR_VERSION}.{archive_ext}"
    ));

    emit_progress(
        app_handle,
        "flaresolverr-download",
        &format!(
            "Downloading bundled FlareSolverr {FLARESOLVERR_VERSION} (Cloudflare bypass)..."
        ),
        0,
        None,
        Some(0.0),
    );
    download_file_with_progress(
        client,
        archive_url,
        &tmp_archive,
        "flaresolverr-download",
        "Downloading bundled FlareSolverr...",
        app_handle,
    )
    .await?;

    #[cfg(target_os = "linux")]
    {
        let tmp_xvfb = paths.engine_dir.join("xvfb-static-no-glx.tar.gz");
        emit_progress(
            app_handle,
            "flaresolverr-download",
            "Downloading bundled virtual display (Xvfb) for FlareSolverr...",
            0,
            None,
            Some(0.0),
        );
        download_file_with_progress(
            client,
            XVFB_STATIC_URL,
            &tmp_xvfb,
            "flaresolverr-download",
            "Downloading bundled Xvfb virtual display...",
            app_handle,
        )
        .await?;

        emit_progress(
            app_handle,
            "flaresolverr-extract",
            "Extracting bundled FlareSolverr...",
            0,
            None,
            None,
        );
        let dir = paths.flaresolverr_dir.clone();
        let archive_clone = tmp_archive.clone();
        tokio::task::spawn_blocking(move || extract_archive(&archive_clone, &dir, true))
            .await
            .context("FlareSolverr extraction task panicked")??;

        emit_progress(
            app_handle,
            "flaresolverr-extract",
            "Extracting bundled Xvfb virtual display...",
            0,
            None,
            None,
        );
        let xvfb_target = paths.flaresolverr_dir.join("xvfb");
        let xvfb_clone = tmp_xvfb.clone();
        tokio::task::spawn_blocking(move || extract_archive(&xvfb_clone, &xvfb_target, false))
            .await
            .context("Xvfb extraction task panicked")??;
        let _ = fs::remove_file(&tmp_xvfb);

        patch_linux_flaresolverr_bundle(&paths.flaresolverr_dir)?;
    }

    #[cfg(target_os = "windows")]
    {
        emit_progress(
            app_handle,
            "flaresolverr-extract",
            "Extracting bundled FlareSolverr...",
            0,
            None,
            None,
        );
        let dir = paths.flaresolverr_dir.clone();
        let archive_clone = tmp_archive.clone();
        tokio::task::spawn_blocking(move || extract_archive(&archive_clone, &dir, true))
            .await
            .context("FlareSolverr extraction task panicked")??;
    }

    let _ = fs::remove_file(&tmp_archive);

    let binary = paths.flaresolverr_binary();
    if !binary.is_file() {
        bail!(
            "FlareSolverr extracted but executable not found at {}",
            binary.display()
        );
    }
    fs::write(paths.flaresolverr_version_file(), FLARESOLVERR_VERSION)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn patch_linux_flaresolverr_bundle(flare_dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    // The official Linux bundle ships old PyInstaller-bundled copies of readline/tinfo
    // (which break host `/bin/sh`) and NSS/NSPR libraries (which mismatch the host's
    // dynamically loaded libsoftokn3 on modern distros). Removing them lets Chromium and
    // the Python runtime use the host's consistent system libraries.
    let internal = flare_dir.join("_internal");
    if internal.is_dir() {
        for entry in fs::read_dir(&internal)
            .with_context(|| format!("Failed to inspect {}", internal.display()))?
        {
            let entry = entry?;
            let name_os = entry.file_name();
            let name = name_os.to_string_lossy();
            let conflicts = matches!(name.as_ref(), "libreadline.so.8" | "libtinfo.so.6")
                || name.starts_with("libnss")
                || name.starts_with("libnspr")
                || name.starts_with("libsmime")
                || name.starts_with("libplc")
                || name.starts_with("libplds");
            if conflicts && entry.path().is_file() {
                fs::remove_file(entry.path()).with_context(|| {
                    format!("Failed to remove conflicting library {}", entry.path().display())
                })?;
            }
        }
    }

    let bin = flare_dir.join("flaresolverr");
    if !bin.is_file() {
        bail!(
            "FlareSolverr extracted but executable not found at {}",
            bin.display()
        );
    }
    let mut perms = fs::metadata(&bin)?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&bin, perms)?;

    let xvfb = flare_dir.join("xvfb").join("bin").join("Xvfb");
    if !xvfb.is_file() {
        bail!(
            "Bundled Xvfb was not extracted correctly (missing {})",
            xvfb.display()
        );
    }
    let mut perms = fs::metadata(&xvfb)?.permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&xvfb, perms)?;
    Ok(())
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

async fn download_suwayomi_jar(
    client: &reqwest::Client,
    paths: &AppPaths,
    app_handle: &tauri::AppHandle,
) -> Result<()> {
    emit_progress(
        app_handle,
        "suwayomi-meta",
        "Checking latest Suwayomi-Server release on GitHub...",
        0,
        None,
        None,
    );

    let release: GithubRelease = client
        .get("https://api.github.com/repos/Suwayomi/Suwayomi-Server/releases/latest")
        .send()
        .await
        .context("Failed to query Suwayomi-Server GitHub releases")?
        .error_for_status()
        .context("GitHub API returned an error for Suwayomi-Server releases")?
        .json()
        .await
        .context("Failed to parse Suwayomi-Server release metadata")?;

    let jar_asset = release
        .assets
        .iter()
        .find(|a| a.name.ends_with(".jar") && a.name.starts_with("Suwayomi-Server"))
        .or_else(|| release.assets.iter().find(|a| a.name.ends_with(".jar")))
        .context("Could not find a .jar asset in the latest Suwayomi-Server release")?;

    let tmp_jar = paths.suwayomi_dir.join("Suwayomi-Server.jar.part");
    download_file_with_progress(
        client,
        &jar_asset.browser_download_url,
        &tmp_jar,
        "suwayomi-download",
        &format!("Downloading {}...", jar_asset.name),
        app_handle,
    )
    .await?;

    fs::rename(&tmp_jar, paths.suwayomi_jar())?;
    fs::write(paths.suwayomi_version_file(), &release.tag_name)?;
    Ok(())
}

async fn download_file_with_progress(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    stage: &str,
    label: &str,
    app_handle: &tauri::AppHandle,
) -> Result<()> {
    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("Failed to request {url}"))?
        .error_for_status()
        .with_context(|| format!("HTTP error downloading {url}"))?;

    let total = resp.content_length();
    let mut file = fs::File::create(dest)
        .with_context(|| format!("Failed to create {}", dest.display()))?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_emit = std::time::Instant::now();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.context("Network stream interrupted during download")?;
        file.write_all(&bytes)?;
        downloaded += bytes.len() as u64;

        if last_emit.elapsed().as_millis() >= 150 {
            let pct = total.map(|t| (downloaded as f32 / t as f32) * 100.0);
            emit_progress(app_handle, stage, label, downloaded, total, pct);
            last_emit = std::time::Instant::now();
        }
    }

    file.flush()?;
    emit_progress(app_handle, stage, label, downloaded, total, Some(100.0));
    Ok(())
}

fn emit_progress(
    app_handle: &tauri::AppHandle,
    stage: &str,
    message: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    percent: Option<f32>,
) {
    let _ = app_handle.emit(
        "engine://bootstrap-progress",
        BootstrapProgress {
            stage: stage.to_string(),
            message: message.to_string(),
            downloaded_bytes,
            total_bytes,
            percent,
        },
    );
}
