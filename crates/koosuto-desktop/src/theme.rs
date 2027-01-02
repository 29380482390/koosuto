use gpui::{px, rgb, App, Hsla, WindowBackgroundAppearance};
use gpui_component::{Theme, ThemeMode};
use koosuto_core::{
    db::AppSettings,
    theme::{blend_hex, parse_hex_rgb, ThemeTokens},
};

pub fn appearance(tokens: &ThemeTokens) -> WindowBackgroundAppearance {
    if tokens.supports_transparency && tokens.window_opacity < 0.995 {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

fn color(hex: &str) -> Hsla {
    let (r, g, b) = parse_hex_rgb(hex).unwrap_or_default();
    rgb(u32::from_be_bytes([0, r, g, b])).into()
}

pub fn apply(tokens: &ThemeTokens, settings: &AppSettings, cx: &mut App) {
    let mode = if tokens.scheme == "light" {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let scale = settings
            .ui_scale
            .parse::<u16>()
            .unwrap_or(100)
            .clamp(85, 130) as f32
            / 100.;
        theme.font_size = px(16. * scale);
        theme.font_family = match settings.font_mode.as_str() {
            "custom" if !settings.custom_font_family.trim().is_empty() => {
                settings.custom_font_family.clone().into()
            }
            _ => ".SystemUIFont".into(),
        };
        let radius = match settings.ui_roundness.as_str() {
            "sharp" => 0.,
            "subtle" => 4.,
            "rounded" => 12.,
            "pill" => 24.,
            _ => 8.,
        };
        theme.radius = px(radius * scale);
        theme.radius_lg = px(radius * 1.5 * scale);
        // Stop caret blink after 10s idle so focused inputs never cause permanent 2 Hz full-window GPU redraws.
        theme.cursor_blink =
            gpui_component::input::CursorBlink::blinking(std::time::Duration::from_millis(500))
                .with_idle_timeout(std::time::Duration::from_secs(10));
        let c = &mut theme.colors;
        c.background = color(&tokens.window_bg);
        if matches!(appearance(tokens), WindowBackgroundAppearance::Transparent) {
            c.background.a = tokens.window_opacity;
        }
        c.foreground = color(&tokens.window_fg);
        c.title_bar = color(&tokens.header_bg);
        c.title_bar_border = color(&tokens.border_color);
        c.border = c.title_bar_border;
        c.input = c.border;
        c.primary = color(&tokens.accent_bg);
        c.primary_foreground = color(&tokens.accent_fg);
        c.primary_hover = color(&blend_hex(&tokens.accent_bg, &tokens.accent_fg, 0.08));
        c.primary_active = color(&blend_hex(&tokens.accent_bg, &tokens.accent_fg, 0.16));
        c.ring = c.primary;
        c.caret = c.primary;
        c.link = c.primary;
        c.link_hover = c.primary_hover;
        c.link_active = c.primary_active;
        c.accent = c.primary;
        c.accent_foreground = c.primary_foreground;
        c.button_primary = c.primary;
        c.button_primary_foreground = c.primary_foreground;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.muted = color(&tokens.surface_bg);
        c.muted_foreground = color(&tokens.muted_fg);
        c.popover = c.muted;
        c.popover_foreground = color(&tokens.surface_fg);
        c.secondary = c.muted;
        c.secondary_foreground = c.popover_foreground;
        c.secondary_hover = color(&blend_hex(&tokens.surface_bg, &tokens.surface_fg, 0.08));
        c.secondary_active = color(&blend_hex(&tokens.surface_bg, &tokens.surface_fg, 0.16));
        c.button = c.secondary;
        c.button_foreground = c.secondary_foreground;
        c.button_hover = c.secondary_hover;
        c.button_active = c.secondary_active;
        c.button_secondary = c.secondary;
        c.button_secondary_foreground = c.secondary_foreground;
        c.button_secondary_hover = c.secondary_hover;
        c.button_secondary_active = c.secondary_active;
        c.list = c.muted;
        c.list_hover = c.secondary_hover;
        c.list_active = c.secondary_active;
        c.list_active_border = c.primary;
        c.success = color(&tokens.success_bg);
        c.warning = color(&tokens.warning_bg);
        c.danger = color(&tokens.danger_bg);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_threshold_respects_platform_capability() {
        let mut tokens = ThemeTokens::preset_dark("dark");
        tokens.supports_transparency = true;
        tokens.window_opacity = 0.995;
        assert!(matches!(
            appearance(&tokens),
            WindowBackgroundAppearance::Opaque
        ));
        tokens.window_opacity = 0.99;
        assert!(matches!(
            appearance(&tokens),
            WindowBackgroundAppearance::Transparent
        ));
        tokens.supports_transparency = false;
        assert!(matches!(
            appearance(&tokens),
            WindowBackgroundAppearance::Opaque
        ));
    }
}
