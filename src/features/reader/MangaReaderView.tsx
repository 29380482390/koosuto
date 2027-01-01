import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useCallback,
} from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  Maximize2,
  Minimize2,
  SlidersHorizontal,
  Play,
  Pause,
  CheckCircle2,
  Loader2,
  BookOpen,
  List,
  Library,
  Sparkles,
  Save,
  Bookmark,
  Trash2,
  Star,
  ZoomIn,
  GalleryHorizontalEnd,
  Scissors,
  Copy,
  Download,
  Moon,
  FlaskConical,
  Wand2,
} from "lucide-react";
import {
  api,
  type AppSettings,
  type LibraryEntry,
  type NormalizedChapter,
  type PageBookmark,
  type UpscalerProgressEvent,
  type UpscalerStatus,
} from "@/api/commands";
import {
  clearUpscalerMemoryCache,
  upscaleMangaPage,
  type ShaderStrength,
  type UpscaleMode,
  type UpscaledPageResult,
} from "@/utils/mangaUpscaler";
import { READER_PRESETS } from "@/presets";
import {
  formatKeyLabel,
  keyMatches,
  resolveKeybinds,
} from "@/keybinds";
import { detectScannerMargins, type TrimInsets } from "@/utils/autoTrim";

export type ReaderMode =
  | "long-strip"
  | "single-rtl"
  | "single-ltr"
  | "spread-rtl"
  | "spread-ltr";

type ZoomMode = "fit-width" | "fit-height" | "original";

export interface ReaderSession {
  entry: LibraryEntry | null;
  title: string;
  providerType: "suwayomi" | "local";
  sourceId: string;
  sourceName: string;
  /** Chapters ordered descending (index 0 = newest, last index = Ch. 1) */
  chapters: NormalizedChapter[];
  chapterIndex: number;
  initialPage?: number;
}

interface MangaReaderViewProps {
  session: ReaderSession;
  settings: AppSettings;
  onClose: () => void;
  onOpenChapterList?: () => void;
  onUpdateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  onLibraryUpdated: () => Promise<void>;
}

export interface PagePixelMetrics {
  width: number;
  height: number;
  pixels: number;
}

/**
 * Pixel-budgeted sliding window for Long-Strip mode:
 * Keeps normal manga mounted across [-2..+3] pages (~36 MB RGBA) while capping massive
 * 16,000px webtoon strips to [-1..+1] (~175 MB instead of 1.1+ GB!).
 */
export function computeLongStripWindow(
  pageCount: number,
  currentPage: number,
  pageMetrics: Record<number, PagePixelMetrics>
): { start: number; end: number } {
  if (pageCount <= 0) return { start: 0, end: -1 };
  const AHEAD_PIXEL_BUDGET = 26_000_000;
  const BEHIND_PIXEL_BUDGET = 18_000_000;
  const DEFAULT_PAGE_PIXELS = 2_000_000;
  const MAX_AHEAD = 3;
  const MAX_BEHIND = 2;

  const clamped = Math.max(0, Math.min(pageCount - 1, currentPage));
  const estPixels = (i: number) =>
    pageMetrics[i]?.pixels ?? DEFAULT_PAGE_PIXELS;

  let end = Math.min(pageCount - 1, clamped + 1);
  let aheadPixels = end > clamped ? estPixels(end) : 0;
  while (
    end + 1 < pageCount &&
    end - clamped < MAX_AHEAD &&
    aheadPixels + estPixels(end + 1) <= AHEAD_PIXEL_BUDGET
  ) {
    end += 1;
    aheadPixels += estPixels(end);
  }

  let start = Math.max(0, clamped - 1);
  let behindPixels = start < clamped ? estPixels(start) : 0;
  while (
    start - 1 >= 0 &&
    clamped - start < MAX_BEHIND &&
    behindPixels + estPixels(start - 1) <= BEHIND_PIXEL_BUDGET
  ) {
    start -= 1;
    behindPixels += estPixels(start);
  }

  return { start, end };
}

export interface SlotBounds {
  top: number;
  bottom: number;
}

/**
 * Containment-first O(log N) lookup for Long-Strip page tracking.
 * A page slot ALWAYS owns `targetY` whenever `top <= targetY <= bottom` — a shorter
 * or unloaded neighbor's center can never steal `currentPage` from a tall webtoon strip.
 */
export function findLongStripPageAtY(
  slots: SlotBounds[],
  targetY: number
): number {
  const n = slots.length;
  if (n === 0) return 0;
  if (targetY <= slots[0].top) return 0;
  if (targetY >= slots[n - 1].bottom) return n - 1;

  let lo = 0;
  let hi = n - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const { top, bottom } = slots[mid];
    if (targetY < top) {
      hi = mid - 1;
    } else if (targetY > bottom) {
      lo = mid + 1;
    } else {
      return mid;
    }
  }

  // `targetY` landed inside a vertical gap between `slots[hi]` and `slots[lo]`:
  // keep the preceding page until `targetY` crosses closer to the next page's top.
  const prevIdx = Math.max(0, Math.min(n - 1, hi));
  const nextIdx = Math.max(0, Math.min(n - 1, lo));
  if (prevIdx === nextIdx) return prevIdx;
  const distPrev = Math.abs(targetY - slots[prevIdx].bottom);
  const distNext = Math.abs(slots[nextIdx].top - targetY);
  return distNext < distPrev ? nextIdx : prevIdx;
}

function resolveInitialMode(
  entry: LibraryEntry | null,
  settings: AppSettings
): ReaderMode {
  if (
    entry?.readerModeOverride &&
    [
      "long-strip",
      "single-rtl",
      "single-ltr",
      "spread-rtl",
      "spread-ltr",
    ].includes(entry.readerModeOverride)
  ) {
    return entry.readerModeOverride as ReaderMode;
  }
  return settings.readerDefaultMode || "long-strip";
}

