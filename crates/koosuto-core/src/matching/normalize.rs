use crate::providers::RemoteChapter;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedChapter {
    pub id: String,
    pub manga_id: String,
    pub raw_name: String,
    pub chapter_number: Option<f64>,
    pub is_outlier: bool,
    pub scanlator: Option<String>,
    pub upload_date: Option<i64>,
    pub url: String,
    pub page_count: Option<i32>,
    pub is_downloaded: bool,
    #[serde(default)]
    pub is_read: bool,
    #[serde(default)]
    pub last_page_read: i32,
    pub alternatives: Vec<NormalizedChapter>,
}

/// Extract a clean chapter number from messy source titles like:
/// - `Vol. 3 Ch. 14 - The Awakening` -> `Some(14.0)`
/// - `Season 2 Episode 14.5` -> `Some(14.5)`
/// - `Ch.007.2 (Extra)` -> `Some(7.2)`
/// - `Chapter 104: Finale` -> `Some(104.0)`
/// - `2024.05.12 Notice` -> `None`
///
/// Prefers explicit chapter keywords over Suwayomi's raw `chapter_number` when the raw number
/// looks missing or invalid, and ignores volume/season prefixes.
pub fn parse_chapter_number(raw_name: &str, raw_number: Option<f64>) -> Option<f64> {
    static EXPLICIT_CH_RE: OnceLock<Regex> = OnceLock::new();
    static HASH_NUM_RE: OnceLock<Regex> = OnceLock::new();
    static VOL_PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    static DATE_RE: OnceLock<Regex> = OnceLock::new();
    static STANDALONE_NUM_RE: OnceLock<Regex> = OnceLock::new();

    let explicit_re = EXPLICIT_CH_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\b(?:ch(?:ap(?:ter)?)?|ep(?:isode)?|c)\b\.?\s*#?\s*)(\d+(?:\.\d+)?)")
            .unwrap()
    });
    let hash_re = HASH_NUM_RE.get_or_init(|| Regex::new(r"#\s*(\d+(?:\.\d+)?)").unwrap());
    let vol_re = VOL_PREFIX_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:vol(?:ume)?|v|season|s|book|bk|part|pt)\.?\s*\d+(?:\.\d+)?").unwrap()
    });
    let date_re = DATE_RE.get_or_init(|| {
        Regex::new(r"\b(?:19\d{2}|20\d{2})[-./]\d{1,2}(?:[-./]\d{1,2})?\b|\b\d{8}\b").unwrap()
    });
    let standalone_re = STANDALONE_NUM_RE
        .get_or_init(|| Regex::new(r"(?:^|[\s\-:–—\[])(\d+(?:\.\d+)?)(?:$|[\s\-:–—\]])").unwrap());

    // Strip date tokens first so `2024.05.12` is never mistaken for a chapter number
    let cleaned = date_re.replace_all(raw_name, " ");

    // 1. Explicit `Ch. 14.5`, `Chapter 14`, `Episode 14.5`
    if let Some(cap) = explicit_re.captures(&cleaned) {
        if let Ok(val) = cap[1].parse::<f64>() {
            if is_plausible_raw_number(val) {
                return Some(round_chapter(val));
            }
        }
    }

    // 2. `#14` style
    if let Some(cap) = hash_re.captures(&cleaned) {
        if let Ok(val) = cap[1].parse::<f64>() {
            if is_plausible_raw_number(val) {
                return Some(round_chapter(val));
            }
        }
    }

    // 3. Suwayomi/extension numeric `chapter_number` if provided and plausible
    if let Some(n) = raw_number {
        if n >= 0.0 && is_plausible_raw_number(n) {
            return Some(round_chapter(n));
        }
    }

    // 4. Strip `Vol. 3`, `Season 2`, etc. and inspect remaining standalone numbers
    let without_vol = vol_re.replace_all(&cleaned, " ");
    if let Some(cap) = standalone_re.captures(&without_vol) {
        if let Ok(val) = cap[1].parse::<f64>() {
            if is_plausible_raw_number(val) {
                return Some(round_chapter(val));
            }
        }
    }

    None
}

fn is_plausible_raw_number(n: f64) -> bool {
    n.is_finite() && (0.0..=10_000.0).contains(&n)
}

