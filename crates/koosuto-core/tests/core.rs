use anyhow::Result;
use koosuto_core::{events::CoreEvent, trackers::SourceBindingInfo, KoosutoCore};

#[tokio::test]
async fn injected_roots_keep_portable_state_separate_and_checkpoint_on_exit() -> Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let primary = KoosutoCore::open_at(a.path().into(), true)?;
    let other = KoosutoCore::open_at(b.path().into(), false)?;
    assert_eq!(primary.db.stats()?.schema_version, 11);
    assert!(!other.paths.portable);
    #[cfg(not(feature = "desktop-sidecar"))]
    assert!(!other.paths.engine_dir.exists());
    primary.add_local_library_entry("Fixture".into(), None, false)?;
    assert!(other.get_library_entries()?.is_empty());
    primary.shutdown().await?;
    assert_eq!(a.path().join("app.db-wal").metadata()?.len(), 0);
    drop(primary);
    let reopened = KoosutoCore::open_at(a.path().into(), true)?;
    assert_eq!(
        reopened.get_library_entries()?[0].entry.title_romaji,
        "Fixture"
    );
    reopened.shutdown().await?;
    other.shutdown().await
}

#[tokio::test]
async fn incognito_changes_notify_subscribers_without_starting_services() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let core = KoosutoCore::open_at(dir.path().into(), true)?;
    let mut events = core.subscribe();
    let mut settings = core.db.get_settings()?;
    settings.incognito_mode = true;
    core.update_settings(settings).await?;
    assert!(matches!(events.try_recv()?, CoreEvent::SettingsChanged));
    assert!(events.is_empty());
    let id = core.add_local_library_entry("Fixture".into(), None, false)?;
    core.record_chapter_read_progress(
        id,
        "local".into(),
        "chapter".into(),
        None,
        "Chapter".into(),
        None,
        4,
        10,
        false,
        None,
    )
    .await?;
    core.record_reading_heartbeat(10, 4)?;
    let count:i64=core.db.with_conn(|c|Ok(c.query_row("SELECT (SELECT count(*) FROM chapter_history) + (SELECT count(*) FROM reading_sessions)",[],|r| r.get(0))?))?;
    assert_eq!(count, 0);
    core.shutdown().await
}

#[tokio::test]
async fn completed_chapter_does_not_resume_on_a_stale_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let core = KoosutoCore::open_at(dir.path().into(), true)?;
    let id = core.add_local_library_entry("Fixture".into(), None, false)?;
    core.bind_manga_source(
        id,
        SourceBindingInfo {
            provider_type: "local".into(),
            source_id: "local".into(),
            source_name: "Local".into(),
            manga_id: "folder".into(),
            manga_url: "folder".into(),
            manga_title: "Fixture".into(),
            bound_at: String::new(),
        },
    )?;
    for (page, completed, resume) in [(2, false, 2), (4, true, 0), (1, false, 0)] {
        core.record_chapter_read_progress(
            id,
            "local".into(),
            "chapter".into(),
            Some(1.),
            "One".into(),
            None,
            page,
            5,
            completed,
            None,
        )
        .await?;
        assert_eq!(
            core.get_chapter_resume_page(id, "chapter".into())?,
            Some(resume)
        );
    }
    core.shutdown().await
}

#[tokio::test]
async fn detail_mutations_emit_library_updated_and_persist_cleanly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let core = KoosutoCore::open_at(dir.path().into(), true)?;
    let mut events = core.subscribe();

    let id = core.add_local_library_entry("Detail Fixture".into(), None, false)?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.set_entry_pinned(id, true)?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.set_entry_private_mode(id, true)?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.set_entry_reader_mode(id, Some("spread-rtl".into()))?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    let up = core.set_entry_upscale_mode(id, "crisp".into())?;
    assert_eq!(up, "crisp");
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.set_entry_custom_cover(id, Some("https://example.org/custom.jpg".into()))?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.update_entry_custom_lists(id, vec!["Favorites".into(), "Weekend".into()])
        .await?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.bind_manga_source(
        id,
        SourceBindingInfo {
            provider_type: "suwayomi".into(),
            source_id: "src-1".into(),
            source_name: "DemoSource".into(),
            manga_id: "99".into(),
            manga_url: "https://example.org/manga/99".into(),
            manga_title: "Detail Fixture".into(),
            bound_at: String::new(),
        },
    )?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    core.set_scanlator_preference(id, Some("ScanGroup".into()))?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));

    let row = core
        .get_library_entries()?
        .into_iter()
        .find(|r| r.entry.id == id)
        .expect("entry present");
    assert!(row.entry.pinned);
    assert!(row.entry.private_mode);
    assert!(row.entry.has_custom_cover);
    assert_eq!(
        row.entry.reader_mode_override.as_deref(),
        Some("spread-rtl")
    );
    assert_eq!(row.entry.upscale_mode, "crisp");
    assert_eq!(row.entry.scanlator_preference.as_deref(), Some("ScanGroup"));
    assert_eq!(row.entry.custom_lists, vec!["Favorites", "Weekend"]);
    assert_eq!(
        row.entry.binding.as_ref().map(|b| b.source_name.as_str()),
        Some("DemoSource")
    );

    core.unbind_manga_source(id)?;
    assert!(matches!(events.try_recv()?, CoreEvent::LibraryUpdated));
    assert!(core.get_library_entries()?[0].entry.binding.is_none());

    core.shutdown().await
}

