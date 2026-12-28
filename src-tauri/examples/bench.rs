use koosuto_lib::db::{AppSettings, Database};
use koosuto_lib::matching::dedupe::deduplicate_chapters;
use koosuto_lib::matching::normalize::normalize_and_validate_chapters;
use koosuto_lib::providers::RemoteChapter;
use koosuto_lib::theme::resolve_theme_from_settings;
use koosuto_lib::trackers::sync_queue;
use std::fs;
use std::time::Instant;

fn read_rss_kb() -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|n| n.parse::<u64>().ok())
        })
        .unwrap_or(0)
}

#[tokio::main]
async fn main() {
    println!("=== Koosuto Release Backend & Memory Leak Benchmark ===");
    let rss_start = read_rss_kb();
    println!("Initial RSS: {:.2} MB", rss_start as f64 / 1024.0);

    // 1. Chapter Normalization + Outlier Filter + Deduplication (20 x 500 = 10,000 chapters)
    let raw_500: Vec<RemoteChapter> = (1..=500)
        .map(|i| RemoteChapter {
            id: format!("ch-{i}"),
            manga_id: "1".into(),
            name: if i == 499 {
                "Vol. 99 Ch. 2024 Special Notice".into()
            } else {
                format!("Vol. {} Ch. {} - Episode Title", (i / 10) + 1, i)
            },
            chapter_number: Some(if i == 499 { 2024.0 } else { i as f64 }),
            scanlator: Some(if i % 2 == 0 { "FlameScans".into() } else { "Asura".into() }),
            upload_date: Some(1_700_000_000_000 + i as i64 * 1000),
            url: format!("/ch/{i}"),
            page_count: Some(22),
            is_downloaded: false,
            is_read: false,
            last_page_read: 0,
        })
        .collect();

    let t0 = Instant::now();
    for _ in 0..20 {
        let norm = normalize_and_validate_chapters(&raw_500, None);
        let deduped = deduplicate_chapters(norm, Some("FlameScans"));
        assert!(deduped.len() >= 498);
    }
    let ch_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let rss_after_ch = read_rss_kb();
    println!(
        "[1] Chapter Normalize+Dedupe (10,000 ch across 20 runs): {:.2} ms total ({:.3} ms per 500-ch manga) | RSS: {:.2} MB",
        ch_ms,
        ch_ms / 20.0,
        rss_after_ch as f64 / 1024.0
    );

    // 2. SQLite 1,000-entry Library + Repeated Settings & Queries + WAL Checkpoint
    let tmp_dir = std::env::temp_dir().join(format!("koosuto_bench_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);
    let db = Database::open(&tmp_dir.join("app.db")).expect("open bench db");

    let t1 = Instant::now();
    for i in 0..1000 {
        sync_queue::create_local_entry(&db, &format!("Benchmark Manga Series #{i}"), None, false)
            .expect("insert");
    }
    let insert_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let t2 = Instant::now();
    for _ in 0..50 {
        let list = sync_queue::list_library_entries(&db).expect("list");
        assert_eq!(list.len(), 1000);
    }
    let query_ms = t2.elapsed().as_secs_f64() * 1000.0;

    let t3 = Instant::now();
    let mut cfg = AppSettings::default();
    for i in 0..200 {
        cfg.window_opacity = 0.6 + ((i % 40) as f32) * 0.01;
        db.save_settings(&cfg).expect("save settings");
        let _ = db.get_settings().expect("load settings");
    }
    let settings_ms = t3.elapsed().as_secs_f64() * 1000.0;

    let t4 = Instant::now();
    db.checkpoint().expect("checkpoint");
    let ckpt_ms = t4.elapsed().as_secs_f64() * 1000.0;
    let rss_after_db = read_rss_kb();

    println!(
        "[2] SQLite 1,000 inserts: {:.2} ms | 50x full 1,000-row joins: {:.2} ms ({:.2} ms/query) | 200x settings r/w: {:.2} ms | WAL checkpoint: {:.2} ms | RSS: {:.2} MB",
        insert_ms,
        query_ms,
        query_ms / 50.0,
        settings_ms,
        ckpt_ms,
        rss_after_db as f64 / 1024.0
    );

    // 3. Repeated Linux GTK + Matugen Theme Resolution (100 cycles -> leak & latency check)
    let rss_before_theme = read_rss_kb();
    let t5 = Instant::now();
    let mut sys_cfg = AppSettings::default();
    sys_cfg.theme_override = "system".to_string();
    for _ in 0..50 {
        let tok = resolve_theme_from_settings(&sys_cfg).await;
        assert!(!tok.window_bg.is_empty());
    }
    sys_cfg.theme_override = "matugen".to_string();
    for _ in 0..50 {
        let tok = resolve_theme_from_settings(&sys_cfg).await;
        assert!(!tok.window_bg.is_empty());
    }
    let theme_ms = t5.elapsed().as_secs_f64() * 1000.0;
    let rss_after_theme = read_rss_kb();
    println!(
        "[3] Theme Resolver (50x GTK + 50x Matugen): {:.2} ms total ({:.2} ms/call) | RSS delta: {:+} KB (now {:.2} MB)",
        theme_ms,
        theme_ms / 100.0,
        rss_after_theme as i64 - rss_before_theme as i64,
        rss_after_theme as f64 / 1024.0
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}
