use super::resolve_theme_from_settings;
use futures_util::StreamExt;
use koosuto_core::theme::{blend_hex, contrast_fg_for_hex, sanitize_hex, ThemeTokens};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::SystemTime;
use tokio::sync::watch;

/// Detect Linux color-scheme via `org.freedesktop.portal.Settings` and resolve active
/// GTK3/GTK4 `@define-color` AND `:root { --var: ...; }` semantic palette from theme & user CSS
/// (supports Noctalia, Matugen, Libadwaita, adw-gtk3, Catppuccin, Stylix, etc.).
pub async fn detect_os_theme() -> ThemeTokens {
    let portal_scheme = query_portal_color_scheme().await;
    let gtk_theme_name = detect_gtk_theme_name();
    let prefer_dark_ini = read_gtk_prefer_dark();

    let is_dark = match portal_scheme {
        Some(1) => true,
        Some(2) => false,
        _ => {
            prefer_dark_ini
                || gtk_theme_name.to_lowercase().contains("dark")
                || gtk_theme_name.to_lowercase().contains("mocha")
                || gtk_theme_name.to_lowercase().contains("frappe")
                || gtk_theme_name.to_lowercase().contains("macchiato")
        }
    };

    let mut base = if is_dark {
        ThemeTokens::preset_dark("system")
    } else {
        ThemeTokens::preset_light("system")
    };
    base.source = "linux-gtk".to_string();
    base.theme_name = if gtk_theme_name.is_empty() {
        if is_dark {
            "GTK Dark".to_string()
        } else {
            "GTK Light".to_string()
        }
    } else {
        gtk_theme_name.clone()
    };

    let palette = load_gtk_palette(&gtk_theme_name, is_dark);

    if let Some(c) = pick_color(&palette, &["window_bg_color", "theme_bg_color", "bg_color"]) {
        base.window_bg = c;
    }
    if let Some(c) = pick_color(&palette, &["window_fg_color", "theme_fg_color", "fg_color"]) {
        base.window_fg = c;
    }
    // Prefer card/popover/sidebar bg over view_bg_color so elevated cards stay distinct on dark themes like Noctalia/Libadwaita
    if let Some(c) = pick_color(
        &palette,
        &[
            "card_bg_color",
            "popover_bg_color",
            "sidebar_bg_color",
            "overview_bg_color",
            "view_bg_color",
            "theme_base_color",
            "base_color",
        ],
    ) {
        base.surface_bg = c;
    } else {
        base.surface_bg = blend_hex(&base.window_bg, &base.window_fg, 0.06);
    }
    if let Some(c) = pick_color(
        &palette,
        &[
            "card_fg_color",
            "popover_fg_color",
            "view_fg_color",
            "window_fg_color",
            "theme_text_color",
            "text_color",
        ],
    ) {
        base.surface_fg = c;
    } else {
        base.surface_fg = base.window_fg.clone();
    }
    if let Some(c) = pick_color(
        &palette,
        &[
            "headerbar_bg_color",
            "header_bg_color",
            "sidebar_bg_color",
            "window_bg_color",
            "theme_bg_color",
        ],
    ) {
        base.header_bg = c;
    } else {
        base.header_bg = blend_hex(&base.window_bg, &base.surface_bg, 0.5);
    }
    if let Some(c) = pick_color(
        &palette,
        &[
            "headerbar_fg_color",
            "header_fg_color",
            "window_fg_color",
            "theme_fg_color",
        ],
    ) {
        base.header_fg = c;
    } else {
        base.header_fg = base.window_fg.clone();
    }
    if let Some(c) = pick_color(
        &palette,
        &[
            "accent_bg_color",
            "accent_color",
            "theme_selected_bg_color",
            "selected_bg_color",
        ],
    ) {
        base.accent_bg = c;
    }
    if let Some(c) = pick_color(
        &palette,
        &[
            "accent_fg_color",
            "theme_selected_fg_color",
            "selected_fg_color",
        ],
    ) {
        base.accent_fg = c;
    } else {
        base.accent_fg = contrast_fg_for_hex(&base.accent_bg);
    }

    // Derive harmonious border & muted text directly from the active GTK palette if not explicitly specified
    if let Some(c) = pick_color(
        &palette,
        &["borders", "border_color", "headerbar_border_color"],
    ) {
        base.border_color = c;
    } else {
        base.border_color = blend_hex(&base.surface_bg, &base.window_fg, 0.10);
    }
    base.muted_fg = blend_hex(&base.window_fg, &base.window_bg, 0.40);

    if let Some(c) = pick_color(
        &palette,
        &["destructive_bg_color", "error_bg_color", "error_color"],
    ) {
        base.danger_bg = c;
    }
    if let Some(c) = pick_color(&palette, &["success_color", "success_bg_color"]) {
        base.success_bg = c;
    }
    if let Some(c) = pick_color(
        &palette,
        &["warning_color", "warning_fg_color", "warning_bg_color"],
    ) {
        base.warning_bg = c;
    }

    base
}

