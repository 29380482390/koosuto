#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

use koosuto_core::{db::AppSettings, theme::*};
pub async fn resolve_theme_from_settings(settings: &AppSettings) -> ThemeTokens {
    let mut tokens = match settings.theme_override.as_str() {
        "dark" => ThemeTokens::preset_dark("dark"),
        "light" => ThemeTokens::preset_light("light"),
        "amoled" => ThemeTokens::preset_amoled(),
        "custom" => build_custom_theme(settings),
        "matugen" => {
            #[cfg(target_os = "linux")]
            {
                linux::detect_matugen_theme(&settings.matugen_path).await
            }
            #[cfg(not(target_os = "linux"))]
            {
                ThemeTokens::preset_dark("matugen")
            }
        }
        _ => {
            #[cfg(target_os = "linux")]
            {
                linux::detect_os_theme().await
            }
            #[cfg(target_os = "windows")]
            {
                windows::detect_os_theme()
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            {
                ThemeTokens::preset_dark("system")
            }
        }
    };

    // Allow custom color-wheel accent override on top of ANY theme (including System GTK / Warm Dark)
    if let Some(hex) = sanitize_hex(&settings.custom_accent_color) {
        tokens.accent_bg = hex.clone();
        tokens.accent_fg = contrast_fg_for_hex(&hex);
    }

    tokens.supports_transparency = cfg!(target_os = "linux");
    tokens.window_opacity = if cfg!(target_os = "linux") {
        settings.window_opacity.clamp(0.55, 1.0)
    } else {
        1.0
    };

    tokens
}
