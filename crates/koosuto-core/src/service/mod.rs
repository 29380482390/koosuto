pub mod activity;
mod backups;
mod downloads;
mod engine;
mod extensions;
mod library;
pub mod reader;
mod trackers;

use crate::{
    cache::CacheManager,
    db::Database,
    engine::EngineManager,
    events::{CoreEvent, EventBus},
    flaresolverr::{FlareSolverrClient, FlareSolverrConfig},
    media::MediaService,
    paths::AppPaths,
    providers::{
        composite::CompositeProvider, local_cbz::LocalCbzProvider, suwayomi::SuwayomiProvider,
    },
    trackers::anilist::AniListClient,
};
#[cfg(feature = "desktop-sidecar")]
use crate::{flaresolverr::sidecar::FlareSolverrManager, upscaler::UpscalerManager};
use anyhow::Result;
use std::{path::PathBuf, sync::Mutex};
use tokio::sync::{broadcast, oneshot};

pub struct KoosutoCore {
    pub paths: AppPaths,
    pub db: Database,
    pub engine: EngineManager,
    pub media: MediaService,
    pub flaresolverr: FlareSolverrClient,
    #[cfg(feature = "desktop-sidecar")]
    pub upscaler: UpscalerManager,
    #[cfg(feature = "desktop-sidecar")]
    flare_manager: FlareSolverrManager,
    suwayomi: SuwayomiProvider,
    local_cbz: LocalCbzProvider,
    composite: CompositeProvider,
    cache: CacheManager,
    anilist: AniListClient,
    oauth_cancel: Mutex<Option<oneshot::Sender<()>>>,
    events: EventBus,
}

impl KoosutoCore {
    pub fn open_at(root: PathBuf, portable: bool) -> Result<Self> {
        Self::open(AppPaths::from_root(root, portable)?)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub fn open_portable() -> Result<Self> {
        Self::open(AppPaths::resolve_portable()?)
    }

    fn open(paths: AppPaths) -> Result<Self> {
        let db = Database::open(&paths.db_file)?;
        let settings = db.get_settings()?;
        let engine = EngineManager::new(paths.clone(), &settings);
        let suwayomi = SuwayomiProvider::new(engine.clone());
        let local_cbz = LocalCbzProvider::new(paths.local_library_dir.clone());
        let flaresolverr = FlareSolverrClient::new(FlareSolverrConfig::from_settings(&settings));
        let cache = CacheManager::new(
            paths.cache_dir.clone(),
            paths.downloads_dir.clone(),
            db.clone(),
            flaresolverr.clone(),
            Some(engine.clone()),
        );
        Ok(Self {
            #[cfg(feature = "desktop-sidecar")]
            flare_manager: FlareSolverrManager::new(paths.clone(), flaresolverr.clone()),
            #[cfg(feature = "desktop-sidecar")]
            upscaler: UpscalerManager::new(
                paths.upscaler_dir(),
                paths.cache_dir.clone(),
                db.clone(),
            ),
            composite: CompositeProvider::new(suwayomi.clone(), local_cbz.clone()),
            media: MediaService::new(cache.clone()),
            events: broadcast::channel(128).0,
            anilist: AniListClient::new(),
            oauth_cancel: Mutex::default(),
            paths,
            db,
            engine,
            suwayomi,
            local_cbz,
            cache,
            flaresolverr,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }

    pub fn local_library_changed(&self) {
        let _ = self.events.send(CoreEvent::LocalLibraryChanged);
    }

    pub async fn shutdown(&self) -> Result<()> {
        self.anilist_cancel_oauth();
        #[cfg(feature = "desktop-sidecar")]
        {
            let _ = self.engine.stop(None).await;
            self.flare_manager.stop().await;
        }
        self.db.checkpoint()
    }
}
