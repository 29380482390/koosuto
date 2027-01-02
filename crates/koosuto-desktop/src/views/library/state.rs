use koosuto_core::{
    db::AppSettings,
    reading::{ContinueReadingItem, LibraryRow},
    trackers::LibraryEntry,
};
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashMap, HashSet},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayoutMode {
    Comfortable,
    Compact,
    Large,
    Poster,
    Detailed,
    List,
}

impl LayoutMode {
    pub const ALL: [Self; 6] = [
        Self::Comfortable,
        Self::Compact,
        Self::Large,
        Self::Poster,
        Self::Detailed,
        Self::List,
    ];

    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "large" => Self::Large,
            "poster" => Self::Poster,
            "detailed" => Self::Detailed,
            "list" => Self::List,
            _ => Self::Comfortable,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Compact => "compact",
            Self::Large => "large",
            Self::Poster => "poster",
            Self::Detailed => "detailed",
            Self::List => "list",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Comfortable => "Visual Grid",
            Self::Compact => "Compact Shelf",
            Self::Large => "Large Showcase",
            Self::Poster => "Cover Wall",
            Self::Detailed => "Wide Cards",
            Self::List => "Minimalist List",
        }
    }

    pub fn cycle_card_density(self) -> Self {
        match self {
            Self::Comfortable => Self::Compact,
            Self::Compact => Self::Large,
            _ => Self::Comfortable,
        }
    }

    pub fn is_card_grid(self) -> bool {
        matches!(self, Self::Comfortable | Self::Compact | Self::Large)
    }

    pub fn columns_for_width(self, viewport_width: f32) -> usize {
        match self {
            Self::List => 1,
            Self::Detailed => {
                if viewport_width >= 1536.0 {
                    3
                } else if viewport_width >= 1024.0 {
                    2
                } else {
                    1
                }
            }
            Self::Poster => {
                if viewport_width >= 1960.0 {
                    7
                } else if viewport_width >= 1536.0 {
                    6
                } else if viewport_width >= 1280.0 {
                    5
                } else if viewport_width >= 1024.0 {
                    4
                } else if viewport_width >= 640.0 {
                    3
                } else {
                    2
                }
            }
            Self::Compact => {
                if viewport_width >= 1960.0 {
                    8
                } else if viewport_width >= 1280.0 {
                    7
                } else if viewport_width >= 1024.0 {
                    6
                } else if viewport_width >= 768.0 {
                    5
                } else if viewport_width >= 640.0 {
                    4
                } else {
                    3
                }
            }
            Self::Large => {
                if viewport_width >= 1850.0 {
                    4
                } else if viewport_width >= 1024.0 {
                    3
                } else if viewport_width >= 640.0 {
                    2
                } else {
                    1
                }
            }
            Self::Comfortable => {
                if viewport_width >= 1960.0 {
                    6
                } else if viewport_width >= 1280.0 {
                    5
                } else if viewport_width >= 1024.0 {
                    4
                } else if viewport_width >= 640.0 {
                    3
                } else {
                    2
                }
            }
        }
    }

    pub fn gap_px(self) -> f32 {
        match self {
            Self::List => 0.0,
            Self::Large => 24.0,
            Self::Comfortable => 18.0,
            Self::Compact => 14.0,
            Self::Poster | Self::Detailed => 16.0,
        }
    }

    pub fn thumb_width(self) -> u32 {
        // Keep all layout thumbnails <= 340x510 so both dimensions stay <= 512px
        // (gpui_renderer_wgpu DEDICATED_TEXTURE_THRESHOLD), allowing shared atlas packing.
        match self {
            Self::List | Self::Compact => 240,
            Self::Large => 340,
            Self::Comfortable | Self::Poster | Self::Detailed => 320,
        }
    }

    /// Computes exact `(cols, card_w, cover_h, card_h, gap)` for uniform_list rows.
    pub fn row_geometry(self, viewport_width: f32, content_width: f32) -> RowGeometry {
        let cols = self.columns_for_width(viewport_width).max(1);
        let gap = self.gap_px();
        let card_w = ((content_width - gap * (cols as f32 - 1.0)) / cols as f32).max(100.0);
        let (cover_h, card_h) = match self {
            Self::List => (44.0, 60.0),
            Self::Detailed => (144.0, 174.0),
            Self::Poster => {
                let h = (card_w * 1.5).round();
                (h, h)
            }
            Self::Compact => {
                let h = (card_w * 1.5).round();
                (h, h + 74.0)
            }
            Self::Comfortable => {
                let h = (card_w * 1.5).round();
                (h, h + 88.0)
            }
            Self::Large => {
                let h = (card_w * 1.5).round();
                (h, h + 114.0)
            }
        };
        RowGeometry {
            cols,
            gap,
            card_w,
            cover_h,
            card_h,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RowGeometry {
    pub cols: usize,
    pub gap: f32,
    pub card_w: f32,
    pub cover_h: f32,
    pub card_h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Updated,
    Unread,
    Title,
    Progress,
    Score,
}

impl SortKey {
    pub const ALL: [Self; 5] = [
        Self::Updated,
        Self::Unread,
        Self::Title,
        Self::Progress,
        Self::Score,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Updated => "Updated",
            Self::Unread => "Unread",
            Self::Title => "Title A–Z",
            Self::Progress => "Progress",
            Self::Score => "Score",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFilter {
    All,
    Pinned,
    Unbound,
    Private,
    Adult,
}

impl QuickFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Pinned => "Pinned",
            Self::Unbound => "Unbound",
            Self::Private => "Private",
            Self::Adult => "18+",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SmartCollectionDef {
    pub id: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
}

pub const SMART_COLLECTIONS: [SmartCollectionDef; 5] = [
    SmartCollectionDef {
        id: "unread-updates",
        label: "Unread Updates",
        hint: "Bound manga with newly released chapters",
    },
    SmartCollectionDef {
        id: "downloaded",
        label: "Downloaded",
        hint: "Titles with downloaded .cbz chapters or local files",
    },
    SmartCollectionDef {
        id: "quick-reads",
        label: "Quick Reads (<50 ch)",
        hint: "Short or completed series with 50 chapters or fewer",
    },
    SmartCollectionDef {
        id: "manhwa",
        label: "Manhwa / Webtoon",
        hint: "Korean & Chinese vertical-strip titles",
    },
    SmartCollectionDef {
        id: "recently-read",
        label: "Active (7d)",
        hint: "Entries updated or read in the last 7 days",
    },
];

pub const STATUS_TABS: [(&str, &str); 7] = [
    ("ALL", "All"),
    ("CURRENT", "Reading"),
    ("PLANNING", "Planning"),
    ("PAUSED", "Paused"),
    ("COMPLETED", "Completed"),
    ("DROPPED", "Dropped"),
    ("LOCAL", "Local"),
];

pub struct ReaderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub apply: fn(&mut AppSettings),
}

pub const READER_PRESETS: [ReaderPreset; 4] = [
    ReaderPreset {
        id: "webtoon-scroll",
        name: "Reader: Webtoon / Scroll (Zero Gap)",
        description: "Continuous scroll, 65% width, 0px gap, pure black.",
        apply: |s| {
            s.reader_default_mode = "long-strip".into();
            s.reader_strip_width_pct = 65;
            s.reader_page_gap_px = 0;
            s.reader_backdrop = "#000000".into();
            s.reader_brightness = 100;
            s.reader_contrast = 100;
            s.reader_warmth = 0;
            s.reader_crop_margin_pct = 0;
        },
    },
    ReaderPreset {
        id: "manga-scroll",
        name: "Reader: Classic Manga Scroll",
        description: "Scroll down, 78% width, 8px gap, dark slate backdrop.",
        apply: |s| {
            s.reader_default_mode = "long-strip".into();
            s.reader_strip_width_pct = 78;
            s.reader_page_gap_px = 8;
            s.reader_backdrop = "#111318".into();
            s.reader_brightness = 100;
            s.reader_contrast = 104;
            s.reader_warmth = 0;
            s.reader_crop_margin_pct = 0;
        },
    },
    ReaderPreset {
        id: "widescreen-spread",
        name: "Reader: Widescreen Dual-Page",
        description: "2-page spread (Right = Next), Fit Height, cover offset ON.",
        apply: |s| {
            s.reader_default_mode = "spread-ltr".into();
            s.reader_default_zoom = "fit-height".into();
            s.reader_cover_offset = true;
            s.reader_backdrop = "#000000".into();
            s.reader_brightness = 100;
            s.reader_contrast = 100;
            s.reader_warmth = 0;
        },
    },
    ReaderPreset {
        id: "night-warm",
        name: "Reader: Night Reading (Warm)",
        description: "Warm tint, 85% brightness, 72% scroll width.",
        apply: |s| {
            s.reader_default_mode = "long-strip".into();
            s.reader_strip_width_pct = 72;
            s.reader_page_gap_px = 4;
            s.reader_backdrop = "#0a0a0c".into();
            s.reader_brightness = 85;
            s.reader_contrast = 98;
            s.reader_warmth = 22;
        },
    },
];

pub fn pick_entry_title<'a>(entry: &'a LibraryEntry, lang: &str) -> &'a str {
    match lang {
        "romaji" => &entry.title_romaji,
        "native" => entry
            .title_native
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&entry.title_romaji),
        _ => entry
            .title_english
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&entry.title_romaji),
    }
}

