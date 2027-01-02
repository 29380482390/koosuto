use anyhow::{Context, Result};
use serde::Serialize;
use std::fs;
#[cfg(feature = "desktop-sidecar")]
use std::path::Path;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPaths {
    pub portable: bool,
    pub root: PathBuf,
    pub db_file: PathBuf,
    pub engine_dir: PathBuf,
    pub jre_dir: PathBuf,
    pub suwayomi_dir: PathBuf,
    pub suwayomi_data_dir: PathBuf,
    pub suwayomi_conf: PathBuf,
    pub flaresolverr_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub downloads_dir: PathBuf,
    pub local_library_dir: PathBuf,
}

impl AppPaths {
    #[cfg(feature = "desktop-sidecar")]
    /// Resolve application data directories with 100% portable mode as the default.
    ///
    /// Resolution order:
    /// 1. `--data-dir <PATH>` CLI flag or `KOOSUTO_DATA_DIR` environment variable.
    /// 2. If `--non-portable` CLI flag or `KOOSUTO_PORTABLE=0` is set -> standard OS app data dir.
    /// 3. Portable `./data`:
    ///    - In release builds: `<dir_of_executable>/data`
    ///    - In debug builds: `<workspace_root>/data` (so `cargo clean` never wipes user dev data)
    pub fn resolve_portable() -> Result<Self> {
        let args: Vec<String> = std::env::args().collect();

        let cli_data_dir = args
            .windows(2)
            .find(|w| w[0] == "--data-dir")
            .map(|w| PathBuf::from(&w[1]));

        let env_data_dir = std::env::var_os("KOOSUTO_DATA_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);

        let non_portable = args.iter().any(|a| a == "--non-portable")
            || std::env::var("KOOSUTO_PORTABLE")
                .map(|v| v == "0" || v.eq_ignore_ascii_case("false"))
                .unwrap_or(false);

        let (portable, root) = if let Some(custom) = cli_data_dir.or(env_data_dir) {
            (true, custom)
        } else if non_portable {
            let base = dirs::data_dir()
                .context("Could not determine OS data directory")?
                .join("koosuto");
            (false, base)
        } else {
            let portable_root = resolve_portable_root()?;
            (true, portable_root)
        };

        Self::from_root(root, portable)
    }

    pub fn from_root(root: PathBuf, portable: bool) -> Result<Self> {
        let engine_dir = root.join("engine");
        let jre_dir = engine_dir.join(format!(
            "jre-{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        let suwayomi_dir = engine_dir.join("suwayomi");
        let suwayomi_data_dir = engine_dir.join("data");
        let suwayomi_conf = suwayomi_data_dir.join("server.conf");
        let flaresolverr_dir = engine_dir.join(format!(
            "flaresolverr-{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        let cache_dir = root.join("cache");
        let downloads_dir = root.join("downloads");
        let local_library_dir = root.join("local");
        let db_file = root.join("app.db");

        for dir in [
            &root,
            #[cfg(feature = "desktop-sidecar")]
            &engine_dir,
            #[cfg(feature = "desktop-sidecar")]
            &jre_dir,
            #[cfg(feature = "desktop-sidecar")]
            &suwayomi_dir,
            #[cfg(feature = "desktop-sidecar")]
            &suwayomi_data_dir,
            #[cfg(feature = "desktop-sidecar")]
            &flaresolverr_dir,
            &cache_dir,
            &downloads_dir,
            &local_library_dir,
        ] {
            fs::create_dir_all(dir)
                .with_context(|| format!("Failed to create directory: {}", dir.display()))?;
        }

        Ok(Self {
            portable,
            root,
            db_file,
            engine_dir,
            jre_dir,
            suwayomi_dir,
            suwayomi_data_dir,
            suwayomi_conf,
            flaresolverr_dir,
            cache_dir,
            downloads_dir,
            local_library_dir,
        })
    }

    pub fn upscaler_dir(&self) -> PathBuf {
        self.engine_dir.join("upscaler")
    }

    pub fn java_binary(&self) -> PathBuf {
        #[cfg(target_os = "windows")]
        let bin = "java.exe";
        #[cfg(not(target_os = "windows"))]
        let bin = "java";

        self.jre_dir.join("bin").join(bin)
    }

    pub fn suwayomi_jar(&self) -> PathBuf {
        self.suwayomi_dir.join("Suwayomi-Server.jar")
    }

    pub fn suwayomi_version_file(&self) -> PathBuf {
        self.suwayomi_dir.join("version.txt")
    }

    /// Path to the bundled FlareSolverr executable for the current platform.
    pub fn flaresolverr_binary(&self) -> PathBuf {
        #[cfg(target_os = "windows")]
        let bin = "flaresolverr.exe";
        #[cfg(not(target_os = "windows"))]
        let bin = "flaresolverr";

        self.flaresolverr_dir.join(bin)
    }

    pub fn flaresolverr_version_file(&self) -> PathBuf {
        self.flaresolverr_dir.join("version.txt")
    }

    /// Directory containing the bundled static `Xvfb` binary (Linux only).
    pub fn flaresolverr_xvfb_bin_dir(&self) -> PathBuf {
        self.flaresolverr_dir.join("xvfb").join("bin")
    }
}

#[cfg(feature = "desktop-sidecar")]
fn resolve_portable_root() -> Result<PathBuf> {
    let exe_path = std::env::current_exe().context("Failed to locate current executable")?;
    let exe_dir = exe_path
        .parent()
        .context("Executable has no parent directory")?;

    // Keep portable dev data at `<repo_root>/data` so it stays outside `target/`.
    if cfg!(debug_assertions) {
        if let Some(repo_root) = find_dev_repo_root(exe_dir) {
            return Ok(repo_root.join("data"));
        }
    }

    // Also handle AppImage on Linux where APPIMAGE points to the actual portable .AppImage file
    if let Ok(appimage_path) = std::env::var("APPIMAGE") {
        if let Some(parent) = Path::new(&appimage_path).parent() {
            return Ok(parent.join("data"));
        }
    }

    Ok(exe_dir.join("data"))
}

#[cfg(feature = "desktop-sidecar")]
fn find_dev_repo_root(start: &Path) -> Option<PathBuf> {
    for ancestor in start.ancestors() {
        if ancestor.join("Cargo.toml").is_file() && ancestor.join("crates/koosuto-core").is_dir() {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}
