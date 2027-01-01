import { useEffect, useRef, useState } from "react";

interface ColorWheelPickerProps {
  value: string;
  onChange: (hex: string) => void;
  size?: number;
}

const CURATED_SWATCHES = [
  "#d4845a", // Warm Terracotta
  "#c99b56", // Ochre Gold
  "#8a9d8a", // Sage Moss
  "#7b99a8", // Muted Slate Teal
  "#b87b88", // Dusty Rose
  "#9b88b4", // Soft Wisteria
  "#c96b59", // Burnt Clay
  "#d4c5b2", // Warm Sand
];

function clamp(n: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, n));
}

function hslToHex(h: number, s: number, l: number): string {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;
  let r = 0,
    g = 0,
    b = 0;
  if (h < 60) [r, g, b] = [c, x, 0];
  else if (h < 120) [r, g, b] = [x, c, 0];
  else if (h < 180) [r, g, b] = [0, c, x];
  else if (h < 240) [r, g, b] = [0, x, c];
  else if (h < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];

  const toHex = (v: number) =>
    Math.round(clamp((v + m) * 255, 0, 255))
      .toString(16)
      .padStart(2, "0");
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
}

function hexToHsl(hex: string): { h: number; s: number; l: number } {
  const clean = hex.trim().replace(/^#/, "");
  if (clean.length !== 6) return { h: 22, s: 0.58, l: 0.59 };
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  const l = (max + min) / 2;
  let h = 0;
  let s = 0;
  if (d !== 0) {
    s = d / (1 - Math.abs(2 * l - 1));
    if (max === r) h = 60 * (((g - b) / d) % 6);
    else if (max === g) h = 60 * ((b - r) / d + 2);
    else h = 60 * ((r - g) / d + 4);
    if (h < 0) h += 360;
  }
  return { h, s: clamp(s, 0, 1), l: clamp(l, 0, 1) };
}

export function ColorWheelPicker({
  value,
  onChange,
  size = 164,
}: ColorWheelPickerProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const wheelCacheRef = useRef<{
    canvas: HTMLCanvasElement;
    lightnessKey: number;
    size: number;
  } | null>(null);
  const draggingRef = useRef(false);

  const initial = hexToHsl(value || "#d4845a");
  const [hsl, setHsl] = useState(initial);
  const [hexDraft, setHexDraft] = useState(value || "#d4845a");

  useEffect(() => {
    if (value && /^#[0-9a-fA-F]{6}$/.test(value)) {
      setHexDraft(value);
      setHsl(hexToHsl(value));
    }
  }, [value]);

  // Cached offscreen wheel rendering: only redraws the 360 wedges when lightness or size changes!
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    // Always supersample >= 2x so the circular rim & wedges stay razor-smooth even at 1x (1440p scale=1)
    const dpr = Math.max(2, window.devicePixelRatio || 1);
    const pxSize = Math.round(size * dpr);
    if (canvas.width !== pxSize || canvas.height !== pxSize) {
      canvas.width = pxSize;
      canvas.height = pxSize;
    }

    const lightnessKey = Math.round(hsl.l * 100);
    if (
      !wheelCacheRef.current ||
      wheelCacheRef.current.lightnessKey !== lightnessKey ||
      wheelCacheRef.current.size !== pxSize
    ) {
      const off = document.createElement("canvas");
      off.width = pxSize;
      off.height = pxSize;
      const octx = off.getContext("2d");
      if (octx) {
        octx.imageSmoothingEnabled = true;
        octx.imageSmoothingQuality = "high";
        octx.scale(dpr, dpr);
        const cx = size / 2;
        const cy = size / 2;
        const radius = size / 2 - 4;

        // Smooth anti-aliased circular clipping mask eliminates wedge stair-stepping
        octx.save();
        octx.beginPath();
        octx.arc(cx, cy, radius, 0, Math.PI * 2);
        octx.clip();

        for (let deg = 0; deg < 360; deg += 1) {
          const a0 = ((deg - 0.8) * Math.PI) / 180;
          const a1 = ((deg + 1.4) * Math.PI) / 180;
          const grad = octx.createRadialGradient(cx, cy, 0, cx, cy, radius);
          grad.addColorStop(0, `hsl(${deg}, 0%, ${lightnessKey}%)`);
          grad.addColorStop(1, `hsl(${deg}, 100%, ${lightnessKey}%)`);
          octx.beginPath();
          octx.moveTo(cx, cy);
          octx.arc(cx, cy, radius + 1, a0, a1);
          octx.closePath();
          octx.fillStyle = grad;
          octx.fill();
        }
        octx.restore();

        octx.beginPath();
        octx.arc(cx, cy, radius, 0, Math.PI * 2);
        octx.strokeStyle = "rgba(255,255,255,0.22)";
        octx.lineWidth = 1.25;
        octx.stroke();
      }
      wheelCacheRef.current = { canvas: off, lightnessKey, size: pxSize };
    }

    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, pxSize, pxSize);
    ctx.drawImage(wheelCacheRef.current.canvas, 0, 0);

    // Draw indicator dot in CSS coords
    ctx.scale(dpr, dpr);
    const cx = size / 2;
    const cy = size / 2;
    const radius = size / 2 - 4;
    const rad = (hsl.h * Math.PI) / 180;
    const px = cx + Math.cos(rad) * (hsl.s * radius);
    const py = cy + Math.sin(rad) * (hsl.s * radius);

    ctx.beginPath();
    ctx.arc(px, py, 7, 0, Math.PI * 2);
    ctx.fillStyle = hslToHex(hsl.h, hsl.s, hsl.l);
    ctx.fill();
    ctx.lineWidth = 2.2;
    ctx.strokeStyle = "#ffffff";
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(px, py, 8.2, 0, Math.PI * 2);
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(0,0,0,0.45)";
    ctx.stroke();
  }, [hsl, size]);

  // Release offscreen canvas on unmount
  useEffect(() => {
    return () => {
      if (wheelCacheRef.current) {
        wheelCacheRef.current.canvas.width = 0;
        wheelCacheRef.current.canvas.height = 0;
        wheelCacheRef.current = null;
      }
    };
  }, []);

  const pickAtEvent = (clientX: number, clientY: number) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const cx = rect.width / 2;
    const cy = rect.height / 2;
    const radius = rect.width / 2 - 4;
    const dx = clientX - rect.left - cx;
    const dy = clientY - rect.top - cy;
    const dist = Math.min(radius, Math.hypot(dx, dy));
    let deg = (Math.atan2(dy, dx) * 180) / Math.PI;
    if (deg < 0) deg += 360;
    const s = clamp(dist / radius, 0, 1);
    const next = { h: deg, s, l: hsl.l };
    const hex = hslToHex(next.h, next.s, next.l);
    setHsl(next);
    setHexDraft(hex);
    onChange(hex);
  };

  return (
    <div className="flex flex-col sm:flex-row items-center sm:items-start gap-4">
      <canvas
        ref={canvasRef}
        style={{ width: size, height: size }}
        className="rounded-full cursor-crosshair touch-none shrink-0"
        onPointerDown={(e) => {
          draggingRef.current = true;
          e.currentTarget.setPointerCapture(e.pointerId);
          pickAtEvent(e.clientX, e.clientY);
        }}
        onPointerMove={(e) => {
          if (draggingRef.current) pickAtEvent(e.clientX, e.clientY);
        }}
        onPointerUp={() => {
          draggingRef.current = false;
        }}
        onPointerCancel={() => {
          draggingRef.current = false;
        }}
      />

      <div className="flex-1 w-full space-y-3 text-xs">
        <label className="block space-y-1">
          <div className="flex justify-between text-muted">
            <span>Lightness</span>
            <span className="tabular-nums">{Math.round(hsl.l * 100)}%</span>
          </div>
          <input
            type="range"
            min={8}
            max={92}
            value={Math.round(hsl.l * 100)}
            onChange={(e) => {
              const l = Number(e.target.value) / 100;
              const next = { ...hsl, l };
              const hex = hslToHex(next.h, next.s, next.l);
              setHsl(next);
              setHexDraft(hex);
              onChange(hex);
            }}
            className="w-full"
          />
        </label>

        <div className="flex items-center gap-2">
          <span
            className="h-7 w-7 rounded-md border border-border shrink-0"
            style={{ backgroundColor: hexDraft }}
          />
          <input
            type="text"
            value={hexDraft}
            onChange={(e) => {
              const v = e.target.value;
              setHexDraft(v);
              if (/^#[0-9a-fA-F]{6}$/.test(v.trim())) {
                const clean = v.trim().toLowerCase();
                setHsl(hexToHsl(clean));
                onChange(clean);
              }
            }}
            placeholder="#d4845a"
            className="w-28 rounded-md border border-border bg-window px-2.5 py-1 font-mono text-xs text-fg focus:outline-none focus:border-accent"
          />
        </div>

        <div className="space-y-1">
          <div className="text-[11px] text-muted">Curated Swatches</div>
          <div className="flex flex-wrap gap-1.5">
            {CURATED_SWATCHES.map((swatch) => (
              <button
                key={swatch}
                type="button"
                onClick={() => {
                  setHexDraft(swatch);
                  setHsl(hexToHsl(swatch));
                  onChange(swatch);
                }}
                className={`keep-circle h-6 w-6 rounded-full border transition-transform hover:scale-110 cursor-pointer ${
                  hexDraft.toLowerCase() === swatch
                    ? "border-fg ring-2 ring-accent/50"
                    : "border-border"
                }`}
                style={{ backgroundColor: swatch }}
                title={swatch}
              />
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
