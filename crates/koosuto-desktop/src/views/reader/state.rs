use koosuto_core::{
    db::{AppSettings, ReaderKeybinds},
    image_ops::normalize_upscale_mode,
    matching::normalize::NormalizedChapter,
    trackers::LibraryEntry,
};
use std::ops::RangeInclusive;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReaderMode {
    LongStrip,
    SingleLtr,
    SingleRtl,
    SpreadLtr,
    SpreadRtl,
}

impl ReaderMode {
    pub const ALL: [Self; 5] = [
        Self::LongStrip,
        Self::SingleLtr,
        Self::SingleRtl,
        Self::SpreadLtr,
        Self::SpreadRtl,
    ];

    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "single-ltr" => Self::SingleLtr,
            "single-rtl" => Self::SingleRtl,
            "spread-ltr" => Self::SpreadLtr,
            "spread-rtl" => Self::SpreadRtl,
            _ => Self::LongStrip,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LongStrip => "long-strip",
            Self::SingleLtr => "single-ltr",
            Self::SingleRtl => "single-rtl",
            Self::SpreadLtr => "spread-ltr",
            Self::SpreadRtl => "spread-rtl",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LongStrip => "Long Strip",
            Self::SingleLtr => "Single (LTR)",
            Self::SingleRtl => "Single (RTL)",
            Self::SpreadLtr => "Spread (LTR)",
            Self::SpreadRtl => "Spread (RTL)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::LongStrip => "Strip",
            Self::SingleLtr => "1P LTR",
            Self::SingleRtl => "1P RTL",
            Self::SpreadLtr => "2P LTR",
            Self::SpreadRtl => "2P RTL",
        }
    }

    pub fn is_long_strip(self) -> bool {
        self == Self::LongStrip
    }

    pub fn is_rtl(self) -> bool {
        matches!(self, Self::SingleRtl | Self::SpreadRtl)
    }

    pub fn is_spread(self) -> bool {
        matches!(self, Self::SpreadLtr | Self::SpreadRtl)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZoomMode {
    FitHeight,
    FitWidth,
    Original,
}

impl ZoomMode {
    pub const ALL: [Self; 3] = [Self::FitHeight, Self::FitWidth, Self::Original];

    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fit-width" => Self::FitWidth,
            "original" => Self::Original,
            _ => Self::FitHeight,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FitHeight => "fit-height",
            Self::FitWidth => "fit-width",
            Self::Original => "original",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FitHeight => "Fit H",
            Self::FitWidth => "Fit W",
            Self::Original => "1:1",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReaderSession {
    pub entry: Option<LibraryEntry>,
    pub title: String,
    pub provider_type: String,
    pub source_id: String,
    pub source_name: String,
    pub manga_id: String,
    /// Chapters ordered descending (index 0 = newest, last index = Ch. 1).
    pub chapters: Vec<NormalizedChapter>,
    pub chapter_index: usize,
    pub initial_page: Option<usize>,
}

impl ReaderSession {
    pub fn current_chapter(&self) -> Option<&NormalizedChapter> {
        self.chapters.get(self.chapter_index)
    }

    pub fn next_chapter(&self) -> Option<&NormalizedChapter> {
        self.chapter_index
            .checked_sub(1)
            .and_then(|idx| self.chapters.get(idx))
    }

    pub fn has_next_chapter(&self) -> bool {
        self.chapter_index > 0
    }

    pub fn has_prev_chapter(&self) -> bool {
        self.chapter_index + 1 < self.chapters.len()
    }

    pub fn is_private(&self) -> bool {
        self.entry.as_ref().is_some_and(|e| e.private_mode)
    }
}

pub fn resolve_initial_mode(entry: Option<&LibraryEntry>, settings: &AppSettings) -> ReaderMode {
    if let Some(over) = entry.and_then(|e| e.reader_mode_override.as_deref()) {
        if !over.trim().is_empty() {
            return ReaderMode::from_str(over);
        }
    }
    ReaderMode::from_str(&settings.reader_default_mode)
}

pub fn resolve_initial_upscale_mode(entry: Option<&LibraryEntry>) -> String {
    entry
        .map(|e| normalize_upscale_mode(&e.upscale_mode).to_owned())
        .unwrap_or_else(|| "off".to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageDims {
    pub width: u32,
    pub height: u32,
}

impl PageDims {
    pub fn is_wide(self) -> bool {
        self.width > 0 && self.height > 0 && (self.width as f32) > (self.height as f32) * 1.05
    }

    pub fn aspect_h_over_w(self) -> f32 {
        if self.width == 0 || self.height == 0 {
            1.45
        } else {
            (self.height as f32 / self.width as f32).clamp(0.25, 24.0)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotBounds {
    pub top: f32,
    pub bottom: f32,
    pub width: f32,
    pub height: f32,
}

/// Computes cumulative vertical layout slots for Long-Strip mode in O(N).
pub fn compute_strip_layout(
    page_count: usize,
    dims: &[Option<PageDims>],
    strip_px: f32,
    page_gap_px: f32,
) -> (Vec<SlotBounds>, f32) {
    if page_count == 0 {
        return (Vec::new(), 0.0);
    }

    let mut known_aspects: Vec<f32> = dims.iter().flatten().map(|d| d.aspect_h_over_w()).collect();
    let default_aspect = if known_aspects.is_empty() {
        1.45
    } else {
        known_aspects.sort_unstable_by(f32::total_cmp);
        known_aspects[known_aspects.len() / 2].clamp(0.8, 3.0)
    };

    let width = strip_px.max(160.0);
    let gap = page_gap_px.max(0.0);
    let mut slots = Vec::with_capacity(page_count);
    let mut y = 0.0f32;

    for i in 0..page_count {
        let aspect = dims
            .get(i)
            .and_then(|d| *d)
            .map(PageDims::aspect_h_over_w)
            .unwrap_or(default_aspect);
        let h = (width * aspect).round().max(120.0);
        let top = y;
        let bottom = top + h;
        slots.push(SlotBounds {
            top,
            bottom,
            width,
            height: h,
        });
        y = bottom + if i + 1 < page_count { gap } else { 0.0 };
    }

    (slots, y)
}

/// Containment-first O(log N) lookup for Long-Strip page tracking.
/// A page slot always owns `target_y` whenever `top <= target_y <= bottom`, so a shorter
/// neighbor can never steal `current_page` from a tall webtoon strip.
pub fn find_strip_page_at_y(slots: &[SlotBounds], target_y: f32) -> usize {
    let n = slots.len();
    if n == 0 {
        return 0;
    }
    if target_y <= slots[0].top {
        return 0;
    }
    if target_y >= slots[n - 1].bottom {
        return n - 1;
    }

    let mut lo = 0usize;
    let mut hi = n - 1;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let slot = slots[mid];
        if target_y < slot.top {
            if mid == 0 {
                return 0;
            }
            hi = mid - 1;
        } else if target_y > slot.bottom {
            lo = mid + 1;
        } else {
            return mid;
        }
    }

    let prev = hi.min(n - 1);
    let next = lo.min(n - 1);
    if prev == next {
        return prev;
    }
    let dist_prev = (target_y - slots[prev].bottom).abs();
    let dist_next = (slots[next].top - target_y).abs();
    if dist_next < dist_prev {
        next
    } else {
        prev
    }
}

/// O(log N) visible page range intersecting `[scroll_y - overdraw, scroll_y + viewport_h + overdraw]`.
pub fn visible_strip_range(
    slots: &[SlotBounds],
    scroll_y: f32,
    viewport_h: f32,
    overdraw_px: f32,
) -> Option<RangeInclusive<usize>> {
    if slots.is_empty() {
        return None;
    }
    let min_y = (scroll_y - overdraw_px).max(0.0);
    let max_y = scroll_y + viewport_h.max(1.0) + overdraw_px;
    let first = slots.partition_point(|s| s.bottom < min_y);
    if first >= slots.len() {
        return Some((slots.len() - 1)..=(slots.len() - 1));
    }
    let last_exclusive = slots.partition_point(|s| s.top <= max_y);
    let last = last_exclusive
        .saturating_sub(1)
        .max(first)
        .min(slots.len() - 1);
    Some(first..=last)
}

/// Builds smart double-page spreads: wide landscape pages render solo & centered,
/// and page 0 renders solo when `cover_offset` is enabled.
pub fn build_spreads(
    page_count: usize,
    mode: ReaderMode,
    cover_offset: bool,
    dims: &[Option<PageDims>],
) -> Vec<Vec<usize>> {
    if !mode.is_spread() {
        return (0..page_count).map(|i| vec![i]).collect();
    }
    let is_wide = |idx: usize| {
        dims.get(idx)
            .and_then(|d| *d)
            .is_some_and(PageDims::is_wide)
    };
    let mut groups = Vec::with_capacity(page_count.div_ceil(2) + 1);
    let mut i = 0usize;
    while i < page_count {
        if i == 0 && cover_offset {
            groups.push(vec![0]);
            i += 1;
            continue;
        }
        if is_wide(i) {
            groups.push(vec![i]);
            i += 1;
            continue;
        }
        if i + 1 < page_count && !is_wide(i + 1) {
            groups.push(vec![i, i + 1]);
            i += 2;
        } else {
            groups.push(vec![i]);
            i += 1;
        }
    }
    groups
}

pub fn spread_index_for_page(spreads: &[Vec<usize>], page: usize) -> usize {
    spreads
        .iter()
        .position(|group| group.contains(&page))
        .unwrap_or(0)
}

/// Matches a GPUI `Keystroke.key` string (e.g. `"right"`, `"space"`, `"m"`, `"]"`)
/// against a saved v1/v2 `ReaderKeybinds` string (e.g. `"ArrowRight"`, `" "`, `"m"`, `"]"`).
pub fn keystroke_matches_bind(gpui_key: &str, bound_key: &str) -> bool {
    if bound_key == " " {
        return gpui_key.eq_ignore_ascii_case("space") || gpui_key == " ";
    }
    let bound = bound_key.trim();
    if bound.is_empty() {
        return false;
    }
    let normalized_bound = match bound {
        "ArrowRight" => "right",
        "ArrowLeft" => "left",
        "ArrowUp" => "up",
        "ArrowDown" => "down",
        "Space" | "space" => "space",
        "Escape" => "escape",
        "Tab" => "tab",
        "Enter" => "enter",
        "PageUp" => "pageup",
        "PageDown" => "pagedown",
        "Home" => "home",
        "End" => "end",
        other => other,
    };
    gpui_key.eq_ignore_ascii_case(normalized_bound)
}

pub fn format_key_label(bound: &str) -> String {
    match bound {
        "ArrowRight" | "right" => "→".into(),
        "ArrowLeft" | "left" => "←".into(),
        "ArrowUp" | "up" => "↑".into(),
        "ArrowDown" | "down" => "↓".into(),
        " " | "Space" | "space" => "Space".into(),
        "Escape" | "escape" => "Esc".into(),
        "Tab" | "tab" => "Tab".into(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => other.to_owned(),
    }
}

pub fn default_keybinds_merged(saved: &ReaderKeybinds) -> ReaderKeybinds {
    let d = ReaderKeybinds::default();
    let pick = |v: &str, fb: String| {
        if v.trim().is_empty() {
            fb
        } else {
            v.to_owned()
        }
    };
    ReaderKeybinds {
        next_page: pick(&saved.next_page, d.next_page),
        prev_page: pick(&saved.prev_page, d.prev_page),
        next_chapter: pick(&saved.next_chapter, d.next_chapter),
        prev_chapter: pick(&saved.prev_chapter, d.prev_chapter),
        toggle_hud: pick(&saved.toggle_hud, d.toggle_hud),
        toggle_fullscreen: pick(&saved.toggle_fullscreen, d.toggle_fullscreen),
        toggle_auto_scroll: pick(&saved.toggle_auto_scroll, d.toggle_auto_scroll),
        auto_scroll_faster: pick(&saved.auto_scroll_faster, d.auto_scroll_faster),
        auto_scroll_slower: pick(&saved.auto_scroll_slower, d.auto_scroll_slower),
        bookmark_page: pick(&saved.bookmark_page, d.bookmark_page),
        toggle_cover_offset: pick(&saved.toggle_cover_offset, d.toggle_cover_offset),
    }
}

pub fn should_trigger_sync(page_index: usize, total_pages: usize, trigger_pct: u8) -> bool {
    if total_pages == 0 {
        return false;
    }
    if page_index + 1 >= total_pages {
        return true;
    }
    let pct = ((page_index + 1) as f64 / total_pages as f64) * 100.0;
    pct >= f64::from(trigger_pct.clamp(10, 100))
}

pub fn parse_hex_rgb(hex: &str) -> u32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let Ok(v) = u32::from_str_radix(s, 16) {
            return v;
        }
    }
    0x000000
}

pub fn shader_strength_value(preset: &str) -> f32 {
    match preset.trim().to_ascii_lowercase().as_str() {
        "subtle" => 0.35,
        "strong" => 0.88,
        _ => 0.60,
    }
}

/// Complete decode-time visual configuration for page processing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilterConfig {
    pub brightness: u8,
    pub contrast: u8,
    pub warmth: u8,
    pub white_dim_enabled: bool,
    pub white_dim_strength: u8,
    pub white_dim_tint: String,
    pub crop_margin_pct: u8,
    pub auto_trim: bool,
    pub upscale_mode: String,
    pub shader_strength: String,
    pub ai_denoise: String,
    pub max_input_width: u32,
    pub compare_original: bool,
}

impl FilterConfig {
    pub fn from_settings(
        settings: &AppSettings,
        upscale_mode: String,
        compare_original: bool,
    ) -> Self {
        Self {
            brightness: settings.reader_brightness,
            contrast: settings.reader_contrast,
            warmth: settings.reader_warmth,
            white_dim_enabled: settings.reader_white_dim_enabled,
            white_dim_strength: settings.reader_white_dim_strength,
            white_dim_tint: settings.reader_white_dim_tint.clone(),
            crop_margin_pct: settings.reader_crop_margin_pct,
            auto_trim: settings.experimental_auto_trim_margins,
            upscale_mode: normalize_upscale_mode(&upscale_mode).to_owned(),
            shader_strength: settings.upscaler_shader_strength.clone(),
            ai_denoise: settings.upscaler_ai_denoise.clone(),
            max_input_width: settings.upscaler_max_input_width,
            compare_original,
        }
    }

    pub fn needs_color_lut(&self) -> bool {
        self.brightness != 100
            || self.contrast != 100
            || self.warmth > 0
            || (self.white_dim_enabled && self.white_dim_strength > 0)
    }

    pub fn effective_upscale_mode(&self) -> &'static str {
        if self.compare_original {
            "off"
        } else {
            normalize_upscale_mode(&self.upscale_mode)
        }
    }

    pub fn to_color_settings(&self) -> AppSettings {
        AppSettings {
            reader_brightness: self.brightness,
            reader_contrast: self.contrast,
            reader_warmth: self.warmth,
            reader_white_dim_enabled: self.white_dim_enabled,
            reader_white_dim_strength: self.white_dim_strength,
            reader_white_dim_tint: self.white_dim_tint.clone(),
            ..Default::default()
        }
    }
}

pub const BACKDROP_SWATCHES: [(&str, &str); 5] = [
    ("#000000", "Pure Black"),
    ("#0a0a0c", "OLED Dark"),
    ("#111318", "Slate"),
    ("#1b1917", "Espresso"),
    ("#f5f0e6", "Warm Paper"),
];

pub fn format_chapter_label(ch: &NormalizedChapter) -> String {
    match ch.chapter_number {
        Some(n) if (n - n.round()).abs() < 0.01 => format!("Ch. {}", n.round() as i64),
        Some(n) => format!("Ch. {n}"),
        None => ch.raw_name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_layout_and_containment_lookup_handle_tall_webtoon_strips() {
        let dims = vec![
            Some(PageDims {
                width: 800,
                height: 1200,
            }),
            Some(PageDims {
                width: 800,
                height: 6400,
            }), // tall webtoon strip
            Some(PageDims {
                width: 800,
                height: 1200,
            }),
            None, // unloaded uses median aspect
        ];
        let (slots, total_h) = compute_strip_layout(4, &dims, 800.0, 10.0);
        assert_eq!(slots.len(), 4);
        assert_eq!(slots[0].top, 0.0);
        assert_eq!(slots[0].bottom, 1200.0);
        assert_eq!(slots[1].top, 1210.0);
        assert_eq!(slots[1].bottom, 7610.0);
        assert!(total_h > 8800.0);

        // Inside the tall strip — must stay page 1 all the way through its height.
        assert_eq!(find_strip_page_at_y(&slots, 0.0), 0);
        assert_eq!(find_strip_page_at_y(&slots, 1215.0), 1);
        assert_eq!(find_strip_page_at_y(&slots, 5000.0), 1);
        assert_eq!(find_strip_page_at_y(&slots, 7605.0), 1);
        assert_eq!(find_strip_page_at_y(&slots, 7630.0), 2);
        assert_eq!(find_strip_page_at_y(&slots, 99999.0), 3);

        let vis = visible_strip_range(&slots, 1000.0, 1000.0, 0.0).unwrap();
        assert_eq!(vis, 0..=1);
    }

    #[test]
    fn spread_pairing_respects_cover_offset_and_wide_landscape_pages() {
        let dims = vec![
            Some(PageDims {
                width: 900,
                height: 1300,
            }), // 0: cover
            Some(PageDims {
                width: 900,
                height: 1300,
            }), // 1
            Some(PageDims {
                width: 900,
                height: 1300,
            }), // 2
            Some(PageDims {
                width: 2000,
                height: 1300,
            }), // 3: wide double-page spread
            Some(PageDims {
                width: 900,
                height: 1300,
            }), // 4
            Some(PageDims {
                width: 900,
                height: 1300,
            }), // 5
        ];
        let with_cover = build_spreads(6, ReaderMode::SpreadRtl, true, &dims);
        assert_eq!(with_cover, vec![vec![0], vec![1, 2], vec![3], vec![4, 5]]);
        assert_eq!(spread_index_for_page(&with_cover, 3), 2);

        let no_cover = build_spreads(6, ReaderMode::SpreadLtr, false, &dims);
        assert_eq!(no_cover, vec![vec![0, 1], vec![2], vec![3], vec![4, 5]]);
    }

    #[test]
    fn keybinds_match_v1_dom_and_gpui_key_names() {
        assert!(keystroke_matches_bind("right", "ArrowRight"));
        assert!(keystroke_matches_bind("left", "ArrowLeft"));
        assert!(keystroke_matches_bind("space", " "));
        assert!(keystroke_matches_bind("m", "M"));
        assert!(keystroke_matches_bind("]", "]"));
        assert!(!keystroke_matches_bind("a", "ArrowLeft"));
    }

    #[test]
    fn sync_trigger_and_hex_parsing_work() {
        assert!(!should_trigger_sync(5, 20, 80));
        assert!(should_trigger_sync(15, 20, 80)); // 16/20 = 80%
        assert!(should_trigger_sync(0, 1, 95)); // last page always triggers
        assert_eq!(parse_hex_rgb("#111318"), 0x111318);
        assert_eq!(parse_hex_rgb("bad"), 0x000000);
    }
}
