use anyhow::{Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
const APP_ICON_PNG: &[u8] = include_bytes!("../../icons/128x128@2x.png");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLauncherStatus {
    pub installed: bool,
    pub platform: String,
    pub shortcut_path: String,
    pub executable_path: String,
}

fn current_exe_and_dir() -> Result<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().context("Could not resolve current executable path")?;
    let dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((exe, dir))
}

#[cfg(target_os = "linux")]
fn linux_desktop_paths() -> Result<(PathBuf, PathBuf)> {
    let data_dir = dirs::data_local_dir()
        .ok_or_else(|| anyhow::anyhow!("Could not resolve ~/.local/share"))?;
    let desktop = data_dir.join("applications").join("koosuto.desktop");
    let icon = data_dir
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join("koosuto.png");
    Ok((desktop, icon))
}

pub fn build_linux_desktop_entry(exe_path: &Path, work_dir: &Path, icon_value: &str) -> String {
    let esc_exec = exe_path.to_string_lossy().replace('"', "\\\"");
    let esc_path = work_dir.to_string_lossy();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=Koosuto\n\
         GenericName=Manga Reader\n\
         Comment=Portable AniList-first manga reader\n\
         Exec=\"{esc_exec}\"\n\
         Path={esc_path}\n\
         Icon={icon_value}\n\
         Terminal=false\n\
         Categories=Graphics;Viewer;Utility;\n\
         StartupWMClass=koosuto\n"
    )
}

#[cfg(target_os = "windows")]
fn windows_shortcut_path() -> Result<PathBuf> {
    let roaming = dirs::data_dir()
        .ok_or_else(|| anyhow::anyhow!("Could not resolve %APPDATA% directory"))?;
    Ok(roaming
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Koosuto.lnk"))
}

pub fn get_status() -> Result<AppLauncherStatus> {
    let (exe, _) = current_exe_and_dir()?;

    #[cfg(target_os = "linux")]
    {
        let (desktop, _) = linux_desktop_paths()?;
        Ok(AppLauncherStatus {
            installed: desktop.exists(),
            platform: "linux".to_string(),
            shortcut_path: desktop.to_string_lossy().to_string(),
            executable_path: exe.to_string_lossy().to_string(),
        })
    }

    #[cfg(target_os = "windows")]
    {
        let lnk = windows_shortcut_path()?;
        Ok(AppLauncherStatus {
            installed: lnk.exists(),
            platform: "windows".to_string(),
            shortcut_path: lnk.to_string_lossy().to_string(),
            executable_path: exe.to_string_lossy().to_string(),
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Ok(AppLauncherStatus {
            installed: false,
            platform: std::env::consts::OS.to_string(),
            shortcut_path: String::new(),
            executable_path: exe.to_string_lossy().to_string(),
        })
    }
}

pub fn install() -> Result<AppLauncherStatus> {
    let (exe, dir) = current_exe_and_dir()?;

    #[cfg(target_os = "linux")]
    {
        let (desktop, icon) = linux_desktop_paths()?;
        if let Some(parent) = desktop.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Some(parent) = icon.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&icon, APP_ICON_PNG)
            .with_context(|| format!("Failed to write icon at {}", icon.display()))?;

        let content = build_linux_desktop_entry(&exe, &dir, &icon.to_string_lossy());
        std::fs::write(&desktop, content)
            .with_context(|| format!("Failed to write {}", desktop.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&desktop, std::fs::Permissions::from_mode(0o755));
        }

        // Refresh desktop database & icon cache best-effort
        if let Some(apps_dir) = desktop.parent() {
            let _ = std::process::Command::new("update-desktop-database")
                .arg(apps_dir)
                .output();
        }
        if let Some(hicolor) = icon.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let _ = std::process::Command::new("gtk-update-icon-cache")
                .arg("-f")
                .arg("-t")
                .arg(hicolor)
                .output();
        }
    }

    #[cfg(target_os = "windows")]
    {
        use windows::core::{HSTRING, Interface};
        use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

        let lnk = windows_shortcut_path()?;
        if let Some(parent) = lnk.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Create the Start Menu .lnk directly via Windows Shell COM API (IShellLinkW)
        // without spawning any external script host.
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }

        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let should_uninit = if hr.is_ok() {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                false
            } else {
                return Err(anyhow::anyhow!("Failed to initialize COM: {hr:?}"));
            };
            let _com_guard = ComGuard(should_uninit);

            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .context("Failed to create Windows ShellLink COM object")?;
            link.SetPath(&HSTRING::from(exe.as_os_str()))
                .context("Failed to set shortcut target path")?;
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .context("Failed to set shortcut working directory")?;
            link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)
                .context("Failed to set shortcut icon location")?;
            link.SetDescription(&HSTRING::from("Koosuto Portable Manga Reader"))
                .context("Failed to set shortcut description")?;

            let persist: IPersistFile = link
                .cast()
                .context("Failed to query IPersistFile on ShellLink")?;
            persist
                .Save(&HSTRING::from(lnk.as_os_str()), true)
                .with_context(|| format!("Failed to save shortcut at {}", lnk.display()))?;
        }
    }

    get_status()
}

pub fn uninstall() -> Result<AppLauncherStatus> {
    #[cfg(target_os = "linux")]
    {
        let (desktop, icon) = linux_desktop_paths()?;
        if desktop.exists() {
            let _ = std::fs::remove_file(&desktop);
        }
        if icon.exists() {
            let _ = std::fs::remove_file(&icon);
        }
        if let Some(apps_dir) = desktop.parent() {
            let _ = std::process::Command::new("update-desktop-database")
                .arg(apps_dir)
                .output();
        }
    }

    #[cfg(target_os = "windows")]
    {
        let lnk = windows_shortcut_path()?;
        if lnk.exists() {
            let _ = std::fs::remove_file(&lnk);
        }
    }

    get_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_portable_desktop_entry() {
        let entry = build_linux_desktop_entry(
            Path::new("/home/user/My Apps/Koosuto-Portable/koosuto"),
            Path::new("/home/user/My Apps/Koosuto-Portable"),
            "/home/user/.local/share/icons/hicolor/256x256/apps/koosuto.png",
        );
        assert!(entry.contains("Name=Koosuto"));
        assert!(entry.contains("Exec=\"/home/user/My Apps/Koosuto-Portable/koosuto\""));
        assert!(entry.contains("Path=/home/user/My Apps/Koosuto-Portable"));
        assert!(entry.contains("StartupWMClass=koosuto"));
    }
}
