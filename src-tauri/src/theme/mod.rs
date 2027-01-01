#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

use crate::db::AppSettings;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeTokens {
    pub scheme: String,        // "dark" | "light"
    pub source: String,        // "linux-gtk" | "windows-warm" | "override" | "custom"
    pub theme_name: String,    // e.g. "adw-gtk3-dark", "Warm Espresso", "Custom"
    pub override_mode: String, // "system" | "dark" | "light" | "amoled" | "custom"
    pub window_opacity: f32,
    pub supports_transparency: bool,
    pub window_bg: String,
    pub window_fg: String,
    pub surface_bg: String,
    pub surface_fg: String,
    pub header_bg: String,
    pub header_fg: String,
    pub border_color: String,
    pub accent_bg: String,
    pub accent_fg: String,
    pub muted_fg: String,
    pub danger_bg: String,
    pub success_bg: String,
    pub warning_bg: String,
}

impl ThemeTokens {
    /// Handcrafted warm espresso dark theme (editorial ink-and-paper aesthetic, zero generic blue/slate).
    pub fn preset_dark(override_mode: &str) -> Self {
        Self {
            scheme: "dark".to_string(),
            source: "override".to_string(),
            theme_name: "Warm Espresso".to_string(),
            override_mode: override_mode.to_string(),
            window_opacity: 1.0,
            supports_transparency: cfg!(target_os = "linux"),
            window_bg: "#141210".to_string(),
            window_fg: "#ede7df".to_string(),
            surface_bg: "#1f1b18".to_string(),
            surface_fg: "#ede7df".to_string(),
            header_bg: "#191613".to_string(),
            header_fg: "#f3ede6".to_string(),
            border_color: "#322c26".to_string(),
            accent_bg: "#d4845a".to_string(),
            accent_fg: "#181310".to_string(),
            muted_fg: "#9e9386".to_string(),
            danger_bg: "#c95d5d".to_string(),
            success_bg: "#6fa87a".to_string(),
            warning_bg: "#d9a45b".to_string(),
        }
    }

    /// Handcrafted warm parchment light theme.
    pub fn preset_light(override_mode: &str) -> Self {
        Self {
            scheme: "light".to_string(),
            source: "override".to_string(),
            theme_name: "Warm Paper".to_string(),
            override_mode: override_mode.to_string(),
            window_opacity: 1.0,
            supports_transparency: cfg!(target_os = "linux"),
            window_bg: "#f5f0e8".to_string(),
            window_fg: "#231e19".to_string(),
            surface_bg: "#fbf8f3".to_string(),
            surface_fg: "#231e19".to_string(),
            header_bg: "#ede6db".to_string(),
            header_fg: "#1c1713".to_string(),
            border_color: "#dcd3c6".to_string(),
            accent_bg: "#b8633b".to_string(),
            accent_fg: "#ffffff".to_string(),
            muted_fg: "#6f6458".to_string(),
            danger_bg: "#b84444".to_string(),
            success_bg: "#4a8559".to_string(),
            warning_bg: "#b98030".to_string(),
        }
    }

    pub fn preset_amoled() -> Self {
        Self {
            scheme: "dark".to_string(),
            source: "override".to_string(),
            theme_name: "Pure Black (AMOLED)".to_string(),
            override_mode: "amoled".to_string(),
            window_opacity: 1.0,
            supports_transparency: cfg!(target_os = "linux"),
            window_bg: "#000000".to_string(),
            window_fg: "#efeae3".to_string(),
            surface_bg: "#0e0d0c".to_string(),
            surface_fg: "#efeae3".to_string(),
            header_bg: "#080707".to_string(),
            header_fg: "#f7f3ee".to_string(),
            border_color: "#23201d".to_string(),
            accent_bg: "#d4845a".to_string(),
            accent_fg: "#14100d".to_string(),
            muted_fg: "#91887d".to_string(),
            danger_bg: "#c95d5d".to_string(),
            success_bg: "#6fa87a".to_string(),
            warning_bg: "#d9a45b".to_string(),
        }
    }
}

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

