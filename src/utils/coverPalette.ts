import { api } from "@/api/commands";

export interface CoverPalette {
  hex: string;
  fg: string;
  glow: string;
  border: string;
}

const PALETTE_CACHE = new Map<string, CoverPalette>();
const MAX_PALETTE_CACHE = 160;

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === rn) h = (gn - bn) / d + (gn < bn ? 6 : 0);
  else if (max === gn) h = (bn - rn) / d + 2;
  else h = (rn - gn) / d + 4;
  return [h * 60, s, l];
}

function hslToRgb(h: number, s: number, l: number): [number, number, number] {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;
  let r = 0;
  let g = 0;
  let b = 0;
  if (h < 60) [r, g, b] = [c, x, 0];
  else if (h < 120) [r, g, b] = [x, c, 0];
  else if (h < 180) [r, g, b] = [0, c, x];
  else if (h < 240) [r, g, b] = [0, x, c];
  else if (h < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  return [
    Math.round((r + m) * 255),
    Math.round((g + m) * 255),
    Math.round((b + m) * 255),
  ];
}

function toHex(r: number, g: number, b: number): string {
  return (
    "#" +
    [r, g, b]
      .map((v) => Math.max(0, Math.min(255, v)).toString(16).padStart(2, "0"))
      .join("")
  );
}

function contrastFg(r: number, g: number, b: number): string {
  const yiq = (r * 299 + g * 587 + b * 114) / 1000;
  return yiq >= 145 ? "#14110f" : "#ffffff";
}

function loadImage(src: string, useCors: boolean): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    if (useCors) img.crossOrigin = "anonymous";
    img.decoding = "async";
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Image load failed"));
    img.src = src;
  });
}

async function loadReadableImage(coverUrl: string): Promise<{
  img: HTMLImageElement;
  cleanup: () => void;
}> {
  const hasTauri =
    typeof window !== "undefined" &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__);

  // 1. Inside Tauri: fetch cached bytes via Rust -> same-origin Blob URL (100% immune to WebKitGTK/WebView2 CORS tainting!)
  if (hasTauri && (coverUrl.startsWith("http://") || coverUrl.startsWith("https://"))) {
    try {
      const bytes = await api.readCoverBytes(coverUrl);
      if (bytes.length > 32) {
        const blob = new Blob([new Uint8Array(bytes)]);
        const blobUrl = URL.createObjectURL(blob);
        try {
          const img = await loadImage(blobUrl, false);
          return { img, cleanup: () => URL.revokeObjectURL(blobUrl) };
        } catch (err) {
          URL.revokeObjectURL(blobUrl);
          throw err;
        }
      }
    } catch {
      // fall through to direct fetch/img
    }
  }

  // 2. Same-origin or CORS-enabled URL fallback
  const img = await loadImage(coverUrl, true);
  return { img, cleanup: () => {} };
}

/**
 * Samples a muted, WCAG-readable dominant accent palette from a manga cover.
 * Uses a tiny 24x36 offscreen canvas (~1ms) and an LRU cache (max 160 entries).
 */
export async function extractCoverPalette(
  coverUrl: string | null | undefined,
  isLightTheme: boolean
): Promise<CoverPalette | null> {
  if (!coverUrl) return null;
  const cacheKey = `${isLightTheme ? "L" : "D"}:${coverUrl}`;
  const cached = PALETTE_CACHE.get(cacheKey);
  if (cached) return cached;

  let loaded: { img: HTMLImageElement; cleanup: () => void };
  try {
    loaded = await loadReadableImage(coverUrl);
  } catch {
    return null;
  }

  try {
    const w = 24;
    const h = 36;
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return null;
    ctx.drawImage(loaded.img, 0, 0, w, h);
    const { data } = ctx.getImageData(0, 0, w, h);

    // 18 hue buckets (20 deg each), weighted by saturation and pleasant mid-luminance
    const bucketWeight = new Float64Array(18);
    const bucketR = new Float64Array(18);
    const bucketG = new Float64Array(18);
    const bucketB = new Float64Array(18);

    for (let i = 0; i < data.length; i += 4) {
      if (data[i + 3] < 180) continue;
      const r = data[i];
      const g = data[i + 1];
      const b = data[i + 2];
      const [hue, sat, lig] = rgbToHsl(r, g, b);
      if (sat < 0.14 || lig < 0.10 || lig > 0.90) continue;
      const weight = sat * sat * (1 - Math.abs(lig - 0.52) * 1.05);
      const bin = Math.min(17, Math.floor(hue / 20));
      bucketWeight[bin] += weight;
      bucketR[bin] += r * weight;
      bucketG[bin] += g * weight;
      bucketB[bin] += b * weight;
    }

    let bestBin = -1;
    let bestW = 0;
    for (let b = 0; b < 18; b++) {
      if (bucketWeight[b] > bestW) {
        bestW = bucketWeight[b];
        bestBin = b;
      }
    }
    if (bestBin < 0 || bestW <= 0.005) return null;

    const avgR = bucketR[bestBin] / bestW;
    const avgG = bucketG[bestBin] / bestW;
    const avgB = bucketB[bestBin] / bestW;
    const [hue, rawSat, rawLig] = rgbToHsl(avgR, avgG, avgB);

    // Clamp saturation & lightness so tint looks rich yet editorial across both Warm Dark and Warm Light
    const clampedSat = isLightTheme
      ? Math.max(0.42, Math.min(0.68, rawSat))
      : Math.max(0.36, Math.min(0.68, rawSat));
    const clampedLig = isLightTheme
      ? Math.max(0.35, Math.min(0.45, rawLig * 0.82))
      : Math.max(0.58, Math.min(0.68, rawLig));

    const [fr, fg, fb] = hslToRgb(hue, clampedSat, clampedLig);
    const palette: CoverPalette = {
      hex: toHex(fr, fg, fb),
      fg: contrastFg(fr, fg, fb),
      glow: `rgba(${fr}, ${fg}, ${fb}, ${isLightTheme ? 0.24 : 0.30})`,
      border: `rgba(${fr}, ${fg}, ${fb}, ${isLightTheme ? 0.48 : 0.52})`,
    };

    if (PALETTE_CACHE.size >= MAX_PALETTE_CACHE) {
      const oldest = PALETTE_CACHE.keys().next().value;
      if (oldest) PALETTE_CACHE.delete(oldest);
    }
    PALETTE_CACHE.set(cacheKey, palette);
    return palette;
  } catch {
    return null;
  } finally {
    loaded.cleanup();
  }
}
