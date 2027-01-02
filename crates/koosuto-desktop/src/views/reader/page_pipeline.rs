use super::state::{shader_strength_value, FilterConfig, PageDims};
use anyhow::{Context as _, Result};
use gpui::{App, RenderImage, Window};
use image::{imageops, Frame, RgbaImage};
use koosuto_core::{image_ops, media::MediaSource, KoosutoCore};
use std::{
    collections::{HashMap, HashSet},
    ops::RangeInclusive,
    sync::Arc,
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, Semaphore},
};

/// Strict sliding-window GPU texture caps so 4K manga/webtoon reading stays ≤ 400 MiB VRAM.
pub const MAX_RESIDENT_PAGES: usize = 14;
pub const MAX_RESIDENT_PIXELS: u64 = 40_000_000; // ~160 MiB raw RGBA/BGRA in VRAM
/// Slices tall webtoon strips so individual textures never exceed Vulkan/D3D11 limits.
pub const MAX_TILE_HEIGHT: u32 = 4096;
const MAX_CONCURRENT_DECODES: usize = 3;

#[derive(Clone)]
pub struct DecodedPage {
    pub tiles: Vec<Arc<RenderImage>>,
    pub dims: PageDims,
    pub pixels: u64,
}

pub struct PageLoadEvent {
    pub page_idx: usize,
    pub generation: u64,
    pub result: Result<DecodedPage, String>,
}

struct ResidentEntry {
    page: DecodedPage,
    last_used: u64,
}

/// Manages prioritized off-thread page decode, Rust image post-processing, AI/Crisp upscaling,
/// and a strict sliding-window GPU texture LRU with deterministic `window.drop_image` eviction.
pub struct PagePipeline {
    generation: u64,
    tick: u64,
    resident: HashMap<usize, ResidentEntry>,
    resident_pixels: u64,
    known_dims: Vec<Option<PageDims>>,
    in_flight: HashSet<usize>,
    failed: HashMap<usize, String>,
    sem: Arc<Semaphore>,
    tx: mpsc::UnboundedSender<PageLoadEvent>,
}

