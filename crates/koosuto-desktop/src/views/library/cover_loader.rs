use super::state::LayoutMode;
use gpui::{
    AnyImageCache, App, AppContext, Entity, ImageCache, ImageCacheError, ImageCacheItem,
    ImageCacheProvider, RenderImage, Resource, RetainAllImageCache, Window,
};
use koosuto_core::{media::MediaSource, reading::LibraryRow, KoosutoCore};
use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::Arc,
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, Semaphore},
};

pub const DEFAULT_MAX_CACHED_COVERS: usize = 128;
const MAX_CONCURRENT_COVER_FETCHES: usize = 6;

fn resource_key(resource: &Resource) -> u64 {
    let mut hasher = DefaultHasher::new();
    resource.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone)]
pub enum CoverImageCache {
    Lru(Entity<LruImageCache>),
    RetainAll(Entity<RetainAllImageCache>),
}

impl CoverImageCache {
    pub fn new(retain_all: bool, max_entries: usize, cx: &mut App) -> Self {
        if retain_all {
            Self::RetainAll(RetainAllImageCache::new(cx))
        } else {
            Self::Lru(LruImageCache::new(max_entries, cx))
        }
    }

    pub fn mode_name(&self) -> &'static str {
        match self {
            Self::Lru(_) => "lru",
            Self::RetainAll(_) => "retain-all",
        }
    }
}

impl ImageCacheProvider for CoverImageCache {
    fn provide(&mut self, window: &mut Window, cx: &mut App) -> AnyImageCache {
        match self {
            Self::Lru(e) => e.provide(window, cx),
            Self::RetainAll(e) => e.provide(window, cx),
        }
    }
}

struct LruSlot {
    item: ImageCacheItem,
    last_used: u64,
}

/// Bounded LRU GPU image cache. Evicts least-recently-used textures via `cx.drop_image`
/// so VRAM stays flat even when scrolling through large libraries.
pub struct LruImageCache {
    max_entries: usize,
    tick: u64,
    slots: HashMap<u64, LruSlot>,
}

