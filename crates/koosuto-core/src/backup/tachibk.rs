use crate::db::Database;
use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::io::Read;

const ANILIST_TRACKER_SYNC_ID: i64 = 2;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupImportReport {
    pub total_found: usize,
    pub imported: usize,
    pub updated: usize,
    pub anilist_linked: usize,
}

#[derive(Debug, Default)]
struct ParsedBackupManga {
    title: String,
    thumbnail_url: Option<String>,
    max_read_chapter: f32,
    anilist_id: Option<i64>,
    anilist_progress: i32,
    anilist_status: Option<String>,
}

/// Decodes a Mihon / Tachiyomi `.tachibk` or `.proto.gz` Protobuf backup (gzipped or raw)
/// and imports library entries, read progress, and AniList tracking IDs into Koosuto's SQLite DB.
pub fn import_tachibk_bytes(db: &Database, raw_bytes: &[u8]) -> Result<BackupImportReport> {
    let proto_bytes = maybe_gunzip(raw_bytes)?;
    let mangas = decode_backup_message(&proto_bytes)?;

    let total_found = mangas.len();
    let mut imported = 0usize;
    let mut updated = 0usize;
    let mut anilist_linked = 0usize;
    let now = chrono::Utc::now().to_rfc3339();

    db.with_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        for m in &mangas {
            if m.title.trim().is_empty() {
                continue;
            }
            let progress = m.anilist_progress.max(m.max_read_chapter.floor() as i32);
            let status = m.anilist_status.clone().unwrap_or_else(|| {
                if progress > 0 {
                    "CURRENT".to_string()
                } else {
                    "PLANNING".to_string()
                }
            });

            if let Some(al_id) = m.anilist_id {
                anilist_linked += 1;
                let existing: Option<(i64, i32)> = tx
                    .query_row(
                        "SELECT id, progress FROM library_entries WHERE anilist_id = ?1",
                        params![al_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;

                if let Some((id, cur_prog)) = existing {
                    let merged = cur_prog.max(progress);
                    tx.execute(
                        "UPDATE library_entries SET progress = ?1, local_updated_at = ?2 WHERE id = ?3",
                        params![merged, now, id],
                    )?;
                    updated += 1;
                } else {
                    tx.execute(
                        r#"
                        INSERT INTO library_entries (
                            anilist_id, local_only, title_romaji, cover_url, status, progress,
                            is_adult, private_mode, local_updated_at
                        ) VALUES (?1, 0, ?2, ?3, ?4, ?5, 0, 0, ?6)
                        "#,
                        params![al_id, m.title, m.thumbnail_url, status, progress, now],
                    )?;
                    imported += 1;
                }
            } else {
                // Untracked Mihon entry -> import as Local / Untracked unless matching title exists
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM library_entries WHERE LOWER(title_romaji) = LOWER(?1)",
                        params![m.title],
                        |r| r.get(0),
                    )
                    .optional()?;

                if let Some(id) = existing {
                    tx.execute(
                        "UPDATE library_entries SET progress = MAX(progress, ?1), local_updated_at = ?2 WHERE id = ?3",
                        params![progress, now, id],
                    )?;
                    updated += 1;
                } else {
                    tx.execute(
                        r#"
                        INSERT INTO library_entries (
                            anilist_id, local_only, title_romaji, cover_url, status, progress,
                            is_adult, private_mode, local_updated_at
                        ) VALUES (NULL, 1, ?1, ?2, ?3, ?4, 0, 1, ?5)
                        "#,
                        params![m.title, m.thumbnail_url, status, progress, now],
                    )?;
                    imported += 1;
                }
            }
        }
        tx.commit()?;
        Ok(())
    })?;

    Ok(BackupImportReport {
        total_found,
        imported,
        updated,
        anilist_linked,
    })
}

fn maybe_gunzip(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut decoder = GzDecoder::new(bytes);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .context("Failed to decompress gzipped .tachibk backup")?;
        Ok(out)
    } else {
        Ok(bytes.to_vec())
    }
}

// ============================================================================
// Lightweight zero-codegen Protobuf wire decoder for Mihon/Tachiyomi Backup
// ============================================================================