/// Detect and parse Matugen-generated Material You palettes (JSON or GTK CSS).
/// Checks `custom_path` first, then standard Matugen output paths (`~/.config/matugen/`,
/// `~/.cache/matugen/`, `~/.config/gtk-4.0/colors.css`, `~/.config/gtk-3.0/colors.css`).
pub async fn detect_matugen_theme(custom_path: &str) -> ThemeTokens {
    let portal_scheme = query_portal_color_scheme().await;
    let is_dark = portal_scheme != Some(2);

    let candidates = matugen_candidate_paths(custom_path);
    for path in &candidates {
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if ext == "json" {
            if let Ok(text) = fs::read_to_string(path) {
                if let Some(tokens) = parse_matugen_json(&text, is_dark) {
                    return tokens;
                }
            }
        } else {
            let mut raw = HashMap::new();
            let mut visited = HashSet::new();
            parse_css_file(path, &mut raw, &mut visited, 0);
            if !raw.is_empty() {
                let mut resolved = HashMap::new();
                for k in raw.keys() {
                    if let Some(v) = resolve_var(k, &raw, 0) {
                        resolved.insert(k.clone(), v);
                    }
                }
                if let Some(tokens) = palette_to_matugen_tokens(&resolved, is_dark, path) {
                    return tokens;
                }
            }
        }
    }

    // Fallback to active GTK CSS so Matugen-imported gtk-4.0/gtk.css still works out of the box
    let mut fallback = detect_os_theme().await;
    fallback.override_mode = "matugen".to_string();
    fallback.source = "linux-matugen".to_string();
    fallback.theme_name = format!("Matugen (GTK fallback · {})", fallback.theme_name);
    fallback
}

fn matugen_candidate_paths(custom_path: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        if let Some(stripped) = trimmed.strip_prefix("~/") {
            if let Some(home) = dirs::home_dir() {
                paths.push(home.join(stripped));
            }
        } else {
            paths.push(PathBuf::from(trimmed));
        }
    }

    if let Some(cfg) = dirs::config_dir() {
        paths.push(cfg.join("matugen/colors.json"));
        paths.push(cfg.join("matugen/colors.css"));
        paths.push(cfg.join("gtk-4.0/colors.css"));
        paths.push(cfg.join("gtk-4.0/matugen.css"));
        paths.push(cfg.join("gtk-3.0/colors.css"));
        paths.push(cfg.join("gtk-3.0/matugen.css"));
    }
    if let Some(cache) = dirs::cache_dir() {
        paths.push(cache.join("matugen/colors.json"));
        paths.push(cache.join("matugen/colors.css"));
    }
    paths
}

