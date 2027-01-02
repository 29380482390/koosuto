use crate::{engine::EngineStatus, trackers::TrackerAccount};
use tokio::sync::broadcast;

pub type EventBus = broadcast::Sender<CoreEvent>;

#[derive(Debug, Clone)]
pub enum CoreEvent {
    EngineStatus(EngineStatus),
    #[cfg(feature = "desktop-sidecar")]
    EngineBootstrap(crate::engine::bootstrap::BootstrapProgress),
    #[cfg(feature = "desktop-sidecar")]
    FlareSolverrStatus(crate::flaresolverr::sidecar::FlareSolverrRuntimeStatus),
    #[cfg(feature = "desktop-sidecar")]
    UpscalerInstall(crate::upscaler::UpscalerProgressEvent),
    AniListAuthenticated(TrackerAccount),
    SettingsChanged,
    LocalLibraryChanged,
    LibraryUpdated,
    DownloadQueueUpdated(crate::providers::suwayomi::DownloadQueueStatus),
}
