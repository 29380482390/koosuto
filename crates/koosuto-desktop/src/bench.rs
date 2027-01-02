use gpui::Window;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const SCROLL_SPEED_PX_PER_SEC: f32 = 2400.0;
const WARMUP_SECS: f32 = 1.5;
const MEASURE_SECS: f32 = 5.0;

pub struct ScrollBench {
    pub exit: bool,
    start: Option<Instant>,
    last: Option<Instant>,
    scroll_y: f32,
    scroll_dir: f32,
    samples: Vec<f64>,
}

impl ScrollBench {
    pub fn new(exit: bool) -> Self {
        Self {
            exit,
            start: None,
            last: None,
            scroll_y: 0.0,
            scroll_dir: 1.0,
            samples: Vec::with_capacity(2048),
        }
    }

    pub fn step_dt(&mut self, now: Instant) -> f32 {
        let start = *self.start.get_or_insert(now);
        let dt = self
            .last
            .replace(now)
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(0.0)
            .clamp(0.0005, 0.1);
        if now.duration_since(start).as_secs_f32() >= WARMUP_SECS && dt > 0.0 {
            self.samples.push(f64::from(dt) * 1000.0);
        }
        dt
    }

    pub fn advance_scroll(&mut self, dt: f32, max_y: f32) -> f32 {
        self.scroll_y += self.scroll_dir * (dt * SCROLL_SPEED_PX_PER_SEC);
        if self.scroll_y >= max_y {
            self.scroll_y = max_y;
            self.scroll_dir = -1.0;
        } else if self.scroll_y <= 0.0 {
            self.scroll_y = 0.0;
            self.scroll_dir = 1.0;
        }
        self.scroll_y
    }

    fn take_summary(&mut self, now: Instant, window: &Window) -> Option<BenchSummary> {
        let elapsed = now.duration_since(*self.start.get_or_insert(now));
        if elapsed < Duration::from_secs_f32(WARMUP_SECS + MEASURE_SECS) || self.samples.is_empty()
        {
            return None;
        }
        let samples = &mut self.samples;
        samples.sort_unstable_by(f64::total_cmp);
        let n = samples.len();
        let avg = samples.iter().sum::<f64>() / n as f64;
        let percentile = |p: usize| samples[(n * p).div_ceil(100) - 1];
        let over = |ms| samples.iter().filter(|&&v| v > ms).count();
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let scale = window.scale_factor();
        Some(BenchSummary {
            w,
            h,
            scale,
            n,
            avg,
            p50: percentile(50),
            p95: percentile(95),
            p99: percentile(99),
            max: samples[n - 1],
            over_8_5: over(8.5),
            over_16_7: over(16.7),
        })
    }

    pub fn record_and_maybe_report(
        &mut self,
        now: Instant,
        window: &Window,
        layout: &str,
        cache_mode: &str,
    ) -> bool {
        let Some(s) = self.take_summary(now, window) else {
            return false;
        };
        eprintln!(
            "KOOSUTO_BENCH view=library layout={layout} cache={cache_mode} size={:.0}x{:.0} scale={:.2} phys={:.0}x{:.0} frames={} fps={:.1} avg={:.2} p50={:.2} p95={:.2} p99={:.2} max={:.2} >8.5ms={} >16.7ms={}",
            s.w,
            s.h,
            s.scale,
            s.w * s.scale,
            s.h * s.scale,
            s.n,
            1000.0 / s.avg,
            s.avg,
            s.p50,
            s.p95,
            s.p99,
            s.max,
            s.over_8_5,
            s.over_16_7
        );
        true
    }

    pub fn record_reader_and_maybe_report(
        &mut self,
        now: Instant,
        window: &Window,
        mode: &str,
        pages: usize,
        resident: usize,
        filter_tag: &str,
    ) -> bool {
        let Some(s) = self.take_summary(now, window) else {
            return false;
        };
        eprintln!(
            "KOOSUTO_BENCH view=reader mode={mode} pages={pages} resident={resident} filter={filter_tag} size={:.0}x{:.0} scale={:.2} phys={:.0}x{:.0} frames={} fps={:.1} avg={:.2} p50={:.2} p95={:.2} p99={:.2} max={:.2} >8.5ms={} >16.7ms={}",
            s.w,
            s.h,
            s.scale,
            s.w * s.scale,
            s.h * s.scale,
            s.n,
            1000.0 / s.avg,
            s.avg,
            s.p50,
            s.p95,
            s.p99,
            s.max,
            s.over_8_5,
            s.over_16_7
        );
        true
    }
}

struct BenchSummary {
    w: f32,
    h: f32,
    scale: f32,
    n: usize,
    avg: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
    over_8_5: usize,
    over_16_7: usize,
}

pub type LibraryBench = ScrollBench;

/// Launch configuration for `--bench-reader PATH` automated 4K reader & VRAM-reclaim tests.
#[derive(Debug, Clone)]
pub struct ReaderBenchConfig {
    pub chapter_path: PathBuf,
    pub exit_after_return: bool,
    pub with_filters: bool,
    pub delay_open_secs: u64,
    pub idle_after_close_secs: u64,
}