fn parse_matugen_json(text: &str, is_dark: bool) -> Option<ThemeTokens> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    let mode_key = if is_dark { "dark" } else { "light" };
    let colors_node = root.get("colors").unwrap_or(&root);

    // Supports both:
    // A) Matugen v2 `{ colors: { primary: { dark: "#...", light: "#..." } } }`
    // B) Matugen v1 `{ colors: { dark: { primary: "#..." } } }`
    let get_color = |name: &str| -> Option<String> {
        if let Some(mode_obj) = colors_node.get(mode_key).and_then(|v| v.as_object()) {
            if let Some(v) = mode_obj.get(name) {
                if let Some(s) = extract_json_hex(v) {
                    return Some(s);
                }
            }
        }
        if let Some(token_obj) = colors_node.get(name) {
            if let Some(mode_val) = token_obj.get(mode_key) {
                if let Some(s) = extract_json_hex(mode_val) {
                    return Some(s);
                }
            }
            if let Some(def_val) = token_obj.get("default") {
                if let Some(s) = extract_json_hex(def_val) {
                    return Some(s);
                }
            }
            if let Some(s) = extract_json_hex(token_obj) {
                return Some(s);
            }
        }
        None
    };

    let bg = get_color("background")
        .or_else(|| get_color("surface_dim"))
        .or_else(|| get_color("surface"))?;
    let fg = get_color("on_background").or_else(|| get_color("on_surface"))?;
    let surface = get_color("surface_container")
        .or_else(|| get_color("surface_container_low"))
        .or_else(|| get_color("surface_container_high"))
        .unwrap_or_else(|| blend_hex(&bg, &fg, 0.06));
    let header = get_color("surface_container_low")
        .or_else(|| get_color("surface"))
        .unwrap_or_else(|| blend_hex(&bg, &surface, 0.5));
    let accent = get_color("primary")?;
    let accent_fg = get_color("on_primary").unwrap_or_else(|| contrast_fg_for_hex(&accent));
    let border = get_color("outline_variant").unwrap_or_else(|| blend_hex(&surface, &fg, 0.10));
    let muted = get_color("on_surface_variant").unwrap_or_else(|| blend_hex(&fg, &bg, 0.40));

    let mut base = if is_dark {
        ThemeTokens::preset_dark("matugen")
    } else {
        ThemeTokens::preset_light("matugen")
    };
    base.source = "linux-matugen".to_string();
    base.theme_name = format!("Matugen ({})", if is_dark { "Dark" } else { "Light" });
    base.window_bg = bg;
    base.window_fg = fg.clone();
    base.surface_bg = surface;
    base.surface_fg = fg.clone();
    base.header_bg = header;
    base.header_fg = fg;
    base.border_color = border;
    base.accent_bg = accent;
    base.accent_fg = accent_fg;
    base.muted_fg = muted;
    if let Some(err) = get_color("error") {
        base.danger_bg = err;
    }
    if let Some(tert) = get_color("tertiary") {
        base.warning_bg = tert;
    }
    if let Some(sec) = get_color("secondary") {
        base.success_bg = sec;
    }
    Some(base)
}

fn extract_json_hex(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        return sanitize_hex(s);
    }
    if let Some(c) = val.get("color").and_then(|v| v.as_str()) {
        return sanitize_hex(c);
    }
    None
}

fn palette_to_matugen_tokens(
    palette: &HashMap<String, String>,
    is_dark: bool,
    path: &Path,
) -> Option<ThemeTokens> {
    let bg = pick_color(
        palette,
        &["window_bg_color", "background", "surface", "theme_bg_color"],
    )?;
    let fg = pick_color(
        palette,
        &[
            "window_fg_color",
            "on_background",
            "on_surface",
            "theme_fg_color",
        ],
    )?;
    let surface = pick_color(
        palette,
        &[
            "card_bg_color",
            "surface_container",
            "popover_bg_color",
            "sidebar_bg_color",
            "view_bg_color",
        ],
    )
    .unwrap_or_else(|| blend_hex(&bg, &fg, 0.06));
    let accent = pick_color(
        palette,
        &[
            "accent_bg_color",
            "accent_color",
            "primary",
            "theme_selected_bg_color",
        ],
    )?;

    let mut base = if is_dark {
        ThemeTokens::preset_dark("matugen")
    } else {
        ThemeTokens::preset_light("matugen")
    };
    base.source = "linux-matugen".to_string();
    base.theme_name = format!(
        "Matugen ({})",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("CSS")
    );
    base.window_bg = bg.clone();
    base.window_fg = fg.clone();
    base.surface_bg = surface.clone();
    base.surface_fg = fg.clone();
    base.header_bg = pick_color(palette, &["headerbar_bg_color", "surface_container_low"])
        .unwrap_or_else(|| blend_hex(&bg, &surface, 0.5));
    base.header_fg = fg.clone();
    base.accent_bg = accent.clone();
    base.accent_fg = pick_color(palette, &["accent_fg_color", "on_primary"])
        .unwrap_or_else(|| contrast_fg_for_hex(&accent));
    base.border_color = pick_color(palette, &["borders", "outline_variant"])
        .unwrap_or_else(|| blend_hex(&surface, &fg, 0.10));
    base.muted_fg =
        pick_color(palette, &["on_surface_variant"]).unwrap_or_else(|| blend_hex(&fg, &bg, 0.40));
    Some(base)
}