fn decode_backup_message(data: &[u8]) -> Result<Vec<ParsedBackupManga>> {
    let mut cursor = 0usize;
    let mut mangas = Vec::new();

    while cursor < data.len() {
        let (field_num, wire_type) = read_tag(data, &mut cursor)?;
        match (field_num, wire_type) {
            (1, 2) => {
                let slice = read_len_delimited(data, &mut cursor)?;
                mangas.push(decode_backup_manga(slice)?);
            }
            _ => skip_field(data, &mut cursor, wire_type)?,
        }
    }

    Ok(mangas)
}

fn decode_backup_manga(data: &[u8]) -> Result<ParsedBackupManga> {
    let mut cursor = 0usize;
    let mut out = ParsedBackupManga::default();

    while cursor < data.len() {
        let (field_num, wire_type) = read_tag(data, &mut cursor)?;
        match (field_num, wire_type) {
            (3, 2) => {
                // title
                let s = read_len_delimited(data, &mut cursor)?;
                out.title = String::from_utf8_lossy(s).to_string();
            }
            (10, 2) => {
                // thumbnailUrl
                let s = read_len_delimited(data, &mut cursor)?;
                let url = String::from_utf8_lossy(s).trim().to_string();
                if !url.is_empty() {
                    out.thumbnail_url = Some(url);
                }
            }
            (16, 2) => {
                // chapters (BackupChapter)
                let slice = read_len_delimited(data, &mut cursor)?;
                let (read, ch_num) = decode_backup_chapter(slice)?;
                if read && ch_num > out.max_read_chapter {
                    out.max_read_chapter = ch_num;
                }
            }
            (18, 2) => {
                // tracking (BackupTracking)
                let slice = read_len_delimited(data, &mut cursor)?;
                if let Some((al_id, prog, status)) = decode_backup_tracking(slice)? {
                    out.anilist_id = Some(al_id);
                    out.anilist_progress = prog;
                    out.anilist_status = status;
                }
            }
            _ => skip_field(data, &mut cursor, wire_type)?,
        }
    }

    Ok(out)
}

fn decode_backup_chapter(data: &[u8]) -> Result<(bool, f32)> {
    let mut cursor = 0usize;
    let mut read = false;
    let mut chapter_number = 0.0_f32;

    while cursor < data.len() {
        let (field_num, wire_type) = read_tag(data, &mut cursor)?;
        match (field_num, wire_type) {
            (4, 0) => read = read_varint(data, &mut cursor)? != 0,
            (9, 5) => chapter_number = read_f32(data, &mut cursor)?,
            _ => skip_field(data, &mut cursor, wire_type)?,
        }
    }

    Ok((read, chapter_number))
}

fn decode_backup_tracking(data: &[u8]) -> Result<Option<(i64, i32, Option<String>)>> {
    let mut cursor = 0usize;
    let mut sync_id: i64 = 0;
    let mut media_id: i64 = 0;
    let mut last_chapter_read: f32 = 0.0;
    let mut status_code: i64 = 0;

    while cursor < data.len() {
        let (field_num, wire_type) = read_tag(data, &mut cursor)?;
        match (field_num, wire_type) {
            (1, 0) => sync_id = read_varint(data, &mut cursor)? as i64,
            (3, 0) => {
                // legacy mediaIdInt
                let v = read_varint(data, &mut cursor)? as i64;
                if media_id == 0 {
                    media_id = v;
                }
            }
            (100, 0) => {
                // modern 64-bit mediaId
                media_id = read_varint(data, &mut cursor)? as i64;
            }
            (5, 5) => last_chapter_read = read_f32(data, &mut cursor)?,
            (8, 0) => status_code = read_varint(data, &mut cursor)? as i64,
            _ => skip_field(data, &mut cursor, wire_type)?,
        }
    }

    if sync_id == ANILIST_TRACKER_SYNC_ID && media_id > 0 {
        let mapped_status = match status_code {
            1 => Some("CURRENT".to_string()),
            2 => Some("COMPLETED".to_string()),
            3 => Some("PAUSED".to_string()),
            4 => Some("DROPPED".to_string()),
            5 => Some("PLANNING".to_string()),
            6 => Some("REPEATING".to_string()),
            _ => None,
        };
        Ok(Some((
            media_id,
            last_chapter_read.floor() as i32,
            mapped_status,
        )))
    } else {
        Ok(None)
    }
}

