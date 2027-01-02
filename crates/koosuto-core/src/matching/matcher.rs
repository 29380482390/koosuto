use crate::db::Database;
use crate::matching::dedupe::deduplicate_chapters;
use crate::matching::normalize::{
    max_validated_chapter, normalize_and_validate_chapters, NormalizedChapter,
};
use crate::providers::{RemoteManga, SourceInfo, SourceProvider};
use crate::trackers::{LibraryEntry, SourceBindingInfo};
use anyhow::{Context, Result};
use futures_util::future::join_all;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceMatchCandidate {
    pub provider_type: String,
    pub source_id: String,
    pub source_name: String,
    pub source_lang: String,
    pub manga_id: String,
    pub manga_title: String,
    pub manga_url: String,
    pub thumbnail_url: Option<String>,
    pub matched_query: String,
    pub similarity_score: f32,
    pub latest_chapter: Option<f64>,
    pub chapter_count: usize,
    pub has_next_unread: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverCandidate {
    pub source_name: String,
    pub manga_title: String,
    pub cover_url: String,
    pub is_default_anilist: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSearchHit {
    pub source_id: String,
    pub source_name: String,
    pub source_lang: String,
    pub provider_type: String,
    pub manga: RemoteManga,
    pub similarity_score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterFallbackHit {
    pub source_id: String,
    pub source_name: String,
    pub source_lang: String,
    pub manga_id: String,
    pub manga_title: String,
    pub chapter: NormalizedChapter,
}

/// Persist or swap a manga's primary source binding in SQLite without losing progress/history.
pub fn bind_source(db: &Database, entry_id: i64, binding: &SourceBindingInfo) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    let server = if binding.provider_type == "suwayomi" {
        Some(crate::trackers::suwayomi::scope(&db.get_settings()?))
    } else {
        None
    };
    db.with_conn(|conn| {
        conn.execute(
            r#"
            INSERT INTO source_bindings (
                library_entry_id, provider_type, source_id, source_name,
                manga_id, manga_url, manga_title, bound_at, server_scope
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(library_entry_id) DO UPDATE SET
                provider_type = excluded.provider_type,
                source_id = excluded.source_id,
                source_name = excluded.source_name,
                manga_id = excluded.manga_id,
                manga_url = excluded.manga_url,
                manga_title = excluded.manga_title,
                server_scope = excluded.server_scope,
                chapter_index = NULL,
                bound_at = excluded.bound_at
            "#,
            params![
                entry_id,
                binding.provider_type,
                binding.source_id,
                binding.source_name,
                binding.manga_id,
                binding.manga_url,
                binding.manga_title,
                now,
                server,
            ],
        )?;
        Ok(())
    })
}

pub fn unbind_source(db: &Database, entry_id: i64) -> Result<()> {
    db.with_conn(|conn| {
        conn.execute(
            "DELETE FROM source_bindings WHERE library_entry_id = ?1",
            params![entry_id],
        )?;
        Ok(())
    })
}

pub fn set_scanlator_preference(
    db: &Database,
    entry_id: i64,
    preference: Option<&str>,
) -> Result<()> {
    let cleaned = preference.map(|s| s.trim()).filter(|s| !s.is_empty());
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE library_entries SET scanlator_preference = ?1 WHERE id = ?2",
            params![cleaned, entry_id],
        )?;
        Ok(())
    })
}

pub fn record_extension_health(
    db: &Database,
    source_id: &str,
    source_name: &str,
    error: Option<&str>,
) {
    let now = chrono::Utc::now().to_rfc3339();
    let _ = db.with_conn(|conn| {
        if let Some(err) = error {
            conn.execute(
                r#"
                INSERT INTO extension_health (source_id, source_name, error_count, last_error, last_error_at)
                VALUES (?1, ?2, 1, ?3, ?4)
                ON CONFLICT(source_id) DO UPDATE SET
                    source_name = excluded.source_name,
                    error_count = extension_health.error_count + 1,
                    last_error = excluded.last_error,
                    last_error_at = excluded.last_error_at
                "#,
                params![source_id, source_name, err, now],
            )?;
        } else {
            conn.execute(
                r#"
                INSERT INTO extension_health (source_id, source_name, error_count, last_ok_at)
                VALUES (?1, ?2, 0, ?3)
                ON CONFLICT(source_id) DO UPDATE SET
                    source_name = excluded.source_name,
                    error_count = 0,
                    last_error = NULL,
                    last_ok_at = excluded.last_ok_at
                "#,
                params![source_id, source_name, now],
            )?;
        }
        Ok(())
    });
}

/// Build smart, deduplicated search queries from a manga's English, Romaji, base/subtitle-stripped
/// titles, ASCII synonyms, and Native title.
pub fn candidate_queries(entry: &LibraryEntry) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut queries = Vec::new();

    fn push_one(seen: &mut HashSet<String>, queries: &mut Vec<String>, q: &str) {
        let trimmed = q.trim();
        if trimmed.len() < 2 {
            return;
        }
        let key = normalize_title(trimmed);
        if !key.is_empty() && seen.insert(key) {
            queries.push(trimmed.to_string());
        }
    }

    fn push_variants(seen: &mut HashSet<String>, queries: &mut Vec<String>, raw: &str) {
        push_one(seen, queries, raw);
        // Strip subtitles (e.g. "KAIJIN FUGEKI: Kindled Spirits" -> "KAIJIN FUGEKI")
        if let Some(base) = strip_subtitle(raw) {
            push_one(seen, queries, &base);
        }
        // Strip parenthetical / bracket qualifiers
        let core = strip_title_qualifiers(raw);
        if core.len() >= 2 {
            push_one(seen, queries, &core);
        }
        // Punctuation-cleaned query for sites whose search chokes on colons, apostrophes, symbols
        let clean = normalize_title(raw);
        if clean != raw.to_lowercase()
            && clean.len() >= 2
            && !queries
                .iter()
                .any(|existing| normalize_title(existing) == clean)
        {
            queries.push(clean);
        }
    }

    if let Some(en) = &entry.title_english {
        push_variants(&mut seen, &mut queries, en);
    }
    push_variants(&mut seen, &mut queries, &entry.title_romaji);

    // Prefer Latin-script synonyms first (higher hit rate across global sources), then others
    let mut latin_syns = Vec::new();
    let mut other_syns = Vec::new();
    for syn in &entry.synonyms {
        if syn.chars().any(|c| c.is_ascii_alphabetic()) {
            latin_syns.push(syn.as_str());
        } else {
            other_syns.push(syn.as_str());
        }
    }
    for syn in latin_syns.into_iter().take(3) {
        push_variants(&mut seen, &mut queries, syn);
    }
    for syn in other_syns.into_iter().take(1) {
        push_one(&mut seen, &mut queries, syn);
    }
    if let Some(nat) = &entry.title_native {
        push_one(&mut seen, &mut queries, nat);
    }

    queries.truncate(5);
    queries
}