async fn query_portal_color_scheme() -> Option<u32> {
    let conn = zbus::Connection::session().await.ok()?;
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        .await;

    let msg = match reply {
        Ok(m) => m,
        Err(_) => conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "Read",
                &("org.freedesktop.appearance", "color-scheme"),
            )
            .await
            .ok()?,
    };

    let body = msg.body();
    if let Ok(val) = body.deserialize::<zbus::zvariant::OwnedValue>() {
        if let Some(n) = extract_u32_from_value(&val) {
            return Some(n);
        }
    }
    None
}

fn extract_u32_from_value(val: &zbus::zvariant::Value<'_>) -> Option<u32> {
    match val {
        zbus::zvariant::Value::U32(n) => Some(*n),
        zbus::zvariant::Value::Value(inner) => extract_u32_from_value(inner),
        _ => None,
    }
}

/// Watch both xdg-desktop-portal color-scheme changes AND GTK4/GTK3 user CSS mtimes
/// (e.g. Noctalia / Matugen live palette updates on Hyprland).
pub fn spawn_portal_and_css_watcher(
    updates: watch::Sender<ThemeTokens>,
    db: koosuto_core::db::Database,
) {
    // 1. Portal signal watcher
    let portal_updates = updates.clone();
    let db_portal = db.clone();
    tokio::spawn(async move {
        let Ok(conn) = zbus::Connection::session().await else {
            return;
        };
        let Ok(proxy) = zbus::Proxy::new(
            &conn,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )
        .await
        else {
            return;
        };
        let Ok(mut stream) = proxy.receive_signal("SettingChanged").await else {
            return;
        };

        while let Some(signal) = stream.next().await {
            if let Ok((ns, key, _val)) = signal
                .body()
                .deserialize::<(String, String, zbus::zvariant::OwnedValue)>()
            {
                if ns == "org.freedesktop.appearance" && key == "color-scheme" {
                    if let Ok(cfg) = db_portal.get_settings() {
                        if cfg.theme_override == "system" || cfg.theme_override == "matugen" {
                            let tokens = resolve_theme_from_settings(&cfg).await;
                            let _ = portal_updates.send(tokens);
                        }
                    }
                }
            }
        }
    });

    // 2. Lightweight GTK & Matugen CSS/JSON mtime watcher (live updates on wallpaper/theme change)
    tokio::spawn(async move {
        let db_init = db.clone();
        let mut last_stamp =
            tokio::task::spawn_blocking(move || gtk_and_matugen_fingerprint(&db_init))
                .await
                .unwrap_or_default();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let db_poll = db.clone();
            let Ok(cur) =
                tokio::task::spawn_blocking(move || gtk_and_matugen_fingerprint(&db_poll)).await
            else {
                continue;
            };
            if cur != last_stamp {
                last_stamp = cur;
                if let Ok(cfg) = db.get_settings() {
                    if cfg.theme_override == "system" || cfg.theme_override == "matugen" {
                        let tokens = resolve_theme_from_settings(&cfg).await;
                        if *updates.borrow() != tokens {
                            let _ = updates.send(tokens);
                        }
                    }
                }
            }
        }
    });
}