fn read_tag(data: &[u8], cursor: &mut usize) -> Result<(u32, u8)> {
    let v = read_varint(data, cursor)?;
    Ok(((v >> 3) as u32, (v & 0x7) as u8))
}

fn read_varint(data: &[u8], cursor: &mut usize) -> Result<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    while *cursor < data.len() {
        let byte = data[*cursor];
        *cursor += 1;
        result |= ((byte & 0x7f) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            bail!("Malformed protobuf varint");
        }
    }
    bail!("Unexpected EOF while reading protobuf varint")
}

fn read_len_delimited<'a>(data: &'a [u8], cursor: &mut usize) -> Result<&'a [u8]> {
    let len = read_varint(data, cursor)? as usize;
    if *cursor + len > data.len() {
        bail!("Unexpected EOF in protobuf length-delimited field");
    }
    let slice = &data[*cursor..*cursor + len];
    *cursor += len;
    Ok(slice)
}

fn read_f32(data: &[u8], cursor: &mut usize) -> Result<f32> {
    if *cursor + 4 > data.len() {
        bail!("Unexpected EOF reading protobuf float");
    }
    let arr: [u8; 4] = data[*cursor..*cursor + 4].try_into()?;
    *cursor += 4;
    Ok(f32::from_le_bytes(arr))
}

fn skip_field(data: &[u8], cursor: &mut usize, wire_type: u8) -> Result<()> {
    match wire_type {
        0 => {
            read_varint(data, cursor)?;
        }
        1 => {
            if *cursor + 8 > data.len() {
                bail!("Unexpected EOF skipping 64-bit field");
            }
            *cursor += 8;
        }
        2 => {
            read_len_delimited(data, cursor)?;
        }
        5 => {
            if *cursor + 4 > data.len() {
                bail!("Unexpected EOF skipping 32-bit field");
            }
            *cursor += 4;
        }
        _ => bail!("Unsupported protobuf wire type {wire_type}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trackers::sync_queue;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn encode_len_field(field_num: u32, payload: &[u8], out: &mut Vec<u8>) {
        encode_varint(((field_num as u64) << 3) | 2, out);
        encode_varint(payload.len() as u64, out);
        out.extend_from_slice(payload);
    }

    #[test]
    fn imports_gzipped_tachibk_with_anilist_tracking() {
        // Build BackupTracking: syncId=2 (AniList), mediaId=105778 (Chainsaw Man), lastChapterRead=42.0, status=1 (CURRENT)
        let mut tracking = Vec::new();
        encode_varint(1 << 3, &mut tracking);
        encode_varint(2, &mut tracking);
        encode_varint(100 << 3, &mut tracking);
        encode_varint(105778, &mut tracking);
        encode_varint((5 << 3) | 5, &mut tracking);
        tracking.extend_from_slice(&42.0_f32.to_le_bytes());
        encode_varint(8 << 3, &mut tracking);
        encode_varint(1, &mut tracking);

        // Build BackupManga: title="Chainsaw Man", tracking=[...]
        let mut manga = Vec::new();
        encode_len_field(3, b"Chainsaw Man", &mut manga);
        encode_len_field(18, &tracking, &mut manga);

        // Build Backup: backupManga=[manga]
        let mut backup = Vec::new();
        encode_len_field(1, &manga, &mut backup);

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&backup).unwrap();
        let compressed = gz.finish().unwrap();

        let dir = std::env::temp_dir().join(format!("koosuto_tachibk_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = Database::open(&dir.join("app.db")).unwrap();

        let report = import_tachibk_bytes(&db, &compressed).unwrap();
        assert_eq!(report.total_found, 1);
        assert_eq!(report.imported, 1);
        assert_eq!(report.anilist_linked, 1);

        let entries = sync_queue::list_library_entries(&db).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].anilist_id, Some(105778));
        assert_eq!(entries[0].progress, 42);
        assert_eq!(entries[0].status, "CURRENT");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