/// Search ALL installed extensions in parallel for a given library entry using its
/// Romaji, English, Native titles, subtitle variants, and synonyms, then fetch & validate chapters.
pub async fn search_sources_for_entry<P: SourceProvider + 'static>(
    provider: &P,
    db: &Database,
    entry: &LibraryEntry,
    custom_query: Option<&str>,
) -> Result<Vec<SourceMatchCandidate>> {
    let sources = provider
        .list_sources()
        .await
        .context("Failed to list installed sources")?;
    if sources.is_empty() {
        return Ok(Vec::new());
    }

    let cleaned_custom = custom_query.map(str::trim).filter(|s| !s.is_empty());
    let is_custom = cleaned_custom.is_some();

    let queries = if let Some(q) = cleaned_custom {
        let mut qs = vec![q.to_string()];
        let clean = normalize_title(q);
        if clean != q.to_lowercase() && clean.len() >= 2 {
            qs.push(clean);
        }
        qs
    } else {
        candidate_queries(entry)
    };

    let mut all_ref_titles = all_reference_titles(entry);
    // Crucial: when the user supplies a custom query (e.g. author name like "makoto mizuta"),
    // score candidates against that custom query too so manual searches are never filtered out!
    if let Some(q) = cleaned_custom {
        all_ref_titles.push(q.to_string());
    }

    let next_unread = (entry.progress + 1) as f64;
    let sem = Arc::new(Semaphore::new(10));

    let tasks = sources.into_iter().map(|source| {
        let queries = queries.clone();
        let ref_titles = all_ref_titles.clone();
        let sem = sem.clone();
        let db = db.clone();
        let known_total = entry.total_chapters;

        async move {
            let _permit = sem.acquire_owned().await.ok()?;
            search_single_source(
                provider,
                &db,
                &source,
                &queries,
                &ref_titles,
                known_total,
                next_unread,
                is_custom,
            )
            .await
        }
    });

    let mut candidates: Vec<SourceMatchCandidate> = join_all(tasks)
        .await
        .into_iter()
        .flatten()
        .flatten()
        .collect();

    // Rank: strong title match + has_next_unread first, then similarity, then latest validated chapter
    candidates.sort_by(|a, b| {
        let a_exact = a.similarity_score >= 0.88;
        let b_exact = b.similarity_score >= 0.88;
        let a_tier = (a_exact && a.has_next_unread, a_exact, a.has_next_unread);
        let b_tier = (b_exact && b.has_next_unread, b_exact, b.has_next_unread);

        b_tier
            .cmp(&a_tier)
            .then_with(|| {
                b.similarity_score
                    .partial_cmp(&a.similarity_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                b.latest_chapter
                    .unwrap_or(-1.0)
                    .partial_cmp(&a.latest_chapter.unwrap_or(-1.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    Ok(candidates)
}

#[allow(clippy::too_many_arguments)]
async fn search_single_source<P: SourceProvider>(
    provider: &P,
    db: &Database,
    source: &SourceInfo,
    queries: &[String],
    ref_titles: &[String],
    known_total: Option<i32>,
    next_unread: f64,
    is_custom_query: bool,
) -> Option<Vec<SourceMatchCandidate>> {
    // Map manga_id -> (RemoteManga, best_query, best_similarity)
    let mut best_map: HashMap<String, (RemoteManga, String, f32)> = HashMap::new();
    let min_threshold = if is_custom_query { 0.15 } else { 0.28 };
    let max_queries = if is_custom_query { 2 } else { 4 };

    for query in queries.iter().take(max_queries) {
        // Short 1-word titles (like "OUT", "Home", "Monster") often bury the exact title past page 1
        // on big aggregators like MangaKatana. Paginate up to 3 pages for short queries if no strong match yet.
        let norm_q = normalize_title(query);
        let is_short_single_word = !norm_q.contains(' ') && norm_q.len() <= 5;
        let max_pages: u32 = if is_short_single_word { 3 } else { 2 };

        let mut source_failed = false;

        for page_num in 1..=max_pages {
            let res = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                provider.search(&source.id, query, page_num),
            )
            .await;

            match res {
                Ok(Ok(page)) => {
                    record_extension_health(db, &source.id, &source.name, None);
                    let total_on_page = page.items.len();

                    // Scan ALL items on the page (up to 50) — never blindly drop results past #6!
                    for (rank_idx, manga) in page.items.into_iter().take(50).enumerate() {
                        let sim = score_candidate(&manga, ref_titles);
                        let accept = sim >= min_threshold
                            || (is_custom_query && page_num == 1 && rank_idx < 3);

                        if accept {
                            // Keep a small floor for top custom-query hits so author/alias queries still surface
                            let effective_sim = if is_custom_query && sim < 0.20 {
                                (0.25 - (rank_idx as f32) * 0.03).max(0.15)
                            } else {
                                sim
                            };
                            match best_map.get(&manga.id) {
                                Some((_, _, prev_sim)) if *prev_sim >= effective_sim => {}
                                _ => {
                                    best_map.insert(
                                        manga.id.clone(),
                                        (manga, query.clone(), effective_sim),
                                    );
                                }
                            }
                        }
                    }

                    let has_strong_hit = best_map.values().any(|(_, _, s)| *s >= 0.88);
                    if has_strong_hit || !page.has_next_page || total_on_page == 0 {
                        break;
                    }
                }
                Ok(Err(e)) => {
                    if page_num == 1 {
                        record_extension_health(db, &source.id, &source.name, Some(&e.to_string()));
                        source_failed = true;
                    }
                    break;
                }
                Err(_) => {
                    if page_num == 1 {
                        record_extension_health(
                            db,
                            &source.id,
                            &source.name,
                            Some("Search timed out"),
                        );
                        source_failed = true;
                    }
                    break;
                }
            }
        }

        if source_failed {
            break;
        }
        // Stop trying alternate queries once we already found a strong match on this source
        if best_map.values().any(|(_, _, sim)| *sim >= 0.88) {
            break;
        }
    }

    let mut best_hits: Vec<(RemoteManga, String, f32)> = best_map.into_values().collect();
    best_hits.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    // Keep up to 4 top hits per source (disambiguates identically-named manga like "OUT (Makoto Mizuta)")
    best_hits.truncate(4);

    // Fetch & validate chapters for this source's top candidates in parallel
    let chapter_tasks =
        best_hits
            .into_iter()
            .map(|(manga, matched_query, similarity_score)| async move {
                let chapters_res = tokio::time::timeout(
                    std::time::Duration::from_secs(16),
                    provider.fetch_chapters(&manga.id, false),
                )
                .await;

                let (latest_chapter, chapter_count) = match chapters_res {
                    Ok(Ok(raw)) => {
                        let normalized = normalize_and_validate_chapters(&raw, known_total);
                        let deduped = deduplicate_chapters(normalized, None);
                        let latest = max_validated_chapter(&deduped);
                        (latest, deduped.len())
                    }
                    _ => (None, 0),
                };

                let has_next_unread = latest_chapter
                    .map(|latest| latest + 0.01 >= next_unread)
                    .unwrap_or(false);

                SourceMatchCandidate {
                    provider_type: source.provider_type.clone(),
                    source_id: source.id.clone(),
                    source_name: source.name.clone(),
                    source_lang: source.lang.clone(),
                    manga_id: manga.id,
                    manga_title: manga.title,
                    manga_url: manga.url,
                    thumbnail_url: manga.thumbnail_url,
                    matched_query,
                    similarity_score,
                    latest_chapter,
                    chapter_count,
                    has_next_unread,
                }
            });

    let out: Vec<SourceMatchCandidate> = join_all(chapter_tasks).await;
    Some(out)
}

/// Direct URL / Paste-to-Bind: given a manga page URL (e.g. https://mangakatana.com/manga/out-makoto-mizuta.21302),
/// match installed extensions by domain, search using URL/slug queries, and score exact URL hits at 100%.
pub async fn resolve_manga_url<P: SourceProvider + 'static>(
    provider: &P,
    db: &Database,
    entry: &LibraryEntry,
    raw_url: &str,
) -> Result<Vec<SourceMatchCandidate>> {
    let trimmed = raw_url.trim();
    let parsed = url::Url::parse(trimmed)
        .with_context(|| "Please paste a full manga URL starting with https:// or http://")?;
    let host = parsed
        .host_str()
        .context("URL is missing a host/domain")?
        .to_lowercase();

    let sources = provider
        .list_sources()
        .await
        .context("Failed to list installed sources")?;
    if sources.is_empty() {
        anyhow::bail!(
            "No extensions are installed yet. Install extensions first in the Extensions tab."
        );
    }

    let domain_key = normalize_host_brand(&host);
    let url_path = parsed.path().trim_matches('/').to_lowercase();
    let (slug_query, id_token) = extract_slug_and_id(&url_path);

    // Match installed sources whose normalized name matches the pasted domain
    let mut matched_sources: Vec<(SourceInfo, f32)> = sources
        .into_iter()
        .map(|s| {
            let s_key = compact_alnum(&s.name);
            let score = if s_key == domain_key {
                1.0
            } else if s_key.contains(&domain_key) || domain_key.contains(&s_key) {
                0.85
            } else {
                bigram_dice(&s_key, &domain_key)
            };
            (s, score)
        })
        .filter(|(_, score)| *score >= 0.45)
        .collect();

    matched_sources.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    matched_sources.truncate(4);

    if matched_sources.is_empty() {
        anyhow::bail!(
            "No installed extension matches \"{host}\". Install the extension for this site in the Extensions tab first."
        );
    }

    // Build focused queries from the URL: clean slug words, shorter head words, and full URL
    let mut queries = Vec::new();
    if slug_query.len() >= 2 {
        queries.push(slug_query.clone());
        let first_two: String = slug_query
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        if first_two.len() >= 2 && first_two != slug_query {
            queries.push(first_two);
        }
        let first_one = slug_query.split_whitespace().next().unwrap_or("");
        if first_one.len() >= 2
            && first_one != slug_query
            && !queries.iter().any(|q| q == first_one)
        {
            queries.push(first_one.to_string());
        }
    }
    queries.push(trimmed.to_string());
    for q in candidate_queries(entry).into_iter().take(2) {
        if !queries
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&q))
        {
            queries.push(q);
        }
    }

    let mut ref_titles = all_reference_titles(entry);
    if !slug_query.is_empty() {
        ref_titles.push(slug_query.clone());
    }

    let next_unread = (entry.progress + 1) as f64;
    let known_total = entry.total_chapters;

    let tasks = matched_sources.into_iter().map(|(source, _)| {
        let queries = queries.clone();
        let ref_titles = ref_titles.clone();
        let url_path = url_path.clone();
        let id_token = id_token.clone();
        let db = db.clone();

        async move {
            let mut best_map: HashMap<String, (RemoteManga, String, f32)> = HashMap::new();

            for query in queries.iter().take(4) {
                let norm_q = normalize_title(query);
                let max_pages: u32 = if !norm_q.contains(' ') && norm_q.len() <= 5 {
                    3
                } else {
                    2
                };

                for page_num in 1..=max_pages {
                    let res = tokio::time::timeout(
                        std::time::Duration::from_secs(20),
                        provider.search(&source.id, query, page_num),
                    )
                    .await;

                    let Ok(Ok(page)) = res else {
                        break;
                    };
                    record_extension_health(&db, &source.id, &source.name, None);
                    let total_on_page = page.items.len();

                    for manga in page.items.into_iter().take(50) {
                        let url_match =
                            url_matches_target(&manga.url, &url_path, id_token.as_deref());
                        let sim = if url_match {
                            1.0
                        } else {
                            score_candidate(&manga, &ref_titles)
                        };

                        if sim >= 0.30 {
                            match best_map.get(&manga.id) {
                                Some((_, _, prev)) if *prev >= sim => {}
                                _ => {
                                    best_map.insert(manga.id.clone(), (manga, query.clone(), sim));
                                }
                            }
                        }
                    }

                    if best_map.values().any(|(_, _, s)| *s >= 0.99)
                        || !page.has_next_page
                        || total_on_page == 0
                    {
                        break;
                    }
                }

                if best_map.values().any(|(_, _, s)| *s >= 0.99) {
                    break;
                }
            }

            let mut hits: Vec<(RemoteManga, String, f32)> = best_map.into_values().collect();
            hits.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
            hits.truncate(4);

            let ch_tasks = hits
                .into_iter()
                .map(|(manga, matched_query, similarity_score)| {
                    let source = source.clone();
                    async move {
                        let chapters_res = tokio::time::timeout(
                            std::time::Duration::from_secs(16),
                            provider.fetch_chapters(&manga.id, false),
                        )
                        .await;

                        let (latest_chapter, chapter_count) = match chapters_res {
                            Ok(Ok(raw)) => {
                                let normalized = normalize_and_validate_chapters(&raw, known_total);
                                let deduped = deduplicate_chapters(normalized, None);
                                let latest = max_validated_chapter(&deduped);
                                (latest, deduped.len())
                            }
                            _ => (None, 0),
                        };

                        let has_next_unread = latest_chapter
                            .map(|latest| latest + 0.01 >= next_unread)
                            .unwrap_or(false);

                        SourceMatchCandidate {
                            provider_type: source.provider_type,
                            source_id: source.id,
                            source_name: source.name,
                            source_lang: source.lang,
                            manga_id: manga.id,
                            manga_title: manga.title,
                            manga_url: manga.url,
                            thumbnail_url: manga.thumbnail_url,
                            matched_query,
                            similarity_score,
                            latest_chapter,
                            chapter_count,
                            has_next_unread,
                        }
                    }
                });

            join_all(ch_tasks).await
        }
    });

    let mut out: Vec<SourceMatchCandidate> = join_all(tasks).await.into_iter().flatten().collect();
    out.sort_by(|a, b| {
        b.similarity_score
            .partial_cmp(&a.similarity_score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.latest_chapter
                    .unwrap_or(-1.0)
                    .partial_cmp(&a.latest_chapter.unwrap_or(-1.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    Ok(out)
}

fn compact_alnum(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn normalize_host_brand(host: &str) -> String {
    let trimmed = host
        .trim_start_matches("www.")
        .trim_start_matches("m.")
        .trim_start_matches("en.");
    let parts: Vec<&str> = trimmed.split('.').collect();
    let core = if parts.len() >= 2 {
        // e.g. "mangakatana.com" -> "mangakatana", "co.uk" -> take part before TLD
        if parts.len() >= 3 && matches!(parts[parts.len() - 2], "co" | "com" | "org" | "net") {
            parts[parts.len() - 3]
        } else {
            parts[parts.len() - 2]
        }
    } else {
        trimmed
    };
    compact_alnum(core)
}

fn extract_slug_and_id(url_path: &str) -> (String, Option<String>) {
    let segments: Vec<&str> = url_path.split('/').filter(|s| !s.is_empty()).collect();
    // Pick the most descriptive path segment (skip generic prefixes like "manga", "series", "title", "comic")
    let raw_seg = segments
        .iter()
        .rev()
        .find(|seg| {
            !matches!(
                **seg,
                "manga" | "series" | "title" | "comic" | "comics" | "read" | "en" | "chapters"
            )
        })
        .copied()
        .unwrap_or("");

    // Split optional trailing ".21302" style ID (e.g. MangaKatana)
    let (slug_part, id_part) = if let Some((head, tail)) = raw_seg.rsplit_once('.') {
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_alphanumeric()) {
            (head, Some(tail.to_string()))
        } else {
            (raw_seg, None)
        }
    } else {
        // Check if previous segment is an ID (e.g. WeebCentral /series/01J76.../out or MangaDex /title/<uuid>/out)
        let prev_id = if segments.len() >= 2 {
            let prev = segments[segments.len() - 2];
            if prev.len() >= 6 && prev.chars().any(|c| c.is_ascii_digit()) {
                Some(prev.to_string())
            } else {
                None
            }
        } else {
            None
        };
        (raw_seg, prev_id)
    };

    let clean_slug = normalize_title(slug_part);
    (clean_slug, id_part)
}

fn url_matches_target(candidate_url: &str, target_path: &str, target_id: Option<&str>) -> bool {
    let cand_lower = candidate_url.trim().to_lowercase();
    let cand_path = if let Ok(u) = url::Url::parse(&cand_lower) {
        u.path().trim_matches('/').to_string()
    } else {
        cand_lower.trim_matches('/').to_string()
    };

    if !target_path.is_empty() && (cand_path == target_path || cand_path.ends_with(target_path)) {
        return true;
    }
    if let Some(id) = target_id {
        if id.len() >= 4
            && (cand_path.ends_with(&format!(".{id}"))
                || cand_path.contains(&format!("/{id}/"))
                || cand_path.ends_with(&format!("/{id}")))
        {
            return true;
        }
    }
    false
}

/// Gather cover thumbnails across AniList + all installed extensions in parallel
/// (fast: searches thumbnails only, does not fetch chapters).
pub async fn fetch_cover_candidates<P: SourceProvider + 'static>(
    provider: &P,
    db: &Database,
    entry: &LibraryEntry,
) -> Result<Vec<CoverCandidate>> {
    use rusqlite::OptionalExtension;
    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();

    // 1. Original AniList cover from DB (even if a custom cover is currently active)
    let default_cover: Option<String> = db
        .with_conn(|conn| {
            let c: Option<String> = conn
                .query_row(
                    "SELECT cover_url FROM library_entries WHERE id = ?1",
                    params![entry.id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            Ok(c)
        })
        .unwrap_or(None);

    if let Some(url) = default_cover.filter(|u| !u.trim().is_empty()) {
        if seen_urls.insert(url.clone()) {
            out.push(CoverCandidate {
                source_name: "AniList (Default)".to_string(),
                manga_title: entry
                    .title_english
                    .clone()
                    .unwrap_or_else(|| entry.title_romaji.clone()),
                cover_url: url,
                is_default_anilist: true,
            });
        }
    }

    // 2. Search installed extensions in parallel for alternate cover art
    let sources = provider.list_sources().await.unwrap_or_default();
    let queries = candidate_queries(entry);
    let ref_titles = all_reference_titles(entry);
    let Some(primary_q) = queries.first().cloned() else {
        return Ok(out);
    };

    let sem = Arc::new(Semaphore::new(10));
    let tasks = sources.into_iter().map(|source| {
        let primary_q = primary_q.clone();
        let ref_titles = ref_titles.clone();
        let sem = sem.clone();
        async move {
            let _permit = sem.acquire_owned().await.ok()?;
            let page = tokio::time::timeout(
                std::time::Duration::from_secs(12),
                provider.search(&source.id, &primary_q, 1),
            )
            .await
            .ok()?
            .ok()?;

            let mut hits: Vec<(RemoteManga, f32)> = page
                .items
                .into_iter()
                .take(25)
                .filter(|m| {
                    m.thumbnail_url
                        .as_deref()
                        .map(|s| !s.is_empty())
                        .unwrap_or(false)
                })
                .map(|m| {
                    let s = score_candidate(&m, &ref_titles);
                    (m, s)
                })
                .filter(|(_, s)| *s >= 0.45)
                .collect();
            hits.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            hits.truncate(2);

            Some(
                hits.into_iter()
                    .filter_map(|(m, _)| {
                        Some(CoverCandidate {
                            source_name: source.name.clone(),
                            manga_title: m.title,
                            cover_url: m.thumbnail_url?,
                            is_default_anilist: false,
                        })
                    })
                    .collect::<Vec<_>>(),
            )
        }
    });

    for cand in join_all(tasks).await.into_iter().flatten().flatten() {
        if seen_urls.insert(cand.cover_url.clone()) {
            out.push(cand);
        }
    }

    Ok(out)
}

/// Global cross-extension search for discovering new manga by title across all installed sources.
pub async fn search_all_extensions<P: SourceProvider + 'static>(
    provider: &P,
    db: &Database,
    query: &str,
) -> Result<Vec<GlobalSearchHit>> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return Ok(Vec::new());
    }
    let sources = provider
        .list_sources()
        .await
        .context("Failed to list installed sources")?;
    if sources.is_empty() {
        return Ok(Vec::new());
    }

    let ref_titles = vec![trimmed.to_string()];
    let sem = Arc::new(Semaphore::new(10));

    let tasks = sources.into_iter().map(|source| {
        let q = trimmed.to_string();
        let ref_titles = ref_titles.clone();
        let sem = sem.clone();
        let db = db.clone();
        async move {
            let _permit = sem.acquire_owned().await.ok()?;
            let res = tokio::time::timeout(
                std::time::Duration::from_secs(14),
                provider.search(&source.id, &q, 1),
            )
            .await;

            match res {
                Ok(Ok(page)) => {
                    record_extension_health(&db, &source.id, &source.name, None);
                    let mut scored: Vec<GlobalSearchHit> = page
                        .items
                        .into_iter()
                        .take(15)
                        .map(|m| {
                            let sim = score_candidate(&m, &ref_titles);
                            GlobalSearchHit {
                                source_id: source.id.clone(),
                                source_name: source.name.clone(),
                                source_lang: source.lang.clone(),
                                provider_type: source.provider_type.clone(),
                                manga: m,
                                similarity_score: sim,
                            }
                        })
                        .collect();
                    scored.sort_by(|a, b| {
                        b.similarity_score
                            .partial_cmp(&a.similarity_score)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                    scored.truncate(4);
                    Some(scored)
                }
                Ok(Err(e)) => {
                    record_extension_health(&db, &source.id, &source.name, Some(&e.to_string()));
                    None
                }
                Err(_) => {
                    record_extension_health(
                        &db,
                        &source.id,
                        &source.name,
                        Some("Search timed out"),
                    );
                    None
                }
            }
        }
    });

    let mut all: Vec<GlobalSearchHit> = join_all(tasks)
        .await
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    all.sort_by(|a, b| {
        b.similarity_score
            .partial_cmp(&a.similarity_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    all.truncate(36);
    Ok(all)
}

/// 1-click Per-Chapter Fallback: search other installed extensions for a specific chapter
/// without changing the manga's primary source binding.
pub async fn find_chapter_fallback<P: SourceProvider + 'static>(
    provider: &P,
    db: &Database,
    entry: &LibraryEntry,
    target_chapter: f64,
) -> Result<Vec<ChapterFallbackHit>> {
    let exclude_source = entry.binding.as_ref().map(|b| b.source_id.as_str());
    let sources: Vec<SourceInfo> = provider
        .list_sources()
        .await?
        .into_iter()
        .filter(|s| exclude_source != Some(s.id.as_str()))
        .collect();

    if sources.is_empty() {
        return Ok(Vec::new());
    }

    let queries = candidate_queries(entry);
    let ref_titles = all_reference_titles(entry);
    let sem = Arc::new(Semaphore::new(8));

    let tasks = sources.into_iter().map(|source| {
        let queries = queries.clone();
        let ref_titles = ref_titles.clone();
        let sem = sem.clone();
        let db = db.clone();
        let known_total = entry.total_chapters;

        async move {
            let _permit = sem.acquire_owned().await.ok()?;
            let mut best: Option<(RemoteManga, f32)> = None;

            for query in queries.iter().take(2) {
                let page = match tokio::time::timeout(
                    std::time::Duration::from_secs(14),
                    provider.search(&source.id, query, 1),
                )
                .await
                {
                    Ok(Ok(p)) => p,
                    _ => continue,
                };
                record_extension_health(&db, &source.id, &source.name, None);

                for manga in page.items.into_iter().take(40) {
                    let s = score_candidate(&manga, &ref_titles);
                    if s >= 0.45 && best.as_ref().map(|b| s > b.1).unwrap_or(true) {
                        best = Some((manga, s));
                    }
                }
                if best.as_ref().map(|b| b.1 >= 0.85).unwrap_or(false) {
                    break;
                }
            }

            let best_manga = best?.0;
            let raw_chapters = tokio::time::timeout(
                std::time::Duration::from_secs(14),
                provider.fetch_chapters(&best_manga.id, false),
            )
            .await
            .ok()?
            .ok()?;

            let normalized = normalize_and_validate_chapters(&raw_chapters, known_total);
            let matched = normalized.into_iter().find(|c| {
                !c.is_outlier
                    && c.chapter_number
                        .map(|n| (n - target_chapter).abs() < 0.05)
                        .unwrap_or(false)
            })?;

            Some(ChapterFallbackHit {
                source_id: source.id,
                source_name: source.name,
                source_lang: source.lang,
                manga_id: best_manga.id,
                manga_title: best_manga.title,
                chapter: matched,
            })
        }
    });

    Ok(join_all(tasks).await.into_iter().flatten().collect())
}

fn all_reference_titles(entry: &LibraryEntry) -> Vec<String> {
    let mut titles = vec![entry.title_romaji.clone()];
    if let Some(en) = &entry.title_english {
        titles.push(en.clone());
    }
    if let Some(nat) = &entry.title_native {
        titles.push(nat.clone());
    }
    titles.extend(entry.synonyms.iter().cloned());
    titles
}

/// Strip parenthetical/bracketed disambiguators like "(Makoto Mizuta)", "[Official]", "(2012)", "【公式】".
pub fn strip_title_qualifiers(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth_paren: usize = 0;
    let mut depth_bracket: usize = 0;
    let mut depth_cjk: usize = 0;

    for ch in s.chars() {
        match ch {
            '(' | '（' => depth_paren += 1,
            ')' | '）' => depth_paren = depth_paren.saturating_sub(1),
            '[' => depth_bracket += 1,
            ']' => depth_bracket = depth_bracket.saturating_sub(1),
            '【' => depth_cjk += 1,
            '】' => depth_cjk = depth_cjk.saturating_sub(1),
            _ if depth_paren == 0 && depth_bracket == 0 && depth_cjk == 0 => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_string()
}

/// Extract main title before subtitle separators (": ", " - ", " — ", " ~ ") when the base is non-trivial.
fn strip_subtitle(s: &str) -> Option<String> {
    for sep in [": ", "： ", "：", " - ", " — ", " – ", " ~ "] {
        if let Some((head, _)) = s.split_once(sep) {
            let trimmed = head.trim();
            if trimmed.len() >= 3 && trimmed.len() < s.trim().len() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

pub fn normalize_title(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c
            } else if c == '\'' || c == '’' {
                // Keep contractions together ("don't" -> "dont", "jojo's" -> "jojos")
                '\0'
            } else {
                ' '
            }
        })
        .filter(|&c| c != '\0')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn score_candidate(manga: &RemoteManga, references: &[String]) -> f32 {
    let title_score = best_title_similarity(&manga.title, references);

    // Also check author + title combined (helps when a user searches "out makoto mizuta"
    // or "makoto mizuta" and the site puts author in the author metadata field or URL slug)
    let mut extra_score = 0.0_f32;
    if let Some(author) = &manga.author {
        if !author.trim().is_empty() {
            let combined = format!("{} {}", manga.title, author);
            extra_score = extra_score.max(best_title_similarity(&combined, references) * 0.96);
            extra_score = extra_score.max(best_title_similarity(author, references) * 0.88);
        }
    }

    // URL slug fallback (e.g. "/manga/out-makoto-mizuta.21302" -> "out makoto mizuta")
    if !manga.url.is_empty() {
        if let Some(slug) = manga
            .url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .map(|seg| seg.split('.').next().unwrap_or(seg))
        {
            let slug_clean = normalize_title(slug);
            if !slug_clean.is_empty() {
                extra_score =
                    extra_score.max(best_title_similarity(&slug_clean, references) * 0.92);
            }
        }
    }

    title_score.max(extra_score)
}

pub fn best_title_similarity(candidate: &str, references: &[String]) -> f32 {
    let cand_full = normalize_title(candidate);
    if cand_full.is_empty() {
        return 0.0;
    }
    let cand_core = normalize_title(&strip_title_qualifiers(candidate));

    references
        .iter()
        .map(|r| {
            let ref_full = normalize_title(r);
            let ref_core = normalize_title(&strip_title_qualifiers(r));

            let mut best = title_similarity(&cand_full, &ref_full);

            // Exact core match: e.g. "OUT (Makoto Mizuta)" -> core "out" == ref "out" -> 0.97!
            if !cand_core.is_empty() && !ref_core.is_empty() {
                if cand_core == ref_core {
                    best = best.max(0.97);
                } else {
                    best = best.max(title_similarity(&cand_core, &ref_core) * 0.97);
                }
            }

            // Subtitle-stripped reference comparison (e.g. "KAIJIN FUGEKI" vs "KAIJIN FUGEKI: Kindled Spirits")
            if let Some(ref_base) = strip_subtitle(r) {
                let ref_base_norm = normalize_title(&ref_base);
                if !ref_base_norm.is_empty() {
                    if cand_core == ref_base_norm || cand_full == ref_base_norm {
                        best = best.max(0.95);
                    } else {
                        best = best.max(title_similarity(&cand_core, &ref_base_norm) * 0.94);
                    }
                }
            }

            best
        })
        .fold(0.0_f32, f32::max)
}

fn title_similarity(a: &str, b: &str) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }

    let a_tokens: Vec<&str> = a.split_whitespace().collect();
    let b_tokens: Vec<&str> = b.split_whitespace().collect();
    let a_set: HashSet<&str> = a_tokens.iter().copied().collect();
    let b_set: HashSet<&str> = b_tokens.iter().copied().collect();

    let intersection = a_set.intersection(&b_set).count() as f32;
    let token_dice = (2.0 * intersection) / ((a_set.len() + b_set.len()) as f32);

    // Whole-word prefix / boundary bonus (prevents "out" accidentally matching "without" / "bout")
    let word_boundary_contains = (a_set.len() <= b_set.len() && a_set.is_subset(&b_set))
        || (b_set.len() <= a_set.len() && b_set.is_subset(&a_set));

    let prefix_bonus = if a.starts_with(&format!("{b} ")) || b.starts_with(&format!("{a} ")) {
        0.16
    } else if word_boundary_contains {
        0.10
    } else {
        0.0
    };

    // Character bigram Dice catches romanization variations ("Ousama" vs "Osama", "Shounen" vs "Shonen")
    // Only apply bigram similarity for non-tiny strings so 3-letter words don't false-match unrelated words
    let char_dice = if a.chars().count() >= 5 && b.chars().count() >= 5 {
        bigram_dice(a, b) * 0.88
    } else {
        0.0
    };

    (token_dice + prefix_bonus).max(char_dice).min(0.96)
}

fn bigram_dice(a: &str, b: &str) -> f32 {
    let a_chars: Vec<char> = a.chars().filter(|c| !c.is_whitespace()).collect();
    let b_chars: Vec<char> = b.chars().filter(|c| !c.is_whitespace()).collect();
    if a_chars.len() < 2 || b_chars.len() < 2 {
        return 0.0;
    }
    let a_grams: HashSet<(char, char)> = a_chars.windows(2).map(|w| (w[0], w[1])).collect();
    let b_grams: HashSet<(char, char)> = b_chars.windows(2).map(|w| (w[0], w[1])).collect();
    let inter = a_grams.intersection(&b_grams).count() as f32;
    (2.0 * inter) / ((a_grams.len() + b_grams.len()) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{PagedMangaList, RemoteChapter};
    use async_trait::async_trait;

    #[test]
    fn qualifier_stripping_ranks_out_makoto_mizuta_above_noise() {
        let refs = vec!["Out".to_string(), "OUT".to_string()];
        let target = best_title_similarity("OUT (Makoto Mizuta)", &refs);
        let burn_out = best_title_similarity("Burn Out", &refs);
        let one_outs = best_title_similarity("One Outs", &refs);
        let outbreak = best_title_similarity("Outbreak Company", &refs);

        assert!(
            target >= 0.95,
            "Expected >= 0.95 for OUT (Makoto Mizuta), got {target}"
        );
        assert!(
            target > burn_out,
            "Expected OUT (Makoto Mizuta) ({target}) > Burn Out ({burn_out})"
        );
        assert!(
            one_outs < 0.2,
            "Expected One Outs to score low, got {one_outs}"
        );
        assert!(
            outbreak < 0.2,
            "Expected Outbreak Company to score low, got {outbreak}"
        );
    }

    #[test]
    fn generates_subtitle_stripped_and_clean_queries() {
        let entry = LibraryEntry {
            suwayomi: None,
            id: 1,
            anilist_id: Some(100),
            local_only: false,
            title_romaji: "KAIJIN FUGEKI: Kindled Spirits".to_string(),
            title_english: Some("KAIJIN FUGEKI: Kindled Spirits".to_string()),
            title_native: Some("灰仭巫覡".to_string()),
            synonyms: vec![],
            cover_url: None,
            has_custom_cover: false,
            status: "CURRENT".to_string(),
            progress: 0,
            total_chapters: None,
            score: None,
            country_of_origin: Some("JP".to_string()),
            is_adult: false,
            private_mode: false,
            pinned: false,
            custom_lists: vec![],
            reader_mode_override: None,
            upscale_mode: "off".to_string(),
            scanlator_preference: None,
            anilist_updated_at: None,
            local_updated_at: String::new(),
            binding: None,
        };
        let qs = candidate_queries(&entry);
        assert!(
            qs.iter().any(|q| q == "KAIJIN FUGEKI"),
            "Missing subtitle-stripped query in {qs:?}"
        );
    }

    struct MockPaginatedProvider;

    #[async_trait]
    impl SourceProvider for MockPaginatedProvider {
        fn provider_type(&self) -> &'static str {
            "suwayomi"
        }
        async fn list_sources(&self) -> Result<Vec<SourceInfo>> {
            Ok(vec![SourceInfo {
                id: "mk".into(),
                provider_type: "suwayomi".into(),
                name: "MangaKatana".into(),
                lang: "en".into(),
                icon_url: None,
                supports_latest: true,
                is_nsfw: false,
            }])
        }
        async fn search(&self, _source_id: &str, query: &str, page: u32) -> Result<PagedMangaList> {
            if query.to_lowercase().contains("makoto") {
                return Ok(PagedMangaList {
                    items: vec![RemoteManga {
                        id: "21302".into(),
                        source_id: "mk".into(),
                        title: "OUT (Makoto Mizuta)".into(),
                        url: "https://mangakatana.com/manga/out-makoto-mizuta.21302".into(),
                        thumbnail_url: None,
                        author: Some("Makoto Mizuta".into()),
                        description: None,
                    }],
                    has_next_page: false,
                });
            }
            if page == 1 {
                // 10 noisy items on page 1, none exact
                let items = (1..=10)
                    .map(|i| RemoteManga {
                        id: format!("noise-{i}"),
                        source_id: "mk".into(),
                        title: format!("Burn Out Vol {i}"),
                        url: format!("https://mangakatana.com/manga/burn-out-{i}"),
                        thumbnail_url: None,
                        author: None,
                        description: None,
                    })
                    .collect();
                Ok(PagedMangaList {
                    items,
                    has_next_page: true,
                })
            } else {
                // Target buried at position #9 on page 2
                let mut items: Vec<RemoteManga> = (1..=8)
                    .map(|i| RemoteManga {
                        id: format!("p2-noise-{i}"),
                        source_id: "mk".into(),
                        title: format!("Drop Out {i}"),
                        url: format!("https://mangakatana.com/manga/drop-out-{i}"),
                        thumbnail_url: None,
                        author: None,
                        description: None,
                    })
                    .collect();
                items.push(RemoteManga {
                    id: "21302".into(),
                    source_id: "mk".into(),
                    title: "OUT (Makoto Mizuta)".into(),
                    url: "https://mangakatana.com/manga/out-makoto-mizuta.21302".into(),
                    thumbnail_url: None,
                    author: Some("Makoto Mizuta".into()),
                    description: None,
                });
                Ok(PagedMangaList {
                    items,
                    has_next_page: false,
                })
            }
        }
        async fn popular(&self, _s: &str, _p: u32) -> Result<PagedMangaList> {
            Ok(PagedMangaList {
                items: vec![],
                has_next_page: false,
            })
        }
        async fn latest(&self, _s: &str, _p: u32) -> Result<PagedMangaList> {
            Ok(PagedMangaList {
                items: vec![],
                has_next_page: false,
            })
        }
        async fn fetch_chapters(&self, manga_id: &str, _f: bool) -> Result<Vec<RemoteChapter>> {
            if manga_id == "21302" {
                Ok(vec![RemoteChapter {
                    id: "c1".into(),
                    manga_id: "21302".into(),
                    name: "Chapter 245".into(),
                    chapter_number: Some(245.0),
                    scanlator: None,
                    upload_date: None,
                    url: String::new(),
                    page_count: Some(20),
                    is_downloaded: false,
                    is_read: false,
                    last_page_read: 0,
                }])
            } else {
                Ok(vec![])
            }
        }
    }

    #[tokio::test]
    async fn finds_short_title_buried_on_page_2_and_ranks_first() {
        let tmp =
            std::env::temp_dir().join(format!("koosuto_matcher_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();
        let entry = LibraryEntry {
            suwayomi: None,
            id: 1,
            anilist_id: Some(70507),
            local_only: false,
            title_romaji: "OUT".to_string(),
            title_english: Some("Out".to_string()),
            title_native: Some("OUT".to_string()),
            synonyms: vec![],
            cover_url: None,
            has_custom_cover: false,
            status: "CURRENT".to_string(),
            progress: 0,
            total_chapters: None,
            score: None,
            country_of_origin: Some("JP".to_string()),
            is_adult: false,
            private_mode: false,
            pinned: false,
            custom_lists: vec![],
            reader_mode_override: None,
            upscale_mode: "off".to_string(),
            scanlator_preference: None,
            anilist_updated_at: None,
            local_updated_at: String::new(),
            binding: None,
        };

        let hits = search_sources_for_entry(&MockPaginatedProvider, &db, &entry, None)
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].manga_id, "21302");
        assert_eq!(hits[0].manga_title, "OUT (Makoto Mizuta)");
        assert_eq!(hits[0].latest_chapter, Some(245.0));

        // Also verify custom author query works
        let custom_hits =
            search_sources_for_entry(&MockPaginatedProvider, &db, &entry, Some("makoto mizuta"))
                .await
                .unwrap();
        assert_eq!(custom_hits[0].manga_id, "21302");

        // Also verify Direct URL / Paste-to-Bind resolves exact MangaKatana URL with 100% match
        let url_hits = resolve_manga_url(
            &MockPaginatedProvider,
            &db,
            &entry,
            "https://mangakatana.com/manga/out-makoto-mizuta.21302",
        )
        .await
        .unwrap();
        assert!(!url_hits.is_empty());
        assert_eq!(url_hits[0].manga_id, "21302");
        assert!(url_hits[0].similarity_score >= 0.99);

        let _ = std::fs::remove_file(&tmp);
    }
}