impl PagePipeline {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<PageLoadEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Self {
                generation: 1,
                tick: 0,
                resident: HashMap::with_capacity(MAX_RESIDENT_PAGES + 4),
                resident_pixels: 0,
                known_dims: Vec::new(),
                in_flight: HashSet::new(),
                failed: HashMap::new(),
                sem: Arc::new(Semaphore::new(MAX_CONCURRENT_DECODES)),
                tx,
            },
            rx,
        )
    }

    pub fn known_dims(&self) -> &[Option<PageDims>] {
        &self.known_dims
    }

    pub fn resident_count(&self) -> usize {
        self.resident.len()
    }

    pub fn get_page(&mut self, page_idx: usize) -> Option<&DecodedPage> {
        self.tick = self.tick.wrapping_add(1);
        let stamp = self.tick;
        if let Some(entry) = self.resident.get_mut(&page_idx) {
            entry.last_used = stamp;
            return Some(&entry.page);
        }
        None
    }

    pub fn error_for(&self, page_idx: usize) -> Option<&str> {
        self.failed.get(&page_idx).map(String::as_str)
    }

    /// Resets chapter dimensions and evicts every resident GPU texture cleanly.
    pub fn reset_chapter(&mut self, page_count: usize, window: &mut Window) {
        self.evict_all(window);
        self.known_dims = vec![None; page_count];
    }

    /// Re-triggers decodes with updated visual filters while preserving known page dimensions.
    pub fn invalidate_for_filter_change(&mut self, window: &mut Window) {
        self.evict_all(window);
    }

    /// Drops every resident GPU texture via `window.drop_image` and advances generation
    /// so any stale background decodes are discarded upon arrival.
    pub fn evict_all(&mut self, window: &mut Window) {
        self.generation = self.generation.wrapping_add(1);
        self.in_flight.clear();
        self.failed.clear();
        self.resident_pixels = 0;
        for (_, entry) in self.resident.drain() {
            for tile in entry.page.tiles {
                let _ = window.drop_image(tile);
            }
        }
    }

    /// Fallback cleanup when no `&mut Window` is available (e.g. `observe_release`).
    pub fn drop_all_on_app(&mut self, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        self.in_flight.clear();
        self.failed.clear();
        self.resident_pixels = 0;
        for (_, entry) in self.resident.drain() {
            for tile in entry.page.tiles {
                cx.drop_image(tile, None);
            }
        }
    }

    /// Applies a completed background decode result. Returns `(inserted, dims_changed)`.
    pub fn apply_event(
        &mut self,
        event: PageLoadEvent,
        protected: Option<RangeInclusive<usize>>,
        current_page: usize,
        window: &mut Window,
    ) -> (bool, Option<(usize, Option<PageDims>, PageDims)>) {
        if event.generation != self.generation {
            // Stale decode from previous chapter or filter state — immediately drop tiles.
            if let Ok(page) = event.result {
                for tile in page.tiles {
                    let _ = window.drop_image(tile);
                }
            }
            return (false, None);
        }

        self.in_flight.remove(&event.page_idx);
        match event.result {
            Ok(page) => {
                self.failed.remove(&event.page_idx);
                let dims_change = if event.page_idx < self.known_dims.len() {
                    let prev = self.known_dims[event.page_idx];
                    if prev != Some(page.dims) {
                        self.known_dims[event.page_idx] = Some(page.dims);
                        Some((event.page_idx, prev, page.dims))
                    } else {
                        None
                    }
                } else {
                    None
                };

                self.tick = self.tick.wrapping_add(1);
                let stamp = self.tick;
                if let Some(old) = self.resident.insert(
                    event.page_idx,
                    ResidentEntry {
                        page,
                        last_used: stamp,
                    },
                ) {
                    self.resident_pixels = self.resident_pixels.saturating_sub(old.page.pixels);
                    for tile in old.page.tiles {
                        let _ = window.drop_image(tile);
                    }
                }
                if let Some(inserted) = self.resident.get(&event.page_idx) {
                    self.resident_pixels =
                        self.resident_pixels.saturating_add(inserted.page.pixels);
                }

                self.evict_excess(event.page_idx, protected, current_page, window);
                (true, dims_change)
            }
            Err(err) => {
                self.failed.insert(event.page_idx, err);
                (true, None)
            }
        }
    }

    pub fn retry_page(&mut self, page_idx: usize) {
        self.failed.remove(&page_idx);
    }

    /// Schedules prioritized decodes (`current → +1..+preload → -1`) and evicts pages far
    /// outside the active window so GPU VRAM stays strictly bounded.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_window(
        &mut self,
        current_page: usize,
        visible_range: Option<RangeInclusive<usize>>,
        sources: &[MediaSource],
        preload_ahead: usize,
        filter: &FilterConfig,
        entry_id: Option<i64>,
        chapter_id: Option<&str>,
        core: &Arc<KoosutoCore>,
        rt: &Handle,
        window: &mut Window,
    ) {
        let total = sources.len();
        if total == 0 {
            return;
        }
        let cur = current_page.min(total - 1);
        let ahead = preload_ahead.clamp(1, 8);

        // Priority order: currently visible pages first, then current -> +1..+ahead -> -1 -> -2.
        let mut wanted = Vec::with_capacity(ahead + 6);
        let mut push_unique = |idx: usize| {
            if idx < total && !wanted.contains(&idx) {
                wanted.push(idx);
            }
        };

        if let Some(ref vis) = visible_range {
            for idx in *vis.start()..=*vis.end() {
                push_unique(idx);
            }
        }
        push_unique(cur);
        for offset in 1..=ahead {
            if cur + offset < total {
                push_unique(cur + offset);
            }
        }
        if cur > 0 {
            push_unique(cur - 1);
        }
        if cur > 1 {
            push_unique(cur - 2);
        }

        // Touch desired pages so LRU keeps our immediate neighborhood warm.
        self.tick = self.tick.wrapping_add(1);
        let stamp = self.tick;
        for &idx in &wanted {
            if let Some(entry) = self.resident.get_mut(&idx) {
                entry.last_used = stamp;
            }
        }

        // Proactively evict pages far outside the sliding window when over budget.
        self.evict_excess(cur, visible_range, cur, window);

        // Spawn bounded background decodes for missing pages in strict priority order.
        let generation = self.generation;
        for idx in wanted {
            if self.resident.contains_key(&idx)
                || self.in_flight.contains(&idx)
                || self.failed.contains_key(&idx)
            {
                continue;
            }
            let Some(source) = sources.get(idx).cloned() else {
                continue;
            };
            self.in_flight.insert(idx);
            let core = core.clone();
            let sem = self.sem.clone();
            let tx = self.tx.clone();
            let filter = filter.clone();
            let chapter_id = chapter_id.map(str::to_owned);
            rt.spawn(async move {
                let Ok(_permit) = sem.acquire_owned().await else {
                    return;
                };
                let result =
                    decode_and_process_page(&core, source, filter, entry_id, chapter_id.as_deref())
                        .await
                        .map_err(|e| e.to_string());
                let _ = tx.send(PageLoadEvent {
                    page_idx: idx,
                    generation,
                    result,
                });
            });
        }
    }

    fn evict_excess(
        &mut self,
        keep_idx: usize,
        protected: Option<RangeInclusive<usize>>,
        current_page: usize,
        window: &mut Window,
    ) {
        while self.resident.len() > MAX_RESIDENT_PAGES
            || (self.resident.len() > 3 && self.resident_pixels > MAX_RESIDENT_PIXELS)
        {
            let victim = self
                .resident
                .iter()
                .filter(|(&idx, _)| {
                    idx != keep_idx && protected.as_ref().is_none_or(|range| !range.contains(&idx))
                })
                .max_by_key(|(&idx, entry)| {
                    // Evict farthest page first, breaking ties by oldest timestamp.
                    let dist = idx.abs_diff(current_page);
                    (dist, u64::MAX - entry.last_used)
                })
                .map(|(&idx, _)| idx);

            let Some(victim_idx) = victim else {
                break;
            };
            if let Some(removed) = self.resident.remove(&victim_idx) {
                self.resident_pixels = self.resident_pixels.saturating_sub(removed.page.pixels);
                for tile in removed.page.tiles {
                    let _ = window.drop_image(tile);
                }
            }
        }
    }
}

