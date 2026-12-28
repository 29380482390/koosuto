import type { AppSettings, LibraryEntry } from "@/api/commands";

export interface ReaderPreset {
  id: string;
  name: string;
  description: string;
  patch: Partial<AppSettings>;
}

export interface LayoutPreset {
  id: string;
  name: string;
  description: string;
  patch: Partial<AppSettings>;
}

export const READER_PRESETS: ReaderPreset[] = [
  {
    id: "webtoon-scroll",
    name: "Webtoon / Scroll (Zero Gap)",
    description: "Continuous scroll down, 65% centered width, 0px gap, pure black.",
    patch: {
      readerDefaultMode: "long-strip",
      readerStripWidthPct: 65,
      readerPageGapPx: 0,
      readerBackdrop: "#000000",
      readerBrightness: 100,
      readerContrast: 100,
      readerWarmth: 0,
      readerCropMarginPct: 0,
    },
  },
  {
    id: "manga-scroll",
    name: "Classic Manga Scroll",
    description: "Scroll down, 78% width, crisp 8px page gap, dark slate backdrop.",
    patch: {
      readerDefaultMode: "long-strip",
      readerStripWidthPct: 78,
      readerPageGapPx: 8,
      readerBackdrop: "#111318",
      readerBrightness: 100,
      readerContrast: 104,
      readerWarmth: 0,
      readerCropMarginPct: 0,
    },
  },
  {
    id: "widescreen-spread",
    name: "Widescreen Dual-Page",
    description: "2-page spread (Right = Next), Fit Height, cover offset ON.",
    patch: {
      readerDefaultMode: "spread-ltr",
      readerDefaultZoom: "fit-height",
      readerCoverOffset: true,
      readerBackdrop: "#000000",
      readerBrightness: 100,
      readerContrast: 100,
      readerWarmth: 0,
    },
  },
  {
    id: "night-warm",
    name: "Night Reading (Warm)",
    description: "Easy-on-the-eyes warm tint, 85% brightness, 72% scroll width.",
    patch: {
      readerDefaultMode: "long-strip",
      readerStripWidthPct: 72,
      readerPageGapPx: 4,
      readerBackdrop: "#0a0a0c",
      readerBrightness: 85,
      readerContrast: 98,
      readerWarmth: 22,
    },
  },
];

export const LAYOUT_PRESETS: LayoutPreset[] = [
  {
    id: "visual-grid",
    name: "Visual Grid (Default)",
    description: "Balanced covers, Continue Reading shelf, badges & progress bars.",
    patch: {
      libraryLayout: "comfortable",
      showContinueShelf: true,
      showCountryBadges: true,
      showProgressBars: true,
    },
  },
  {
    id: "cover-wall",
    name: "Cover Wall (Borderless)",
    description:
      "Full-bleed poster art with soft bottom title vignette and zero footer clutter.",
    patch: {
      libraryLayout: "poster",
      showContinueShelf: true,
      showCountryBadges: true,
      showProgressBars: true,
    },
  },
  {
    id: "wide-cards",
    name: "Wide Cards (Editorial)",
    description:
      "Spacious horizontal cards with subtitles, progress bar, source & quick actions.",
    patch: {
      libraryLayout: "detailed",
      showContinueShelf: true,
      showCountryBadges: true,
      showProgressBars: true,
    },
  },
  {
    id: "compact-shelf",
    name: "Compact Shelf (Large Library)",
    description: "Dense cover grid ideal for 200+ AniList titles, minimal chrome.",
    patch: {
      libraryLayout: "compact",
      showContinueShelf: true,
      showCountryBadges: false,
      showProgressBars: true,
    },
  },
  {
    id: "showcase",
    name: "Large Showcase",
    description: "Bigger high-art cover cards with full metadata.",
    patch: {
      libraryLayout: "large",
      showContinueShelf: true,
      showCountryBadges: true,
      showProgressBars: true,
    },
  },
  {
    id: "minimal-list",
    name: "Minimalist List",
    description: "Ultra-fast compact rows with chapter progress & source info.",
    patch: {
      libraryLayout: "list",
      showContinueShelf: true,
      showCountryBadges: true,
      showProgressBars: true,
    },
  },
];

export function pickEntryTitle(
  entry: Pick<LibraryEntry, "titleRomaji" | "titleEnglish" | "titleNative">,
  lang: string | undefined
): string {
  if (lang === "romaji") return entry.titleRomaji;
  if (lang === "native") {
    return entry.titleNative || entry.titleRomaji;
  }
  return entry.titleEnglish || entry.titleRomaji;
}
