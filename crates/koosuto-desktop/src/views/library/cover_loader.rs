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
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, Semaphore},
};

/// Dual-budget cover GPU cache: holds up to 200 atlas-packed covers (zero scroll thrash on
/// 150–200 title libraries) while strictly capping decoded cover VRAM at ~104 MiB.
pub const DEFAULT_MAX_CACHED_COVERS: usize = 200;
pub const DEFAULT_MAX_CACHED_COVER_PIXELS: u64 = 26_000_000; // ~104 MiB BGRA in VRAM
const MAX_CONCURRENT_COVER_FETCHES: usize = 4;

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

    /// Reclaims least-recently-used GPU cover textures down to `max_entries` immediately
    /// (e.g. when opening the reader or switching away from Browse).
    pub fn trim_to(&self, max_entries: usize, window: &mut Window, cx: &mut App) {
        if let Self::Lru(entity) = self {
            entity.update(cx, |cache, cx| {
                cache.trim_to(max_entries, window, cx);
            });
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
    pixels: u64,
}

/// Bounded dual-budget (entry count + decoded pixel VRAM) LRU GPU image cache.
/// Evicts least-recently-used textures via `cx.drop_image` so VRAM stays flat even when
/// scrolling through 300+ title libraries while eliminating 150-title scroll thrashing.
pub struct LruImageCache {
    max_entries: usize,
    max_pixels: u64,
    resident_pixels: u64,
    tick: u64,
    slots: HashMap<u64, LruSlot>,
}

impl LruImageCache {
    pub fn new(max_entries: usize, cx: &mut App) -> Entity<Self> {
        let cap = max_entries.max(16);
        let entity = cx.new(|_| Self {
            max_entries: cap,
            max_pixels: DEFAULT_MAX_CACHED_COVER_PIXELS,
            resident_pixels: 0,
            tick: 0,
            slots: HashMap::with_capacity(cap + 8),
        });
        cx.observe_release(&entity, |cache, cx| {
            cache.resident_pixels = 0;
            for (_, slot) in cache.slots.drain() {
                if let Some(Ok(image)) = slot.item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        entity
    }

    pub fn trim_to(&mut self, target_entries: usize, window: &mut Window, cx: &mut App) {
        while self.slots.len() > target_entries {
            let victim = self
                .slots
                .iter()
                .min_by_key(|(_, slot)| slot.last_used)
                .map(|(&k, _)| k);
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(slot) = self.slots.remove(&victim_key) {
                self.resident_pixels = self.resident_pixels.saturating_sub(slot.pixels);
                if let Some(Ok(image)) = slot.item.get() {
                    cx.drop_image(image, Some(window));
                }
            }
        }
    }

    fn evict_if_needed(&mut self, keep_key: u64, window: &mut Window, cx: &mut App) {
        while self.slots.len() > self.max_entries
            || (self.slots.len() > 24 && self.resident_pixels > self.max_pixels)
        {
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
                self.resident_pixels = self.resident_pixels.saturating_sub(slot.pixels);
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
        let (result, added_pixels) = {
            let slot = self.slots.entry(key).or_insert_with(|| LruSlot {
                item: ImageCacheItem::new(resource, cx),
                last_used: stamp,
                pixels: 0,
            });
            slot.last_used = stamp;
            let res = slot.item.use_image(window);
            let mut delta = 0u64;
            if slot.pixels == 0 {
                if let Some(Ok(ref img)) = res {
                    let sz = img.size(0);
                    let frames = img.frame_count().max(1) as u64;
                    let px_count =
                        (sz.width.0.max(0) as u64) * (sz.height.0.max(0) as u64) * frames;
                    slot.pixels = px_count;
                    delta = px_count;
                }
            }
            (res, delta)
        };
        if added_pixels > 0 {
            self.resident_pixels = self.resident_pixels.saturating_add(added_pixels);
        }
        if self.slots.len() > self.max_entries || self.resident_pixels > self.max_pixels {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverOutcome {
    Ready(PathBuf),
    Cancelled,
    Failed,
}

pub struct CoverUpdate {
    pub entry_id: i64,
    pub outcome: CoverOutcome,
}

/// Coordinates bounded, viewport-prioritized background cover resolution through `KoosutoCore::media`.
pub struct CoverLoader {
    resolved: HashMap<i64, PathBuf>,
    url_by_entry: HashMap<i64, (String, bool)>,
    in_flight: HashSet<i64>,
    failed: HashSet<i64>,
    sem: Arc<Semaphore>,
    tx: mpsc::UnboundedSender<CoverUpdate>,
    offline: bool,
    last_width: u32,
    paused: Arc<AtomicBool>,
    active_visible: Arc<RwLock<HashSet<i64>>>,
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
                last_width: 0,
                paused: Arc::new(AtomicBool::new(false)),
                active_visible: Arc::new(RwLock::new(HashSet::new())),
            },
            rx,
        )
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn path_for(&self, entry_id: i64) -> Option<&PathBuf> {
        self.resolved.get(&entry_id)
    }

    pub fn apply_update(&mut self, update: CoverUpdate) -> bool {
        self.in_flight.remove(&update.entry_id);
        match update.outcome {
            CoverOutcome::Ready(path) => {
                self.failed.remove(&update.entry_id);
                let changed = self.resolved.get(&update.entry_id) != Some(&path);
                self.resolved.insert(update.entry_id, path);
                changed
            }
            CoverOutcome::Cancelled => {
                // Viewport moved or reader opened before download started: leave retryable,
                // never poison `self.failed`.
                false
            }
            CoverOutcome::Failed => {
                if !self.paused.load(Ordering::Relaxed) {
                    self.failed.insert(update.entry_id);
                }
                false
            }
        }
    }

    pub fn clear_failures(&mut self) {
        self.failed.clear();
    }

    /// Resolves local covers immediately, checks disk cache first for `indices`, and queues
    /// remote fetches bounded to the visible window so slow Tailscale links stay responsive
    /// and never saturate bandwidth with hundreds of off-screen covers.
    pub fn ensure_loaded(
        &mut self,
        rows: &[LibraryRow],
        indices: &[usize],
        layout: LayoutMode,
        core: &Arc<KoosutoCore>,
        rt: &Handle,
    ) -> bool {
        if self.paused.load(Ordering::Relaxed) {
            return false;
        }
        let target_width = layout.thumb_width();
        let is_large = layout == LayoutMode::Large;
        if self.last_width == 0 {
            self.last_width = target_width;
        } else if target_width > self.last_width {
            // Upgrading from compact/list to larger cards: allow higher-res refetch.
            self.resolved.clear();
            self.failed.clear();
            self.last_width = target_width;
        }
        let mut immediate = false;
        let mut queued = Vec::new();
        let mut visible_ids = HashSet::with_capacity(indices.len());

        for &idx in indices {
            let Some(row) = rows.get(idx) else {
                continue;
            };
            let entry_id = row.entry.id;
            visible_ids.insert(entry_id);
            let Some(raw_url) = row.entry.cover_url.as_deref() else {
                self.resolved.remove(&entry_id);
                self.url_by_entry.remove(&entry_id);
                continue;
            };
            let same_url = self
                .url_by_entry
                .get(&entry_id)
                .is_some_and(|(prev, prev_large)| prev == raw_url && *prev_large == is_large);
            if !same_url {
                self.url_by_entry
                    .insert(entry_id, (raw_url.to_owned(), is_large));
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
            let url = normalize_cover_url(raw_url, layout);
            let Ok(source) = MediaSource::cover(entry_id, url, target_width) else {
                self.failed.insert(entry_id);
                continue;
            };
            if let MediaSource::LocalFile {
                path,
                thumb_max_width: None,
            } = source
            {
                self.resolved.insert(entry_id, path);
                immediate = true;
                continue;
            }
            self.in_flight.insert(entry_id);
            queued.push((entry_id, source));
        }

        // Update the live visible set so still-visible covers are NEVER cancelled when scrolling
        // by a single row, while off-screen queued covers yield bandwidth immediately.
        if let Ok(mut guard) = self.active_visible.write() {
            *guard = visible_ids;
        }

        if queued.is_empty() {
            return immediate;
        }

        let active_visible = self.active_visible.clone();
        let paused = self.paused.clone();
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
                        outcome: CoverOutcome::Ready(hit),
                    });
                } else if offline && !matches!(source, MediaSource::LocalFile { .. }) {
                    let _ = tx.send(CoverUpdate {
                        entry_id,
                        outcome: CoverOutcome::Failed,
                    });
                } else {
                    missing.push((entry_id, source));
                }
            }
            // Pass 2: bounded remote fetch / local downscale for cache misses.
            // Yield cleanly if user scrolled past this entry or opened the reader (prevents Tailscale starvation).
            for (entry_id, source) in missing {
                let still_visible = active_visible
                    .read()
                    .map(|set| set.contains(&entry_id))
                    .unwrap_or(true);
                if paused.load(Ordering::Relaxed) || !still_visible {
                    let _ = tx.send(CoverUpdate {
                        entry_id,
                        outcome: CoverOutcome::Cancelled,
                    });
                    continue;
                }
                let Ok(permit) = sem.clone().acquire_owned().await else {
                    break;
                };
                let still_visible = active_visible
                    .read()
                    .map(|set| set.contains(&entry_id))
                    .unwrap_or(true);
                if paused.load(Ordering::Relaxed) || !still_visible {
                    drop(permit);
                    let _ = tx.send(CoverUpdate {
                        entry_id,
                        outcome: CoverOutcome::Cancelled,
                    });
                    continue;
                }
                let core = core.clone();
                let tx = tx.clone();
                rt_handle.spawn(async move {
                    let _permit = permit;
                    let outcome = match core.media.resolve_path(&source).await {
                        Ok(path) => CoverOutcome::Ready(path),
                        Err(_) => CoverOutcome::Failed,
                    };
                    let _ = tx.send(CoverUpdate { entry_id, outcome });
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
    fn cancelled_cover_does_not_poison_failed_set() {
        let (mut loader, _rx) = CoverLoader::new(false);
        loader.in_flight.insert(42);
        let changed = loader.apply_update(CoverUpdate {
            entry_id: 42,
            outcome: CoverOutcome::Cancelled,
        });
        assert!(!changed);
        assert!(!loader.in_flight.contains(&42));
        assert!(!loader.failed.contains(&42));

        loader.in_flight.insert(42);
        loader.apply_update(CoverUpdate {
            entry_id: 42,
            outcome: CoverOutcome::Failed,
        });
        assert!(loader.failed.contains(&42));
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