async fn decode_and_process_page(
    core: &Arc<KoosutoCore>,
    source: MediaSource,
    filter: FilterConfig,
    entry_id: Option<i64>,
    chapter_id: Option<&str>,
) -> Result<DecodedPage> {
    let (mut bytes, mime) = core.media.read(&source).await?;
    let mut ai_fallback_to_crisp = false;

    let effective_upscale = filter.effective_upscale_mode();
    if effective_upscale == "ai" {
        let out = core
            .upscaler
            .upscale_page_bytes(
                bytes,
                mime,
                &filter.ai_denoise,
                filter.max_input_width,
                entry_id,
                chapter_id,
            )
            .await;
        bytes = out.bytes;
        ai_fallback_to_crisp = matches!(out.status, "not-installed" | "fallback");
    }

    tokio::task::spawn_blocking(move || {
        let decoded = image::load_from_memory(&bytes).context("Failed to decode manga page")?;
        let mut rgba = decoded.into_rgba8();
        let (orig_w, orig_h) = rgba.dimensions();
        anyhow::ensure!(
            orig_w > 0 && orig_h > 0,
            "Decoded image has zero dimensions"
        );

        // 1. Optional Rust auto-trim + manual crop margin percentage.
        let trim_insets = if filter.auto_trim {
            image_ops::auto_trim(&rgba)
        } else {
            [0.0; 4]
        };
        let manual = f32::from(filter.crop_margin_pct.min(18));
        let top_pct = (trim_insets[0] + manual).min(30.0);
        let right_pct = (trim_insets[1] + manual).min(30.0);
        let bottom_pct = (trim_insets[2] + manual).min(30.0);
        let left_pct = (trim_insets[3] + manual).min(30.0);
        if top_pct > 0.0 || right_pct > 0.0 || bottom_pct > 0.0 || left_pct > 0.0 {
            let x = ((orig_w as f32 * left_pct) / 100.0).round() as u32;
            let y = ((orig_h as f32 * top_pct) / 100.0).round() as u32;
            let r = ((orig_w as f32 * right_pct) / 100.0).round() as u32;
            let b = ((orig_h as f32 * bottom_pct) / 100.0).round() as u32;
            let cw = orig_w.saturating_sub(x + r).max(16).min(orig_w);
            let ch = orig_h.saturating_sub(y + b).max(16).min(orig_h);
            if cw < orig_w || ch < orig_h {
                rgba = imageops::crop_imm(&rgba, x.min(orig_w - cw), y.min(orig_h - ch), cw, ch)
                    .to_image();
            }
        }

        // 2. Optional Crisp unsharp sharpening (also used as fallback when AI upscaler isn't installed).
        if effective_upscale == "crisp" || ai_fallback_to_crisp {
            let strength = shader_strength_value(&filter.shader_strength);
            rgba = image_ops::crisp(&rgba, strength);
        }

        // 3. Optional color / warmth / white-page dimming LUT (zero-cost skip when neutral).
        if filter.needs_color_lut() {
            let lut = image_ops::color_lut(&filter.to_color_settings());
            image_ops::apply_lut(&mut rgba, &lut);
        }

        let (width, height) = rgba.dimensions();
        let tiles = rgba_into_bgra_tiles(rgba);
        let pixels = u64::from(width) * u64::from(height);

        Ok(DecodedPage {
            tiles,
            dims: PageDims { width, height },
            pixels,
        })
    })
    .await
    .context("Page decode worker panicked")?
}

