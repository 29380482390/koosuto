use koosuto_core::{matching::normalize::NormalizedChapter, service::reader::ChapterHistoryState};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterFilter {
    All,
    Unread,
    Downloaded,
}

impl ChapterFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Unread => "Unread",
            Self::Downloaded => "Downloaded",
        }
    }
}

pub fn has_read_chapter(
    ch: &NormalizedChapter,
    progress: i32,
    history: &HashMap<String, ChapterHistoryState>,
) -> bool {
    if ch.chapter_number.is_some_and(|n| n <= f64::from(progress)) {
        return true;
    }
    std::iter::once(ch)
        .chain(&ch.alternatives)
        .any(|c| c.is_read || history.get(&c.id).is_some_and(|h| h.completed))
}

pub fn next_unread_index(
    chapters: &[NormalizedChapter],
    progress: i32,
    history: &HashMap<String, ChapterHistoryState>,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, ch) in chapters.iter().enumerate() {
        if ch.is_outlier || has_read_chapter(ch, progress, history) {
            continue;
        }
        let num = ch.chapter_number.unwrap_or(f64::INFINITY);
        if best.is_none_or(|(_, best_num)| num < best_num) {
            best = Some((i, num));
        }
    }
    best.map(|(i, _)| i)
}

pub fn distinct_scanlators(chapters: &[NormalizedChapter]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for ch in chapters {
        for c in std::iter::once(ch).chain(&ch.alternatives) {
            if let Some(sc) = c
                .scanlator
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                set.insert(sc.to_owned());
            }
        }
    }
    set.into_iter().collect()
}

pub fn filter_and_sort_chapters(
    chapters: &[NormalizedChapter],
    progress: i32,
    history: &HashMap<String, ChapterHistoryState>,
    filter: ChapterFilter,
    scanlator: Option<&str>,
    query: &str,
    sort_asc: bool,
) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    let mut out: Vec<usize> = chapters
        .iter()
        .enumerate()
        .filter(|(_, ch)| {
            match filter {
                ChapterFilter::All => {}
                ChapterFilter::Unread => {
                    if ch.is_outlier || has_read_chapter(ch, progress, history) {
                        return false;
                    }
                }
                ChapterFilter::Downloaded => {
                    if !ch.is_downloaded && !ch.alternatives.iter().any(|a| a.is_downloaded) {
                        return false;
                    }
                }
            }
            if let Some(sc) = scanlator {
                let has_sc = std::iter::once(*ch).chain(&ch.alternatives).any(|c| {
                    c.scanlator
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(sc))
                });
                if !has_sc {
                    return false;
                }
            }
            if !q.is_empty() {
                let num_hit = ch
                    .chapter_number
                    .is_some_and(|n| format!("{n}").contains(&q));
                let name_hit = ch.raw_name.to_ascii_lowercase().contains(&q);
                let sc_hit = ch
                    .scanlator
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains(&q));
                if !(num_hit || name_hit || sc_hit) {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    out.sort_by(|&ai, &bi| {
        let a = chapters[ai].chapter_number.unwrap_or(-1.0);
        let b = chapters[bi].chapter_number.unwrap_or(-1.0);
        if sort_asc {
            a.total_cmp(&b).then_with(|| ai.cmp(&bi))
        } else {
            b.total_cmp(&a).then_with(|| ai.cmp(&bi))
        }
    });
    out
}

pub fn format_chapter_number(ch: &NormalizedChapter) -> String {
    match ch.chapter_number {
        Some(n) if (n - n.round()).abs() < 0.001 => format!("Ch. {}", n.round() as i64),
        Some(n) => format!("Ch. {n}"),
        None => "Chapter".into(),
    }
}

pub fn format_relative_date(epoch: Option<i64>) -> String {
    let Some(raw) = epoch.filter(|&v| v > 0) else {
        return String::new();
    };
    let ms = if raw < 1_000_000_000_000 {
        raw * 1000
    } else {
        raw
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    let diff_sec = ((now_ms - ms) / 1000).max(0);
    if diff_sec < 3600 {
        format!("{}m ago", (diff_sec / 60).max(1))
    } else if diff_sec < 86_400 {
        format!("{}h ago", diff_sec / 3600)
    } else {
        let days = diff_sec / 86_400;
        if days < 30 {
            format!("{days}d ago")
        } else if days < 365 {
            format!("{}mo ago", days / 30)
        } else {
            format!("{}y ago", days / 365)
        }
    }
}

/// Strips HTML tags and common entities from AniList synopsis descriptions.
pub fn strip_html_synopsis(raw: &str) -> String {
    let with_breaks = raw
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</p>", "\n");
    let mut out = String::with_capacity(with_breaks.len());
    let mut in_tag = false;
    for ch in with_breaks.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    let mut collapsed = String::with_capacity(decoded.len());
    let mut prev_nl = 0usize;
    for line in decoded.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if prev_nl < 1 && !collapsed.is_empty() {
                collapsed.push('\n');
                prev_nl += 1;
            }
        } else {
            if !collapsed.is_empty() {
                collapsed.push('\n');
            }
            collapsed.push_str(trimmed);
            prev_nl = 0;
        }
    }
    collapsed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_chapter(num: i32, scanlator: &str, downloaded: bool) -> NormalizedChapter {
        NormalizedChapter {
            id: format!("ch-{num}"),
            manga_id: "1".into(),
            raw_name: format!("Chapter {num}: Arc"),
            chapter_number: Some(f64::from(num)),
            is_outlier: false,
            scanlator: Some(scanlator.into()),
            upload_date: None,
            url: format!("/ch/{num}"),
            page_count: Some(20),
            is_downloaded: downloaded,
            is_read: false,
            last_page_read: 0,
            alternatives: vec![],
        }
    }

    #[test]
    fn filters_and_sorts_600_chapter_manga_accurately() {
        let chapters: Vec<_> = (1..=600)
            .map(|n| make_chapter(n, if n % 2 == 0 { "GroupA" } else { "GroupB" }, n > 590))
            .collect();
        let history = HashMap::new();

        assert_eq!(next_unread_index(&chapters, 120, &history), Some(120));
        let unread = filter_and_sort_chapters(
            &chapters,
            120,
            &history,
            ChapterFilter::Unread,
            None,
            "",
            false,
        );
        assert_eq!(unread.len(), 480);
        assert_eq!(chapters[unread[0]].chapter_number, Some(600.0));
        assert_eq!(
            chapters[*unread.last().unwrap()].chapter_number,
            Some(121.0)
        );

        let dl = filter_and_sort_chapters(
            &chapters,
            120,
            &history,
            ChapterFilter::Downloaded,
            Some("GroupA"),
            "",
            true,
        );
        assert_eq!(dl.len(), 5);
        assert_eq!(chapters[dl[0]].chapter_number, Some(592.0));
    }

    #[test]
    fn strips_anilist_html_cleanly() {
        let raw = "<i>Hello</i> &amp; welcome!<br><br>Line <b>two</b> &quot;quoted&quot;.";
        assert_eq!(
            strip_html_synopsis(raw),
            "Hello & welcome!\n\nLine two \"quoted\"."
        );
    }
}
