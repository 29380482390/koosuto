use super::KoosutoCore;
use crate::{
    backup::{
        portable_json,
        tachibk::{self, BackupImportReport},
    },
    db::{list_db_snapshots_in_dir, DbSnapshotInfo},
    events::CoreEvent,
};
use anyhow::Result;

impl KoosutoCore {
    pub fn import_tachibk_backup(&self, bytes: Vec<u8>) -> Result<BackupImportReport> {
        let report = tachibk::import_tachibk_bytes(&self.db, &bytes)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(report)
    }

    pub fn export_portable_backup(&self) -> Result<String> {
        portable_json::export_portable_json(&self.db)
    }

    pub fn import_portable_backup(&self, json_text: String) -> Result<BackupImportReport> {
        let report = portable_json::import_portable_json(&self.db, &json_text)?;
        let _ = self.events.send(CoreEvent::LibraryUpdated);
        Ok(report)
    }

    pub fn list_db_snapshots(&self) -> Result<Vec<DbSnapshotInfo>> {
        let backups_dir = self.paths.root.join("backups");
        Ok(list_db_snapshots_in_dir(&backups_dir))
    }

    pub fn create_db_snapshot_now(&self) -> Result<DbSnapshotInfo> {
        let backups_dir = self.paths.root.join("backups");
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
        self.db
            .create_snapshot(&backups_dir, &format!("koosuto-{stamp}.db"), 5)
    }

    pub fn get_sync_helper_status(&self) -> Result<crate::sync_helper::SyncHelperStatus> {
        Ok(crate::sync_helper::get_status(&self.paths.root))
    }

    pub fn generate_syncthing_stignore(&self) -> Result<crate::sync_helper::SyncHelperStatus> {
        crate::sync_helper::generate_stignore(&self.paths.root)
    }

    pub fn merge_sync_conflict_db(
        &self,
        conflict_path: String,
    ) -> Result<crate::sync_helper::ConflictMergeReport> {
        crate::sync_helper::merge_conflict_db(
            &self.db,
            &self.paths.root,
            std::path::Path::new(&conflict_path),
        )
    }
}
