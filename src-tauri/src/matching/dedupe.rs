use crate::matching::normalize::NormalizedChapter;
use std::collections::BTreeMap;

/// Deduplicate duplicate chapter uploads across scanlator groups while preserving all
/// alternative uploads inside `chapter.alternatives` so the user can swap groups anytime.
pub fn deduplicate_chapters(
    chapters: Vec<NormalizedChapter>,
    preferred_scanlator: Option<&str>,
) -> Vec<NormalizedChapter> {
    let pref_lower = preferred_scanlator
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());

    let mut grouped: BTreeMap<i64, Vec<NormalizedChapter>> = BTreeMap::new();
    let mut unnumbered: Vec<NormalizedChapter> = Vec::new();

    for ch in chapters {
        if let Some(num) = ch.chapter_number {
            let key = (num * 100.0).round() as i64;
            grouped.entry(key).or_default().push(ch);
        } else {
            unnumbered.push(ch);
        }
    }

    let mut result: Vec<NormalizedChapter> = Vec::with_capacity(grouped.len() + unnumbered.len());

    // Highest chapter number first (standard manga chapter list order)
    for (_key, mut group) in grouped.into_iter().rev() {
        group.sort_by(|a, b| score_candidate(b, pref_lower.as_deref()).cmp(&score_candidate(a, pref_lower.as_deref())));
        let mut primary = group.remove(0);
        primary.alternatives = group;
        result.push(primary);
    }

    result.extend(unnumbered);
    result
}

fn score_candidate(ch: &NormalizedChapter, pref_lower: Option<&str>) -> (u8, u8, u8, u8, i64) {
    let not_outlier = u8::from(!ch.is_outlier);
    let matches_pref = match (pref_lower, ch.scanlator.as_deref()) {
        (Some(pref), Some(scan)) if scan.to_lowercase().contains(pref) => 1,
        _ => 0,
    };
    let downloaded = u8::from(ch.is_downloaded);
    let has_pages = u8::from(ch.page_count.unwrap_or(0) > 0);
    let upload = ch.upload_date.unwrap_or(0);
    (not_outlier, matches_pref, downloaded, has_pages, upload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: &str, num: f64, scanlator: &str, upload: i64) -> NormalizedChapter {
        NormalizedChapter {
            id: id.into(),
            manga_id: "1".into(),
            raw_name: format!("Ch. {num}"),
            chapter_number: Some(num),
            is_outlier: false,
            scanlator: Some(scanlator.into()),
            upload_date: Some(upload),
            url: format!("/{id}"),
            page_count: Some(18),
            is_downloaded: false,
            is_read: false,
            last_page_read: 0,
            alternatives: vec![],
        }
    }

    #[test]
    fn picks_preferred_scanlator_and_retains_alternatives() {
        let list = vec![
            mk("a", 12.0, "RandomScans", 2000),
            mk("b", 12.0, "FlameScans", 1000),
            mk("c", 13.0, "RandomScans", 3000),
        ];
        let deduped = deduplicate_chapters(list, Some("flame"));
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].id, "c");
        assert_eq!(deduped[1].id, "b");
        assert_eq!(deduped[1].alternatives.len(), 1);
        assert_eq!(deduped[1].alternatives[0].id, "a");
    }
}
