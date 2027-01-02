use koosuto_core::theme::{contrast_fg_for_hex, ThemeTokens};
use winreg::enums::*;
use winreg::RegKey;

/// Windows default theme: Koosuto's handcrafted Warm Espresso dark palette
/// (or Warm Paper light palette when Windows is explicitly set to light mode).
pub fn detect_os_theme() -> ThemeTokens {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    let is_light = hkcu
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(false);

    let mut tokens = if is_light {
        ThemeTokens::preset_light("system")
    } else {
        ThemeTokens::preset_dark("system")
    };

    // DWM stores AccentColor as 0xAABBGGRR.
    if let Ok(value) = hkcu
        .open_subkey(r"Software\Microsoft\Windows\DWM")
        .and_then(|k| k.get_value::<u32, _>("AccentColor"))
    {
        let [r, g, b, _] = value.to_le_bytes();
        tokens.accent_bg = format!("#{r:02x}{g:02x}{b:02x}");
        tokens.accent_fg = contrast_fg_for_hex(&tokens.accent_bg);
    }
    tokens.source = "windows-warm".to_string();
    tokens.theme_name = if is_light {
        "Windows Warm Paper".to_string()
    } else {
        "Windows Warm Espresso".to_string()
    };

    tokens
}