pub fn pick_continue_title<'a>(item: &'a ContinueReadingItem, lang: &str) -> &'a str {
    match lang {
        "romaji" => &item.title_romaji,
        "native" => item
            .title_native
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&item.title_romaji),
        _ => item
            .title_english
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&item.title_romaji),
    }
}

pub fn total_chapter_cap(row: &LibraryRow) -> Option<i32> {
    row.latest_available
        .map(|v| v.floor() as i32)
        .filter(|&v| v > 0)
        .or(row.entry.total_chapters)
}

pub fn can_increment(row: &LibraryRow) -> bool {
    if row.unread_count == Some(0) {
        return false;
    }
    match total_chapter_cap(row) {
        Some(cap) => row.entry.progress < cap,
        None => row.entry.status != "COMPLETED",
    }
}

pub fn progress_percent(progress: i32, total: Option<i32>) -> u8 {
    let Some(total) = total.filter(|&t| t > 0) else {
        return 0;
    };
    if progress >= total {
        100
    } else {
        ((progress.max(0) as f32 / total as f32) * 100.0)
            .round()
            .clamp(0.0, 99.0) as u8
    }
}

pub fn smart_collection_matches(
    row: &LibraryRow,
    id: &str,
    downloaded_ids: &HashSet<i64>,
    now_utc: chrono::DateTime<chrono::Utc>,
) -> bool {
    let e = &row.entry;
    match id {
        "unread-updates" => row.unread_count.unwrap_or(0) > 0,
        "downloaded" => {
            downloaded_ids.contains(&e.id)
                || e.binding
                    .as_ref()
                    .is_some_and(|b| b.provider_type == "local")
        }
        "quick-reads" => e.total_chapters.is_some_and(|t| t > 0 && t <= 50),
        "manhwa" => matches!(e.country_of_origin.as_deref(), Some("KR" | "CN")),
        "recently-read" => chrono::DateTime::parse_from_rfc3339(&e.local_updated_at)
            .ok()
            .is_some_and(|ts| (now_utc - ts.with_timezone(&chrono::Utc)).num_days() <= 7),
        _ => false,
    }
}