#[tokio::test]
async fn reader_bookmarks_clips_and_heartbeat_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let core = KoosutoCore::open_at(dir.path().into(), true)?;
    let id = core.add_local_library_entry("Reader Test".into(), None, false)?;

    let bm = core.upsert_page_bookmark(
        Some(id),
        "Reader Test".into(),
        None,
        "local".into(),
        "koosuto-local".into(),
        "Local".into(),
        "/tmp/manga".into(),
        "ch-1".into(),
        "Chapter 1".into(),
        Some(1.0),
        7,
        24,
        "Great spread".into(),
    )?;
    assert_eq!(bm.page_index, 7);
    assert_eq!(bm.note, "Great spread");
    assert_eq!(core.list_page_bookmarks(Some(id))?.len(), 1);

    // Updating same page bookmark replaces note cleanly via UPSERT.
    let updated = core.upsert_page_bookmark(
        Some(id),
        "Reader Test".into(),
        None,
        "local".into(),
        "koosuto-local".into(),
        "Local".into(),
        "/tmp/manga".into(),
        "ch-1".into(),
        "Chapter 1".into(),
        Some(1.0),
        7,
        24,
        "Updated note".into(),
    )?;
    assert_eq!(updated.note, "Updated note");
    assert_eq!(core.list_page_bookmarks(Some(id))?.len(), 1);

    core.delete_page_bookmark(updated.id)?;
    assert!(core.list_page_bookmarks(Some(id))?.is_empty());

    // Reader clip export saves cleanly under ./clips/.
    let clip = core.save_reader_clip(
        "Reader Test".into(),
        "ch1".into(),
        8,
        vec![0x89, b'P', b'N', b'G', 0, 1, 2, 3],
        Some("png".into()),
    )?;
    assert!(std::path::Path::new(&clip.path).is_file());
    assert_eq!(clip.size_bytes, 8);

    // Reading heartbeat records active seconds and pages turned.
    core.record_reading_heartbeat(45, 12)?;
    let (secs, pages): (i64, i64) = core.db.with_conn(|c| {
        Ok(c.query_row(
            "SELECT active_seconds, pages_turned FROM reading_sessions LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })?;
    assert_eq!((secs, pages), (45, 12));

    core.shutdown().await
}

#[tokio::test]
async fn milestone5_backups_snapshots_and_syncthing_round_trip() -> Result<()> {
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    let src_dir = tempfile::tempdir()?;
    let src = KoosutoCore::open_at(src_dir.path().into(), true)?;

    // 1. Seed a real entry + preferences + bookmark + snapshot.
    let id = src.add_local_library_entry("Portable Roundtrip".into(), None, false)?;
    src.set_entry_reader_mode(id, Some("spread-rtl".into()))?;
    src.set_entry_upscale_mode(id, "crisp".into())?;
    src.upsert_page_bookmark(
        Some(id),
        "Portable Roundtrip".into(),
        None,
        "local".into(),
        "koosuto-local".into(),
        "Local".into(),
        "/tmp/p".into(),
        "ch-9".into(),
        "Chapter 9".into(),
        Some(9.0),
        3,
        18,
        "Cliffhanger".into(),
    )?;

    let snap = src.create_db_snapshot_now()?;
    assert!(std::path::Path::new(&snap.path).is_file());
    assert!(snap.size_bytes > 0);
    assert_eq!(src.list_db_snapshots()?.len(), 1);
    let snap_db = koosuto_core::db::Database::open(std::path::Path::new(&snap.path))?;
    let snap_bm_count: i64 = snap_db
        .with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM page_bookmarks", [], |r| r.get(0))?))?;
    assert_eq!(snap_bm_count, 1);

    // 2. Portable JSON export -> import into a fresh isolated DB.
    let exported_json = src.export_portable_backup()?;
    let dst_dir = tempfile::tempdir()?;
    let dst = KoosutoCore::open_at(dst_dir.path().into(), true)?;
    let json_report = dst.import_portable_backup(exported_json)?;
    assert_eq!(json_report.total_found, 1);
    assert_eq!(json_report.imported, 1);
    let imported_rows = dst.get_library_entries()?;
    assert_eq!(imported_rows.len(), 1);
    assert_eq!(
        imported_rows[0].entry.reader_mode_override.as_deref(),
        Some("spread-rtl")
    );
    assert_eq!(imported_rows[0].entry.upscale_mode, "crisp");

    // 3. Import a minimal valid gzipped Tachiyomi/Mihon .tachibk backup.
    // Protobuf Backup { 1: BackupManga { 3: title ("Tachibk Title") } }
    let title_bytes = b"Tachibk Title";
    let mut manga_msg = Vec::new();
    manga_msg.push((3 << 3) | 2); // field 3, length-delimited
    manga_msg.push(title_bytes.len() as u8);
    manga_msg.extend_from_slice(title_bytes);
    let mut backup_msg = Vec::new();
    backup_msg.push((1 << 3) | 2); // field 1, length-delimited
    backup_msg.push(manga_msg.len() as u8);
    backup_msg.extend_from_slice(&manga_msg);
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&backup_msg)?;
    let gz_bytes = gz.finish()?;

    let tachi_report = dst.import_tachibk_backup(gz_bytes)?;
    assert_eq!(tachi_report.total_found, 1);
    assert_eq!(tachi_report.imported, 1);
    assert_eq!(dst.get_library_entries()?.len(), 2);

    // 4. Syncthing .stignore generation & clean WAL checkpoint on exit.
    let st = dst.generate_syncthing_stignore()?;
    assert!(st.stignore_exists);
    assert!(std::path::Path::new(&st.stignore_path).is_file());

    src.shutdown().await?;
    dst.shutdown().await?;
    assert_eq!(dst_dir.path().join("app.db-wal").metadata()?.len(), 0);
    Ok(())
}
