use crate::db::AppSettings;
use crate::flaresolverr::normalize_base_url;
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

/// Ensure `./data/engine/data/server.conf` configures Suwayomi for headless portable sidecar usage
/// with `server.downloadAsCbz = true` and FlareSolverr Cloudflare bypass settings,
/// while preserving any custom user-added lines.
pub fn ensure_server_conf(
    conf_path: &Path,
    settings: &AppSettings,
    downloads_dir: &Path,
) -> Result<()> {
    let downloads_escaped = downloads_dir
        .to_string_lossy()
        .replace('\\', "/");
    let flare_url_escaped = normalize_base_url(&settings.flaresolverr_url).replace('"', "\\\"");
    let flare_enabled = if settings.flaresolverr_enabled {
        "true"
    } else {
        "false"
    };
    let flare_timeout = settings.flaresolverr_timeout_secs.clamp(5, 300).to_string();

    let managed_entries: Vec<(&str, String)> = vec![
        ("server.ip", "\"127.0.0.1\"".to_string()),
        ("server.port", settings.engine_port.to_string()),
        ("server.webUIEnabled", "false".to_string()),
        ("server.initialOpenInBrowserEnabled", "false".to_string()),
        ("server.systemTrayEnabled", "false".to_string()),
        ("server.downloadAsCbz", "true".to_string()),
        ("server.downloadsPath", format!("\"{downloads_escaped}\"")),
        ("server.autoDownloadNewChapters", "false".to_string()),
        ("server.flareSolverrEnabled", flare_enabled.to_string()),
        (
            "server.flareSolverrUrl",
            format!("\"{flare_url_escaped}\""),
        ),
        ("server.flareSolverrTimeout", flare_timeout),
    ];

    let existing = fs::read_to_string(conf_path).unwrap_or_default();
    let mut output_lines: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();

    for line in existing.lines() {
        let trimmed = line.trim();
        let mut replaced = false;
        for (key, value) in &managed_entries {
            if let Some(rest) = trimmed.strip_prefix(key) {
                let rest_trimmed = rest.trim_start();
                if rest_trimmed.starts_with('=') || rest_trimmed.starts_with(':') {
                    output_lines.push(format!("{key} = {value}"));
                    seen.insert(key);
                    replaced = true;
                    break;
                }
            }
        }
        if !replaced {
            output_lines.push(line.to_string());
        }
    }

    if output_lines.is_empty() {
        output_lines.push("# Managed by Koosuto (custom user settings below are preserved)".to_string());
    }

    for (key, value) in &managed_entries {
        if !seen.contains(key) {
            output_lines.push(format!("{key} = {value}"));
        }
    }

    let final_text = output_lines.join("\n") + "\n";
    fs::write(conf_path, final_text)
        .with_context(|| format!("Failed to write Suwayomi config at {}", conf_path.display()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_custom_lines_and_enforces_cbz() {
        let dir = std::env::temp_dir().join(format!("koosuto_conf_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let conf = dir.join("server.conf");
        fs::write(
            &conf,
            "server.downloadAsCbz = false\nserver.customUserFlag = 42\nserver.flareSolverrEnabled = false\n",
        )
        .unwrap();

        let mut settings = AppSettings::default();
        settings.engine_port = 4567;
        settings.flaresolverr_enabled = true;
        settings.flaresolverr_url = "http://127.0.0.1:8191/v1".to_string();
        settings.flaresolverr_timeout_secs = 90;

        ensure_server_conf(&conf, &settings, &dir.join("downloads")).unwrap();
        let text = fs::read_to_string(&conf).unwrap();
        assert!(text.contains("server.downloadAsCbz = true"));
        assert!(text.contains("server.customUserFlag = 42"));
        assert!(text.contains("server.port = 4567"));
        assert!(text.contains("server.flareSolverrEnabled = true"));
        assert!(text.contains("server.flareSolverrUrl = \"http://127.0.0.1:8191\""));
        assert!(text.contains("server.flareSolverrTimeout = 90"));
        assert!(!text.contains("server.flareSolverrEnabled = false"));

        let _ = fs::remove_dir_all(&dir);
    }
}
