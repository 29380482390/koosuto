import type { AppSettings, ThemeTokens } from "@/api/commands";

// Even pixel radius sets prevent jagged subpixel corner rasterization on 1x (1440p/1080p) displays
// Tuple: [xs, sm, md, lg, xl, 2xl, pillOuter, pillInner]
// Smooth proportional inner/outer progression so Round (pill) has softly rounded inner joints too!
const ROUNDNESS_MAP: Record<
  AppSettings["uiRoundness"],
  [number, number, number, number, number, number, number, number]
> = {
  sharp: [0, 0, 0, 0, 0, 0, 0, 0],
  subtle: [2, 4, 4, 6, 8, 10, 6, 3],
  default: [4, 6, 8, 10, 12, 16, 12, 6],
  rounded: [6, 8, 10, 12, 16, 20, 18, 9],
  pill: [8, 10, 14, 16, 20, 24, 999, 12],
};

// Integer root font-size pixels keep 1px borders razor-sharp while scaling all rem-based spacing, typography & icons
const SCALE_ROOT_PX: Record<Exclude<AppSettings["uiScale"], "auto">, number> = {
  "85": 14,
  "95": 15,
  "100": 16,
  "110": 17,
  "120": 19,
  "130": 21,
};

export function applyThemeTokens(tokens: ThemeTokens): void {
  const root = document.documentElement;
  const opacity = tokens.supportsTransparency
    ? Math.min(1, Math.max(0.55, tokens.windowOpacity ?? 1))
    : 1;
  const winPct = Math.round(opacity * 100);
  const headerPct = Math.min(100, Math.round(opacity * 100) + 4);
  const surfacePct = Math.min(100, Math.round(opacity * 100) + 7);

  root.style.setProperty("--os-window-bg-solid", tokens.windowBg);
  root.style.setProperty(
    "--os-window-bg",
    opacity < 0.995
      ? `color-mix(in srgb, ${tokens.windowBg} ${winPct}%, transparent)`
      : tokens.windowBg
  );
  root.style.setProperty("--os-window-fg", tokens.windowFg);
  root.style.setProperty(
    "--os-surface-bg",
    opacity < 0.995
      ? `color-mix(in srgb, ${tokens.surfaceBg} ${surfacePct}%, transparent)`
      : tokens.surfaceBg
  );
  root.style.setProperty("--os-surface-fg", tokens.surfaceFg);
  root.style.setProperty(
    "--os-header-bg",
    opacity < 0.995
      ? `color-mix(in srgb, ${tokens.headerBg} ${headerPct}%, transparent)`
      : tokens.headerBg
  );
  root.style.setProperty("--os-header-fg", tokens.headerFg);
  root.style.setProperty("--os-border", tokens.borderColor);
  root.style.setProperty("--os-accent-bg", tokens.accentBg);
  root.style.setProperty("--os-accent-fg", tokens.accentFg);
  root.style.setProperty("--os-muted-fg", tokens.mutedFg);
  root.style.setProperty("--os-danger-bg", tokens.dangerBg);
  root.style.setProperty("--os-success-bg", tokens.successBg);
  root.style.setProperty("--os-warning-bg", tokens.warningBg);
  root.style.colorScheme = tokens.scheme;
  root.dataset.themeScheme = tokens.scheme;

  // Keep root backing store opaque whenever opacity is 100% so the GPU compositor can skip alpha blending
  const opaqueBg = opacity < 0.995 ? "transparent" : tokens.windowBg;
  root.style.backgroundColor = opaqueBg;
  if (document.body) {
    document.body.style.backgroundColor = opaqueBg;
  }
}

export function applyUiPreferences(settings: AppSettings): void {
  const root = document.documentElement;

  // Font override (app bundled Plus Jakarta Sans / native OS system / custom font family)
  let fontStack =
    '"Plus Jakarta Sans Variable", "Plus Jakarta Sans", system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
  if (settings.fontMode === "system") {
    fontStack =
      'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Adwaita Sans", "Noto Sans", sans-serif';
  } else if (
    settings.fontMode === "custom" &&
    settings.customFontFamily.trim().length > 0
  ) {
    const clean = settings.customFontFamily.trim().replace(/["';<>]/g, "");
    fontStack = `"${clean}", "Plus Jakarta Sans Variable", system-ui, sans-serif`;
  }
  root.style.setProperty("--app-font-family", fontStack);

  // Unified even-pixel corner roundness scale across all controls, pills, cards & modals
  const [xs, sm, md, lg, xl, x2, pillOuter, pillInner] =
    ROUNDNESS_MAP[settings.uiRoundness] ?? ROUNDNESS_MAP.default;
  root.style.setProperty("--ui-radius-xs", `${xs}px`);
  root.style.setProperty("--ui-radius-sm", `${sm}px`);
  root.style.setProperty("--ui-radius-md", `${md}px`);
  root.style.setProperty("--ui-radius-lg", `${lg}px`);
  root.style.setProperty("--ui-radius-xl", `${xl}px`);
  root.style.setProperty("--ui-radius-2xl", `${x2}px`);
  root.style.setProperty("--ui-radius-pill-outer", `${pillOuter}px`);
  root.style.setProperty("--ui-radius-pill-inner", `${pillInner}px`);

  // Display Scaling (Auto responsive 720p..4K via CSS media queries, or manual integer root px)
  const scale = settings.uiScale || "auto";
  if (scale === "auto") {
    root.style.removeProperty("font-size");
  } else {
    const px = SCALE_ROOT_PX[scale] ?? 16;
    root.style.fontSize = `${px}px`;
  }
}