fn gtk_and_matugen_fingerprint(
    db: &koosuto_core::db::Database,
) -> Vec<(String, Option<SystemTime>)> {
    let mut out = Vec::new();
    if let Some(config_dir) = dirs::config_dir() {
        for dir_name in ["gtk-4.0", "gtk-3.0", "matugen"] {
            let dir = config_dir.join(dir_name);
            if let Ok(rd) = fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    let ext = p.extension().and_then(|e| e.to_str());
                    if matches!(ext, Some("css") | Some("json"))
                        || p.file_name().and_then(|n| n.to_str()) == Some("settings.ini")
                    {
                        let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
                        out.push((p.to_string_lossy().to_string(), mtime));
                    }
                }
            }
        }
    }
    if let Ok(cfg) = db.get_settings() {
        for p in matugen_candidate_paths(&cfg.matugen_path) {
            if let Ok(meta) = fs::metadata(&p) {
                out.push((p.to_string_lossy().to_string(), meta.modified().ok()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

fn detect_gtk_theme_name() -> String {
    if let Ok(env_theme) = std::env::var("GTK_THEME") {
        let trimmed = env_theme.split(':').next().unwrap_or("").trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .output()
    {
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout)
                .trim()
                .trim_matches('\'')
                .trim_matches('"')
                .to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }

    if let Some(config_dir) = dirs::config_dir() {
        for sub in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
            if let Ok(text) = fs::read_to_string(config_dir.join(sub)) {
                for line in text.lines() {
                    if let Some(rest) = line.trim().strip_prefix("gtk-theme-name") {
                        if let Some((_, val)) = rest.split_once('=') {
                            let name = val.trim();
                            if !name.is_empty() {
                                return name.to_string();
                            }
                        }
                    }
                }
            }
        }
    }

    String::new()
}

fn read_gtk_prefer_dark() -> bool {
    if let Some(config_dir) = dirs::config_dir() {
        for sub in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
            if let Ok(text) = fs::read_to_string(config_dir.join(sub)) {
                for line in text.lines() {
                    if let Some(rest) = line
                        .trim()
                        .strip_prefix("gtk-application-prefer-dark-theme")
                    {
                        if let Some((_, val)) = rest.split_once('=') {
                            let v = val.trim().to_lowercase();
                            if v == "1" || v == "true" {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

fn load_gtk_palette(theme_name: &str, is_dark: bool) -> HashMap<String, String> {
    let mut raw_vars: HashMap<String, String> = HashMap::new();
    let mut visited: HashSet<PathBuf> = HashSet::new();

    // 1. Installed theme CSS (GTK3 then GTK4)
    if !theme_name.is_empty() {
        let mut search_bases = Vec::new();
        if let Some(home) = dirs::home_dir() {
            search_bases.push(home.join(".themes"));
        }
        if let Some(data_dir) = dirs::data_dir() {
            search_bases.push(data_dir.join("themes"));
        }
        search_bases.push(PathBuf::from("/usr/share/themes"));
        search_bases.push(PathBuf::from("/usr/local/share/themes"));

        let file_candidates = if is_dark {
            ["gtk-dark.css", "gtk.css"]
        } else {
            ["gtk.css", "gtk-dark.css"]
        };

        for gtk_ver in ["gtk-3.0", "gtk-4.0"] {
            'outer: for base in &search_bases {
                let dir = base.join(theme_name).join(gtk_ver);
                for fname in file_candidates {
                    let path = dir.join(fname);
                    if path.is_file() {
                        parse_css_file(&path, &mut raw_vars, &mut visited, 0);
                        break 'outer;
                    }
                }
            }
        }
    }

    // 2. User overrides (highest priority: Noctalia / Matugen / Stylix / user gtk.css)
    if let Some(config_dir) = dirs::config_dir() {
        for rel in ["gtk-3.0/gtk.css", "gtk-4.0/gtk.css"] {
            let p = config_dir.join(rel);
            if p.is_file() {
                parse_css_file(&p, &mut raw_vars, &mut visited, 0);
            }
        }
    }

    let mut resolved = HashMap::new();
    for key in raw_vars.keys() {
        if let Some(val) = resolve_var(key, &raw_vars, 0) {
            resolved.insert(key.clone(), val);
        }
    }
    resolved
}

fn parse_css_file(
    path: &Path,
    vars: &mut HashMap<String, String>,
    visited: &mut HashSet<PathBuf>,
    depth: usize,
) {
    if depth > 6 {
        return;
    }
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(canonical.clone()) {
        return;
    }
    let Ok(raw_content) = fs::read_to_string(&canonical) else {
        return;
    };

    // Pre-compiled regexes (zero recompilation overhead across file parses)
    static COMMENT_RE: OnceLock<Regex> = OnceLock::new();
    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();
    static DEFINE_RE: OnceLock<Regex> = OnceLock::new();
    static CSS_VAR_RE: OnceLock<Regex> = OnceLock::new();

    let comment_re = COMMENT_RE.get_or_init(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
    let content = comment_re.replace_all(&raw_content, "");

    let import_re = IMPORT_RE
        .get_or_init(|| Regex::new(r#"@import\s+(?:url\()?["']([^"']+)["']\)?\s*;"#).unwrap());
    let define_re = DEFINE_RE
        .get_or_init(|| Regex::new(r#"@define-color\s+([A-Za-z0-9_\-]+)\s+([^;]+);"#).unwrap());
    let css_var_re =
        CSS_VAR_RE.get_or_init(|| Regex::new(r#"--([A-Za-z0-9_\-]+)\s*:\s*([^;]+);"#).unwrap());

    if let Some(parent) = canonical.parent() {
        for cap in import_re.captures_iter(&content) {
            let target = cap[1].trim();
            if target.starts_with("resource://") || target.starts_with("http") {
                continue;
            }
            let import_path = if Path::new(target).is_absolute() {
                PathBuf::from(target)
            } else {
                parent.join(target)
            };
            if import_path.is_file() {
                parse_css_file(&import_path, vars, visited, depth + 1);
            }
        }
    }

    for cap in define_re.captures_iter(&content) {
        let name = cap[1].trim().replace('-', "_");
        let val = cap[2].trim().to_string();
        vars.insert(name, val);
    }

    for cap in css_var_re.captures_iter(&content) {
        let name = cap[1].trim().replace('-', "_");
        let val = cap[2].trim().to_string();
        vars.insert(name, val);
    }
}

fn resolve_var(name: &str, vars: &HashMap<String, String>, depth: usize) -> Option<String> {
    if depth > 10 {
        return None;
    }
    let norm = name.replace('-', "_");
    let raw = vars.get(&norm)?.trim();
    if let Some(ref_name) = raw.strip_prefix('@') {
        return resolve_var(ref_name.trim(), vars, depth + 1);
    }
    if let Some(inner) = raw.strip_prefix("var(--").and_then(|s| s.strip_suffix(')')) {
        let var_key = inner.split(',').next().unwrap_or("").trim();
        return resolve_var(var_key, vars, depth + 1);
    }
    if is_valid_css_color(raw) {
        return Some(raw.to_string());
    }
    None
}

fn is_valid_css_color(s: &str) -> bool {
    let lower = s.to_lowercase();
    if lower.starts_with('#') && matches!(lower.len(), 4 | 5 | 7 | 9) {
        return lower[1..].chars().all(|c| c.is_ascii_hexdigit());
    }
    if (lower.starts_with("rgb(") || lower.starts_with("rgba(") || lower.starts_with("hsl("))
        && lower.ends_with(')')
        && !lower.contains('@')
    {
        return true;
    }
    false
}

fn pick_color(palette: &HashMap<String, String>, candidates: &[&str]) -> Option<String> {
    for &key in candidates {
        if let Some(val) = palette.get(key) {
            return Some(val.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_chained_gtk_define_colors() {
        let mut vars = HashMap::new();
        vars.insert("accent_color".to_string(), "#8a9d8a".to_string());
        vars.insert("accent_bg_color".to_string(), "@accent_color".to_string());
        assert_eq!(
            resolve_var("accent_bg_color", &vars, 0).as_deref(),
            Some("#8a9d8a")
        );
    }

    #[test]
    fn parses_gtk4_root_vars_and_define_colors() {
        let dir = std::env::temp_dir().join(format!("koosuto_gtk_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let css = dir.join("test.css");
        fs::write(
            &css,
            r#"
            /* comment */
            @define-color window_bg_color #050505;
            @define-color card_bg_color #171715;
            :root {
                --accent-bg-color: #8a9d8a;
                --warning-color: #ac9b8b;
            }
            "#,
        )
        .unwrap();

        let mut vars = HashMap::new();
        let mut visited = HashSet::new();
        parse_css_file(&css, &mut vars, &mut visited, 0);
        assert_eq!(
            resolve_var("window_bg_color", &vars, 0).as_deref(),
            Some("#050505")
        );
        assert_eq!(
            resolve_var("card_bg_color", &vars, 0).as_deref(),
            Some("#171715")
        );
        assert_eq!(
            resolve_var("accent_bg_color", &vars, 0).as_deref(),
            Some("#8a9d8a")
        );
        assert_eq!(
            resolve_var("warning_color", &vars, 0).as_deref(),
            Some("#ac9b8b")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_matugen_v2_json_palette() {
        let sample = r##"{
            "colors": {
                "background": { "dark": "#121310", "light": "#f8f9f4" },
                "surface_container": { "dark": "#1d201a", "light": "#eceee7" },
                "on_background": { "dark": "#e3e3dc", "light": "#191c18" },
                "primary": { "dark": "#a6d396", "light": "#3f6836" },
                "on_primary": { "dark": "#11380b", "light": "#ffffff" },
                "outline_variant": { "dark": "#42493f", "light": "#c2c9bd" }
            }
        }"##;
        let tokens = parse_matugen_json(sample, true).expect("parse matugen json");
        assert_eq!(tokens.window_bg, "#121310");
        assert_eq!(tokens.surface_bg, "#1d201a");
        assert_eq!(tokens.accent_bg, "#a6d396");
        assert_eq!(tokens.border_color, "#42493f");
    }
}