fn build_custom_theme(settings: &AppSettings) -> ThemeTokens {
    let win_bg = sanitize_hex(&settings.custom_window_bg).unwrap_or_else(|| "#141210".to_string());
    let surf_bg =
        sanitize_hex(&settings.custom_surface_bg).unwrap_or_else(|| "#1f1b18".to_string());
    let win_fg = sanitize_hex(&settings.custom_window_fg).unwrap_or_else(|| "#ede7df".to_string());
    let accent =
        sanitize_hex(&settings.custom_accent_color).unwrap_or_else(|| "#d4845a".to_string());

    let is_light = is_light_hex(&win_bg);
    let mut base = if is_light {
        ThemeTokens::preset_light("custom")
    } else {
        ThemeTokens::preset_dark("custom")
    };

    base.source = "custom".to_string();
    base.theme_name = "Custom Palette".to_string();
    base.window_bg = win_bg.clone();
    base.window_fg = win_fg.clone();
    base.surface_bg = surf_bg.clone();
    base.surface_fg = win_fg.clone();
    base.header_bg = blend_hex(&win_bg, &surf_bg, 0.45);
    base.header_fg = win_fg.clone();
    base.border_color = blend_hex(&surf_bg, &win_fg, 0.14);
    base.muted_fg = blend_hex(&win_fg, &win_bg, 0.42);
    base.accent_bg = accent.clone();
    base.accent_fg = contrast_fg_for_hex(&accent);
    base
}

pub fn sanitize_hex(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.starts_with('#') && s.len() == 7 && s[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        Some(s.to_lowercase())
    } else {
        None
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.trim().strip_prefix('#')?;
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else if s.len() == 3 {
        let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
        Some((r, g, b))
    } else {
        None
    }
}

pub fn blend_hex(a: &str, b: &str, t: f32) -> String {
    let Some((ar, ag, ab)) = parse_hex_rgb(a) else {
        return a.to_string();
    };
    let Some((br, bg, bb)) = parse_hex_rgb(b) else {
        return a.to_string();
    };
    let t = t.clamp(0.0, 1.0);
    let r = (ar as f32 * (1.0 - t) + br as f32 * t).round() as u8;
    let g = (ag as f32 * (1.0 - t) + bg as f32 * t).round() as u8;
    let bl = (ab as f32 * (1.0 - t) + bb as f32 * t).round() as u8;
    format!("#{r:02x}{g:02x}{bl:02x}")
}

pub fn is_light_hex(hex: &str) -> bool {
    if let Some((r, g, b)) = parse_hex_rgb(hex) {
        let lum = 0.2126 * (r as f32) + 0.7152 * (g as f32) + 0.0722 * (b as f32);
        lum > 140.0
    } else {
        false
    }
}

pub fn contrast_fg_for_hex(hex: &str) -> String {
    if is_light_hex(hex) {
        "#141210".to_string()
    } else {
        "#f7f3ee".to_string()
    }
}

/// Sync the native WebView/window background color with the active theme's opacity.
/// On Linux GTK3/WebKitGTK, keeping the WebView opaque whenever `window_opacity >= 0.995`
/// avoids allocating extra full-window RGBA alpha surfaces (~57-140 MiB VRAM at 4K/HiDPI),
/// while switching back to transparent `rgba(0,0,0,0)` live whenever opacity is lowered < 100%.
pub fn sync_window_background(app: &tauri::AppHandle, tokens: &ThemeTokens) {
    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        let Some(win) = app.get_webview_window("main") else {
            return;
        };
        let color = if tokens.window_opacity < 0.995 {
            tauri::window::Color(0, 0, 0, 0)
        } else {
            let (r, g, b) = parse_hex_rgb(&tokens.window_bg).unwrap_or((20, 18, 16));
            tauri::window::Color(r, g, b, 255)
        };
        let _ = win.set_background_color(Some(color));
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, tokens);
    }
}

/// Spawn a background watcher that emits `theme://changed` when OS appearance or GTK CSS changes.
pub fn spawn_theme_watcher(app_handle: tauri::AppHandle, db: crate::db::Database) {
    #[cfg(target_os = "linux")]
    {
        linux::spawn_portal_and_css_watcher(app_handle, db);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app_handle, db);
    }
}