impl LruImageCache {
    pub fn new(max_entries: usize, cx: &mut App) -> Entity<Self> {
        let cap = max_entries.max(16);
        let entity = cx.new(|_| Self {
            max_entries: cap,
            tick: 0,
            slots: HashMap::with_capacity(cap + 8),
        });
        cx.observe_release(&entity, |cache, cx| {
            for (_, slot) in cache.slots.drain() {
                if let Some(Ok(image)) = slot.item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        entity
    }

    fn evict_if_needed(&mut self, keep_key: u64, window: &mut Window, cx: &mut App) {
        while self.slots.len() > self.max_entries {
            let victim = self
                .slots
                .iter()
                .filter(|(&k, _)| k != keep_key)
                .min_by_key(|(_, slot)| slot.last_used)
                .map(|(&k, _)| k);
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(slot) = self.slots.remove(&victim_key) {
                if let Some(Ok(image)) = slot.item.get() {
                    cx.drop_image(image, Some(window));
                }
            }
        }
    }
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let key = resource_key(resource);
        self.tick = self.tick.wrapping_add(1);
        let stamp = self.tick;
        let result = {
            let slot = self.slots.entry(key).or_insert_with(|| LruSlot {
                item: ImageCacheItem::new(resource, cx),
                last_used: stamp,
            });
            slot.last_used = stamp;
            slot.item.use_image(window)
        };
        if self.slots.len() > self.max_entries {
            self.evict_if_needed(key, window, cx);
        }
        result
    }
}

/// Rewrites AniList cover CDN paths to `/cover/medium/` for dense layouts to keep
/// decode time and VRAM minimal, preserving `/cover/large/` only for `Large` showcase.
pub fn normalize_cover_url(url: &str, layout: LayoutMode) -> String {
    if layout != LayoutMode::Large && url.contains("anilistcdn/media/manga/cover/") {
        url.replace("/cover/extraLarge/", "/cover/medium/")
            .replace("/cover/large/", "/cover/medium/")
    } else {
        url.to_owned()
    }
}

pub struct CoverUpdate {
    pub entry_id: i64,
    pub path: Option<PathBuf>,
}

/// Coordinates bounded background cover resolution through `KoosutoCore::media`.
pub struct CoverLoader {
    resolved: HashMap<i64, PathBuf>,
    url_by_entry: HashMap<i64, String>,
    in_flight: HashSet<i64>,
    failed: HashSet<i64>,
    sem: Arc<Semaphore>,
    tx: mpsc::UnboundedSender<CoverUpdate>,
    offline: bool,
    last_width: u32,
}

impl CoverLoader {
    pub fn new(offline: bool) -> (Self, mpsc::UnboundedReceiver<CoverUpdate>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Self {
                resolved: HashMap::new(),
                url_by_entry: HashMap::new(),
                in_flight: HashSet::new(),
                failed: HashSet::new(),
                sem: Arc::new(Semaphore::new(MAX_CONCURRENT_COVER_FETCHES)),
                tx,
                offline,
                last_width: 360,
            },
            rx,
        )
    }

    pub fn path_for(&self, entry_id: i64) -> Option<&PathBuf> {
        self.resolved.get(&entry_id)
    }

    pub fn apply_update(&mut self, update: CoverUpdate) -> bool {
        self.in_flight.remove(&update.entry_id);
        match update.path {
            Some(path) => {
                self.failed.remove(&update.entry_id);
                let changed = self.resolved.get(&update.entry_id) != Some(&path);
                self.resolved.insert(update.entry_id, path);
                changed
            }
            None => {
                self.failed.insert(update.entry_id);
                false
            }
        }
    }

    pub fn clear_failures(&mut self) {
        self.failed.clear();
    }

    /// Synchronously resolves local-file covers and spawns bounded async MediaService tasks
    /// for remote covers. Returns true if any local cover resolved immediately.
    pub fn ensure_loaded(
        &mut self,
        rows: &[LibraryRow],
        indices: &[usize],
        layout: LayoutMode,
        core: &Arc<KoosutoCore>,
        rt: &Handle,
    ) -> bool {
        let target_width = layout.thumb_width();
        if target_width > self.last_width {
            // Upgrading from compact/list to large showcase: allow higher-res refetch.
            self.resolved.clear();
            self.failed.clear();
            self.last_width = target_width;
        }
        let mut immediate = false;
        let mut queued = Vec::new();

        for &idx in indices {
            let Some(row) = rows.get(idx) else {
                continue;
            };
            let entry_id = row.entry.id;
            let Some(raw_url) = row.entry.cover_url.as_deref() else {
                self.resolved.remove(&entry_id);
                self.url_by_entry.remove(&entry_id);
                continue;
            };
            let url = normalize_cover_url(raw_url, layout);
            if self.url_by_entry.get(&entry_id).map(String::as_str) != Some(url.as_str()) {
                self.url_by_entry.insert(entry_id, url.clone());
                self.resolved.remove(&entry_id);
                self.failed.remove(&entry_id);
                self.in_flight.remove(&entry_id);
            }
            if self.resolved.contains_key(&entry_id)
                || self.in_flight.contains(&entry_id)
                || self.failed.contains(&entry_id)
            {
                continue;
            }
            let Ok(source) = MediaSource::cover(entry_id, url, target_width) else {
                self.failed.insert(entry_id);
                continue;
            };
            if let MediaSource::LocalFile { path } = source {
                self.resolved.insert(entry_id, path);
                immediate = true;
                continue;
            }
            self.in_flight.insert(entry_id);
            queued.push((entry_id, source));
        }

        if queued.is_empty() {
            return immediate;
        }

        let core = core.clone();
        let sem = self.sem.clone();
        let tx = self.tx.clone();
        let offline = self.offline;
        let rt_handle = rt.clone();
        rt.spawn(async move {
            // Pass 1: resolve every already-cached disk thumbnail first (instant, zero network).
            let mut missing = Vec::new();
            for (entry_id, source) in queued {
                if let Some(hit) = core.media.cached_path(&source).await {
                    let _ = tx.send(CoverUpdate {
                        entry_id,
                        path: Some(hit),
                    });
                } else if offline {
                    let _ = tx.send(CoverUpdate {
                        entry_id,
                        path: None,
                    });
                } else {
                    missing.push((entry_id, source));
                }
            }
            // Pass 2: bounded remote fetch + downscale for cache misses.
            for (entry_id, source) in missing {
                let Ok(permit) = sem.clone().acquire_owned().await else {
                    break;
                };
                let core = core.clone();
                let tx = tx.clone();
                rt_handle.spawn(async move {
                    let _permit = permit;
                    let path = core.media.resolve_path(&source).await.ok();
                    let _ = tx.send(CoverUpdate { entry_id, path });
                });
            }
        });

        immediate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_anilist_cover_size_by_layout() {
        let large = "https://s4.anilist.co/file/anilistcdn/media/manga/cover/large/bx1-abc.jpg";
        let medium = "https://s4.anilist.co/file/anilistcdn/media/manga/cover/medium/bx1-abc.jpg";
        assert_eq!(normalize_cover_url(large, LayoutMode::Comfortable), medium);
        assert_eq!(normalize_cover_url(large, LayoutMode::Poster), medium);
        assert_eq!(normalize_cover_url(large, LayoutMode::Large), large);
    }

    #[test]
    fn lru_eviction_order_picks_oldest_stamp() {
        let mut stamps: HashMap<u64, u64> = HashMap::new();
        stamps.insert(10, 1);
        stamps.insert(20, 5);
        stamps.insert(30, 3);
        let victim = stamps
            .iter()
            .filter(|(&k, _)| k != 20)
            .min_by_key(|(_, &ts)| ts)
            .map(|(&k, _)| k);
        assert_eq!(victim, Some(10));
    }
}
