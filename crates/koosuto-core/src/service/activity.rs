use super::KoosutoCore;
use crate::trackers::{anilist::AniListMangaStats, suwayomi};
use anyhow::Result;
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyActivityPoint {
    pub date: String,
    pub label: String,
    pub chapters: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapDay {
    pub date: String,
    pub chapters: i64,
    pub active_minutes: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalReadingStats {
    pub chapters_logged: i64,
    pub chapters_completed: i64,
    pub chapters_last_7_days: i64,
    pub bookmarks_count: i64,
    pub current_streak_days: i64,
    pub longest_streak_days: i64,
    pub total_reading_seconds: i64,
    pub reading_seconds_last_7_days: i64,
    pub avg_pages_per_minute: f64,
    pub daily_activity: Vec<DailyActivityPoint>,
    pub heatmap_365: Vec<HeatmapDay>,
}

fn compute_reading_streaks_and_sparkline(
    read_timestamps: &[String],
) -> (i64, i64, Vec<DailyActivityPoint>) {
    use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
    use std::collections::{BTreeSet, HashMap};

    let mut counts_by_day: HashMap<NaiveDate, i64> = HashMap::new();
    let mut active_days: BTreeSet<NaiveDate> = BTreeSet::new();

    for ts in read_timestamps {
        let parsed_day = DateTime::parse_from_rfc3339(ts)
            .map(|dt| dt.with_timezone(&Local).date_naive())
            .or_else(|_| {
                ts.get(0..10)
                    .ok_or(())
                    .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| ()))
            });
        if let Ok(day) = parsed_day {
            *counts_by_day.entry(day).or_insert(0) += 1;
            active_days.insert(day);
        }
    }

    let today = Utc::now().with_timezone(&Local).date_naive();

    // Current streak: consecutive days ending today or yesterday
    let mut current_streak = 0_i64;
    let mut cursor = if active_days.contains(&today) {
        today
    } else if active_days.contains(&(today - Duration::days(1))) {
        today - Duration::days(1)
    } else {
        today + Duration::days(1) // sentinel -> 0
    };
    while active_days.contains(&cursor) {
        current_streak += 1;
        cursor -= Duration::days(1);
    }

    // Longest streak across recorded history
    let mut longest_streak = 0_i64;
    let mut run = 0_i64;
    let mut prev: Option<NaiveDate> = None;
    for day in &active_days {
        if let Some(p) = prev {
            if *day == p + Duration::days(1) {
                run += 1;
            } else {
                run = 1;
            }
        } else {
            run = 1;
        }
        longest_streak = longest_streak.max(run);
        prev = Some(*day);
    }

    // 14-day sparkline
    let mut daily_activity = Vec::with_capacity(14);
    for offset in (0..14).rev() {
        let day = today - Duration::days(offset);
        daily_activity.push(DailyActivityPoint {
            date: day.format("%Y-%m-%d").to_string(),
            label: day.format("%a").to_string(),
            chapters: *counts_by_day.get(&day).unwrap_or(&0),
        });
    }

    (current_streak, longest_streak, daily_activity)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsDashboardPayload {
    pub anilist: Option<AniListMangaStats>,
    pub local: LocalReadingStats,
}

impl KoosutoCore {
    pub async fn get_anilist_manga_stats(
        &self,
        force_refresh: Option<bool>,
    ) -> Result<StatsDashboardPayload> {
        use rusqlite::OptionalExtension;

        let local = self.db.with_conn(|conn| {
            let chapters_logged: i64 = conn
                .query_row("SELECT COUNT(*) FROM chapter_history", [], |r| r.get(0))
                .unwrap_or(0);
            let chapters_completed: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM chapter_history WHERE completed = 1",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let week_ago = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
            let chapters_last_7_days: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM chapter_history WHERE read_at >= ?1",
                    rusqlite::params![week_ago],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let bookmarks_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM page_bookmarks", [], |r| r.get(0))
                .unwrap_or(0);
            let mut stmt = conn.prepare("SELECT read_at FROM chapter_history")?;
            let timestamps: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .filter_map(Result::ok)
                .collect();
            let (current_streak_days, longest_streak_days, daily_activity) =
                compute_reading_streaks_and_sparkline(&timestamps);

            // Active reading time & 365-day heatmap
            let total_reading_seconds: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(active_seconds), 0) FROM reading_sessions",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let total_pages_turned: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(pages_turned), 0) FROM reading_sessions",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let week_date = (chrono::Local::now().date_naive() - chrono::Duration::days(6))
                .format("%Y-%m-%d")
                .to_string();
            let reading_seconds_last_7_days: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(active_seconds), 0) FROM reading_sessions WHERE date >= ?1",
                    rusqlite::params![week_date],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let avg_pages_per_minute = if total_reading_seconds >= 60 {
                ((total_pages_turned as f64) / (total_reading_seconds as f64 / 60.0) * 10.0)
                    .round()
                    / 10.0
            } else {
                0.0
            };

            // Build 365-day heatmap combining chapter_history + reading_sessions
            let mut ch_by_date = std::collections::HashMap::<String, i64>::new();
            for ts in &timestamps {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts) {
                    let key = dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string();
                    *ch_by_date.entry(key).or_insert(0) += 1;
                } else if ts.len() >= 10 {
                    *ch_by_date.entry(ts[0..10].to_string()).or_insert(0) += 1;
                }
            }
            let mut mins_by_date = std::collections::HashMap::<String, i64>::new();
            if let Ok(mut s2) = conn.prepare("SELECT date, active_seconds FROM reading_sessions") {
                if let Ok(rows) = s2.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                }) {
                    for row in rows.flatten() {
                        mins_by_date.insert(row.0, (row.1 + 30) / 60);
                    }
                }
            }
            let today = chrono::Local::now().date_naive();
            let mut heatmap_365 = Vec::with_capacity(365);
            for offset in (0..365).rev() {
                let d = today - chrono::Duration::days(offset);
                let key = d.format("%Y-%m-%d").to_string();
                heatmap_365.push(HeatmapDay {
                    chapters: *ch_by_date.get(&key).unwrap_or(&0),
                    active_minutes: *mins_by_date.get(&key).unwrap_or(&0),
                    date: key,
                });
            }

            Ok(LocalReadingStats {
                chapters_logged,
                chapters_completed,
                chapters_last_7_days,
                bookmarks_count,
                current_streak_days,
                longest_streak_days,
                total_reading_seconds,
                reading_seconds_last_7_days,
                avg_pages_per_minute,
                daily_activity,
                heatmap_365,
            })
        })?;

        let direct_creds: Option<(String, String)> = self
            .db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT access_token, COALESCE(username, '') FROM anilist_account WHERE id = 1",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(Into::into)
            })
            .unwrap_or(None)
            .filter(|(t, _)| !t.trim().is_empty());

        let suwayomi_linked = if direct_creds.is_none() {
            suwayomi::linked_anilist_account(&self.db)
                .ok()
                .flatten()
                .filter(|a| a.viewer_id > 0)
        } else {
            None
        };

        let active_username: Option<&str> = direct_creds
            .as_ref()
            .map(|(_, u)| u.as_str())
            .or_else(|| suwayomi_linked.as_ref().map(|a| a.username.as_str()));

        let cached: Option<AniListMangaStats> = self
            .db
            .with_conn(|conn| {
                let raw: Option<String> = conn
                    .query_row(
                        "SELECT payload_json FROM anilist_stats_cache WHERE id = 1",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok(raw.and_then(|s| serde_json::from_str::<AniListMangaStats>(&s).ok()))
            })
            .unwrap_or(None)
            .filter(|c| match active_username {
                Some(u) if !u.is_empty() => c.username.eq_ignore_ascii_case(u),
                _ => false,
            });

        let want_refresh = force_refresh.unwrap_or(false) || cached.is_none();
        if !want_refresh {
            return Ok(StatsDashboardPayload {
                anilist: cached,
                local,
            });
        }

        let fetched = if let Some((token, _)) = direct_creds {
            Some(self.anilist.fetch_manga_statistics(&token).await)
        } else if let Some(linked) = suwayomi_linked {
            Some(
                self.anilist
                    .fetch_manga_statistics_by_user_id(linked.viewer_id)
                    .await,
            )
        } else {
            None
        };

        let Some(res) = fetched else {
            return Ok(StatsDashboardPayload {
                anilist: None,
                local,
            });
        };

        match res {
            Ok(fresh) => {
                if let Ok(json) = serde_json::to_string(&fresh) {
                    let now = chrono::Utc::now().to_rfc3339();
                    let _ = self.db.with_conn(|conn| {
                        conn.execute(
                            r#"
                        INSERT INTO anilist_stats_cache (id, payload_json, updated_at)
                        VALUES (1, ?1, ?2)
                        ON CONFLICT(id) DO UPDATE SET
                            payload_json = excluded.payload_json,
                            updated_at = excluded.updated_at
                        "#,
                            rusqlite::params![json, now],
                        )?;
                        Ok(())
                    });
                }
                Ok(StatsDashboardPayload {
                    anilist: Some(fresh),
                    local,
                })
            }
            Err(_) => Ok(StatsDashboardPayload {
                anilist: cached,
                local,
            }),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_reading_streaks_and_14_day_sparkline() {
        let today = chrono::Local::now().date_naive();
        let day = |offset: i64| -> String {
            (today - chrono::Duration::days(offset))
                .and_hms_opt(12, 0, 0)
                .unwrap()
                .and_local_timezone(chrono::Local)
                .single()
                .unwrap()
                .to_rfc3339()
        };

        // Current 3-day streak (today, yesterday, 2 days ago) + older 4-day streak (6..=9 days ago)
        let stamps = vec![
            day(0),
            day(0),
            day(1),
            day(2),
            day(6),
            day(7),
            day(8),
            day(9),
        ];

        let (current, longest, spark) = compute_reading_streaks_and_sparkline(&stamps);
        assert_eq!(current, 3);
        assert_eq!(longest, 4);
        assert_eq!(spark.len(), 14);
        assert_eq!(spark.last().unwrap().chapters, 2);
        assert_eq!(spark[12].chapters, 1);
        assert_eq!(spark[11].chapters, 1);
        assert_eq!(spark[10].chapters, 0);
    }
}