/// Converts an `RgbaImage` in-place to GPUI BGRA and slices ultra-tall strips into
/// vertical tiles of at most `MAX_TILE_HEIGHT` px so GPU max-texture limits are never exceeded.
pub fn rgba_into_bgra_tiles(mut rgba: RgbaImage) -> Vec<Arc<RenderImage>> {
    let (w, h) = rgba.dimensions();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    if h <= MAX_TILE_HEIGHT {
        let img = RenderImage::new(vec![Frame::new(rgba)]);
        return vec![Arc::new(img)];
    }

    let mut tiles = Vec::with_capacity((h as usize).div_ceil(MAX_TILE_HEIGHT as usize));
    let mut y = 0u32;
    while y < h {
        let tile_h = (h - y).min(MAX_TILE_HEIGHT);
        let sub = imageops::crop_imm(&rgba, 0, y, w, tile_h).to_image();
        tiles.push(Arc::new(RenderImage::new(vec![Frame::new(sub)])));
        y += tile_h;
    }
    tiles
}

/// Encodes a page's current processed image (or raw bytes) to PNG for Reader Clip export.
pub async fn encode_page_clip_png(
    core: &Arc<KoosutoCore>,
    source: MediaSource,
    filter: FilterConfig,
) -> Result<Vec<u8>> {
    let (bytes, _mime) = core.media.read(&source).await?;
    tokio::task::spawn_blocking(move || {
        let decoded = image::load_from_memory(&bytes).context("Decode clip image")?;
        let mut rgba = decoded.into_rgba8();
        if filter.needs_color_lut() {
            let lut = image_ops::color_lut(&filter.to_color_settings());
            image_ops::apply_lut(&mut rgba, &lut);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut out, image::ImageFormat::Png)
            .context("Encode clip PNG")?;
        Ok(out.into_inner())
    })
    .await
    .context("Clip encoder panicked")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn bgra_tiling_swaps_channels_and_slices_tall_strips() {
        let normal = RgbaImage::from_pixel(100, 200, Rgba([255, 10, 20, 255]));
        let tiles = rgba_into_bgra_tiles(normal);
        assert_eq!(tiles.len(), 1);
        let bytes = tiles[0].as_bytes(0).unwrap();
        assert_eq!(&bytes[0..4], &[20, 10, 255, 255]); // BGRA

        let tall = RgbaImage::from_pixel(16, MAX_TILE_HEIGHT * 2 + 123, Rgba([1, 2, 3, 255]));
        let tall_tiles = rgba_into_bgra_tiles(tall);
        assert_eq!(tall_tiles.len(), 3);
        assert_eq!(tall_tiles[0].size(0).height.0, MAX_TILE_HEIGHT as i32);
        assert_eq!(tall_tiles[1].size(0).height.0, MAX_TILE_HEIGHT as i32);
        assert_eq!(tall_tiles[2].size(0).height.0, 123);
    }
}