pub fn matches_tab(row: &LibraryRow, tab: &str) -> bool {
    let e = &row.entry;
    if tab == "ALL" {
        return true;
    }
    if tab == "OTHER" {
        return e.suwayomi.is_none();
    }
    if let Some(cat_str) = tab.strip_prefix("category:") {
        if let Ok(cat_id) = cat_str.parse::<i64>() {
            return e
                .suwayomi
                .as_ref()
                .is_some_and(|s| s.category_ids.contains(&cat_id));
        }
        return false;
    }
    if tab == "LOCAL" {
        return e.local_only;
    }
    if e.local_only {
        return false;
    }
    if tab == "CURRENT" {
        return e.status == "CURRENT" || e.status == "REPEATING";
    }
    e.status == tab
}

pub fn tab_counts(rows: &[LibraryRow], tabs: &[String]) -> HashMap<String, usize> {
    let mut counts = HashMap::with_capacity(tabs.len());
    for tab in tabs {
        let count = rows.iter().filter(|row| matches_tab(row, tab)).count();
        counts.insert(tab.clone(), count);
    }
    counts
}

pub fn custom_lists(rows: &[LibraryRow]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for row in rows {
        for list in &row.entry.custom_lists {
            let trimmed = list.trim();
            if !trimmed.is_empty() {
                set.insert(trimmed.to_owned());
            }
        }
    }
    set.into_iter().collect()
}