fn round_chapter(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// Normalize a chapter list and flag obvious mislabeled outliers:
/// - Date years like `2024` / `2025` when neighboring chapters are far below
/// - Impossible jumps past AniList's known `total_chapters`
/// - Isolated massive jumps far past the neighboring distribution
pub fn normalize_and_validate_chapters(
    raw_chapters: &[RemoteChapter],
    known_total_chapters: Option<i32>,
) -> Vec<NormalizedChapter> {
    let mut items: Vec<NormalizedChapter> = raw_chapters
        .iter()
        .map(|c| {
            let num = parse_chapter_number(&c.name, c.chapter_number);
            NormalizedChapter {
                id: c.id.clone(),
                manga_id: c.manga_id.clone(),
                raw_name: c.name.clone(),
                chapter_number: num,
                is_outlier: false,
                scanlator: c.scanlator.clone(),
                upload_date: c.upload_date,
                url: c.url.clone(),
                page_count: c.page_count,
                is_downloaded: c.is_downloaded,
                // Unopened chapters also report page zero, even for one-page releases.
                is_read: c.is_read
                    || (c.last_page_read > 0
                        && c.page_count
                            .is_some_and(|p| p > 0 && c.last_page_read >= p - 1)),
                last_page_read: c.last_page_read,
                alternatives: Vec::new(),
            }
        })
        .collect();

    // Collect sorted finite chapter numbers to detect statistical outliers
    let mut nums: Vec<f64> = items.iter().filter_map(|c| c.chapter_number).collect();
    nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    nums.dedup_by(|a, b| (*a - *b).abs() < 0.01);

    let baseline_ceiling = compute_outlier_ceiling(&nums, known_total_chapters);

    for ch in &mut items {
        if let Some(n) = ch.chapter_number {
            if let Some(ceiling) = baseline_ceiling {
                if n > ceiling {
                    ch.is_outlier = true;
                }
            }
            // Standalone year-like chapter (1990..=2035) when the series has < 500 chapters
            if (1990.0..=2035.0).contains(&n) {
                let below_1500_count = nums.iter().filter(|&&x| x < 1500.0).count();
                if below_1500_count >= 1 && nums.len() < 1200 {
                    ch.is_outlier = true;
                }
            }
        }
    }

    items
}

fn compute_outlier_ceiling(sorted_unique: &[f64], known_total: Option<i32>) -> Option<f64> {
    let mut ceiling = known_total
        .filter(|&t| t > 0)
        .map(|total| (total as f64) + ((total as f64) * 0.15).max(15.0));

    // Detect isolated massive upward jumps at the tail (e.g. [1,2,3,4, 2024, 9999])
    if sorted_unique.len() >= 3 {
        for i in 0..(sorted_unique.len() - 1) {
            let cur = sorted_unique[i];
            let next = sorted_unique[i + 1];
            // Never flag a chapter that is within AniList's known total chapter count
            if let Some(total) = known_total {
                if total > 0 && next <= total as f64 {
                    continue;
                }
            }
            let gap = next - cur;
            let tail_len = sorted_unique.len() - 1 - i;
            let tail_is_tiny =
                tail_len <= 3 && (tail_len as f64) <= (sorted_unique.len() as f64 * 0.40).max(2.0);
            let jump_threshold = (cur * 1.5).max(50.0);

            if gap > jump_threshold && tail_is_tiny {
                let jump_cap = cur + 10.0;
                ceiling = Some(match ceiling {
                    Some(existing) => existing.min(jump_cap),
                    None => jump_cap,
                });
                break;
            }
        }
    }

    ceiling
}

pub fn max_validated_chapter(chapters: &[NormalizedChapter]) -> Option<f64> {
    chapters
        .iter()
        .filter(|c| !c.is_outlier)
        .filter_map(|c| c.chapter_number)
        .reduce(f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_ch(id: &str, name: &str, num: Option<f64>) -> RemoteChapter {
        RemoteChapter {
            id: id.into(),
            manga_id: "1".into(),
            name: name.into(),
            chapter_number: num,
            scanlator: None,
            upload_date: None,
            url: format!("/ch/{id}"),
            page_count: Some(20),
            is_downloaded: false,
            is_read: false,
            last_page_read: 0,
        }
    }

    #[test]
    fn parses_messy_titles_and_ignores_volumes() {
        assert_eq!(
            parse_chapter_number("Vol. 3 Ch. 14 - Duel", None),
            Some(14.0)
        );
        assert_eq!(
            parse_chapter_number("Season 2 Episode 14.5", None),
            Some(14.5)
        );
        assert_eq!(
            parse_chapter_number("Vol.12 Chapter 099.2 (Omake)", None),
            Some(99.2)
        );
        assert_eq!(parse_chapter_number("Ch. 7", Some(7.0)), Some(7.0));
        assert_eq!(parse_chapter_number("2024.08.15 Hiatus Notice", None), None);
    }

    #[test]
    fn rejects_date_and_jump_outliers() {
        let raw = vec![
            mk_ch("1", "Ch. 1", Some(1.0)),
            mk_ch("2", "Ch. 2", Some(2.0)),
            mk_ch("3", "Ch. 3", Some(3.0)),
            mk_ch("4", "Ch. 4", Some(4.0)),
            mk_ch("5", "Ch. 2024 Special", Some(2024.0)),
            mk_ch("6", "Ch. 9999 Broken", Some(9999.0)),
        ];

        let normalized = normalize_and_validate_chapters(&raw, None);
        assert_eq!(max_validated_chapter(&normalized), Some(4.0));
        assert!(normalized.iter().find(|c| c.id == "5").unwrap().is_outlier);
        assert!(normalized.iter().find(|c| c.id == "6").unwrap().is_outlier);
    }

    #[test]
    fn rejects_chapters_far_past_known_anilist_total() {
        let raw = vec![
            mk_ch("1", "Ch. 50", Some(50.0)),
            mk_ch("2", "Ch. 162", Some(162.0)),
            mk_ch("3", "Ch. 500 Mislabel", Some(500.0)),
        ];
        let normalized = normalize_and_validate_chapters(&raw, Some(162));
        assert_eq!(max_validated_chapter(&normalized), Some(162.0));
        assert!(normalized.iter().find(|c| c.id == "3").unwrap().is_outlier);
    }
}
