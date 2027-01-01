export type LibraryLayoutMode =
  | "comfortable"
  | "compact"
  | "large"
  | "poster"
  | "detailed"
  | "list";

export interface LibraryRowWindow {
  startRow: number;
  endRow: number; // inclusive
  totalRows: number;
  startIdx: number;
  endIdx: number; // exclusive
  topSpacerPx: number;
  bottomSpacerPx: number;
  totalHeightPx: number;
}

/**
 * Matches the exact Tailwind responsive grid breakpoints in LibraryView so
 * virtualized row slicing always aligns cleanly to column 0.
 */
export function getLibraryGridColumns(
  layout: LibraryLayoutMode,
  viewportWidth: number
): number {
  if (layout === "list") return 1;
  if (layout === "detailed") {
    if (viewportWidth >= 1536) return 3;
    if (viewportWidth >= 1024) return 2;
    return 1;
  }
  if (layout === "poster") {
    if (viewportWidth >= 1960) return 7;
    if (viewportWidth >= 1536) return 6;
    if (viewportWidth >= 1280) return 5;
    if (viewportWidth >= 1024) return 4;
    if (viewportWidth >= 640) return 3;
    return 2;
  }
  if (layout === "compact") {
    if (viewportWidth >= 1960) return 8;
    if (viewportWidth >= 1280) return 7;
    if (viewportWidth >= 1024) return 6;
    if (viewportWidth >= 768) return 5;
    if (viewportWidth >= 640) return 4;
    return 3;
  }
  if (layout === "large") {
    if (viewportWidth >= 1850) return 4;
    if (viewportWidth >= 1024) return 3;
    if (viewportWidth >= 640) return 2;
    return 1;
  }
  // comfortable (default)
  if (viewportWidth >= 1960) return 6;
  if (viewportWidth >= 1280) return 5;
  if (viewportWidth >= 1024) return 4;
  if (viewportWidth >= 640) return 3;
  return 2;
}

export function getLibraryGridGapPx(layout: LibraryLayoutMode): number {
  if (layout === "list") return 0;
  if (layout === "large") return 24;
  if (layout === "comfortable") return 18;
  if (layout === "compact") return 14;
  return 16; // poster & detailed
}

export function estimateLibraryRowStride(
  layout: LibraryLayoutMode,
  containerWidth: number,
  cols: number
): number {
  if (layout === "list") return 62;
  if (layout === "detailed") return 190;
  const gap = getLibraryGridGapPx(layout);
  const safeCols = Math.max(1, cols);
  const colW = Math.max(100, (containerWidth - gap * (safeCols - 1)) / safeCols);
  const coverH = colW * 1.5;
  if (layout === "poster") return Math.round(coverH + gap);
  if (layout === "compact") return Math.round(coverH + 82 + gap);
  if (layout === "large") return Math.round(coverH + 124 + gap);
  return Math.round(coverH + 96 + gap);
}

/**
 * Pure row-window computation for LibraryView virtualization.
 * Keeps only visible rows + overscan mounted in the DOM (typically ~20-35 cards)
 * while maintaining exact scrollbar height via top/bottom spacers.
 */
export function computeLibraryRowWindow(
  totalItems: number,
  cols: number,
  rowStride: number,
  scrollTop: number,
  gridOffsetTop: number,
  viewportHeight: number,
  overscanRows = 3
): LibraryRowWindow {
  if (totalItems <= 0) {
    return {
      startRow: 0,
      endRow: -1,
      totalRows: 0,
      startIdx: 0,
      endIdx: 0,
      topSpacerPx: 0,
      bottomSpacerPx: 0,
      totalHeightPx: 0,
    };
  }
  const safeCols = Math.max(1, cols);
  const totalRows = Math.ceil(totalItems / safeCols);
  const totalHeightPx = Math.round(totalRows * Math.max(0, rowStride));

  if (viewportHeight <= 0 || rowStride <= 0) {
    return {
      startRow: 0,
      endRow: totalRows - 1,
      totalRows,
      startIdx: 0,
      endIdx: totalItems,
      topSpacerPx: 0,
      bottomSpacerPx: 0,
      totalHeightPx,
    };
  }

  const relTop = Math.max(0, scrollTop - gridOffsetTop);
  const relBottom = Math.max(0, scrollTop + viewportHeight - gridOffsetTop);

  const firstVisibleRow = Math.floor(relTop / rowStride);
  const lastVisibleRow = Math.floor(relBottom / rowStride);

  const startRow = Math.max(0, Math.min(totalRows - 1, firstVisibleRow - overscanRows));
  const endRow = Math.min(
    totalRows - 1,
    Math.max(firstVisibleRow, lastVisibleRow) + overscanRows
  );

  return {
    startRow,
    endRow,
    totalRows,
    startIdx: startRow * safeCols,
    endIdx: Math.min(totalItems, (endRow + 1) * safeCols),
    topSpacerPx: Math.round(startRow * rowStride),
    bottomSpacerPx: Math.round(Math.max(0, totalRows - 1 - endRow) * rowStride),
    totalHeightPx,
  };
}

/**
 * Returns a VRAM-friendly cover URL sized for library grid/list thumbnails:
 * - AniList CDN: uses `/cover/medium/` (230x326, ~0.3 MB RGBA) instead of `/large/` or `/extraLarge/` (1.2-4.8 MB RGBA)
 *   for dense layouts, keeping `/large/` only for the `large` showcase layout.
 * - Koosuto media proxy (`/remote`): requests Rust-side downscaled & disk-cached thumbnails (`&thumb=240|360|480`)
 *   so 2000x3000px Suwayomi covers (~24 MB VRAM each) shrink to <0.8 MB VRAM each.
 */
export function getLibraryCoverUrl(
  url: string | null | undefined,
  layout: LibraryLayoutMode
): string | null | undefined {
  if (!url) return url;

  if (
    layout !== "large" &&
    url.includes("anilistcdn/media/manga/cover/")
  ) {
    return url
      .replace("/cover/extraLarge/", "/cover/medium/")
      .replace("/cover/large/", "/cover/medium/");
  }

  if (
    (url.startsWith("koosuto-media://") ||
      url.startsWith("http://koosuto-media.localhost/")) &&
    url.includes("/remote?") &&
    !url.includes("thumb=")
  ) {
    const targetW =
      layout === "list" || layout === "compact"
        ? 240
        : layout === "large"
          ? 480
          : 360;
    return `${url}&thumb=${targetW}`;
  }

  return url;
}