pub fn continue_reading_items(rows: &[LibraryRow], limit: usize) -> Vec<ContinueReadingItem> {
    let mut items: Vec<_> = rows.iter().filter_map(|r| r.resume.clone()).collect();
    items.sort_by(|a, b| b.read_at.cmp(&a.read_at));
    items.truncate(limit);
    items
}

pub struct FilterParams<'a> {
    pub active_tab: &'a str,
    pub active_smart_collection: Option<&'a str>,
    pub use_categories: bool,
    pub custom_list: Option<&'a str>,
    pub quick_filter: QuickFilter,
    pub only_unread: bool,
    pub search: &'a str,
    pub sort_by: SortKey,
    pub title_lang: &'a str,
    pub downloaded_ids: &'a HashSet<i64>,
    pub now_utc: chrono::DateTime<chrono::Utc>,
}

pub fn filter_and_sort_indices(rows: &[LibraryRow], params: &FilterParams<'_>) -> Vec<usize> {
    let query = params.search.trim().to_ascii_lowercase();
    let mut indices: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            let e = &row.entry;
            if let Some(smart_id) = params.active_smart_collection {
                if !smart_collection_matches(row, smart_id, params.downloaded_ids, params.now_utc) {
                    return false;
                }
            } else if !matches_tab(row, params.active_tab) {
                return false;
            }
            match params.quick_filter {
                QuickFilter::All => {}
                QuickFilter::Pinned if !e.pinned => return false,
                QuickFilter::Unbound if e.binding.is_some() => return false,
                QuickFilter::Private if !e.private_mode => return false,
                QuickFilter::Adult if !e.is_adult => return false,
                _ => {}
            }
            if params.only_unread && row.unread_count.unwrap_or(0) == 0 {
                return false;
            }
            if !params.use_categories {
                if let Some(list) = params.custom_list {
                    if !e.custom_lists.iter().any(|l| l == list) {
                        return false;
                    }
                }
            }
            if !query.is_empty() {
                let matched = e.title_romaji.to_ascii_lowercase().contains(&query)
                    || e.title_english
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&query))
                    || e.title_native
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&query))
                    || e.synonyms
                        .iter()
                        .any(|s| s.to_ascii_lowercase().contains(&query))
                    || e.binding
                        .as_ref()
                        .is_some_and(|b| b.source_name.to_ascii_lowercase().contains(&query));
                if !matched {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    indices.sort_by(|&ai, &bi| {
        let a = &rows[ai];
        let b = &rows[bi];
        // Pinned favorites always float first.
        b.entry
            .pinned
            .cmp(&a.entry.pinned)
            // Unread updates float next.
            .then_with(|| (b.unread_count.unwrap_or(0) > 0).cmp(&(a.unread_count.unwrap_or(0) > 0)))
            .then_with(|| match params.sort_by {
                SortKey::Unread => b
                    .unread_count
                    .unwrap_or(0)
                    .cmp(&a.unread_count.unwrap_or(0)),
                SortKey::Title => pick_entry_title(&a.entry, params.title_lang)
                    .to_ascii_lowercase()
                    .cmp(&pick_entry_title(&b.entry, params.title_lang).to_ascii_lowercase()),
                SortKey::Progress => b.entry.progress.cmp(&a.entry.progress),
                SortKey::Score => b
                    .entry
                    .score
                    .unwrap_or(0.0)
                    .total_cmp(&a.entry.score.unwrap_or(0.0)),
                SortKey::Updated => b.entry.local_updated_at.cmp(&a.entry.local_updated_at),
            })
            .then_with(|| Ordering::Equal)
    });

    indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use koosuto_core::trackers::SourceBindingInfo;

    fn sample_row(id: i64, title: &str, status: &str) -> LibraryRow {
        LibraryRow {
            entry: LibraryEntry {
                id,
                anilist_id: Some(id * 10),
                local_only: false,
                title_romaji: title.into(),
                title_english: Some(format!("{title} EN")),
                title_native: None,
                synonyms: vec![],
                cover_url: None,
                has_custom_cover: false,
                status: status.into(),
                progress: 10,
                total_chapters: Some(40),
                score: Some(8.5),
                country_of_origin: Some("JP".into()),
                is_adult: false,
                private_mode: false,
                pinned: false,
                custom_lists: vec![],
                reader_mode_override: None,
                upscale_mode: "off".into(),
                scanlator_preference: None,
                anilist_updated_at: None,
                local_updated_at: chrono::Utc::now().to_rfc3339(),
                binding: None,
                suwayomi: None,
            },
            unread_count: None,
            latest_available: None,
            resume: None,
        }
    }

    #[test]
    fn layout_breakpoints_match_expected_columns() {
        assert_eq!(LayoutMode::List.columns_for_width(2560.0), 1);
        assert_eq!(LayoutMode::Detailed.columns_for_width(2560.0), 3);
        assert_eq!(LayoutMode::Poster.columns_for_width(2560.0), 7);
        assert_eq!(LayoutMode::Compact.columns_for_width(2560.0), 8);
        assert_eq!(LayoutMode::Large.columns_for_width(2560.0), 4);
        assert_eq!(LayoutMode::Comfortable.columns_for_width(2560.0), 6);
    }

    #[test]
    fn smart_collections_and_sorting_work() {
        let mut a = sample_row(1, "Alpha", "CURRENT");
        a.entry.country_of_origin = Some("KR".into());
        a.unread_count = Some(3);
        let mut b = sample_row(2, "Beta", "PLANNING");
        b.entry.pinned = true;
        b.entry.total_chapters = Some(120);
        b.entry.binding = Some(SourceBindingInfo {
            provider_type: "local".into(),
            source_id: "koosuto-local".into(),
            source_name: "Local CBZ".into(),
            manga_id: "/tmp/b".into(),
            manga_url: String::new(),
            manga_title: "Beta".into(),
            bound_at: String::new(),
        });
        let rows = vec![a, b];
        let now = chrono::Utc::now();
        let dl = HashSet::new();

        assert!(smart_collection_matches(&rows[0], "manhwa", &dl, now));
        assert!(smart_collection_matches(&rows[0], "quick-reads", &dl, now));
        assert!(smart_collection_matches(
            &rows[0],
            "unread-updates",
            &dl,
            now
        ));
        assert!(smart_collection_matches(&rows[1], "downloaded", &dl, now));

        let sorted = filter_and_sort_indices(
            &rows,
            &FilterParams {
                active_tab: "ALL",
                active_smart_collection: None,
                use_categories: false,
                custom_list: None,
                quick_filter: QuickFilter::All,
                only_unread: false,
                search: "",
                sort_by: SortKey::Title,
                title_lang: "english",
                downloaded_ids: &dl,
                now_utc: now,
            },
        );
        // Pinned entry floats ahead of unread entry even on Title sort.
        assert_eq!(sorted, vec![1, 0]);
        assert!(can_increment(&rows[0]));
        assert_eq!(progress_percent(10, Some(40)), 25);
    }
}