export function MangaReaderView({
  session,
  settings,
  onClose,
  onOpenChapterList,
  onUpdateSettings,
  onLibraryUpdated,
}: MangaReaderViewProps) {
  const [chapterIdx, setChapterIdx] = useState(session.chapterIndex);
  const [pages, setPages] = useState<string[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [mode, setMode] = useState<ReaderMode>(() =>
    resolveInitialMode(session.entry, settings)
  );
  const [zoom, setZoom] = useState<ZoomMode>(settings.readerDefaultZoom);
  const [stripWidthPct, setStripWidthPct] = useState(
    settings.readerStripWidthPct
  );
  const [pageGapPx, setPageGapPx] = useState(settings.readerPageGapPx);
  const [coverOffset, setCoverOffset] = useState(settings.readerCoverOffset);
  const [autoScroll, setAutoScroll] = useState(false);
  const [autoScrollSpeed, setAutoScrollSpeed] = useState(1.5); // 0.5x..5.0x (1x = 75px/s, display-refresh independent)

  // Page/Panel Bookmarks (SQLite portable)
  const [bookmarks, setBookmarks] = useState<PageBookmark[]>([]);
  const [showBookmarks, setShowBookmarks] = useState(false);
  const [bookmarkNote, setBookmarkNote] = useState("");
  const [savingBookmark, setSavingBookmark] = useState(false);

  // Image adjustments initialized from global settings
  const [brightness, setBrightness] = useState(settings.readerBrightness);
  const [contrast, setContrast] = useState(settings.readerContrast);
  const [warmth, setWarmth] = useState(settings.readerWarmth);
  const [cropMarginPct, setCropMarginPct] = useState(
    settings.readerCropMarginPct
  );
  const [backdrop, setBackdrop] = useState(settings.readerBackdrop);
  const [ambientBackdrop, setAmbientBackdrop] = useState(false);
  const [ambientColor, setAmbientColor] = useState<string | null>(null);
  const [splitWideSpreads, setSplitWideSpreads] = useState(false);

  // Smart White-Page Dimming (opt-in B&W night reading, preserves color art)
  const [whiteDimEnabled, setWhiteDimEnabled] = useState(
    settings.readerWhiteDimEnabled ?? false
  );
  const [whiteDimStrength, setWhiteDimStrength] = useState(
    settings.readerWhiteDimStrength ?? 24
  );
  const [whiteDimTint, setWhiteDimTint] = useState<"warm" | "neutral" | "sepia">(
    settings.readerWhiteDimTint ?? "warm"
  );

  // Experimental Edge-Detection Auto-Trim Scanner Margins (opt-in)
  const [autoTrimMargins, setAutoTrimMargins] = useState(
    settings.experimentalAutoTrimMargins ?? false
  );
  const [trimMap, setTrimMap] = useState<Record<number, TrimInsets>>({});

  // Per-Manga Upscaler ("off" | "crisp" GPU shader | "ai" Real-CUGAN Vulkan 2x)
  const [upscaleMode, setUpscaleMode] = useState<UpscaleMode>(
    () => (session.entry?.upscaleMode as UpscaleMode | undefined) ?? "off"
  );
  const [upscalerStatus, setUpscalerStatus] = useState<UpscalerStatus | null>(
    null
  );
  const [upscalerInstalling, setUpscalerInstalling] = useState(false);
  const [upscalerProgress, setUpscalerProgress] =
    useState<UpscalerProgressEvent | null>(null);
  const [upscaledPages, setUpscaledPages] = useState<
    Record<number, UpscaledPageResult>
  >({});
  const upscaledPagesRef = useRef<Record<number, UpscaledPageResult>>({});
  const [upscalingActiveIdx, setUpscalingActiveIdx] = useState<number | null>(
    null
  );
  const [compareOriginal, setCompareOriginal] = useState(false);

  // Interactive Panel Crop Box & End-of-Chapter Card (Paged/Spread) + Last Sync Status
  const [cropMode, setCropMode] = useState(false);
  const [cropDragStart, setCropDragStart] = useState<{ x: number; y: number } | null>(null);
  const [cropRect, setCropRect] = useState<{
    x: number;
    y: number;
    w: number;
    h: number;
  } | null>(null);
  const [showPagedEndCard, setShowPagedEndCard] = useState(false);
  const [lastSyncStatus, setLastSyncStatus] = useState<string | null>(null);
  const [scrubberHover, setScrubberHover] = useState<{
    pageIdx: number;
    leftPct: number;
  } | null>(null);

  // Active Reading-Time Tracker refs (pauses automatically after 60s idle or when window hidden)
  const lastActivityRef = useRef<number>(Date.now());
  const activeSecsRef = useRef<number>(0);
  const pagesTurnedRef = useRef<number>(0);
  const lastCountedPageRef = useRef<number>(0);

  // Hold-to-Zoom Loupe (Hold Z or Middle-Click over any page image)
  const [loupeActive, setLoupeActive] = useState(false);
  const [loupeState, setLoupeState] = useState<{
    src: string;
    x: number;
    y: number;
    bgX: number;
    bgY: number;
    bgW: number;
    bgH: number;
  } | null>(null);

  // Finish-Series AniList Rating Prompt state
  const [finishRating, setFinishRating] = useState<number>(
    Math.round(session.entry?.score ?? 0)
  );
  const [finishRatingSaved, setFinishRatingSaved] = useState(false);
  const [savingFinishRating, setSavingFinishRating] = useState(false);

  // HUD stays completely hidden while reading/scrolling; reveal only via top/bottom edge hover, click, or M/Tab
  const [hudPinned, setHudPinned] = useState(false);
  const [edgeHover, setEdgeHover] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showFilmstrip, setShowFilmstrip] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const filmstripRef = useRef<HTMLDivElement | null>(null);
  const [currentPage, setCurrentPage] = useState(0);
  const [wideFlags, setWideFlags] = useState<Record<number, boolean>>({});
  const [syncBadge, setSyncBadge] = useState<string | null>(null);
  const [savedDefaultToast, setSavedDefaultToast] = useState(false);

  const syncedChaptersRef = useRef<Set<string>>(new Set());
  const stripContainerRef = useRef<HTMLDivElement | null>(null);
  const pageRefs = useRef<Record<number, HTMLImageElement | null>>({});
  const pageSlotRefs = useRef<Record<number, HTMLElement | null>>({});
  const pageMetricsRef = useRef<
    Record<number, { width: number; height: number; pixels: number }>
  >({});
  const [metricsTick, setMetricsTick] = useState(0);
  const [stripViewportWidth, setStripViewportWidth] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerWidth : 1280
  );
  const [filmstripCenterIdx, setFilmstripCenterIdx] = useState(0);
  const preloadPoolRef = useRef<HTMLImageElement[]>([]);
  const scrollRafRef = useRef<number | null>(null);
  const syncBadgeTimerRef = useRef<number | null>(null);
  const pendingResumePageRef = useRef<number | null>(
    session.initialPage ?? null
  );
  const pendingInitialAnchorRef = useRef<{
    chapterId: string;
    targetPage: number;
    targetLoaded: boolean;
    prevLoaded: boolean;
  } | null>(null);
  const historyTimerRef = useRef<number | null>(null);
  const pendingHistory = useRef<(() => void) | null>(null);
  const historyWrite = useRef<Promise<void> | null>(null);
  const loadedChapter = useRef<string | null>(null);
  const highestProgress = useRef(session.entry?.progress ?? 0);

  const hudVisible =
    hudPinned || edgeHover || showSettings || showBookmarks || showFilmstrip;
  const keybinds = useMemo(
    () => resolveKeybinds(settings.readerKeybinds),
    [settings.readerKeybinds]
  );

  const chapter = session.chapters[chapterIdx];
  const nextChapter = chapterIdx > 0 ? session.chapters[chapterIdx - 1] : null;
  const hasNextChapter = chapterIdx > 0;
  const hasPrevChapter = chapterIdx < session.chapters.length - 1;
  const isRtl = mode === "single-rtl" || mode === "spread-rtl";

  // Build smart double-page spread groups: wide landscape images always render solo & centered
  const spreads = useMemo(() => {
    if (mode !== "spread-rtl" && mode !== "spread-ltr") {
      return pages.map((_, i) => [i]);
    }
    const groups: number[][] = [];
    let i = 0;
    while (i < pages.length) {
      if (i === 0 && coverOffset) {
        groups.push([0]);
        i += 1;
        continue;
      }
      if (wideFlags[i]) {
        groups.push([i]);
        i += 1;
        continue;
      }
      if (i + 1 < pages.length && !wideFlags[i + 1]) {
        groups.push([i, i + 1]);
        i += 2;
      } else {
        groups.push([i]);
        i += 1;
      }
    }
    return groups;
  }, [pages, mode, coverOffset, wideFlags]);

  const currentSpreadIdx = useMemo(() => {
    const idx = spreads.findIndex((g) => g.includes(currentPage));
    return idx >= 0 ? idx : 0;
  }, [spreads, currentPage]);

  // Load current chapter pages + exact page resume + background preload next chapter
  useEffect(() => {
    if (!chapter) return;
    let active = true;
    loadedChapter.current = null;
    pendingInitialAnchorRef.current = null;
    setLoading(true);
    setError(null);
    setPages([]);
    setWideFlags({});
    setTrimMap({});
    upscaledPagesRef.current = {};
    setUpscaledPages({});
    clearUpscalerMemoryCache();
    api.trimProcessMemory().catch(() => {});
    setUpscalingActiveIdx(null);
    setShowPagedEndCard(false);
    setLastSyncStatus(null);
    pageRefs.current = {};
    pageSlotRefs.current = {};
    pageMetricsRef.current = {};
    setMetricsTick((t) => t + 1);

    const resolveResumePage = async (): Promise<number> => {
      if (pendingResumePageRef.current !== null) {
        const p = pendingResumePageRef.current;
        pendingResumePageRef.current = null;
        return p;
      }
      if (session.entry) {
        const saved = await api
          .getChapterResumePage(session.entry.id, chapter.id)
          .catch(() => null);
        if (saved !== null) return saved;
      }
      return chapter.isRead ? 0 : chapter.lastPageRead ?? 0;
    };

    Promise.all([
      api.fetchChapterPages(
        session.providerType,
        chapter.id,
        session.entry?.id ?? null
      ),
      resolveResumePage(),
    ])
      .then(([urls, resumeIdx]) => {
        if (!active) return;
        const clamped = Math.min(
          Math.max(0, urls.length - 1),
          Math.max(0, resumeIdx)
        );
        loadedChapter.current = chapter.id;
        pendingInitialAnchorRef.current =
          urls.length > 0
            ? {
                chapterId: chapter.id,
                targetPage: clamped,
                targetLoaded: false,
                prevLoaded: clamped === 0,
              }
            : null;
        setPages(urls);
        setCurrentPage(clamped);
        setLoading(false);

        // Background pre-warm next N unread chapters directly into Rust's ./data/cache/
        // disk cache (zero WebKit RGBA bitmap decode overhead!)
        const chaptersAhead = Math.max(1, settings.autoPreloadNextChapters ?? 0);
        for (let offset = 1; offset <= chaptersAhead; offset++) {
          const targetIdx = chapterIdx - offset;
          if (targetIdx < 0) break;
          const nextCh = session.chapters[targetIdx];
          api
            .fetchChapterPages(
              session.providerType,
              nextCh.id,
              session.entry?.id ?? null
            )
            .then((nextUrls) => {
              const limit = offset === 1 ? 4 : 2;
              const toWarm = nextUrls.slice(0, limit);
              if (toWarm.length > 0) {
                api.prefetchMediaUrls(toWarm).catch(() => {});
              }
            })
            .catch(() => {});
        }
      })
      .catch((err) => {
        if (!active) return;
        setError(String(err));
        setLoading(false);
      });

    return () => {
      active = false;
    };
  }, [chapter?.id, chapterIdx, session.providerType, session.entry?.id]);

  // Immediately anchor initial scroll position right after the strip mounts
  // so slow-loading chapters NEVER start at the bottom and resumes land cleanly at the page top.
  useLayoutEffect(() => {
    if (loading || mode !== "long-strip" || pages.length === 0) return;
    const anchor = pendingInitialAnchorRef.current;
    const container = stripContainerRef.current;
    if (!anchor || anchor.chapterId !== chapter?.id || !container) return;

    if (anchor.targetPage <= 0) {
      container.scrollTop = 0;
    } else {
      const slot = pageSlotRefs.current[anchor.targetPage];
      if (slot) {
        container.scrollTop = slot.offsetTop;
      }
    }
  }, [loading, chapter?.id, mode, pages.length]);

  // Track strip viewport width so unloaded placeholder heights stay exact on resize
  useEffect(() => {
    const el = stripContainerRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    setStripViewportWidth(el.clientWidth || window.innerWidth);
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (w && w > 0) setStripViewportWidth(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [mode]);

  // Pixel-budgeted sliding window for Long-Strip mode
  const longStripWindow = useMemo(
    () =>
      computeLongStripWindow(
        pages.length,
        currentPage,
        pageMetricsRef.current
      ),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [currentPage, pages.length, metricsTick]
  );

  // Estimate placeholder height for unloaded Long-Strip slots (exact for previously loaded pages)
  const effectiveStripPx = Math.max(
    240,
    Math.min(stripViewportWidth, (stripViewportWidth * stripWidthPct) / 100)
  );
  const defaultPlaceholderHeight = useMemo(() => {
    const heights = Object.values(pageMetricsRef.current).map((m) =>
      Math.round(effectiveStripPx * (m.height / Math.max(1, m.width)))
    );
    if (heights.length === 0) return Math.round(effectiveStripPx * 1.45);
    heights.sort((a, b) => a - b);
    const med = heights[Math.floor(heights.length / 2)];
    return Math.max(420, Math.min(2400, med));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [effectiveStripPx, metricsTick]);

  // Background preload upcoming pages in current chapter:
  // - Long-strip: DOM window already mounts [start..end]; warm further pages directly into
  //   Rust's disk cache with ZERO duplicate WebKit `new Image()` bitmap allocations!
  // - Single / Spread: keep only 2 instant `new Image()` flips in WebKit and disk-warm the rest.
  useEffect(() => {
    if (pages.length === 0) return;
    const count = Math.max(2, settings.readerPreloadPages || 5);

    if (mode === "long-strip") {
      const diskStart = longStripWindow.end + 1;
      const diskEnd = Math.min(pages.length - 1, diskStart + count - 1);
      if (diskStart <= diskEnd) {
        api.prefetchMediaUrls(pages.slice(diskStart, diskEnd + 1)).catch(() => {});
      }
      return;
    }

    const pool: HTMLImageElement[] = [];
    const domPreloadCount = Math.min(2, count);
    for (
      let i = currentPage + 1;
      i <= Math.min(pages.length - 1, currentPage + domPreloadCount);
      i++
    ) {
      const img = new Image();
      img.decoding = "async";
      img.src = pages[i];
      pool.push(img);
    }
    preloadPoolRef.current = pool;

    const diskStart = currentPage + domPreloadCount + 1;
    const diskEnd = Math.min(pages.length - 1, currentPage + count);
    if (diskStart <= diskEnd) {
      api.prefetchMediaUrls(pages.slice(diskStart, diskEnd + 1)).catch(() => {});
    }

    return () => {
      for (const img of pool) {
        img.src = "";
      }
      if (preloadPoolRef.current === pool) {
        preloadPoolRef.current = [];
      }
    };
  }, [currentPage, pages, settings.readerPreloadPages, mode, longStripWindow.end]);

  // Load bookmarks for this manga so we can highlight bookmarked pages & jump between them
  const loadBookmarks = useCallback(async () => {
    try {
      const list = await api.listPageBookmarks(session.entry?.id ?? null);
      setBookmarks(
        session.entry
          ? list
          : list.filter((b) => b.sourceId === session.sourceId && b.mangaTitle === session.title)
      );
    } catch {
      // ignore
    }
  }, [session.entry?.id, session.sourceId, session.title]);

  useEffect(() => {
    loadBookmarks();
  }, [loadBookmarks]);

  const currentPageBookmark = useMemo(
    () =>
      bookmarks.find(
        (b) => b.chapterId === chapter?.id && b.pageIndex === currentPage
      ) ?? null,
    [bookmarks, chapter?.id, currentPage]
  );

  const showToast = useCallback((msg: string) => {
    setSyncBadge(msg);
    if (syncBadgeTimerRef.current) {
      window.clearTimeout(syncBadgeTimerRef.current);
    }
    syncBadgeTimerRef.current = window.setTimeout(() => setSyncBadge(null), 3000);
  }, []);

  const handleSaveCurrentBookmark = useCallback(
    async (noteText: string) => {
      if (!chapter || pages.length === 0) return;
      setSavingBookmark(true);
      try {
        await api.upsertPageBookmark({
          entryId: session.entry?.id ?? null,
          mangaTitle: session.title,
          coverUrl: session.entry?.coverUrl ?? null,
          providerType: session.providerType,
          sourceId: session.sourceId,
          sourceName: session.sourceName,
          mangaId: session.entry?.binding?.mangaId ?? chapter.mangaId,
          chapterId: chapter.id,
          chapterTitle: chapter.rawName,
          chapterNumber: chapter.chapterNumber,
          pageIndex: currentPage,
          totalPages: pages.length,
          note: noteText,
        });
        await loadBookmarks();
        showToast(`Bookmarked Page ${currentPage + 1}`);
      } catch {
        // ignore
      } finally {
        setSavingBookmark(false);
      }
    },
    [
      chapter,
      pages.length,
      session,
      currentPage,
      loadBookmarks,
      showToast,
    ]
  );

  const handleQuickToggleBookmark = useCallback(() => {
    setShowSettings(false);
    setBookmarkNote(currentPageBookmark?.note ?? "");
    if (!currentPageBookmark) {
      // Save immediately on first press so 1-tap `B` always bookmarks right away,
      // and open the compact note box if user wants to add a panel note.
      handleSaveCurrentBookmark("").catch(() => {});
    }
    setShowBookmarks((v) => !v);
  }, [currentPageBookmark, handleSaveCurrentBookmark]);

  // Discord Rich Presence live update (strictly skips Incognito / Private / 18+ titles!)
  useEffect(() => {
    if (!settings.discordRpcEnabled || !chapter || pages.length === 0) return;
    const isPrivateOrAdult = Boolean(
      settings.incognitoMode ||
        session.entry?.privateMode ||
        session.entry?.isAdult
    );
    const chLabel =
      chapter.chapterNumber !== null
        ? `Ch. ${chapter.chapterNumber}`
        : chapter.rawName;
    const timer = window.setTimeout(() => {
      api
        .setDiscordPresence({
          details: session.title,
          activityState: `${chLabel} · Page ${currentPage + 1} / ${pages.length}`,
          largeImage: session.entry?.coverUrl ?? null,
          isPrivateOrAdult,
        })
        .catch(() => {});
    }, 350);
    return () => window.clearTimeout(timer);
  }, [
    settings.discordRpcEnabled,
    settings.incognitoMode,
    session.title,
    session.entry?.coverUrl,
    session.entry?.privateMode,
    session.entry?.isAdult,
    chapter?.id,
    chapter?.chapterNumber,
    chapter?.rawName,
    currentPage,
    pages.length,
  ]);

  // Active Reading-Time Tracker (counts active seconds while reading; auto-pauses after 60s idle or window hidden)
  useEffect(() => {
    const bump = () => {
      lastActivityRef.current = Date.now();
    };
    window.addEventListener("mousemove", bump, { passive: true });
    window.addEventListener("wheel", bump, { passive: true });
    window.addEventListener("keydown", bump);

    const flush = () => {
      const secs = activeSecsRef.current;
      const turned = pagesTurnedRef.current;
      if (secs > 0 || turned > 0) {
        activeSecsRef.current = 0;
        pagesTurnedRef.current = 0;
        api.recordReadingHeartbeat(secs, turned).catch(() => {});
      }
    };

    const tick = window.setInterval(() => {
      if (!document.hidden && Date.now() - lastActivityRef.current < 60_000) {
        activeSecsRef.current += 1;
      }
      if (activeSecsRef.current >= 30) {
        flush();
      }
    }, 1000);

    return () => {
      window.clearInterval(tick);
      window.removeEventListener("mousemove", bump);
      window.removeEventListener("wheel", bump);
      window.removeEventListener("keydown", bump);
      flush();
    };
  }, []);

  useEffect(() => {
    if (currentPage !== lastCountedPageRef.current) {
      lastCountedPageRef.current = currentPage;
      lastActivityRef.current = Date.now();
      pagesTurnedRef.current += 1;
    }
  }, [currentPage]);

  // Clear Discord presence, upscaler blob cache & hint OS allocator when leaving the reader
  useEffect(() => {
    return () => {
      api.clearDiscordPresence().catch(() => {});
      clearUpscalerMemoryCache();
      api.trimProcessMemory().catch(() => {});
    };
  }, []);

  // Load AI upscaler runtime status & listen for download progress
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    api
      .getUpscalerStatus()
      .then(setUpscalerStatus)
      .catch(() => {});
    api
      .onUpscalerProgress((ev) => setUpscalerProgress(ev))
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, []);

  // Hold `U` key to flash-compare Original vs. Upscaled page
  useEffect(() => {
    if (upscaleMode === "off") {
      setCompareOriginal(false);
      return;
    }
    const onDown = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement
      ) {
        return;
      }
      if (e.key === "u" || e.key === "U") {
        setCompareOriginal(true);
      }
    };
    const onUp = (e: KeyboardEvent) => {
      if (e.key === "u" || e.key === "U") {
        setCompareOriginal(false);
      }
    };
    const onBlur = () => setCompareOriginal(false);
    window.addEventListener("keydown", onDown);
    window.addEventListener("keyup", onUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onDown);
      window.removeEventListener("keyup", onUp);
      window.removeEventListener("blur", onBlur);
    };
  }, [upscaleMode]);

  const shaderStrength: ShaderStrength =
    (settings.upscalerShaderStrength as ShaderStrength | undefined) ??
    "balanced";
  const aiDenoise = settings.upscalerAiDenoise ?? "conservative";
  const maxUpscaleWidth = settings.upscalerMaxInputWidth ?? 1600;
  const aiInstalled = upscalerStatus?.installed ?? false;

  // Clear per-chapter upscaled map when mode or quality preset changes
  useEffect(() => {
    upscaledPagesRef.current = {};
    setUpscaledPages({});
    setUpscalingActiveIdx(null);
  }, [upscaleMode, shaderStrength, aiDenoise, maxUpscaleWidth, aiInstalled]);

  // Prioritized progressive upscaler: current page first, then next 2 pages, plus previous page
  useEffect(() => {
    if (upscaleMode === "off" || pages.length === 0) return;

    const controller = new AbortController();
    const candidates = [
      currentPage,
      currentPage + 1,
      currentPage + 2,
      currentPage - 1,
    ].filter((i) => i >= 0 && i < pages.length);

    let cancelled = false;
    (async () => {
      for (const idx of candidates) {
        if (cancelled || controller.signal.aborted) break;
        if (upscaledPagesRef.current[idx]) continue;
        setUpscalingActiveIdx(idx);
        const res = await upscaleMangaPage({
          pageUrl: pages[idx],
          mode: upscaleMode,
          shaderStrength,
          aiDenoise,
          maxInputWidth: maxUpscaleWidth,
          aiInstalled,
          signal: controller.signal,
        });
        if (cancelled || controller.signal.aborted) break;
        upscaledPagesRef.current[idx] = res;
        setUpscaledPages((prev) =>
          prev[idx] ? prev : { ...prev, [idx]: res }
        );
      }
      if (!cancelled) setUpscalingActiveIdx(null);
    })();

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [
    upscaleMode,
    pages,
    currentPage,
    shaderStrength,
    aiDenoise,
    maxUpscaleWidth,
    aiInstalled,
  ]);

  const getDisplayPageUrl = useCallback(
    (idx: number): string => {
      const orig = pages[idx];
      if (!orig || upscaleMode === "off" || compareOriginal) return orig;
      return upscaledPages[idx]?.url ?? orig;
    },
    [pages, upscaleMode, compareOriginal, upscaledPages]
  );

  const handleChangeUpscaleMode = useCallback(
    async (next: UpscaleMode) => {
      setUpscaleMode(next);
      if (session.entry) {
        try {
          await api.setEntryUpscaleMode(session.entry.id, next);
          onLibraryUpdated().catch(() => {});
        } catch {
          // ignore
        }
      }
      showToast(
        next === "off"
          ? "Upscaler off for this manga"
          : next === "crisp"
            ? "Crisp GPU 2× upscaler enabled · Hold U to compare"
            : aiInstalled
              ? "Real-CUGAN AI 2× enabled · Hold U to compare"
              : "AI 2× selected (using Crisp GPU until Real-CUGAN is installed)"
      );
    },
    [session.entry, onLibraryUpdated, showToast, aiInstalled]
  );

  const handleInstallAiUpscaler = useCallback(async () => {
    setUpscalerInstalling(true);
    try {
      const st = await api.installAiUpscaler();
      setUpscalerStatus(st);
      setUpscalerProgress(null);
      showToast("Real-CUGAN AI 2× installed!");
    } catch (err) {
      showToast(`AI install failed: ${String(err)}`);
    } finally {
      setUpscalerInstalling(false);
    }
  }, [showToast]);

  // Auto-center active page thumbnail whenever filmstrip opens or currentPage changes
  useEffect(() => {
    if (!showFilmstrip || !filmstripRef.current) return;
    setFilmstripCenterIdx(currentPage);
    const activeThumb = filmstripRef.current.querySelector<HTMLElement>(
      `[data-thumb-idx="${currentPage}"]`
    );
    activeThumb?.scrollIntoView({
      behavior: "smooth",
      inline: "center",
      block: "nearest",
    });
  }, [showFilmstrip, currentPage]);

  // Ambient Backdrop Color Sampling (gently tints backdrop to match current page's edge palette)
  useEffect(() => {
    if (!ambientBackdrop || pages.length === 0) {
      setAmbientColor(null);
      return;
    }
    const imgEl = pageRefs.current[currentPage];
    if (!imgEl || !imgEl.complete || imgEl.naturalWidth === 0) return;

    try {
      const canvas = document.createElement("canvas");
      canvas.width = 16;
      canvas.height = 16;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.drawImage(imgEl, 0, 0, 16, 16);
      const data = ctx.getImageData(0, 0, 16, 16).data;
      let r = 0;
      let g = 0;
      let b = 0;
      let count = 0;
      for (let i = 0; i < data.length; i += 4) {
        r += data[i];
        g += data[i + 1];
        b += data[i + 2];
        count += 1;
      }
      if (count > 0) {
        // Keep backdrop deep & easy on the eyes (blend heavily with dark base)
        const dr = Math.round((r / count) * 0.24 + 6);
        const dg = Math.round((g / count) * 0.24 + 6);
        const db = Math.round((b / count) * 0.24 + 8);
        setAmbientColor(`rgb(${dr}, ${dg}, ${db})`);
      }
    } catch {
      // Cross-origin tainted canvas fallback
      setAmbientColor(null);
    }
  }, [ambientBackdrop, currentPage, pages]);

  // Hold `Z` key for Loupe Zoom
  useEffect(() => {
    const onDown = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement
      ) {
        return;
      }
      if (e.key === "z" || e.key === "Z") {
        setLoupeActive(true);
      }
    };
    const onUp = (e: KeyboardEvent) => {
      if (e.key === "z" || e.key === "Z") {
        setLoupeActive(false);
        setLoupeState(null);
      }
    };
    const onBlur = () => {
      setLoupeActive(false);
      setLoupeState(null);
    };
    window.addEventListener("keydown", onDown);
    window.addEventListener("keyup", onUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onDown);
      window.removeEventListener("keyup", onUp);
      window.removeEventListener("blur", onBlur);
    };
  }, []);

  const updateLoupeFromPointer = useCallback(
    (e: React.MouseEvent<HTMLElement>) => {
      if (!loupeActive) return;
      const target = e.target as HTMLElement | null;
      if (!(target instanceof HTMLImageElement)) {
        setLoupeState(null);
        return;
      }
      const rect = target.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const zoomFactor = 2.3;
      const lensRadius = 115;
      const relX = e.clientX - rect.left;
      const relY = e.clientY - rect.top;
      setLoupeState({
        src: target.currentSrc || target.src,
        x: e.clientX,
        y: e.clientY,
        bgX: -(relX * zoomFactor - lensRadius),
        bgY: -(relY * zoomFactor - lensRadius),
        bgW: rect.width * zoomFactor,
        bgH: rect.height * zoomFactor,
      });
    },
    [loupeActive]
  );

  // Delta-time smooth auto-scroll in Long-Strip mode (identical smoothness across 60Hz..180Hz!)
  useEffect(() => {
    if (!autoScroll || mode !== "long-strip") return;
    let rafId = 0;
    let lastTs = performance.now();
    let carryPx = 0;

    const step = (now: number) => {
      const dt = Math.min(0.05, Math.max(0, (now - lastTs) / 1000));
      lastTs = now;
      const el = stripContainerRef.current;
      if (el) {
        const pxPerSec = autoScrollSpeed * 85;
        carryPx += pxPerSec * dt;
        const whole = Math.trunc(carryPx);
        if (whole >= 1) {
          el.scrollTop += whole;
          carryPx -= whole;
        }
        // Auto-pause gently upon reaching end-of-chapter card
        if (el.scrollTop + el.clientHeight >= el.scrollHeight - 6) {
          setAutoScroll(false);
          return;
        }
      }
      rafId = window.requestAnimationFrame(step);
    };
    rafId = window.requestAnimationFrame(step);
    return () => window.cancelAnimationFrame(rafId);
  }, [autoScroll, autoScrollSpeed, mode]);

  // Flush the final debounced position on close or chapter change.
  useEffect(() => () => {
    if (historyTimerRef.current !== null) window.clearTimeout(historyTimerRef.current);
    pendingHistory.current?.();
  }, [chapter?.id]);

  // Both pages of a spread are visible, including the final page.
  const lastVisible = spreads[currentSpreadIdx]?.at(-1) ?? currentPage;
  useEffect(() => {
    if (!chapter || loadedChapter.current !== chapter.id || pages.length === 0 || !session.entry) return;
    const entry = session.entry;
    const pct = ((lastVisible + 1) / pages.length) * 100;
    const reachedThreshold =
      lastVisible === pages.length - 1 || pct >= settings.syncTriggerPercent;

    if (historyTimerRef.current !== null) window.clearTimeout(historyTimerRef.current);
    pendingHistory.current = null;
    if (settings.incognitoMode) return;
    const save = () => {
      pendingHistory.current = null;
      historyTimerRef.current = null;
      const write = api
        .recordChapterReadProgress({
          entryId: entry.id,
          sourceId: session.sourceId,
          chapterId: chapter.id,
          chapterNumber: chapter.chapterNumber,
          chapterTitle: chapter.rawName,
          scanlator: chapter.scanlator,
          pageIndex: lastVisible,
          totalPages: pages.length,
          completed: reachedThreshold,
          lastPageUrl: pages[lastVisible] ?? null,
        })
        .catch(() => {});
      historyWrite.current = write;
      write.then(() => {
        if (historyWrite.current === write) historyWrite.current = null;
      });
    };
    if (reachedThreshold) save();
    else {
      pendingHistory.current = save;
      historyTimerRef.current = window.setTimeout(save, 450);
    }

    if (reachedThreshold && !syncedChaptersRef.current.has(chapter.id)) {
      syncedChaptersRef.current.add(chapter.id);
      const targetInt =
        chapter.chapterNumber !== null
          ? Math.floor(chapter.chapterNumber)
          : null;

      if (targetInt !== null && targetInt > highestProgress.current) {
        highestProgress.current = targetInt;
        api
          .updateEntryProgress(entry.id, targetInt)
          .then((res) => {
            onLibraryUpdated().catch(() => {});
            if (res.syncedRemote) {
              const msg = `Synced Ch. ${res.appliedProgress} to AniList`;
              setSyncBadge(msg);
              setLastSyncStatus(msg);
            } else if (res.queuedOffline) {
              const msg = `Queued Ch. ${res.appliedProgress} (Offline)`;
              setSyncBadge(msg);
              setLastSyncStatus(msg);
            } else if (res.skippedReason) {
              setSyncBadge(res.skippedReason);
              setLastSyncStatus(res.skippedReason);
            }
            if (syncBadgeTimerRef.current) {
              window.clearTimeout(syncBadgeTimerRef.current);
            }
            syncBadgeTimerRef.current = window.setTimeout(
              () => setSyncBadge(null),
              3500
            );
          })
          .catch(() => {});
      }
    }
  }, [
    lastVisible,
    pages.length,
    chapter,
    session.entry,
    session.sourceId,
    settings.syncTriggerPercent,
    settings.incognitoMode,
  ]);

  const goNextChapter = useCallback(() => {
    if (hasNextChapter) setChapterIdx((i) => i - 1);
  }, [hasNextChapter]);

  const goPrevChapter = useCallback(() => {
    if (hasPrevChapter) setChapterIdx((i) => i + 1);
  }, [hasPrevChapter]);

  const stepForward = useCallback(() => {
    if (mode === "long-strip") {
      if (pendingInitialAnchorRef.current) {
        if (pendingInitialAnchorRef.current.targetPage <= 0) return;
        pendingInitialAnchorRef.current = null;
      }
      stripContainerRef.current?.scrollBy({
        top: window.innerHeight * 0.78,
        behavior: "smooth",
      });
      return;
    }
    if (showPagedEndCard) {
      if (hasNextChapter) goNextChapter();
      return;
    }
    if (currentSpreadIdx < spreads.length - 1) {
      setCurrentPage(spreads[currentSpreadIdx + 1][0]);
    } else {
      setShowPagedEndCard(true);
    }
  }, [mode, showPagedEndCard, currentSpreadIdx, spreads, hasNextChapter, goNextChapter]);

  const stepBackward = useCallback(() => {
    if (mode === "long-strip") {
      if (pendingInitialAnchorRef.current) {
        if (pendingInitialAnchorRef.current.targetPage <= 0) return;
        pendingInitialAnchorRef.current = null;
      }
      stripContainerRef.current?.scrollBy({
        top: -window.innerHeight * 0.78,
        behavior: "smooth",
      });
      return;
    }
    if (showPagedEndCard) {
      setShowPagedEndCard(false);
      return;
    }
    if (currentSpreadIdx > 0) {
      setCurrentPage(spreads[currentSpreadIdx - 1][0]);
    } else if (hasPrevChapter) {
      goPrevChapter();
    }
  }, [mode, showPagedEndCard, currentSpreadIdx, spreads, hasPrevChapter, goPrevChapter]);

  const toggleFullscreen = useCallback(async () => {
    try {
      const win = getCurrentWindow();
      const next = !(await win.isFullscreen());
      await win.setFullscreen(next);
      setIsFullscreen(next);
    } catch {
      // ignore
    }
  }, []);

  const changeMode = async (next: ReaderMode) => {
    setMode(next);
    setAutoScroll(false);
    if (session.entry) {
      await api.setEntryReaderMode(session.entry.id, next).catch(() => {});
      await onLibraryUpdated().catch(() => {});
    }
  };

  const applyPreset = (patch: Partial<AppSettings>) => {
    if (patch.readerDefaultMode) setMode(patch.readerDefaultMode);
    if (patch.readerDefaultZoom) setZoom(patch.readerDefaultZoom);
    if (patch.readerStripWidthPct !== undefined)
      setStripWidthPct(patch.readerStripWidthPct);
    if (patch.readerPageGapPx !== undefined) setPageGapPx(patch.readerPageGapPx);
    if (patch.readerCoverOffset !== undefined)
      setCoverOffset(patch.readerCoverOffset);
    if (patch.readerBackdrop) setBackdrop(patch.readerBackdrop);
    if (patch.readerBrightness !== undefined)
      setBrightness(patch.readerBrightness);
    if (patch.readerContrast !== undefined) setContrast(patch.readerContrast);
    if (patch.readerWarmth !== undefined) setWarmth(patch.readerWarmth);
    if (patch.readerCropMarginPct !== undefined)
      setCropMarginPct(patch.readerCropMarginPct);
  };

  const saveAsGlobalDefaults = async () => {
    await onUpdateSettings({
      readerDefaultMode: mode,
      readerDefaultZoom: zoom,
      readerStripWidthPct: stripWidthPct,
      readerPageGapPx: pageGapPx,
      readerCoverOffset: coverOffset,
      readerBackdrop: backdrop,
      readerBrightness: brightness,
      readerContrast: contrast,
      readerWarmth: warmth,
      readerCropMarginPct: cropMarginPct,
      readerWhiteDimEnabled: whiteDimEnabled,
      readerWhiteDimStrength: whiteDimStrength,
      readerWhiteDimTint: whiteDimTint,
      experimentalAutoTrimMargins: autoTrimMargins,
    });
    setSavedDefaultToast(true);
    window.setTimeout(() => setSavedDefaultToast(false), 2000);
  };

  // Capture current page or custom crop box as PNG bytes for Copy/Save Panel
  const capturePanelBlob = useCallback(
    async (
      region?: { x: number; y: number; w: number; h: number } | null
    ): Promise<Blob> => {
      const img = pageRefs.current[currentPage];
      if (!img || !img.complete || img.naturalWidth === 0) {
        throw new Error("Current page image is not loaded yet.");
      }

      const canvas = document.createElement("canvas");
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("Canvas context unavailable.");

      if (region && region.w > 8 && region.h > 8) {
        const rect = img.getBoundingClientRect();
        const interLeft = Math.max(rect.left, region.x);
        const interTop = Math.max(rect.top, region.y);
        const interRight = Math.min(rect.right, region.x + region.w);
        const interBottom = Math.min(rect.bottom, region.y + region.h);
        if (interRight - interLeft < 4 || interBottom - interTop < 4) {
          throw new Error("Selection must overlap the current manga page.");
        }
        const scaleX = img.naturalWidth / rect.width;
        const scaleY = img.naturalHeight / rect.height;
        const sx = Math.max(0, Math.round((interLeft - rect.left) * scaleX));
        const sy = Math.max(0, Math.round((interTop - rect.top) * scaleY));
        const sw = Math.min(
          img.naturalWidth - sx,
          Math.max(1, Math.round((interRight - interLeft) * scaleX))
        );
        const sh = Math.min(
          img.naturalHeight - sy,
          Math.max(1, Math.round((interBottom - interTop) * scaleY))
        );
        canvas.width = sw;
        canvas.height = sh;
        ctx.drawImage(img, sx, sy, sw, sh, 0, 0, sw, sh);
      } else {
        canvas.width = img.naturalWidth;
        canvas.height = img.naturalHeight;
        ctx.drawImage(img, 0, 0);
      }

      return await new Promise<Blob>((resolve, reject) => {
        canvas.toBlob(
          (blob) =>
            blob ? resolve(blob) : reject(new Error("Failed to encode PNG.")),
          "image/png"
        );
      });
    },
    [currentPage]
  );

  const handleCopyPanel = useCallback(
    async (region?: { x: number; y: number; w: number; h: number } | null) => {
      try {
        const blob = await capturePanelBlob(region);
        if (navigator.clipboard && typeof ClipboardItem !== "undefined") {
          await navigator.clipboard.write([
            new ClipboardItem({ "image/png": blob }),
          ]);
          showToast(
            region
              ? "Copied cropped panel to clipboard"
              : `Copied Page ${currentPage + 1} to clipboard`
          );
        } else {
          throw new Error("Clipboard image API unavailable");
        }
      } catch (err) {
        showToast(`Copy failed: ${String(err)}`);
      } finally {
        setCropMode(false);
        setCropRect(null);
      }
    },
    [capturePanelBlob, currentPage, showToast]
  );

  const handleSavePanel = useCallback(
    async (region?: { x: number; y: number; w: number; h: number } | null) => {
      try {
        const blob = await capturePanelBlob(region);
        const buf = new Uint8Array(await blob.arrayBuffer());
        const chLabel =
          chapter?.chapterNumber !== null && chapter?.chapterNumber !== undefined
            ? `ch${chapter.chapterNumber}`
            : chapter?.rawName || "chapter";
        const saved = await api.saveReaderClip({
          mangaTitle: session.title,
          chapterLabel: chLabel,
          pageNumber: currentPage + 1,
          bytes: Array.from(buf),
          ext: "png",
        });
        showToast(
          `Saved clip to ./data/clips/ (${Math.round(saved.sizeBytes / 1024)} KB)`
        );
      } catch (err) {
        showToast(`Save clip failed: ${String(err)}`);
      } finally {
        setCropMode(false);
        setCropRect(null);
      }
    },
    [capturePanelBlob, chapter, currentPage, session.title, showToast]
  );

  // Customizable Keyboard Shortcuts (honors Settings -> Reader Keybinds + standard arrows/space)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }

      if (e.key === "Escape") {
        if (cropMode) {
          setCropMode(false);
          setCropRect(null);
          setCropDragStart(null);
        } else if (showPagedEndCard) {
          setShowPagedEndCard(false);
        } else if (showFilmstrip) {
          setShowFilmstrip(false);
        } else if (showBookmarks) {
          setShowBookmarks(false);
        } else if (showSettings) {
          setShowSettings(false);
        } else if (isFullscreen) {
          toggleFullscreen();
        } else {
          onClose();
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c") {
        e.preventDefault();
        handleCopyPanel(cropRect);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        handleSavePanel(cropRect);
        return;
      }
      if (e.key === "Enter" && showPagedEndCard && hasNextChapter) {
        e.preventDefault();
        goNextChapter();
        return;
      }

      if (keyMatches(e.key, keybinds.toggleFullscreen)) {
        e.preventDefault();
        toggleFullscreen();
        return;
      }
      if (keyMatches(e.key, keybinds.toggleHud) || e.key === "Tab") {
        e.preventDefault();
        setHudPinned((v) => !v);
        return;
      }
      if (keyMatches(e.key, keybinds.nextChapter)) {
        e.preventDefault();
        goNextChapter();
        return;
      }
      if (keyMatches(e.key, keybinds.prevChapter)) {
        e.preventDefault();
        goPrevChapter();
        return;
      }
      if (keyMatches(e.key, keybinds.toggleCoverOffset)) {
        e.preventDefault();
        setCoverOffset((v) => !v);
        return;
      }
      if (keyMatches(e.key, keybinds.toggleAutoScroll)) {
        e.preventDefault();
        if (mode === "long-strip") {
          setAutoScroll((v) => !v);
        }
        return;
      }
      if (keyMatches(e.key, keybinds.autoScrollFaster)) {
        e.preventDefault();
        setAutoScrollSpeed((s) => Math.min(5, Math.round((s + 0.5) * 10) / 10));
        return;
      }
      if (keyMatches(e.key, keybinds.autoScrollSlower)) {
        e.preventDefault();
        setAutoScrollSpeed((s) =>
          Math.max(0.5, Math.round((s - 0.5) * 10) / 10)
        );
        return;
      }
      if (keyMatches(e.key, keybinds.bookmarkPage)) {
        e.preventDefault();
        handleQuickToggleBookmark();
        return;
      }
      if (keyMatches(e.key, keybinds.nextPage)) {
        e.preventDefault();
        if (isRtl) stepBackward();
        else stepForward();
        return;
      }
      if (keyMatches(e.key, keybinds.prevPage)) {
        e.preventDefault();
        if (isRtl) stepForward();
        else stepBackward();
        return;
      }

      // Universal comfort shortcuts (Zoom 1/2/3, Space, ArrowUp/Down, WASD/HJKL fallbacks)
      switch (e.key) {
        case "1":
          setZoom("fit-width");
          break;
        case "2":
          setZoom("fit-height");
          break;
        case "3":
          setZoom("original");
          break;
        case " ":
          e.preventDefault();
          if (e.shiftKey) stepBackward();
          else stepForward();
          break;
        case "ArrowDown":
        case "s":
        case "S":
        case "j":
        case "J":
          e.preventDefault();
          stepForward();
          break;
        case "ArrowUp":
        case "w":
        case "W":
        case "k":
        case "K":
          e.preventDefault();
          stepBackward();
          break;
        case "d":
        case "D":
        case "l":
        case "L":
          e.preventDefault();
          if (isRtl) stepBackward();
          else stepForward();
          break;
        case "a":
        case "A":
        case "h":
        case "H":
          e.preventDefault();
          if (isRtl) stepForward();
          else stepBackward();
          break;
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    isFullscreen,
    isRtl,
    mode,
    keybinds,
    cropMode,
    cropRect,
    showPagedEndCard,
    hasNextChapter,
    showBookmarks,
    showSettings,
    showFilmstrip,
    toggleFullscreen,
    onClose,
    goNextChapter,
    goPrevChapter,
    stepForward,
    stepBackward,
    handleQuickToggleBookmark,
    handleCopyPanel,
    handleSavePanel,
  ]);

  useEffect(() => {
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
      }
      if (syncBadgeTimerRef.current !== null) {
        window.clearTimeout(syncBadgeTimerRef.current);
      }
      for (const img of preloadPoolRef.current) {
        img.src = "";
      }
      preloadPoolRef.current = [];
      getCurrentWindow()
        .setFullscreen(false)
        .catch(() => {});
      // Refresh immediately from SQLite, then reconcile any write racing this close.
      onLibraryUpdated().catch(() => {});
      historyWrite.current?.then(onLibraryUpdated).catch(() => {});
    };
  }, [onLibraryUpdated]);

  const getPageImageStyle = useCallback(
    (pageIdx: number): React.CSSProperties => {
      // Smart White-Page Dimming gently softens pure-white paper glare without inverting color spreads
      const dimBright = whiteDimEnabled
        ? Math.max(45, Math.round(brightness * (1 - whiteDimStrength * 0.0055)))
        : brightness;
      const dimContrast = whiteDimEnabled
        ? Math.min(165, Math.round(contrast * (1 + whiteDimStrength * 0.0022)))
        : contrast;
      const dimSepia = whiteDimEnabled
        ? Math.min(
            75,
            warmth +
              (whiteDimTint === "sepia"
                ? Math.round(whiteDimStrength * 0.75)
                : whiteDimTint === "warm"
                  ? Math.round(whiteDimStrength * 0.35)
                  : 0)
          )
        : warmth;

      const trim = autoTrimMargins ? trimMap[pageIdx] : undefined;
      let clipPath: string | undefined;
      if (
        trim &&
        (trim.topPct > 0 ||
          trim.rightPct > 0 ||
          trim.bottomPct > 0 ||
          trim.leftPct > 0)
      ) {
        const l = Math.max(cropMarginPct, trim.leftPct);
        const r = Math.max(cropMarginPct, trim.rightPct);
        clipPath = `inset(${trim.topPct}% ${r}% ${trim.bottomPct}% ${l}%)`;
      } else if (cropMarginPct > 0) {
        clipPath = `inset(0 ${cropMarginPct}% 0 ${cropMarginPct}%)`;
      }

      // Omit CSS `filter` completely when at neutral defaults — WebKitGTK otherwise allocates
      // an extra full-resolution GPU compositing offscreen buffer for every single page image!
      const hasFilter =
        dimBright !== 100 || dimContrast !== 100 || dimSepia !== 0;
      const style: React.CSSProperties = {};
      if (hasFilter) {
        style.filter = `brightness(${dimBright}%) contrast(${dimContrast}%) sepia(${dimSepia}%)`;
      }
      if (clipPath) {
        style.clipPath = clipPath;
      }
      return style;
    },
    [
      brightness,
      contrast,
      warmth,
      cropMarginPct,
      whiteDimEnabled,
      whiteDimStrength,
      whiteDimTint,
      autoTrimMargins,
      trimMap,
    ]
  );

  // Trigger edge-detection scan when toggling experimental auto-trim on already loaded pages
  useEffect(() => {
    if (!autoTrimMargins || pages.length === 0) return;
    const next: Record<number, TrimInsets> = {};
    for (let i = 0; i < pages.length; i++) {
      const img = pageRefs.current[i];
      if (img && img.complete && img.naturalWidth > 0) {
        const res = detectScannerMargins(img);
        if (res) next[i] = res;
      }
    }
    if (Object.keys(next).length > 0) {
      setTrimMap((prev) => ({ ...prev, ...next }));
    }
  }, [autoTrimMargins, pages]);

  // rAF-throttled O(log N) containment-first page tracking in scroll mode
  const handleStripScroll = useCallback(() => {
    if (scrollRafRef.current !== null) return;
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      const el = stripContainerRef.current;
      if (!el || pages.length === 0) return;

      // While starting a chapter at page 0, keep the viewport pinned at the very top
      // until page 0 actually loads so slow pages can never jump the reader to the bottom.
      const anchor = pendingInitialAnchorRef.current;
      if (anchor && anchor.chapterId === chapter?.id) {
        if (anchor.targetPage <= 0) {
          if (el.scrollTop !== 0) {
            el.scrollTop = 0;
          }
          setCurrentPage((prev) => (prev === 0 ? prev : 0));
          return;
        }
        // For mid-chapter resume, don't let transient pre-load scroll events overwrite targetPage.
        return;
      }

      const slots: SlotBounds[] = new Array(pages.length);
      let lastBottom = 0;
      for (let i = 0; i < pages.length; i++) {
        const slot = pageSlotRefs.current[i];
        if (slot) {
          const top = slot.offsetTop;
          const bottom = top + slot.offsetHeight;
          slots[i] = { top, bottom };
          lastBottom = bottom;
        } else {
          slots[i] = { top: lastBottom, bottom: lastBottom };
        }
      }

      // Measure near the upper third of the viewport so tall webtoon strips stay on their
      // own page until the next strip genuinely enters the primary reading area.
      const targetY = el.scrollTop + el.clientHeight * 0.3;
      let bestIdx = findLongStripPageAtY(slots, targetY);

      // If the user has scrolled all the way to the bottom of the final page (e.g. short last
      // page above the end-of-chapter card), count the final page as reached.
      const finalSlot = slots[pages.length - 1];
      if (
        el.scrollTop > 0 &&
        finalSlot &&
        finalSlot.bottom > 0 &&
        el.scrollTop + el.clientHeight >= finalSlot.bottom - 24
      ) {
        bestIdx = pages.length - 1;
      }

      setCurrentPage((prev) => (prev === bestIdx ? prev : bestIdx));
    });
  }, [pages.length, chapter?.id]);

  const activeSpread = spreads[currentSpreadIdx] ?? [];
  const orderedSpread = isRtl ? [...activeSpread].reverse() : activeSpread;

  const activeBackdrop =
    ambientBackdrop && ambientColor ? ambientColor : backdrop;
  const isFinalSeriesChapter =
    !hasNextChapter &&
    session.entry !== null &&
    !session.entry.localOnly &&
    !session.entry.privateMode &&
    (session.entry.totalChapters === null ||
      (chapter?.chapterNumber !== null &&
        chapter.chapterNumber >= session.entry.totalChapters - 0.1));

  return (
    <div
      className="fixed inset-0 z-50 m-0 p-0 overflow-hidden select-none transition-colors duration-500"
      style={{ backgroundColor: activeBackdrop }}
      onMouseMove={updateLoupeFromPointer}
      onMouseDown={(e) => {
        if (e.button === 1) {
          e.preventDefault();
          setLoupeActive(true);
        }
      }}
      onMouseUp={(e) => {
        if (e.button === 1) {
          setLoupeActive(false);
          setLoupeState(null);
        }
      }}
    >
      {/* Hold-to-Zoom Loupe Lens (Hold Z or Middle-Click) */}
      {loupeActive && loupeState && (
        <div
          className="fixed z-50 pointer-events-none rounded-full border-2 border-white/75 shadow-2xl ring-2 ring-black/60"
          style={{
            width: 230,
            height: 230,
            left: Math.min(
              window.innerWidth - 242,
              Math.max(12, loupeState.x - 115)
            ),
            top: Math.min(
              window.innerHeight - 242,
              Math.max(12, loupeState.y - 115)
            ),
            backgroundImage: `url("${loupeState.src}")`,
            backgroundRepeat: "no-repeat",
            backgroundSize: `${loupeState.bgW}px ${loupeState.bgH}px`,
            backgroundPosition: `${loupeState.bgX}px ${loupeState.bgY}px`,
            backgroundColor: "#000",
          }}
        />
      )}
      {/* Invisible Top & Bottom 22px Edge Hotzones — hovering the page while scrolling NEVER triggers HUD */}
      <div
        onMouseEnter={() => setEdgeHover(true)}
        className="fixed top-0 inset-x-0 h-5 z-40 pointer-events-auto"
      />
      <div
        onMouseEnter={() => setEdgeHover(true)}
        className="fixed bottom-0 inset-x-0 h-5 z-40 pointer-events-auto"
      />

      {/* Subtle Always-On Corner Page Pill (Off by default; toggle in Settings) */}
      {settings.readerShowPageNumbers && !hudVisible && pages.length > 0 && (
        <div className="fixed bottom-3 right-3 z-30 rounded-md bg-black/55 text-white/80 px-2 py-0.5 text-[11px] tabular-nums pointer-events-none">
          {currentPage + 1} / {pages.length}
        </div>
      )}

      {/* Non-intrusive Sync / Bookmark Toast */}
      {syncBadge && (
        <div className="fixed bottom-16 right-4 z-50 inline-flex items-center gap-1.5 rounded-full bg-black/80 text-white border border-white/15 px-3 py-1.5 text-xs shadow-lg backdrop-blur-md">
          <CheckCircle2 className="h-3.5 w-3.5 text-emerald-400" />
          {syncBadge}
        </div>
      )}

      {/* Minimal Floating Auto-Scroll Control Pill */}
      {autoScroll && mode === "long-strip" && (
        <div
          onClick={(e) => e.stopPropagation()}
          className="fixed bottom-16 left-4 z-40 inline-flex items-center gap-2 rounded-full bg-black/80 text-white border border-white/15 px-3 py-1.5 text-xs shadow-lg backdrop-blur-md"
        >
          <span className="h-2 w-2 rounded-full bg-emerald-400 animate-pulse" />
          <span className="font-medium tabular-nums">
            Auto-Scroll {autoScrollSpeed.toFixed(1)}×
          </span>
          <button
            onClick={() =>
              setAutoScrollSpeed((s) =>
                Math.max(0.5, Math.round((s - 0.5) * 10) / 10)
              )
            }
            className="px-1.5 py-0.5 rounded bg-white/10 hover:bg-white/20 cursor-pointer"
            title={`Slower (${formatKeyLabel(keybinds.autoScrollSlower)})`}
          >
            −
          </button>
          <button
            onClick={() =>
              setAutoScrollSpeed((s) =>
                Math.min(5, Math.round((s + 0.5) * 10) / 10)
              )
            }
            className="px-1.5 py-0.5 rounded bg-white/10 hover:bg-white/20 cursor-pointer"
            title={`Faster (${formatKeyLabel(keybinds.autoScrollFaster)})`}
          >
            +
          </button>
          <button
            onClick={() => setAutoScroll(false)}
            className="p-1 rounded bg-white/15 hover:bg-white/25 cursor-pointer"
            title={`Pause (${formatKeyLabel(keybinds.toggleAutoScroll)})`}
          >
            <Pause className="h-3 w-3" />
          </button>
        </div>
      )}

      {/* Floating Compare / Upscaler Indicator when holding U or upscaling current page */}
      {upscaleMode !== "off" &&
        (compareOriginal || upscalingActiveIdx === currentPage) && (
          <div className="pointer-events-none fixed top-16 left-1/2 -translate-x-1/2 z-50 rounded-full border border-white/20 bg-neutral-950/88 px-3.5 py-1 text-xs font-medium text-white shadow-xl backdrop-blur-md inline-flex items-center gap-2">
            {compareOriginal ? (
              <>
                <span className="h-2 w-2 rounded-full bg-amber-400" />
                Original (Release U for{" "}
                {upscaleMode === "ai" && aiInstalled ? "AI 2×" : "Crisp GPU"})
              </>
            ) : (
              <>
                <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
                Upscaling Page {currentPage + 1}…
              </>
            )}
          </div>
        )}

      {/* Floating Translucent Pill Top HUD (Unified Pill-Group Aesthetic) */}
      <div
        onMouseEnter={() => setEdgeHover(true)}
        onMouseLeave={() => setEdgeHover(false)}
        className={`fixed top-3 inset-x-3 z-40 flex justify-center transition-all duration-180 ${
          hudVisible
            ? "opacity-100 translate-y-0 pointer-events-auto"
            : "opacity-0 -translate-y-3 pointer-events-none invisible"
        }`}
      >
        <div
          className={`w-full max-w-5xl flex items-center justify-between gap-1.5 sm:gap-3 px-2 sm:px-3 py-1.5 rounded-full bg-neutral-950/90 text-white border border-white/14 shadow-2xl ${
            hudVisible ? "backdrop-blur-md" : ""
          }`}
        >
          <div className="flex items-center gap-2 min-w-0">
            <button
              onClick={onClose}
              className="h-8 w-8 rounded-full inline-flex items-center justify-center bg-white/8 hover:bg-white/18 cursor-pointer shrink-0 transition-colors"
              title="Back to Library (Esc)"
            >
              <ArrowLeft className="h-4 w-4" />
            </button>
            <div className="min-w-0 pr-2">
              <div className="text-xs font-semibold truncate leading-tight">
                {session.title}
              </div>
              <div className="text-[11px] text-white/65 truncate leading-tight">
                {chapter?.chapterNumber !== null
                  ? `Ch. ${chapter?.chapterNumber}`
                  : chapter?.rawName}{" "}
                · {session.sourceName}
              </div>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {/* Chapter Navigation Linked Pill */}
            <div className="inline-flex items-center gap-1 rounded-full bg-white/7 p-0.5 border border-white/10">
              {onOpenChapterList && (
                <button
                  onClick={onOpenChapterList}
                  className="inline-flex items-center gap-1 h-7 px-2.5 rounded-l-full rounded-r-md hover:bg-white/15 text-[11px] font-medium cursor-pointer transition-colors"
                  title="Open chapter list for this manga"
                >
                  <List className="h-3.5 w-3.5" />
                  <span className="hidden sm:inline">Chapters</span>
                </button>
              )}
              <button
                onClick={goPrevChapter}
                disabled={!hasPrevChapter}
                className="inline-flex items-center gap-0.5 h-7 px-2 rounded-md hover:bg-white/15 text-[11px] font-medium cursor-pointer disabled:opacity-35 transition-colors"
                title="Previous chapter (P)"
              >
                <ChevronLeft className="h-3.5 w-3.5" />
                <span className="hidden sm:inline">Prev</span>
              </button>
              <button
                onClick={goNextChapter}
                disabled={!hasNextChapter}
                className="inline-flex items-center gap-0.5 h-7 px-2.5 rounded-r-full rounded-l-md hover:bg-white/15 text-[11px] font-medium cursor-pointer disabled:opacity-35 transition-colors"
                title="Next chapter (N)"
              >
                <span className="hidden sm:inline">Next</span>
                <ChevronRight className="h-3.5 w-3.5" />
              </button>
            </div>

            {/* Reader Tools Linked Pill */}
            <div className="inline-flex items-center gap-1 rounded-full bg-white/7 p-0.5 border border-white/10">
              <button
                onClick={() => {
                  setShowSettings(false);
                  setShowBookmarks(false);
                  setShowFilmstrip((v) => !v);
                }}
                className={`h-7 w-7 inline-flex items-center justify-center rounded-l-full rounded-r-md cursor-pointer transition-colors ${
                  showFilmstrip
                    ? "bg-accent text-accent-fg"
                    : "hover:bg-white/15 text-white/85"
                }`}
                title="Visual page thumbnail filmstrip"
              >
                <GalleryHorizontalEnd className="h-3.5 w-3.5" />
              </button>

              <button
                onClick={handleQuickToggleBookmark}
                className={`inline-flex items-center justify-center gap-1 h-7 px-2 rounded-md text-[11px] cursor-pointer transition-colors ${
                  currentPageBookmark || showBookmarks
                    ? "bg-accent text-accent-fg font-semibold"
                    : "hover:bg-white/15 text-white/85"
                }`}
                title={`Bookmark current page (${formatKeyLabel(keybinds.bookmarkPage)})`}
              >
                <Bookmark
                  className="h-3.5 w-3.5"
                  fill={currentPageBookmark ? "currentColor" : "none"}
                />
                {bookmarks.length > 0 && (
                  <span className="tabular-nums">{bookmarks.length}</span>
                )}
              </button>

              {mode === "long-strip" && (
                <button
                  onClick={() => setAutoScroll((v) => !v)}
                  className={`h-7 w-7 inline-flex items-center justify-center rounded-md cursor-pointer transition-colors ${
                    autoScroll
                      ? "bg-accent text-accent-fg"
                      : "hover:bg-white/15 text-white/85"
                  }`}
                  title={`Toggle smooth auto-scroll (${formatKeyLabel(keybinds.toggleAutoScroll)})`}
                >
                  {autoScroll ? (
                    <Pause className="h-3.5 w-3.5" />
                  ) : (
                    <Play className="h-3.5 w-3.5" />
                  )}
                </button>
              )}

              <button
                onClick={() => handleCopyPanel(null)}
                className="hidden md:inline-flex h-7 w-7 items-center justify-center rounded-md hover:bg-white/15 text-white/85 cursor-pointer transition-colors"
                title="Copy current page to clipboard (Ctrl+C)"
              >
                <Copy className="h-3.5 w-3.5" />
              </button>

              <button
                onClick={() => handleSavePanel(null)}
                className="hidden md:inline-flex h-7 w-7 items-center justify-center rounded-md hover:bg-white/15 text-white/85 cursor-pointer transition-colors"
                title="Save current page to ./data/clips/ (Ctrl+S)"
              >
                <Download className="h-3.5 w-3.5" />
              </button>

              <button
                onClick={() => {
                  setShowSettings(false);
                  setShowBookmarks(false);
                  setCropRect(null);
                  setCropMode((v) => !v);
                }}
                className={`hidden md:inline-flex h-7 w-7 items-center justify-center rounded-md cursor-pointer transition-colors ${
                  cropMode
                    ? "bg-accent text-accent-fg"
                    : "hover:bg-white/15 text-white/85"
                }`}
                title="Drag-crop a panel to copy or save"
              >
                <Scissors className="h-3.5 w-3.5" />
              </button>

              <button
                onClick={() => {
                  setShowBookmarks(false);
                  setShowSettings((v) => !v);
                }}
                className={`h-7 w-7 inline-flex items-center justify-center rounded-md cursor-pointer transition-colors ${
                  showSettings
                    ? "bg-accent text-accent-fg"
                    : "hover:bg-white/15 text-white/85"
                }`}
                title="Reader presets, layout & image adjustments"
              >
                <SlidersHorizontal className="h-3.5 w-3.5" />
              </button>

              <button
                onClick={toggleFullscreen}
                className="h-7 w-7 inline-flex items-center justify-center rounded-r-full rounded-l-md hover:bg-white/15 text-white/85 cursor-pointer transition-colors"
                title="Fullscreen (F)"
              >
                {isFullscreen ? (
                  <Minimize2 className="h-3.5 w-3.5" />
                ) : (
                  <Maximize2 className="h-3.5 w-3.5" />
                )}
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Reader Page Bookmarks Popover */}
      {showBookmarks && (
        <div
          onClick={(e) => e.stopPropagation()}
          className="animate-fade-soft fixed top-16 right-3 sm:right-4 z-50 w-80 max-w-[calc(100vw-24px)] max-h-[78vh] overflow-y-auto rounded-2xl border border-white/15 bg-neutral-950/92 text-white p-3.5 shadow-2xl backdrop-blur-xl space-y-3 text-xs"
        >
          <div className="flex items-center justify-between">
            <span className="font-semibold flex items-center gap-1.5">
              <Bookmark className="h-3.5 w-3.5 text-accent" />
              Page Bookmarks
            </span>
            <span className="text-[11px] text-white/60 tabular-nums">
              Page {currentPage + 1} / {Math.max(1, pages.length)}
            </span>
          </div>

          <form
            onSubmit={(e) => {
              e.preventDefault();
              handleSaveCurrentBookmark(bookmarkNote);
            }}
            className="space-y-2 border-b border-white/10 pb-3"
          >
            <input
              type="text"
              value={bookmarkNote}
              onChange={(e) => setBookmarkNote(e.target.value)}
              placeholder="Optional note for this panel/page..."
              className="w-full rounded-md border border-white/15 bg-white/10 px-2.5 py-1.5 text-xs text-white placeholder:text-white/45 focus:outline-none focus:border-accent"
            />
            <div className="flex items-center gap-1.5">
              <button
                type="submit"
                disabled={savingBookmark}
                className="flex-1 py-1.5 rounded-md bg-accent hover:brightness-110 text-accent-fg font-semibold cursor-pointer disabled:opacity-50"
              >
                {currentPageBookmark ? "Update Note" : "Save Bookmark"}
              </button>
              {currentPageBookmark && (
                <button
                  type="button"
                  onClick={async () => {
                    await api.deletePageBookmark(currentPageBookmark.id);
                    await loadBookmarks();
                    setBookmarkNote("");
                    showToast("Removed bookmark");
                  }}
                  className="px-2.5 py-1.5 rounded-md bg-rose-500/20 hover:bg-rose-500/35 text-rose-300 cursor-pointer"
                  title="Remove bookmark from this page"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              )}
            </div>
          </form>

          {bookmarks.length === 0 ? (
            <div className="text-white/55 text-[11px] py-2 text-center">
              No bookmarks saved for this manga yet.
            </div>
          ) : (
            <div className="space-y-1.5">
              <div className="text-[10px] uppercase tracking-wide text-white/50 font-semibold">
                Saved in this series ({bookmarks.length})
              </div>
              {bookmarks.map((bm) => (
                <div
                  key={bm.id}
                  className="rounded-lg border border-white/10 bg-white/5 p-2 flex items-start justify-between gap-2"
                >
                  <button
                    onClick={() => {
                      const targetChIdx = session.chapters.findIndex(
                        (c) => c.id === bm.chapterId
                      );
                      if (targetChIdx >= 0 && targetChIdx !== chapterIdx) {
                        pendingResumePageRef.current = bm.pageIndex;
                        setChapterIdx(targetChIdx);
                      } else {
                        pendingInitialAnchorRef.current = null;
                        setCurrentPage(bm.pageIndex);
                        if (mode === "long-strip") {
                          (pageSlotRefs.current[bm.pageIndex] ?? pageRefs.current[bm.pageIndex])?.scrollIntoView({
                            behavior: "smooth",
                            block: "start",
                          });
                        }
                      }
                      setShowBookmarks(false);
                    }}
                    className="min-w-0 flex-1 text-left cursor-pointer"
                  >
                    <div className="font-medium text-accent">
                      {bm.chapterNumber !== null
                        ? `Ch. ${bm.chapterNumber}`
                        : bm.chapterTitle}{" "}
                      · Page {bm.pageIndex + 1}
                    </div>
                    {bm.note && (
                      <div className="text-[11px] text-white/80 line-clamp-2 mt-0.5">
                        {bm.note}
                      </div>
                    )}
                  </button>
                  <button
                    onClick={async () => {
                      await api.deletePageBookmark(bm.id);
                      await loadBookmarks();
                    }}
                    className="p-1 text-white/45 hover:text-rose-400 cursor-pointer shrink-0"
                    title="Delete bookmark"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Reader Settings & Presets Popover */}
      {showSettings && (
        <div
          onClick={(e) => e.stopPropagation()}
          className="animate-fade-soft fixed top-16 right-3 sm:right-4 z-50 w-80 max-w-[calc(100vw-24px)] max-h-[80vh] overflow-y-auto rounded-2xl border border-white/15 bg-neutral-950/92 text-white p-3.5 shadow-2xl backdrop-blur-xl space-y-3 text-xs"
        >
          {/* Quick Presets */}
          <div className="space-y-1.5">
            <div className="text-[11px] font-semibold uppercase tracking-wide text-white/60 flex items-center gap-1">
              <Sparkles className="h-3 w-3 text-accent" /> Quick Presets
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              {READER_PRESETS.map((preset) => (
                <button
                  key={preset.id}
                  onClick={() => applyPreset(preset.patch)}
                  className="px-2 py-1.5 rounded border border-white/15 bg-white/5 hover:bg-white/15 text-left cursor-pointer"
                  title={preset.description}
                >
                  <div className="font-medium truncate">{preset.name}</div>
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1.5 border-t border-white/10 pt-2.5">
            <div className="text-[11px] font-semibold uppercase tracking-wide text-white/60">
              Reading Mode
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              {(
                [
                  ["long-strip", "Scroll Down (Default)"],
                  ["single-ltr", "Single (Right = Next)"],
                  ["spread-ltr", "Spread (Right = Next)"],
                  ["single-rtl", "Single (RTL Flip)"],
                  ["spread-rtl", "Spread (RTL Flip)"],
                ] as const
              ).map(([m, label]) => (
                <button
                  key={m}
                  onClick={() => changeMode(m)}
                  className={`px-2 py-1.5 rounded border text-left cursor-pointer ${
                    mode === m
                      ? "bg-accent border-accent text-accent-fg font-semibold"
                      : "border-white/15 bg-white/5 hover:bg-white/10"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {mode === "long-strip" ? (
            <div className="space-y-2">
              <label className="block space-y-1">
                <div className="flex justify-between">
                  <span>Strip Max Width</span>
                  <span>{stripWidthPct}%</span>
                </div>
                <input
                  type="range"
                  min={35}
                  max={100}
                  value={stripWidthPct}
                  onChange={(e) => setStripWidthPct(Number(e.target.value))}
                  className="w-full"
                />
              </label>
              <label className="block space-y-1">
                <div className="flex justify-between">
                  <span>Page Gap</span>
                  <span>{pageGapPx}px</span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={32}
                  step={2}
                  value={pageGapPx}
                  onChange={(e) => setPageGapPx(Number(e.target.value))}
                  className="w-full"
                />
              </label>
              <label className="block space-y-1">
                <div className="flex justify-between">
                  <span>Auto-Scroll Speed</span>
                  <span>{autoScrollSpeed.toFixed(1)}×</span>
                </div>
                <input
                  type="range"
                  min={0.5}
                  max={5}
                  step={0.5}
                  value={autoScrollSpeed}
                  onChange={(e) => setAutoScrollSpeed(Number(e.target.value))}
                  className="w-full"
                />
              </label>
              <label className="flex items-center gap-2 cursor-pointer pt-1">
                <input
                  type="checkbox"
                  checked={splitWideSpreads}
                  onChange={(e) => setSplitWideSpreads(e.target.checked)}
                />
                <span>Auto-split double-page spreads vertically</span>
              </label>
            </div>
          ) : (
            <div className="space-y-2">
              <div className="flex gap-1.5">
                {(
                  [
                    ["fit-height", "Fit Height (2)"],
                    ["fit-width", "Fit Width (1)"],
                    ["original", "100% (3)"],
                  ] as const
                ).map(([z, label]) => (
                  <button
                    key={z}
                    onClick={() => setZoom(z)}
                    className={`flex-1 py-1 rounded border text-[11px] cursor-pointer ${
                      zoom === z
                        ? "bg-accent border-accent text-accent-fg font-semibold"
                        : "border-white/15 bg-white/5"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              {(mode === "spread-rtl" || mode === "spread-ltr") && (
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={coverOffset}
                    onChange={(e) => setCoverOffset(e.target.checked)}
                  />
                  <span>Offset cover page solo (C)</span>
                </label>
              )}
            </div>
          )}

          {/* Image Adjustments */}
          <div className="space-y-2 border-t border-white/10 pt-2.5">
            <div className="text-[11px] font-semibold uppercase tracking-wide text-white/60">
              Image &amp; Backdrop
            </div>
            <label className="block">
              <div className="flex justify-between">
                <span>Brightness</span>
                <span>{brightness}%</span>
              </div>
              <input
                type="range"
                min={50}
                max={150}
                value={brightness}
                onChange={(e) => setBrightness(Number(e.target.value))}
                className="w-full"
              />
            </label>
            <label className="block">
              <div className="flex justify-between">
                <span>Contrast</span>
                <span>{contrast}%</span>
              </div>
              <input
                type="range"
                min={60}
                max={150}
                value={contrast}
                onChange={(e) => setContrast(Number(e.target.value))}
                className="w-full"
              />
            </label>
            <label className="block">
              <div className="flex justify-between">
                <span>Warmth</span>
                <span>{warmth}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={60}
                value={warmth}
                onChange={(e) => setWarmth(Number(e.target.value))}
                className="w-full"
              />
            </label>
            <label className="block">
              <div className="flex justify-between">
                <span>Side Margin Crop</span>
                <span>{cropMarginPct}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={15}
                value={cropMarginPct}
                onChange={(e) => setCropMarginPct(Number(e.target.value))}
                className="w-full"
              />
            </label>
            <div className="flex items-center justify-between">
              <span>Backdrop</span>
              <div className="flex gap-1.5">
                {(
                  [
                    ["#000000", "Pure Black"],
                    ["#0a0a0c", "Obsidian"],
                    ["#111318", "Slate Dark"],
                    ["#202226", "Charcoal"],
                    ["#f4f4f6", "Paper Light"],
                  ] as const
                ).map(([c, label]) => (
                  <button
                    key={c}
                    onClick={() => {
                      setAmbientBackdrop(false);
                      setBackdrop(c);
                    }}
                    title={label}
                    className={`keep-circle h-5 w-5 rounded-full border transition-transform cursor-pointer ${
                      !ambientBackdrop && backdrop === c
                        ? "border-accent scale-110 ring-1 ring-accent"
                        : "border-white/30 hover:scale-105"
                    }`}
                    style={{ backgroundColor: c }}
                  />
                ))}
              </div>
            </div>
            {/* Panel Capture Quick Actions (always reachable on narrow screens too) */}
            <div className="flex items-center gap-1.5 md:hidden pt-1">
              <button
                type="button"
                onClick={() => {
                  setShowSettings(false);
                  handleCopyPanel(null);
                }}
                className="flex-1 inline-flex items-center justify-center gap-1 py-1.5 rounded bg-white/10 hover:bg-white/18 text-[11px] font-medium cursor-pointer"
                title="Copy current page (Ctrl+C)"
              >
                <Copy className="h-3 w-3" /> Copy
              </button>
              <button
                type="button"
                onClick={() => {
                  setShowSettings(false);
                  handleSavePanel(null);
                }}
                className="flex-1 inline-flex items-center justify-center gap-1 py-1.5 rounded bg-white/10 hover:bg-white/18 text-[11px] font-medium cursor-pointer"
                title="Save current page (Ctrl+S)"
              >
                <Download className="h-3 w-3" /> Save
              </button>
              <button
                type="button"
                onClick={() => {
                  setShowSettings(false);
                  setCropRect(null);
                  setCropMode(true);
                }}
                className="flex-1 inline-flex items-center justify-center gap-1 py-1.5 rounded bg-white/10 hover:bg-white/18 text-[11px] font-medium cursor-pointer"
                title="Drag-crop a panel"
              >
                <Scissors className="h-3 w-3" /> Crop
              </button>
            </div>
            {/* Per-Manga Upscaler Control */}
            <div className="rounded-lg border border-white/12 bg-white/5 p-2.5 space-y-2">
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 font-medium">
                  <Wand2 className="h-3.5 w-3.5 text-accent" />
                  Upscaler (This Manga)
                  <span className="text-[10px] px-1 py-0.5 leading-none rounded bg-amber-400/20 text-amber-300">
                    Exp
                  </span>
                </span>
                {upscaleMode !== "off" && (
                  <span className="text-[10px] text-white/60">
                    {upscaledPages[currentPage]?.status === "skipped-hd"
                      ? "HD skipped"
                      : upscaledPages[currentPage]?.status === "ai" ||
                          upscaledPages[currentPage]?.status === "ai-cached"
                        ? "AI 2×"
                        : upscaledPages[currentPage]?.status === "crisp"
                          ? "Crisp GPU"
                          : "Working…"}
                  </span>
                )}
              </div>
              <div className="flex gap-1">
                {(
                  [
                    ["off", "Off"],
                    ["crisp", "Crisp GPU"],
                    ["ai", "AI 2×"],
                  ] as const
                ).map(([m, lbl]) => (
                  <button
                    key={m}
                    onClick={() => handleChangeUpscaleMode(m)}
                    className={`flex-1 py-1 rounded text-[11px] cursor-pointer transition-colors ${
                      upscaleMode === m
                        ? "bg-accent text-accent-fg font-semibold"
                        : "bg-white/10 text-white/75 hover:bg-white/15"
                    }`}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
              {upscaleMode !== "off" && (
                <div className="flex items-center justify-between text-[11px] text-white/65">
                  <span>
                    Hold <code className="text-white/90">U</code> to compare
                  </span>
                  <button
                    type="button"
                    onMouseDown={() => setCompareOriginal(true)}
                    onMouseUp={() => setCompareOriginal(false)}
                    onMouseLeave={() => setCompareOriginal(false)}
                    className="px-2 py-0.5 rounded bg-white/10 hover:bg-white/20 text-white/90 cursor-pointer"
                  >
                    Hold Original
                  </button>
                </div>
              )}
              {upscaleMode === "ai" && !aiInstalled && (
                <div className="pt-1 space-y-1.5 border-t border-white/10">
                  <div className="text-[11px] text-amber-300/90">
                    Real-CUGAN AI isn&apos;t downloaded yet (using Crisp GPU for
                    now).
                  </div>
                  <button
                    type="button"
                    disabled={upscalerInstalling}
                    onClick={handleInstallAiUpscaler}
                    className="w-full py-1.5 rounded bg-accent hover:brightness-110 text-accent-fg text-[11px] font-semibold cursor-pointer disabled:opacity-50 inline-flex items-center justify-center gap-1.5"
                  >
                    {upscalerInstalling ? (
                      <>
                        <Loader2 className="h-3 w-3 animate-spin" />
                        {upscalerProgress?.percent != null
                          ? `Downloading ${Math.round(upscalerProgress.percent)}%…`
                          : "Installing Real-CUGAN…"}
                      </>
                    ) : (
                      <>
                        <Download className="h-3 w-3" />
                        Install Real-CUGAN AI (~46 MB)
                      </>
                    )}
                  </button>
                </div>
              )}
            </div>

            {/* Smart White-Page Dimming (Opt-In Night Paper Softener) */}
            <div className="rounded-lg border border-white/12 bg-white/5 p-2.5 space-y-2">
              <label className="flex items-center justify-between gap-2 cursor-pointer">
                <span className="inline-flex items-center gap-1.5 font-medium">
                  <Moon className="h-3.5 w-3.5 text-amber-300" />
                  Smart White-Page Dimming
                </span>
                <input
                  type="checkbox"
                  checked={whiteDimEnabled}
                  onChange={(e) => setWhiteDimEnabled(e.target.checked)}
                />
              </label>
              {whiteDimEnabled && (
                <div className="space-y-1.5 pt-1">
                  <label className="block">
                    <div className="flex justify-between text-[11px] text-white/75">
                      <span>Paper Dim Strength</span>
                      <span>{whiteDimStrength}%</span>
                    </div>
                    <input
                      type="range"
                      min={10}
                      max={55}
                      value={whiteDimStrength}
                      onChange={(e) =>
                        setWhiteDimStrength(Number(e.target.value))
                      }
                      className="w-full"
                    />
                  </label>
                  <div className="flex gap-1">
                    {(
                      [
                        ["warm", "Warm Ink"],
                        ["neutral", "Neutral"],
                        ["sepia", "Sepia"],
                      ] as const
                    ).map(([t, lbl]) => (
                      <button
                        key={t}
                        onClick={() => setWhiteDimTint(t)}
                        className={`flex-1 py-1 rounded text-[11px] cursor-pointer ${
                          whiteDimTint === t
                            ? "bg-accent text-accent-fg font-semibold"
                            : "bg-white/10 text-white/75 hover:bg-white/15"
                        }`}
                      >
                        {lbl}
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </div>

            {/* Experimental Edge-Detection Auto-Trim */}
            <label
              className="flex items-center justify-between gap-2 cursor-pointer pt-1"
              title="Experimental: inspects outer rows/columns to automatically trim uneven white or black scanner margins"
            >
              <span className="inline-flex items-center gap-1.5">
                <FlaskConical className="h-3.5 w-3.5 text-amber-300 shrink-0" />
                <span>Auto-Trim Scanner Margins</span>
                <span className="text-[10px] px-1 py-0.5 leading-none rounded bg-amber-400/20 text-amber-300">
                  Exp
                </span>
              </span>
              <input
                type="checkbox"
                checked={autoTrimMargins}
                onChange={(e) => setAutoTrimMargins(e.target.checked)}
              />
            </label>

            <label className="flex items-center gap-2 cursor-pointer pt-1">
              <input
                type="checkbox"
                checked={ambientBackdrop}
                onChange={(e) => setAmbientBackdrop(e.target.checked)}
              />
              <span>Ambient page-tinted backdrop</span>
            </label>
            <div className="text-[11px] text-white/55 flex items-center gap-1.5 pt-0.5">
              <ZoomIn className="h-3 w-3 text-accent shrink-0" />
              Hold <code className="text-white/85">Z</code> or Middle-Click for
              2.3× Loupe Zoom
            </div>
          </div>

          <button
            onClick={saveAsGlobalDefaults}
            className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 rounded-md bg-white/10 hover:bg-white/20 text-xs font-medium cursor-pointer"
          >
            <Save className="h-3.5 w-3.5" />
            {savedDefaultToast
              ? "Saved as Global Default!"
              : "Save as Global Default"}
          </button>
        </div>
      )}

      {/* Main Zero-Padding Viewport */}
      {loading ? (
        <div className="h-full w-full flex flex-col items-center justify-center gap-2 text-white/75 text-xs">
          <Loader2 className="h-6 w-6 animate-spin text-accent" />
          Loading chapter pages...
        </div>
      ) : error ? (
        <div className="h-full w-full flex flex-col items-center justify-center gap-3 text-white p-6 text-center">
          <div className="text-sm font-medium text-rose-400">
            Could not load chapter pages
          </div>
          <div className="text-xs text-white/70 max-w-md">{error}</div>
          <div className="flex gap-2">
            {onOpenChapterList && (
              <button
                onClick={onOpenChapterList}
                className="px-3 py-1.5 rounded bg-white/15 text-xs cursor-pointer"
              >
                Chapter List
              </button>
            )}
            <button
              onClick={onClose}
              className="px-3 py-1.5 rounded bg-white/15 text-xs cursor-pointer"
            >
              Back to Library
            </button>
          </div>
        </div>
      ) : mode === "long-strip" ? (
        <div
          key={chapter?.id ?? "strip"}
          ref={stripContainerRef}
          data-native-scroll
          onScroll={handleStripScroll}
          onWheel={(e) => {
            // Release mid-chapter resume lock on explicit user scroll (keep top-of-chapter lock until page 0 loads)
            const anchor = pendingInitialAnchorRef.current;
            if (anchor && anchor.targetPage > 0) {
              pendingInitialAnchorRef.current = null;
            }
            // Scrolling up intentionally pauses hands-free auto-scroll
            if (autoScroll && e.deltaY < -10) {
              setAutoScroll(false);
            }
          }}
          onTouchStart={() => {
            const anchor = pendingInitialAnchorRef.current;
            if (anchor && anchor.targetPage > 0) {
              pendingInitialAnchorRef.current = null;
            }
          }}
          onClick={() => {
            if (showSettings || showBookmarks) {
              setShowSettings(false);
              setShowBookmarks(false);
            } else {
              setHudPinned((v) => !v);
            }
          }}
          className="relative h-full w-full overflow-y-auto overflow-x-hidden m-0 p-0"
        >
          <div
            className="mx-auto flex flex-col items-center p-0 m-0"
            style={{
              width: `${stripWidthPct}%`,
              maxWidth: "100vw",
              gap: `${pageGapPx}px`,
            }}
          >
            {pages.map((_url, idx) => {
              const isWide = Boolean(wideFlags[idx]);
              const isMounted =
                idx >= longStripWindow.start && idx <= longStripWindow.end;
              const recorded = pageMetricsRef.current[idx];
              const isSplitWide = splitWideSpreads && isWide;
              const slotStyle: React.CSSProperties = recorded
                ? isSplitWide
                  ? {
                      height: `${Math.max(
                        240,
                        Math.round(
                          2 *
                            (effectiveStripPx *
                              2 *
                              (recorded.height / Math.max(1, recorded.width))) +
                            pageGapPx
                        )
                      )}px`,
                    }
                  : { aspectRatio: `${recorded.width} / ${recorded.height}` }
                : { height: `${defaultPlaceholderHeight}px` };

              if (!isMounted) {
                return (
                  <div
                    key={`${chapter?.id}:${idx}`}
                    ref={(el) => {
                      pageSlotRefs.current[idx] = el;
                      pageRefs.current[idx] = null;
                    }}
                    style={slotStyle}
                    className="w-full bg-white/[0.02] flex items-center justify-center text-[11px] text-white/25 tabular-nums select-none"
                  >
                    {idx + 1}
                  </div>
                );
              }

              if (isSplitWide) {
                // Render right half then left half (JP manga RTL) or left then right (KR/CN)
                const halves =
                  session.entry?.countryOfOrigin === "JP"
                    ? ["right", "left"]
                    : ["left", "right"];
                return (
                  <div
                    key={`${chapter?.id}:${idx}`}
                    ref={(el) => {
                      pageSlotRefs.current[idx] = el;
                      pageRefs.current[idx] = el?.querySelector("img") ?? null;
                    }}
                    className="w-full flex flex-col"
                    style={{ gap: `${pageGapPx}px` }}
                  >
                    {halves.map((side) => (
                      <div
                        key={side}
                        className="w-full overflow-hidden relative"
                      >
                        <img
                          src={getDisplayPageUrl(idx)}
                          crossOrigin="anonymous"
                          alt={`Page ${idx + 1} (${side})`}
                          decoding="async"
                          draggable={false}
                          style={{
                            ...getPageImageStyle(idx),
                            width: "200%",
                            maxWidth: "none",
                            marginLeft: side === "right" ? "-100%" : "0%",
                          }}
                          className="h-auto block m-0 p-0"
                        />
                      </div>
                    ))}
                  </div>
                );
              }

              return (
                <div
                  key={`${chapter?.id}:${idx}`}
                  ref={(el) => {
                    pageSlotRefs.current[idx] = el;
                  }}
                  style={
                    recorded
                      ? { aspectRatio: `${recorded.width} / ${recorded.height}` }
                      : { minHeight: `${defaultPlaceholderHeight}px` }
                  }
                  className="w-full"
                >
                  <img
                    ref={(el) => {
                      pageRefs.current[idx] = el;
                    }}
                    src={getDisplayPageUrl(idx)}
                    crossOrigin="anonymous"
                    alt={`Page ${idx + 1}`}
                    decoding="async"
                    draggable={false}
                    onLoad={(ev) => {
                      const img = ev.currentTarget;
                      const container = stripContainerRef.current;
                      const anchor = pendingInitialAnchorRef.current;
                      const isAnchoredThisChapter = Boolean(
                        anchor && anchor.chapterId === chapter?.id
                      );

                      if (img.naturalWidth > 0 && img.naturalHeight > 0) {
                        const prev = pageMetricsRef.current[idx];
                        if (!prev && !isAnchoredThisChapter) {
                          // If an unmeasured page above the current scroll top just expanded,
                          // keep the visible reading position anchored (WebKitGTK lacks overflow-anchor).
                          const slot = pageSlotRefs.current[idx];
                          if (
                            container &&
                            slot &&
                            slot.offsetTop + defaultPlaceholderHeight <=
                              container.scrollTop + 4
                          ) {
                            const delta =
                              slot.offsetHeight - defaultPlaceholderHeight;
                            if (Math.abs(delta) > 2) {
                              container.scrollTop += delta;
                            }
                          }
                        }
                        if (
                          !prev ||
                          prev.width !== img.naturalWidth ||
                          prev.height !== img.naturalHeight
                        ) {
                          pageMetricsRef.current[idx] = {
                            width: img.naturalWidth,
                            height: img.naturalHeight,
                            pixels: img.naturalWidth * img.naturalHeight,
                          };
                          setMetricsTick((t) => t + 1);
                        }
                      }

                      if (isAnchoredThisChapter && anchor && container) {
                        if (anchor.targetPage <= 0) {
                          container.scrollTop = 0;
                          if (idx === 0) {
                            pendingInitialAnchorRef.current = null;
                          }
                        } else {
                          if (idx === anchor.targetPage) anchor.targetLoaded = true;
                          if (idx === anchor.targetPage - 1) anchor.prevLoaded = true;
                          const targetSlot = pageSlotRefs.current[anchor.targetPage];
                          if (targetSlot) {
                            container.scrollTop = targetSlot.offsetTop;
                          }
                          if (anchor.targetLoaded && anchor.prevLoaded) {
                            pendingInitialAnchorRef.current = null;
                          }
                        }
                      }
                      if (img.naturalWidth > img.naturalHeight * 1.15) {
                        setWideFlags((prev) =>
                          prev[idx] ? prev : { ...prev, [idx]: true }
                        );
                      }
                      if (autoTrimMargins) {
                        const trim = detectScannerMargins(img);
                        if (trim) {
                          setTrimMap((prev) => ({ ...prev, [idx]: trim }));
                        }
                      }
                    }}
                    onError={() => {
                      const anchor = pendingInitialAnchorRef.current;
                      if (
                        anchor &&
                        anchor.chapterId === chapter?.id &&
                        idx === anchor.targetPage
                      ) {
                        pendingInitialAnchorRef.current = null;
                      }
                    }}
                    style={getPageImageStyle(idx)}
                    className="w-full h-auto block m-0 p-0"
                  />
                </div>
              );
            })}

            {/* End-of-Chapter Transition Card */}
            <div
              onClick={(ev) => ev.stopPropagation()}
              className="w-full max-w-lg my-14 mx-auto rounded-2xl border border-white/15 bg-neutral-900/92 text-white p-6 text-center space-y-4 backdrop-blur-xl shadow-2xl"
            >
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-center justify-center gap-2 text-[11px]">
                  <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-white/10 text-white/85 font-medium">
                    <BookOpen className="h-3 w-3 text-accent" />
                    Finished{" "}
                    {chapter?.chapterNumber !== null
                      ? `Chapter ${chapter?.chapterNumber}`
                      : chapter?.rawName}
                  </span>
                  {lastSyncStatus ? (
                    <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-emerald-500/18 border border-emerald-400/35 text-emerald-300 font-medium">
                      <CheckCircle2 className="h-3 w-3" />
                      {lastSyncStatus}
                    </span>
                  ) : settings.incognitoMode || session.entry?.privateMode ? (
                    <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-white/8 text-white/55">
                      Private · Not synced
                    </span>
                  ) : null}
                </div>
                <div className="text-base font-bold truncate pt-0.5">
                  {session.title}
                </div>
                {hasNextChapter && nextChapter && (
                  <div className="text-xs text-white/65 truncate">
                    Up Next:{" "}
                    <span className="text-white/90 font-medium">
                      {nextChapter.chapterNumber !== null
                        ? `Ch. ${nextChapter.chapterNumber}`
                        : "Next"}
                      {nextChapter.rawName ? ` — ${nextChapter.rawName}` : ""}
                    </span>
                  </div>
                )}
              </div>

              {/* Optional Finish-Series AniList Score & Complete Prompt */}
              {isFinalSeriesChapter && session.entry && (
                <div className="rounded-xl border border-white/12 bg-white/6 p-3.5 space-y-2.5 text-xs">
                  <div className="font-semibold flex items-center justify-center gap-1.5 text-amber-300">
                    <Star className="h-3.5 w-3.5 fill-current" />
                    {finishRatingSaved
                      ? "Saved to AniList!"
                      : "Reached the latest chapter — Rate on AniList?"}
                  </div>
                  <div className="flex items-center justify-center gap-1 flex-wrap">
                    {[1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map((s) => (
                      <button
                        key={s}
                        onClick={() => {
                          setFinishRating(s);
                          setFinishRatingSaved(false);
                        }}
                        className={`h-7 w-7 rounded-lg text-xs font-semibold cursor-pointer transition-colors ${
                          finishRating === s
                            ? "bg-amber-400 text-black"
                            : "bg-white/10 text-white/80 hover:bg-white/20"
                        }`}
                      >
                        {s}
                      </button>
                    ))}
                  </div>
                  <div className="flex items-center justify-center gap-2">
                    <button
                      disabled={savingFinishRating || finishRating <= 0}
                      onClick={async () => {
                        if (!session.entry) return;
                        setSavingFinishRating(true);
                        try {
                          await api.updateEntryMetadata(
                            session.entry.id,
                            "COMPLETED",
                            finishRating
                          );
                          await onLibraryUpdated();
                          setFinishRatingSaved(true);
                          showToast(`Rated ${finishRating}/10 & marked Completed`);
                        } finally {
                          setSavingFinishRating(false);
                        }
                      }}
                      className="px-3 py-1.5 rounded-lg bg-amber-400 text-black font-semibold cursor-pointer disabled:opacity-45"
                    >
                      Save Score &amp; Mark Completed
                    </button>
                  </div>
                </div>
              )}

              <div className="flex flex-wrap items-center justify-center gap-2">
                {hasNextChapter && nextChapter && (
                  <button
                    onClick={goNextChapter}
                    className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-accent hover:brightness-110 text-accent-fg text-xs font-semibold cursor-pointer"
                  >
                    Next:{" "}
                    {nextChapter.chapterNumber !== null
                      ? `Ch. ${nextChapter.chapterNumber}`
                      : nextChapter.rawName}
                    <ChevronRight className="h-4 w-4" />
                  </button>
                )}

                {onOpenChapterList && (
                  <button
                    onClick={onOpenChapterList}
                    className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-white/20 bg-white/10 hover:bg-white/20 text-xs font-medium cursor-pointer"
                  >
                    <List className="h-3.5 w-3.5" /> Chapter List
                  </button>
                )}

                <button
                  onClick={onClose}
                  className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-white/20 bg-white/5 hover:bg-white/15 text-xs font-medium cursor-pointer"
                >
                  <Library className="h-3.5 w-3.5" /> Back to Library
                </button>
              </div>
            </div>
          </div>
        </div>
      ) : (
        /* Single / Smart Double-Page Spread Mode (Zero Padding Edge-to-Edge) */
        <div
          className="h-full w-full flex items-center justify-center overflow-auto m-0 p-0 relative"
          onClick={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const relX = (e.clientX - rect.left) / rect.width;
            if (relX < 0.3) {
              if (isRtl) stepForward();
              else stepBackward();
            } else if (relX > 0.7) {
              if (isRtl) stepBackward();
              else stepForward();
            } else {
              if (showSettings || showBookmarks) {
                setShowSettings(false);
                setShowBookmarks(false);
              } else {
                setHudPinned((v) => !v);
              }
            }
          }}
        >
          <div className="flex items-center justify-center gap-0 m-0 p-0 max-w-full max-h-full">
            {orderedSpread.map((pageIdx) => (
              <img
                key={`${chapter?.id}:${pageIdx}`}
                ref={(el) => {
                  pageRefs.current[pageIdx] = el;
                }}
                src={getDisplayPageUrl(pageIdx)}
                crossOrigin="anonymous"
                alt={`Page ${pageIdx + 1}`}
                decoding="async"
                onLoad={(ev) => {
                  const img = ev.currentTarget;
                  if (img.naturalWidth > img.naturalHeight * 1.15) {
                    setWideFlags((prev) =>
                      prev[pageIdx] ? prev : { ...prev, [pageIdx]: true }
                    );
                  }
                  if (autoTrimMargins) {
                    const trim = detectScannerMargins(img);
                    if (trim) {
                      setTrimMap((prev) => ({ ...prev, [pageIdx]: trim }));
                    }
                  }
                }}
                style={getPageImageStyle(pageIdx)}
                className={
                  zoom === "fit-height"
                    ? "max-h-screen w-auto object-contain block m-0 p-0"
                    : zoom === "fit-width"
                      ? orderedSpread.length > 1
                        ? "max-w-[50vw] h-auto object-contain block m-0 p-0"
                        : "max-w-screen w-full h-auto object-contain block m-0 p-0"
                      : "max-w-none max-h-none block m-0 p-0"
                }
              />
            ))}
          </div>

          {/* End-of-Chapter Transition Overlay for Single / Spread Modes */}
          {showPagedEndCard && (
            <div
              onClick={(ev) => ev.stopPropagation()}
              className="animate-modal-backdrop fixed inset-0 z-40 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
            >
              <div className="animate-modal-surface w-full max-w-md rounded-2xl border border-white/15 bg-neutral-900/95 text-white p-6 text-center space-y-4 shadow-2xl">
                <div className="space-y-1.5">
                  <div className="flex flex-wrap items-center justify-center gap-2 text-[11px]">
                    <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-white/10 text-white/85 font-medium">
                      <BookOpen className="h-3 w-3 text-accent" />
                      Finished{" "}
                      {chapter?.chapterNumber !== null
                        ? `Chapter ${chapter?.chapterNumber}`
                        : chapter?.rawName}
                    </span>
                    {lastSyncStatus && (
                      <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-emerald-500/18 border border-emerald-400/35 text-emerald-300 font-medium">
                        <CheckCircle2 className="h-3 w-3" />
                        {lastSyncStatus}
                      </span>
                    )}
                  </div>
                  <div className="text-base font-bold truncate">
                    {session.title}
                  </div>
                  {hasNextChapter && nextChapter && (
                    <div className="text-xs text-white/65 truncate">
                      Up Next:{" "}
                      <span className="text-white/90 font-medium">
                        {nextChapter.chapterNumber !== null
                          ? `Ch. ${nextChapter.chapterNumber}`
                          : "Next"}
                        {nextChapter.rawName ? ` — ${nextChapter.rawName}` : ""}
                      </span>
                    </div>
                  )}
                </div>

                <div className="flex flex-wrap items-center justify-center gap-2">
                  {hasNextChapter && nextChapter && (
                    <button
                      onClick={goNextChapter}
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-accent hover:brightness-110 text-accent-fg text-xs font-semibold cursor-pointer"
                    >
                      Continue · Enter
                      <ChevronRight className="h-4 w-4" />
                    </button>
                  )}
                  <button
                    onClick={() => setShowPagedEndCard(false)}
                    className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg border border-white/20 bg-white/10 hover:bg-white/20 text-xs font-medium cursor-pointer"
                  >
                    Stay on Page
                  </button>
                  {onOpenChapterList && (
                    <button
                      onClick={onOpenChapterList}
                      className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg border border-white/20 bg-white/5 hover:bg-white/15 text-xs font-medium cursor-pointer"
                    >
                      <List className="h-3.5 w-3.5" /> Chapters
                    </button>
                  )}
                  <button
                    onClick={onClose}
                    className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg border border-white/20 bg-white/5 hover:bg-white/15 text-xs font-medium cursor-pointer"
                  >
                    <Library className="h-3.5 w-3.5" /> Library
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Interactive Drag-to-Crop Panel Overlay */}
      {cropMode && (
        <div
          className="fixed inset-0 z-50 bg-black/45 cursor-crosshair select-none"
          onMouseDown={(e) => {
            if (e.button !== 0) return;
            setCropDragStart({ x: e.clientX, y: e.clientY });
            setCropRect({ x: e.clientX, y: e.clientY, w: 0, h: 0 });
          }}
          onMouseMove={(e) => {
            if (!cropDragStart) return;
            const x = Math.min(cropDragStart.x, e.clientX);
            const y = Math.min(cropDragStart.y, e.clientY);
            const w = Math.abs(e.clientX - cropDragStart.x);
            const h = Math.abs(e.clientY - cropDragStart.y);
            setCropRect({ x, y, w, h });
          }}
          onMouseUp={() => setCropDragStart(null)}
        >
          <div className="fixed top-4 left-1/2 -translate-x-1/2 rounded-full bg-neutral-950/90 border border-white/20 text-white px-4 py-1.5 text-xs shadow-xl pointer-events-none">
            Drag across any panel to crop · Esc to cancel
          </div>

          {cropRect && cropRect.w > 4 && cropRect.h > 4 && (
            <>
              <div
                className="fixed border-2 border-accent bg-accent/12 pointer-events-none shadow-lg"
                style={{
                  left: cropRect.x,
                  top: cropRect.y,
                  width: cropRect.w,
                  height: cropRect.h,
                }}
              />
              {!cropDragStart && cropRect.w > 12 && cropRect.h > 12 && (
                <div
                  onMouseDown={(e) => e.stopPropagation()}
                  className="fixed z-50 flex items-center gap-1.5 rounded-full bg-neutral-950/95 border border-white/20 p-1.5 shadow-2xl text-xs text-white"
                  style={{
                    left: Math.min(
                      window.innerWidth - 260,
                      Math.max(12, cropRect.x)
                    ),
                    top: Math.min(
                      window.innerHeight - 54,
                      cropRect.y + cropRect.h + 10
                    ),
                  }}
                >
                  <button
                    onClick={() => handleCopyPanel(cropRect)}
                    className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-accent hover:brightness-110 text-accent-fg font-semibold cursor-pointer"
                  >
                    <Copy className="h-3.5 w-3.5" /> Copy
                  </button>
                  <button
                    onClick={() => handleSavePanel(cropRect)}
                    className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-white/15 hover:bg-white/25 font-medium cursor-pointer"
                  >
                    <Download className="h-3.5 w-3.5" /> Save Clip
                  </button>
                  <button
                    onClick={() => {
                      setCropMode(false);
                      setCropRect(null);
                    }}
                    className="px-2.5 py-1 rounded-full text-white/70 hover:text-white cursor-pointer"
                  >
                    Cancel
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      )}

      {/* Visual Page Thumbnail Filmstrip Drawer */}
      {showFilmstrip && pages.length > 0 && (
        <div
          onClick={(e) => e.stopPropagation()}
          onMouseEnter={() => setEdgeHover(true)}
          onMouseLeave={() => setEdgeHover(false)}
          className="animate-fade-soft fixed bottom-18 inset-x-4 z-40 flex justify-center pointer-events-auto"
        >
          <div
            ref={filmstripRef}
            onScroll={(e) => {
              const el = e.currentTarget;
              const estIdx = Math.max(
                0,
                Math.min(
                  pages.length - 1,
                  Math.round((el.scrollLeft + el.clientWidth / 2) / 78)
                )
              );
              setFilmstripCenterIdx((prev) =>
                Math.abs(prev - estIdx) >= 3 ? estIdx : prev
              );
            }}
            onWheel={(e) => {
              if (filmstripRef.current && Math.abs(e.deltaY) > 0) {
                e.preventDefault();
                filmstripRef.current.scrollLeft += e.deltaY * 1.4;
              }
            }}
            className="w-full max-w-5xl rounded-2xl bg-neutral-950/92 backdrop-blur-md border border-white/14 shadow-2xl p-3 flex items-center gap-2.5 overflow-x-auto"
          >
            {pages.map((url, idx) => {
              const active = idx === currentPage;
              const thumbMounted = Math.abs(idx - filmstripCenterIdx) <= 14;
              return (
                <button
                  key={`${chapter?.id}:thumb:${idx}`}
                  data-thumb-idx={idx}
                  onClick={() => {
                    pendingInitialAnchorRef.current = null;
                    setCurrentPage(idx);
                    if (mode === "long-strip") {
                      (pageSlotRefs.current[idx] ?? pageRefs.current[idx])?.scrollIntoView({
                        behavior: "auto",
                        block: "start",
                      });
                    }
                  }}
                  className={`relative shrink-0 rounded-lg overflow-hidden cursor-pointer transition-all ${
                    active
                      ? "ring-2 ring-accent scale-[1.03]"
                      : "opacity-65 hover:opacity-100"
                  }`}
                >
                  {thumbMounted ? (
                    <img
                      src={url}
                      alt={`Page ${idx + 1}`}
                      loading="lazy"
                      decoding="async"
                      className="h-24 w-17 object-cover bg-neutral-900 block"
                    />
                  ) : (
                    <div className="h-24 w-17 bg-neutral-900 flex items-center justify-center text-[11px] text-white/35 tabular-nums">
                      {idx + 1}
                    </div>
                  )}
                  <span
                    className={`absolute bottom-1 inset-x-1 text-center text-[10px] font-bold rounded py-0.5 leading-none tabular-nums ${
                      active
                        ? "bg-accent text-accent-fg"
                        : "bg-black/75 text-white/85"
                    }`}
                  >
                    {idx + 1}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}

      {/* Floating Translucent Pill Bottom Scrubber HUD with Hover Thumbnail Preview */}
      <div
        onMouseEnter={() => setEdgeHover(true)}
        onMouseLeave={() => {
          setEdgeHover(false);
          setScrubberHover(null);
        }}
        className={`fixed bottom-3 inset-x-3 z-40 flex justify-center transition-all duration-180 ${
          hudVisible
            ? "opacity-100 translate-y-0 pointer-events-auto"
            : "opacity-0 translate-y-3 pointer-events-none invisible"
        }`}
      >
        <div
          className={`relative w-full max-w-4xl flex items-center gap-3 px-4 py-2 rounded-full bg-neutral-950/90 text-white border border-white/14 shadow-2xl text-xs ${
            hudVisible ? "backdrop-blur-md" : ""
          }`}
        >
          <button
            onClick={() => setShowFilmstrip((v) => !v)}
            className="tabular-nums font-semibold shrink-0 px-2.5 py-1 rounded-full bg-white/10 hover:bg-white/20 cursor-pointer transition-colors"
            title="Toggle visual page filmstrip"
          >
            {pages.length > 0 ? `${currentPage + 1} / ${pages.length}` : "0 / 0"}
          </button>

          <div
            className="relative flex-1 flex items-center"
            onMouseMove={(ev) => {
              if (pages.length <= 1) return;
              const rect = ev.currentTarget.getBoundingClientRect();
              if (rect.width <= 0) return;
              const ratio = Math.max(
                0,
                Math.min(1, (ev.clientX - rect.left) / rect.width)
              );
              const idx = Math.min(
                pages.length - 1,
                Math.round(ratio * (pages.length - 1))
              );
              setScrubberHover({ pageIdx: idx, leftPct: ratio * 100 });
            }}
            onMouseLeave={() => setScrubberHover(null)}
          >
            {/* Hover Scrubber Thumbnail Preview */}
            {scrubberHover &&
              !showFilmstrip &&
              pages[scrubberHover.pageIdx] && (
                <div
                  className="pointer-events-none absolute bottom-8 -translate-x-1/2 rounded-xl border border-white/20 bg-neutral-950/95 p-1.5 shadow-2xl flex flex-col items-center gap-1"
                  style={{
                    left: `${Math.max(10, Math.min(90, scrubberHover.leftPct))}%`,
                  }}
                >
                  <img
                    src={pages[scrubberHover.pageIdx]}
                    alt=""
                    className="h-28 w-20 object-cover rounded-lg bg-neutral-900 block"
                  />
                  <span className="text-[10px] font-bold tabular-nums text-white/90">
                    Page {scrubberHover.pageIdx + 1}
                  </span>
                </div>
              )}

            <input
              type="range"
              min={0}
              max={Math.max(0, pages.length - 1)}
              value={currentPage}
              onChange={(e) => {
                const target = Number(e.target.value);
                pendingInitialAnchorRef.current = null;
                setCurrentPage(target);
                if (mode === "long-strip") {
                  (pageSlotRefs.current[target] ?? pageRefs.current[target])?.scrollIntoView({
                    behavior: "auto",
                    block: "start",
                  });
                }
              }}
              className="w-full"
            />
          </div>

          <span className="text-[11px] text-white/55 hidden md:inline shrink-0">
            {formatKeyLabel(keybinds.toggleHud)} HUD ·{" "}
            {formatKeyLabel(keybinds.toggleFullscreen)} Full ·{" "}
            {formatKeyLabel(keybinds.bookmarkPage)} Bookmark · Hold Z Loupe
          </span>
        </div>
      </div>
    </div>
  );
}
