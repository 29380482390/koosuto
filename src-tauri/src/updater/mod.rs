use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_UPDATE_MANIFEST_URL: &str =
    "https://github.com/29380482390/koosuto/releases/latest/download/latest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformAsset {
    pub url: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: Option<String>,
    #[serde(default)]
    pub release_url: Option<String>,
    pub platforms: HashMap<String, PlatformAsset>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub notes: String,
    pub pub_date: Option<String>,
    pub release_url: Option<String>,
    pub download_url: Option<String>,
    pub sha256: Option<String>,
    pub platform_key: String,
}

pub fn current_platform_key() -> &'static str {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-aarch64"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows-aarch64"
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
    )))]
    {
        "unknown"
    }
}

/// Parses a `v1.2.3` or `1.2.3` semver string into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Cleans up leftover `<exe>.old` binary renamed during a previous Windows self-update.
pub fn cleanup_stale_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_backup_path(&exe);
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
        let staged = staged_download_path(&exe);
        if staged.exists() {
            let _ = std::fs::remove_file(&staged);
        }
    }
}

fn staged_download_path(exe: &Path) -> PathBuf {
    let mut os = exe.as_os_str().to_os_string();
    os.push(".new");
    PathBuf::from(os)
}

fn old_backup_path(exe: &Path) -> PathBuf {
    let mut os = exe.as_os_str().to_os_string();
    os.push(".old");
    PathBuf::from(os)
}

pub async fn check_for_update(manifest_url: &str) -> Result<AppUpdateCheckResult> {
    let url = if manifest_url.trim().is_empty() {
        DEFAULT_UPDATE_MANIFEST_URL
    } else {
        manifest_url.trim()
    };

    let client = reqwest::Client::builder()
        .user_agent(format!("Koosuto/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .build()?;

    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("Failed to reach update feed: {url}"))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Update feed returned HTTP {} ({url})",
            resp.status()
        ));
    }

    let manifest: UpdateManifest = resp
        .json()
        .await
        .context("Update manifest is not valid Koosuto latest.json")?;

    let current = env!("CARGO_PKG_VERSION").to_string();
    let platform_key = current_platform_key().to_string();
    let asset = manifest.platforms.get(&platform_key);
    let update_available = is_newer_version(&current, &manifest.version) && asset.is_some();

    Ok(AppUpdateCheckResult {
        current_version: current,
        latest_version: manifest.version,
        update_available,
        notes: manifest.notes,
        pub_date: manifest.pub_date,
        release_url: manifest.release_url,
        download_url: asset.map(|a| a.url.clone()),
        sha256: asset.and_then(|a| a.sha256.clone()),
        platform_key,
    })
}

/// Downloads the updated portable binary, verifies its SHA-256 digest (when provided),
/// atomically swaps it alongside `./data/` without touching user data, and spawns the new process.
pub async fn download_and_install_update(manifest_url: &str) -> Result<String> {
    let info = check_for_update(manifest_url).await?;
    if !info.update_available {
        return Err(anyhow!(
            "Already on the latest version (v{}).",
            info.current_version
        ));
    }
    let download_url = info
        .download_url
        .ok_or_else(|| anyhow!("No binary published for platform {}", info.platform_key))?;

    let parsed = url::Url::parse(&download_url).context("Invalid update download URL")?;
    if parsed.scheme() != "https" {
        return Err(anyhow!("Refusing non-HTTPS update URL: {download_url}"));
    }

    let client = reqwest::Client::builder()
        .user_agent(format!("Koosuto/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(180))
        .build()?;

    let resp = client
        .get(&download_url)
        .send()
        .await
        .with_context(|| format!("Failed to download update from {download_url}"))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Update binary download failed with HTTP {}",
            resp.status()
        ));
    }

    let bytes = resp.bytes().await.context("Failed reading update payload")?;
    if bytes.len() < 1024 * 512 {
        return Err(anyhow!(
            "Downloaded binary looks too small ({} bytes); aborting swap.",
            bytes.len()
        ));
    }

    if let Some(expected) = info.sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(anyhow!(
                "SHA-256 mismatch! Expected {expected}, got {actual}. Update aborted."
            ));
        }
    }

    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    let staged = staged_download_path(&exe);
    #[cfg(windows)]
    let old = old_backup_path(&exe);

    std::fs::write(&staged, &bytes)
        .with_context(|| format!("Failed to write staged binary at {}", staged.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
            .context("Failed to mark updated binary executable")?;
        std::fs::rename(&staged, &exe).with_context(|| {
            format!(
                "Failed to replace {} with {}",
                exe.display(),
                staged.display()
            )
        })?;
    }

    #[cfg(windows)]
    {
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
        // Windows allows renaming a currently running .exe!
        std::fs::rename(&exe, &old).with_context(|| {
            format!("Failed to move running exe to {}", old.display())
        })?;
        if let Err(err) = std::fs::rename(&staged, &exe) {
            // Roll back so the user is never left without koosuto.exe
            let _ = std::fs::rename(&old, &exe);
            return Err(err).context("Failed to place new koosuto.exe");
        }
    }

    // Spawn the newly installed binary; caller will gracefully exit current process
    let mut cmd = std::process::Command::new(&exe);
    if let Some(parent) = exe.parent() {
        cmd.current_dir(parent);
    }
    let _ = cmd.spawn();

    Ok(info.latest_version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_cleanly() {
        assert!(is_newer_version("1.0.0", "1.0.1"));
        assert!(is_newer_version("1.0.0", "v1.2.0"));
        assert!(is_newer_version("1.9.9", "2.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));
        assert!(!is_newer_version("1.2.0", "1.1.9"));
        assert!(!is_newer_version("1.0.0", "not-a-version"));
    }

    #[test]
    fn computes_expected_sha256_and_parses_manifest() {
        // Verify exact NIST SHA-256 of "abc"
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let raw = r#"{
            "version": "1.1.0",
            "notes": "Added smooth updates",
            "platforms": {
                "linux-x86_64": { "url": "https://example.com/koosuto", "sha256": "deadbeef" },
                "windows-x86_64": { "url": "https://example.com/koosuto.exe" }
            }
        }"#;
        let parsed: UpdateManifest = serde_json::from_str(raw).expect("parse manifest");
        assert_eq!(parsed.version, "1.1.0");
        assert_eq!(parsed.platforms.len(), 2);
    }
}
