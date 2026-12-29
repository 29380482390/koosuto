export interface TrimInsets {
  topPct: number;
  rightPct: number;
  bottomPct: number;
  leftPct: number;
}

const TRIM_CACHE = new Map<string, TrimInsets>();
const MAX_CACHE = 180;

/**
 * Experimental edge-detection scanner margin trimmer.
 * Downsamples the loaded page image onto a tiny offscreen canvas (<= 220px) and detects
 * uniform near-white (>= 236) or near-black (<= 18) scanner borders up to 16% per edge.
 */
export function detectScannerMargins(img: HTMLImageElement): TrimInsets | null {
  const key = img.currentSrc || img.src;
  if (!key || !img.complete || img.naturalWidth < 40 || img.naturalHeight < 40) {
    return null;
  }
  const cached = TRIM_CACHE.get(key);
  if (cached) return cached;

  try {
    const scale = Math.min(1, 220 / Math.max(img.naturalWidth, img.naturalHeight));
    const w = Math.max(24, Math.round(img.naturalWidth * scale));
    const h = Math.max(24, Math.round(img.naturalHeight * scale));

    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return null;
    ctx.drawImage(img, 0, 0, w, h);
    const { data } = ctx.getImageData(0, 0, w, h);

    const isBorderPixel = (idx: number, mode: "white" | "black"): boolean => {
      const a = data[idx + 3];
      if (a < 20) return true;
      const r = data[idx];
      const g = data[idx + 1];
      const b = data[idx + 2];
      if (mode === "white") {
        return r >= 236 && g >= 236 && b >= 236;
      }
      return r <= 18 && g <= 18 && b <= 18;
    };

    // Determine whether outer corners are mostly white or black
    const cornerOffsets = [
      0,
      (w - 1) * 4,
      (h - 1) * w * 4,
      ((h - 1) * w + (w - 1)) * 4,
    ];
    let whiteCorners = 0;
    let blackCorners = 0;
    for (const off of cornerOffsets) {
      if (isBorderPixel(off, "white")) whiteCorners += 1;
      if (isBorderPixel(off, "black")) blackCorners += 1;
    }
    const mode: "white" | "black" | null =
      whiteCorners >= 3 ? "white" : blackCorners >= 3 ? "black" : null;
    if (!mode) {
      const zero = { topPct: 0, rightPct: 0, bottomPct: 0, leftPct: 0 };
      storeCache(key, zero);
      return zero;
    }

    const rowIsMargin = (y: number): boolean => {
      let borderPx = 0;
      const rowStart = y * w * 4;
      for (let x = 0; x < w; x++) {
        if (isBorderPixel(rowStart + x * 4, mode)) borderPx += 1;
      }
      return borderPx / w >= 0.965;
    };

    const colIsMargin = (x: number): boolean => {
      let borderPx = 0;
      for (let y = 0; y < h; y++) {
        if (isBorderPixel((y * w + x) * 4, mode)) borderPx += 1;
      }
      return borderPx / h >= 0.965;
    };

    const maxH = Math.floor(h * 0.16);
    const maxW = Math.floor(w * 0.16);

    let top = 0;
    while (top < maxH && rowIsMargin(top)) top += 1;
    let bottom = 0;
    while (bottom < maxH && rowIsMargin(h - 1 - bottom)) bottom += 1;
    let left = 0;
    while (left < maxW && colIsMargin(left)) left += 1;
    let right = 0;
    while (right < maxW && colIsMargin(w - 1 - right)) right += 1;

    // Leave a tiny 0.5% breathing margin so panel borders never get nicked
    const clean = (px: number, dim: number) => {
      const pct = (px / dim) * 100;
      return pct < 1.2 ? 0 : Math.max(0, Math.round((pct - 0.5) * 10) / 10);
    };

    const result: TrimInsets = {
      topPct: clean(top, h),
      rightPct: clean(right, w),
      bottomPct: clean(bottom, h),
      leftPct: clean(left, w),
    };
    storeCache(key, result);
    return result;
  } catch {
    // Tainted cross-origin canvas fallback — silently skip trim
    return null;
  }
}

function storeCache(key: string, value: TrimInsets) {
  if (TRIM_CACHE.size >= MAX_CACHE) {
    const first = TRIM_CACHE.keys().next().value;
    if (first) TRIM_CACHE.delete(first);
  }
  TRIM_CACHE.set(key, value);
}
