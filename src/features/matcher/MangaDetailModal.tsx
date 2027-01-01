import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useCallback,
} from "react";
import { createPortal } from "react-dom";
import { hasReadChapter, nextUnreadIndex, progressPercent } from "@/features/library/progress";
import {
  X,
  Search,
  RefreshCw,
  Link2,
  CheckCircle2,
  AlertTriangle,
  Eye,
  BookOpen,
  ArrowLeftRight,
  Lock,
  Unlock,
  Loader2,
  Layers,
  Sparkles,
  Download,
  Globe,
  ArrowUpDown,
  Star,
  CheckCheck,
  Minus,
  Plus,
  Unlink,
  Clock,
  ClipboardPaste,
  HelpCircle,
  Pin,
  PinOff,
  CheckSquare,
  Square,
  Compass,
  Image as ImageIcon,
  RotateCcw,
  CalendarClock,
  ExternalLink,
  Wand2,
  SlidersHorizontal,
} from "lucide-react";
import {
  api,
  type AniListMediaDetails,
  type AppSettings,
  type ChapterFallbackHit,
  type ChapterHistoryState,
  type CoverCandidate,
  type ExtensionHealthItem,
  type LibraryEntry,
  type NormalizedChapter,
  type SecondarySearchHit,
  type SecondaryTrackerAccount,
  type SecondaryTrackerLink,
  type SourceMatchCandidate,
  type UpscalerStatus,
} from "@/api/commands";
import { pickEntryTitle } from "@/presets";
import { ThemedSelect } from "@/components/ThemedSelect";
import { CoverImage } from "@/components/CoverImage";
import { RetrackUntrackedModal } from "@/components/RetrackUntrackedModal";
import { predictReleaseCadence } from "@/utils/cadence";
import { extractCoverPalette, type CoverPalette } from "@/utils/coverPalette";

interface MangaDetailModalProps {
  entry: LibraryEntry;
  directAniList: boolean;
  suwayomiAnilistConnected?: boolean;
  allEntries?: LibraryEntry[];
  initialMode?: "chapters" | "matcher";
  originRect?: DOMRect | null;
  extHealth?: ExtensionHealthItem[];
  settings?: AppSettings | null;
  onUpdateSettings?: (patch: Partial<AppSettings>) => Promise<void>;
  titleLanguage?: string;
  onClose: () => void;
  onLibraryChanged: () => Promise<void>;
  onOpenReader?: (
    entry: LibraryEntry,
    chapters: NormalizedChapter[],
    chapterIndex: number,
    overrideSourceName?: string
  ) => void;
}

function formatRelativeDate(epochMs: number | null): string {
  if (!epochMs || epochMs <= 0) return "";
  const ms = epochMs < 1e12 ? epochMs * 1000 : epochMs;
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 3600) return `${Math.max(1, Math.floor(diffSec / 60))}m ago`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h ago`;
  const days = Math.floor(diffSec / 86400);
  if (days < 30) return `${days}d ago`;
  if (days < 365) return `${Math.floor(days / 30)}mo ago`;
  return `${Math.floor(days / 365)}y ago`;
}

export function MangaDetailModal({
  entry,
  directAniList,
  suwayomiAnilistConnected = false,
  allEntries = [],
  initialMode,
  originRect = null,
  extHealth = [],
  settings = null,
  onUpdateSettings,
  titleLanguage = "english",
  onClose,
  onLibraryChanged,
  onOpenReader,
}: MangaDetailModalProps) {
  const [mode, setMode] = useState<
    "matcher" | "chapters" | "related" | "cover" | "info"
  >(initialMode ?? (entry.binding ? "chapters" : "matcher"));
  const [showRetrackModal, setShowRetrackModal] = useState(false);
  const [unbindingTrack, setUnbindingTrack] = useState(false);
  // Shared-Element Cover Morph (Grid Card -> Modal Poster)
  const posterRef = useRef<HTMLButtonElement | null>(null);
  const [morphHidden, setMorphHidden] = useState(Boolean(originRect && entry.coverUrl));
  const [morphClone, setMorphClone] = useState<{
    src: string;
    from: DOMRect;
    to: DOMRect;
    active: boolean;
  } | null>(null);

  // Secondary Trackers (MAL / MangaUpdates)
  const [secAccounts, setSecAccounts] = useState<SecondaryTrackerAccount[]>([]);
  const [secLinks, setSecLinks] = useState<SecondaryTrackerLink[]>([]);
  const [secSearchProv, setSecSearchProv] = useState<"mal" | "mangaupdates" | null>(null);
  const [secHits, setSecHits] = useState<SecondarySearchHit[]>([]);
  const [secBusy, setSecBusy] = useState(false);

  // Opt-In Per-Manga Cover Palette Tinting (default OFF)
  const [coverPalette, setCoverPalette] = useState<CoverPalette | null>(null);
  const [coverCandidates, setCoverCandidates] = useState<CoverCandidate[]>([]);
  const [coversLoading, setCoversLoading] = useState(false);
  const [customCoverDraft, setCustomCoverDraft] = useState("");
  const [customQuery, setCustomQuery] = useState("");
  const [showUrlHelp, setShowUrlHelp] = useState(false);
  const [sourceFilter, setSourceFilter] = useState<string>("all");
  const [candidates, setCandidates] = useState<SourceMatchCandidate[]>([]);
  const [searching, setSearching] = useState(false);
  const [previewCand, setPreviewCand] = useState<SourceMatchCandidate | null>(
    null
  );
  const [previewChapters, setPreviewChapters] = useState<NormalizedChapter[]>(
    []
  );
  const [previewLoading, setPreviewLoading] = useState(false);

  const [chapters, setChapters] = useState<NormalizedChapter[]>([]);
  const [chaptersLoading, setChaptersLoading] = useState(false);
  const [historyMap, setHistoryMap] = useState<
    Record<string, ChapterHistoryState>
  >({});
  const [chapterSearch, setChapterSearch] = useState("");
  const [chapterFilter, setChapterFilter] = useState<
    "all" | "unread" | "downloaded"
  >("all");
  const [expandedAltId, setExpandedAltId] = useState<string | null>(null);
  const [sortAsc, setSortAsc] = useState(false);

  // Batch chapter multi-select state (supports Shift-click range selection)
  const [selectMode, setSelectMode] = useState(false);
  const [selectedChapterIds, setSelectedChapterIds] = useState<Set<string>>(
    () => new Set()
  );
  const [lastSelectedPos, setLastSelectedPos] = useState<number | null>(null);
  const [batchBusy, setBatchBusy] = useState(false);

  // Editorial AniList details (synopsis, genres, status, relations & recommendations)
  const [mediaDetails, setMediaDetails] = useState<AniListMediaDetails | null>(
    null
  );
  const [synopsisExpanded, setSynopsisExpanded] = useState(false);
  const [addingRelatedId, setAddingRelatedId] = useState<number | null>(null);

  // Custom AniList Lists Manager
  const [availableCustomLists, setAvailableCustomLists] = useState<string[]>(
    []
  );
  const [newCustomListDraft, setNewCustomListDraft] = useState("");
  const [savingCustomLists, setSavingCustomLists] = useState(false);

  const [fallbackForChapter, setFallbackForChapter] = useState<number | null>(
    null
  );
  const [fallbackHits, setFallbackHits] = useState<ChapterFallbackHit[]>([]);
  const [fallbackLoading, setFallbackLoading] = useState(false);
  const [upscalerStatus, setUpscalerStatus] = useState<UpscalerStatus | null>(
    null
  );
  const [installingUpscaler, setInstallingUpscaler] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const focusChapterRef = useRef<HTMLDivElement | null>(null);
  const noticeTimerRef = useRef<number | null>(null);
  const displayTitle = pickEntryTitle(entry, titleLanguage);

  // Close on Escape (yield to nested Retrack modal when open)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !showRetrackModal) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, showRetrackModal]);

  useEffect(() => {
    return () => {
      if (noticeTimerRef.current !== null) {
        window.clearTimeout(noticeTimerRef.current);
      }
    };
  }, []);

  const isUrlQuery = /^https?:\/\//i.test(customQuery.trim());

  const runMatcher = useCallback(
    async (queryOverride: string | null = null) => {
      setSearching(true);
      setSourceFilter("all");
      setError(null);
      try {
        const cleaned = queryOverride?.trim() || null;
        const results =
          cleaned && /^https?:\/\//i.test(cleaned)
            ? await api.resolveMangaUrl(entry.id, cleaned)
            : await api.searchSourcesForEntry(entry.id, cleaned);
        setCandidates(results);
      } catch (err) {
        setError(String(err));
      } finally {
        setSearching(false);
      }
    },
    [entry.id]
  );

  const handlePasteUrlFromClipboard = async () => {
    try {
      const text = (await navigator.clipboard.readText()).trim();
      if (!text) {
        setError("Clipboard is empty. Copy a manga page URL first.");
        return;
      }
      setCustomQuery(text);
      await runMatcher(text);
    } catch {
      setShowUrlHelp(true);
      setError("Could not read clipboard automatically — press Ctrl+V in the box above.");
    }
  };

  const matcherSources = useMemo(() => {
    const map = new Map<string, { name: string; count: number }>();
    for (const c of candidates) {
      const existing = map.get(c.sourceId);
      if (existing) existing.count += 1;
      else map.set(c.sourceId, { name: c.sourceName, count: 1 });
    }
    return Array.from(map.entries());
  }, [candidates]);

  const visibleCandidates = useMemo(() => {
    if (sourceFilter === "all") return candidates;
    return candidates.filter((c) => c.sourceId === sourceFilter);
  }, [candidates, sourceFilter]);

  const handleTogglePrivate = async () => {
    try {
      const next = !entry.privateMode;
      await api.setEntryPrivateMode(entry.id, next);
      await onLibraryChanged();
      showTempNotice(
        next
          ? "Private mode on · Progress stays on this device"
          : "Private mode off · Progress sync resumed"
      );
    } catch (err) {
      setError(String(err));
    }
  };

  const loadBoundChapters = useCallback(async (forceRefresh = false) => {
    if (!entry.binding) return;
    setChaptersLoading(true);
    setError(null);
    try {
      const [list, hist] = await Promise.all([
        api.fetchMangaChapters(
          entry.binding.mangaId,
          entry.binding.providerType,
          entry.totalChapters,
          entry.scanlatorPreference,
          forceRefresh
        ),
        api.getEntryChapterHistory(entry.id).catch(() => []),
      ]);
      setChapters(list);
      const map: Record<string, ChapterHistoryState> = {};
      for (const h of hist) map[h.chapterId] = h;
      setHistoryMap(map);
    } catch (err) {
      setError(String(err));
    } finally {
      setChaptersLoading(false);
    }
  }, [entry.binding, entry.id, entry.totalChapters, entry.scanlatorPreference]);

  const loadCovers = useCallback(async () => {
    setCoversLoading(true);
    setError(null);
    try {
      const list = await api.fetchCoverCandidates(entry.id);
      setCoverCandidates(list);
    } catch (err) {
      setError(String(err));
    } finally {
      setCoversLoading(false);
    }
  }, [entry.id]);

  useEffect(() => {
    if (mode === "matcher") {
      runMatcher(null);
    } else if (mode === "chapters" && entry.binding) {
      loadBoundChapters();
    } else if (mode === "cover") {
      loadCovers();
    }
  }, [mode, entry.binding?.mangaId, runMatcher, loadBoundChapters, loadCovers]);

  const handleSelectCover = async (url: string | null) => {
    try {
      await api.setEntryCustomCover(entry.id, url);
      await onLibraryChanged();
      setMode(entry.binding ? "chapters" : "matcher");
      showTempNotice(url ? "Cover updated" : "Restored AniList cover");
    } catch (err) {
      setError(String(err));
    }
  };

  // Fetch cached AniList editorial metadata (synopsis, genres, relations & recommendations)
  useEffect(() => {
    if (!entry.anilistId) {
      setMediaDetails(null);
      return;
    }
    let active = true;
    api
      .getAnilistMediaDetails(entry.anilistId, false)
      .then((d) => {
        if (active) setMediaDetails(d);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [entry.anilistId]);

  // Fetch available AniList custom lists for 1-click assignment
  useEffect(() => {
    if (entry.localOnly || !directAniList) return;
    let active = true;
    api
      .getAnilistCustomLists()
      .then((lists) => {
        if (active) setAvailableCustomLists(lists);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [entry.localOnly, entry.id, directAniList]);

  const handleToggleCustomList = async (listName: string) => {
    const clean = listName.trim();
    if (!clean) return;
    setSavingCustomLists(true);
    try {
      const has = entry.customLists.includes(clean);
      const next = has
        ? entry.customLists.filter((l) => l !== clean)
        : [...entry.customLists, clean];
      const res = await api.updateEntryCustomLists(entry.id, next);
      if (!availableCustomLists.includes(clean)) {
        setAvailableCustomLists((prev) => [...prev, clean].sort());
      }
      await onLibraryChanged();
      showTempNotice(
        res.syncedRemote
          ? `Updated custom lists on AniList`
          : `Updated custom lists locally`
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setSavingCustomLists(false);
    }
  };

  const existingAnilistIds = useMemo(() => {
    const s = new Set<number>();
    for (const e of allEntries) {
      if (e.anilistId) s.add(e.anilistId);
    }
    if (entry.anilistId) s.add(entry.anilistId);
    return s;
  }, [allEntries, entry.anilistId]);

  const handleTogglePin = async () => {
    try {
      const next = !entry.pinned;
      await api.setEntryPinned(entry.id, next);
      await onLibraryChanged();
      showTempNotice(next ? "Pinned to top of Library" : "Unpinned");
    } catch (err) {
      setError(String(err));
    }
  };

  useEffect(() => {
    api
      .getUpscalerStatus()
      .then(setUpscalerStatus)
      .catch(() => {});
  }, []);

  const currentUpscale = entry.upscaleMode ?? "off";
  const handleCycleUpscale = async () => {
    const order: Array<"off" | "crisp" | "ai"> = ["off", "crisp", "ai"];
    const next = order[(order.indexOf(currentUpscale) + 1) % order.length];
    try {
      await api.setEntryUpscaleMode(entry.id, next);
      await onLibraryChanged();
      showTempNotice(
        next === "off"
          ? "Upscaler off for this manga"
          : next === "crisp"
            ? "Upscaler: Crisp GPU 2× (instant shader)"
            : upscalerStatus?.installed
              ? "Upscaler: Real-CUGAN AI 2× (Vulkan)"
              : "Upscaler: AI 2× (install Real-CUGAN below or uses Crisp GPU)"
      );
    } catch (err) {
      setError(String(err));
    }
  };

  const handleInstallUpscaler = async () => {
    setInstallingUpscaler(true);
    setError(null);
    try {
      const st = await api.installAiUpscaler();
      setUpscalerStatus(st);
      showTempNotice("Real-CUGAN AI 2× installed!");
    } catch (err) {
      setError(String(err));
    } finally {
      setInstallingUpscaler(false);
    }
  };

  const handleToggleChapterSelect = (
    chapterId: string,
    pos: number,
    shiftKey: boolean
  ) => {
    setSelectedChapterIds((prev) => {
      const next = new Set(prev);
      if (shiftKey && lastSelectedPos !== null) {
        const start = Math.min(lastSelectedPos, pos);
        const end = Math.max(lastSelectedPos, pos);
        for (let i = start; i <= end; i++) {
          const item = displayedChapters[i];
          if (item) next.add(item.ch.id);
        }
      } else {
        if (next.has(chapterId)) next.delete(chapterId);
        else next.add(chapterId);
      }
      return next;
    });
    setLastSelectedPos(pos);
  };

  const handleBatchDownload = async () => {
    const targets = chapters.filter(
      (c) => selectedChapterIds.has(c.id) && !c.isDownloaded
    );
    if (targets.length === 0) {
      showTempNotice("All selected chapters are already downloaded.");
      return;
    }
    setBatchBusy(true);
    let ok = 0;
    try {
      for (const ch of targets) {
        try {
          await api.enqueueChapterDownload(ch.id);
          ok += 1;
        } catch {
          // continue queuing remaining chapters
        }
      }
      showTempNotice(`Queued ${ok} chapter(s) for .cbz download.`);
      setSelectMode(false);
      setSelectedChapterIds(new Set());
    } finally {
      setBatchBusy(false);
    }
  };

  const handleBatchMarkRead = async (markRead: boolean) => {
    const nums = chapters
      .filter((c) => selectedChapterIds.has(c.id) && c.chapterNumber !== null)
      .map((c) => Math.floor(c.chapterNumber!));
    if (nums.length === 0) return;
    const target = markRead
      ? Math.max(...nums)
      : Math.max(0, Math.min(...nums) - 1);
    await handleSetProgress(target);
    setSelectMode(false);
    setSelectedChapterIds(new Set());
  };

  const handleAddRelatedToPlanning = async (item: {
    anilistId: number;
    titleRomaji: string;
    titleEnglish: string | null;
    coverUrl: string | null;
    chapters: number | null;
    isAdult: boolean;
  }) => {
    setAddingRelatedId(item.anilistId);
    try {
      await api.addAnilistMangaToLibrary({
        anilistId: item.anilistId,
        titleRomaji: item.titleRomaji,
        titleEnglish: item.titleEnglish,
        coverUrl: item.coverUrl,
        chapters: item.chapters,
        isAdult: item.isAdult,
        initialStatus: "PLANNING",
      });
      await onLibraryChanged();
      showTempNotice(`Added "${item.titleEnglish || item.titleRomaji}" to Planning`);
    } catch (err) {
      setError(String(err));
    } finally {
      setAddingRelatedId(null);
    }
  };

  // All distinct scanlators present in chapters so user can pick with 1 click
  const availableScanlators = useMemo(() => {
    const set = new Set<string>();
    for (const ch of chapters) {
      if (ch.scanlator) set.add(ch.scanlator);
      for (const alt of ch.alternatives) {
        if (alt.scanlator) set.add(alt.scanlator);
      }
    }
    return Array.from(set).sort();
  }, [chapters]);

  const hasRead = useCallback((ch: NormalizedChapter) =>
    hasReadChapter(ch, entry.progress, historyMap), [historyMap, entry.progress]);
  const targetResumeIndex = useMemo(
    () => nextUnreadIndex(chapters, entry.progress, historyMap),
    [chapters, entry.progress, historyMap]
  );

  // Auto-scroll chapter list to next unread / latest read chapter
  useEffect(() => {
    if (mode !== "chapters" || chaptersLoading || targetResumeIndex < 0) return;
    if (chapterSearch.trim() || chapterFilter !== "all") return;
    const timer = window.setTimeout(() => {
      focusChapterRef.current?.scrollIntoView({
        behavior: "smooth",
        block: "center",
      });
    }, 80);
    return () => window.clearTimeout(timer);
  }, [mode, chaptersLoading, targetResumeIndex, sortAsc, chapterSearch, chapterFilter]);

  const displayedChapters = useMemo(() => {
    const q = chapterSearch.trim().toLowerCase();
    const indexed = chapters.map((ch, idx) => ({ ch, idx }));
    const filtered = indexed.filter(({ ch }) => {
      const isRead = hasRead(ch);
      if (chapterFilter === "unread" && isRead) return false;
      if (chapterFilter === "downloaded" && !ch.isDownloaded) return false;
      if (q) {
        const hay = `${ch.chapterNumber ?? ""} ${ch.rawName} ${ch.scanlator ?? ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
    return sortAsc ? filtered.reverse() : filtered;
  }, [chapters, chapterSearch, chapterFilter, sortAsc, hasRead]);

  const showTempNotice = (msg: string) => {
    setNotice(msg);
    if (noticeTimerRef.current !== null) {
      window.clearTimeout(noticeTimerRef.current);
    }
    noticeTimerRef.current = window.setTimeout(() => {
      noticeTimerRef.current = null;
      setNotice(null);
    }, 2600);
  };

  const handleBind = async (cand: SourceMatchCandidate) => {
    setError(null);
    try {
      await api.bindMangaSource(entry.id, {
        providerType: cand.providerType,
        sourceId: cand.sourceId,
        sourceName: cand.sourceName,
        mangaId: cand.mangaId,
        mangaUrl: cand.mangaUrl,
        mangaTitle: cand.mangaTitle,
        boundAt: new Date().toISOString(),
      });
      await onLibraryChanged();
      setPreviewCand(null);
      setMode("chapters");
      showTempNotice(`Bound to ${cand.sourceName}`);
    } catch (err) {
      setError(String(err));
    }
  };

  const handlePreview = async (cand: SourceMatchCandidate) => {
    setPreviewCand(cand);
    setPreviewLoading(true);
    setPreviewChapters([]);
    try {
      const list = await api.fetchMangaChapters(
        cand.mangaId,
        cand.providerType,
        entry.totalChapters,
        entry.scanlatorPreference
      );
      setPreviewChapters(list);
    } catch (err) {
      setError(String(err));
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleChapterFallback = async (chapterNum: number) => {
    setFallbackForChapter(chapterNum);
    setFallbackLoading(true);
    setFallbackHits([]);
    setError(null);
    try {
      const hits = await api.findChapterFallback(entry.id, chapterNum);
      setFallbackHits(hits);
    } catch (err) {
      setError(String(err));
    } finally {
      setFallbackLoading(false);
    }
  };

  const handleSetProgress = async (nextProg: number) => {
    const clamped = Math.max(0, nextProg);
    try {
      const res = await api.updateEntryProgress(entry.id, clamped);
      await onLibraryChanged();
      showTempNotice(
        res.syncedRemote
          ? `Synced Ch. ${res.appliedProgress} to AniList`
          : res.queuedOffline
            ? `Queued Ch. ${res.appliedProgress} (Offline)`
            : `Updated to Ch. ${res.appliedProgress}`
      );
    } catch (err) {
      setError(String(err));
    }
  };

  const handleUpdateMeta = async (
    nextStatus: string | null,
    nextScore: number | null
  ) => {
    try {
      const res = await api.updateEntryMetadata(entry.id, nextStatus, nextScore);
      await onLibraryChanged();
      showTempNotice(
        res.syncedRemote ? "Synced changes to AniList" :
          res.queuedOffline ? "Saved locally · AniList update pending" : "Saved locally"
      );
    } catch (err) {
      setError(String(err));
    }
  };

  const latestKnownTotal =
    (chapters.length > 0
      ? Math.max(
          0,
          ...chapters
            .filter((c) => !c.isOutlier && c.chapterNumber !== null)
            .map((c) => c.chapterNumber!)
        )
      : entry.latestAvailable ?? entry.totalChapters);

  // Speculative Release Cadence Predictor (computed strictly from previous upload dates)
  const cadence = useMemo(
    () => predictReleaseCadence(chapters, mediaDetails?.publicationStatus),
    [chapters, mediaDetails?.publicationStatus]
  );

  // Dead-Source Auto-Healer health check for the currently bound source
  const boundSourceHealth = useMemo(() => {
    if (!entry.binding) return null;
    return (
      extHealth.find((h) => h.sourceId === entry.binding!.sourceId) ?? null
    );
  }, [entry.binding, extHealth]);
  const boundSourceFailing =
    Boolean(entry.binding) &&
    ((boundSourceHealth?.errorCount ?? 0) >= 3 ||
      (Boolean(error) && mode === "chapters" && chapters.length === 0));

  // Shared-Element Cover Morph: fly cover smoothly from Library card into Hero poster slot
  useLayoutEffect(() => {
    if (!originRect || !entry.coverUrl) {
      setMorphHidden(false);
      return;
    }
    const reduced =
      window.matchMedia &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const targetEl = posterRef.current;
    if (reduced || !targetEl) {
      setMorphHidden(false);
      return;
    }
    const to = targetEl.getBoundingClientRect();
    if (to.width <= 0 || to.height <= 0) {
      setMorphHidden(false);
      return;
    }
    setMorphClone({
      src: entry.coverUrl,
      from: originRect,
      to,
      active: false,
    });
    const raf = window.requestAnimationFrame(() => {
      setMorphClone((prev) => (prev ? { ...prev, active: true } : null));
    });
    const timer = window.setTimeout(() => {
      setMorphClone(null);
      setMorphHidden(false);
    }, 240);
    return () => {
      window.cancelAnimationFrame(raf);
      window.clearTimeout(timer);
    };
  }, [originRect, entry.coverUrl]);

  // Load secondary tracker accounts & per-entry MAL / MangaUpdates links
  useEffect(() => {
    Promise.all([
      api.listSecondaryAccounts().catch(() => []),
      api.getEntrySecondaryLinks(entry.id).catch(() => []),
    ]).then(([accts, links]) => {
      setSecAccounts(accts);
      setSecLinks(links);
    });
  }, [entry.id]);

  // Sample per-manga cover palette strictly when user opted in
  useEffect(() => {
    if (!settings?.coverPaletteTinting || !entry.coverUrl) {
      setCoverPalette(null);
      return;
    }
    let alive = true;
    const isLight =
      document.documentElement.dataset.themeScheme === "light" ||
      settings.themeOverride === "light";
    extractCoverPalette(entry.coverUrl, isLight)
      .then((pal) => {
        if (alive) setCoverPalette(pal);
      })
      .catch(() => {
        if (alive) setCoverPalette(null);
      });
    return () => {
      alive = false;
    };
  }, [settings?.coverPaletteTinting, settings?.themeOverride, entry.coverUrl]);

  const handleSearchSecondary = async (prov: "mal" | "mangaupdates") => {
    setSecSearchProv(prov);
    setSecBusy(true);
    setSecHits([]);
    try {
      const hits = await api.searchSecondaryTracker(
        prov,
        entry.titleEnglish || entry.titleRomaji
      );
      setSecHits(hits);
    } catch (err) {
      setError(String(err));
    } finally {
      setSecBusy(false);
    }
  };

  const progressPct = progressPercent(entry.progress, latestKnownTotal);

  return (
    <div
      onClick={onClose}
      className="animate-modal-backdrop fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-2 sm:p-4 md:p-6"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        style={
          coverPalette
            ? ({
                "--os-accent-bg": coverPalette.hex,
                "--os-accent-fg": coverPalette.fg,
                "--color-accent": coverPalette.hex,
                "--color-accent-fg": coverPalette.fg,
                borderColor: coverPalette.border,
              } as React.CSSProperties)
            : undefined
        }
        className="animate-modal-surface w-full max-w-6xl h-[92vh] rounded-2xl border border-border bg-window text-fg shadow-2xl flex flex-col overflow-hidden transition-colors duration-300"
      >
        {/* Immersive Blurred Cover Hero Banner */}
        <div className="relative shrink-0 border-b border-border overflow-hidden">
          {entry.coverUrl && (
            <div
              className="absolute inset-0 bg-cover bg-center scale-110 blur-2xl opacity-25 pointer-events-none"
              style={{ backgroundImage: `url(${entry.coverUrl})` }}
            />
          )}
          <div className="absolute inset-0 bg-gradient-to-b from-header/60 via-window/85 to-window pointer-events-none" />
          {coverPalette && (
            <div
              className="absolute inset-0 pointer-events-none transition-opacity duration-500"
              style={{
                background: `radial-gradient(65% 120% at 14% 12%, ${coverPalette.glow} 0%, transparent 72%)`,
              }}
            />
          )}

          <div className="relative z-10 p-4 md:p-5 flex flex-col sm:flex-row gap-4 md:gap-5 items-start">
            {/* Poster Cover (Hover to Change Cover from Sources; target of Shared-Element Morph) */}
            <button
              ref={posterRef}
              type="button"
              onClick={() =>
                setMode((m) =>
                  m === "cover"
                    ? entry.binding
                      ? "chapters"
                      : "matcher"
                    : "cover"
                )
              }
              style={{ opacity: morphHidden ? 0 : 1 }}
              className="group relative h-36 w-24 md:h-40 md:w-28 rounded-xl overflow-hidden border border-border/80 shadow-xl shrink-0 cursor-pointer transition-opacity duration-75"
              title="Change cover thumbnail from AniList or installed sources"
            >
              <CoverImage
                src={entry.coverUrl}
                alt={displayTitle}
                eager
                className="h-full w-full"
              />
              <div className="absolute inset-0 bg-black/55 opacity-0 group-hover:opacity-100 transition-opacity flex flex-col items-center justify-center gap-1 text-white text-[11px] font-semibold">
                <ImageIcon className="h-4 w-4" />
                <span>Cover</span>
              </div>
            </button>

            {/* Title, Metadata & Primary Action Bar */}
            <div className="flex-1 min-w-0 flex flex-col justify-between gap-3 w-full">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0 space-y-1">
                  <h2 className="text-lg md:text-xl font-bold leading-tight line-clamp-2">
                    {displayTitle}
                  </h2>
                  {(entry.titleRomaji !== displayTitle || entry.titleNative) && (
                    <div className="text-xs text-muted truncate">
                      {[
                        entry.titleRomaji !== displayTitle
                          ? entry.titleRomaji
                          : null,
                        entry.titleNative,
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                    </div>
                  )}

                  <div className="flex flex-wrap items-center gap-1.5 pt-1 text-[11px]">
                    {mediaDetails?.publicationStatus && (
                      <span className="px-2 py-0.5 rounded-md bg-accent/15 text-accent border border-accent/30 font-semibold capitalize">
                        {mediaDetails.publicationStatus
                          .toLowerCase()
                          .replace(/_/g, " ")}
                      </span>
                    )}
                    {mediaDetails?.startYear && (
                      <span className="px-2 py-0.5 rounded-md bg-surface/90 border border-border/80 font-medium text-muted">
                        {mediaDetails.startYear}
                      </span>
                    )}
                    {mediaDetails?.averageScore && (
                      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-surface/90 border border-border/80 font-semibold text-warning">
                        <Star className="h-3 w-3" /> {mediaDetails.averageScore}%
                      </span>
                    )}
                    {entry.countryOfOrigin && (
                      <span className="px-2 py-0.5 rounded-md bg-surface/90 border border-border/80 font-semibold">
                        {entry.countryOfOrigin}
                      </span>
                    )}
                    {entry.isAdult && (
                      <span className="px-2 py-0.5 rounded-md bg-danger/20 text-danger border border-danger/40 font-semibold">
                        18+ Adult
                      </span>
                    )}
                    {entry.binding ? (
                      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-accent/15 text-accent border border-accent/30 font-medium">
                        <Link2 className="h-3 w-3" /> {entry.binding.sourceName}
                      </span>
                    ) : (
                      <span className="px-2 py-0.5 rounded-md bg-warning/15 text-warning border border-warning/30 font-medium">
                        Unbound — Pick a source below
                      </span>
                    )}
                    {cadence && (
                      <span
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-surface/90 border border-border/80 text-fg/85 font-medium"
                        title={cadence.disclaimer}
                      >
                        <CalendarClock className="h-3 w-3 text-accent" />
                        {cadence.cadenceLabel} · {cadence.nextEstimateLabel}
                        <span className="text-[10px] text-muted">
                          (speculated)
                        </span>
                      </span>
                    )}
                    {mediaDetails?.genres.slice(0, 5).map((g) => (
                      <span
                        key={g}
                        className="px-2 py-0.5 rounded-md bg-window/80 border border-border/70 text-muted"
                      >
                        {g}
                      </span>
                    ))}
                    {entry.customLists.map((listName) => (
                      <span
                        key={listName}
                        className="px-2 py-0.5 rounded-md bg-surface/80 border border-border text-muted"
                      >
                        {listName}
                      </span>
                    ))}
                  </div>
                </div>

                <button
                  onClick={onClose}
                  className="btn-surface h-9 w-9 inline-flex items-center justify-center rounded-full bg-surface/80 hover:bg-surface text-muted hover:text-fg cursor-pointer shrink-0"
                  title="Close (Esc)"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>

              {/* Primary Hero Action Bar (Linked Pill Group) */}
              <div className="flex flex-wrap items-center gap-2 pt-1">
                <div className="pill-group flex-wrap">
                  {entry.binding && targetResumeIndex >= 0 && onOpenReader ? (
                    <button
                      onClick={() =>
                        onOpenReader(entry, chapters, targetResumeIndex)
                      }
                      className="pill-btn inline-flex items-center gap-2 h-9 px-4 bg-accent text-accent-fg !border-accent text-xs font-semibold shadow-md hover:opacity-95 cursor-pointer"
                    >
                      <BookOpen className="h-4 w-4" />
                      {chapters[targetResumeIndex]?.chapterNumber !== null
                        ? entry.progress > 0
                          ? `Continue · Ch. ${chapters[targetResumeIndex].chapterNumber}`
                          : `Start · Ch. ${chapters[targetResumeIndex].chapterNumber}`
                        : "Continue"}
                    </button>
                  ) : entry.binding ? (
                    <span className="pill-btn inline-flex items-center gap-2 h-9 px-4 text-xs font-semibold">
                      {chaptersLoading ? "Loading…" : chapters.length ? "Caught up" : "No chapters"}
                    </span>
                  ) : (
                    <button
                      onClick={() => setMode("matcher")}
                      className="pill-btn inline-flex items-center gap-2 h-9 px-4 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer"
                    >
                      <Sparkles className="h-4 w-4" /> Match Source
                    </button>
                  )}

                  {entry.binding && (
                    <button
                      onClick={() =>
                        setMode((m) =>
                          m === "chapters" ? "matcher" : "chapters"
                        )
                      }
                      className="pill-btn inline-flex items-center gap-1.5 h-9 px-3 bg-surface/90 text-xs font-medium cursor-pointer"
                      title="Switch or migrate to another extension source"
                    >
                      <ArrowLeftRight className="h-3.5 w-3.5" />
                      {mode === "chapters" ? "Source" : "Chapters"}
                    </button>
                  )}

                  <button
                    onClick={() =>
                      setMode((m) =>
                        m === "cover"
                          ? entry.binding
                            ? "chapters"
                            : "matcher"
                          : "cover"
                      )
                    }
                    className={`pill-btn inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
                      mode === "cover"
                        ? "bg-accent text-accent-fg !border-accent"
                        : "bg-surface/90 text-muted hover:text-fg"
                    }`}
                    title="Pick an alternate cover thumbnail from AniList or installed sources"
                  >
                    <ImageIcon className="h-3.5 w-3.5" />
                    Cover
                  </button>

                  {mediaDetails &&
                    (mediaDetails.relations.length > 0 ||
                      mediaDetails.recommendations.length > 0) && (
                      <button
                        onClick={() =>
                          setMode((m) =>
                            m === "related"
                              ? entry.binding
                                ? "chapters"
                                : "matcher"
                              : "related"
                          )
                        }
                        className={`pill-btn inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
                          mode === "related"
                            ? "bg-accent text-accent-fg !border-accent"
                            : "bg-surface/90 text-muted hover:text-fg"
                        }`}
                        title="Sequels, spin-offs & AniList recommendations"
                      >
                        <Compass className="h-3.5 w-3.5" />
                        Related
                      </button>
                    )}

                  <button
                    onClick={() =>
                      setMode((m) =>
                        m === "info"
                          ? entry.binding
                            ? "chapters"
                            : "matcher"
                          : "info"
                      )
                    }
                    className={`pill-btn lg:hidden inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
                      mode === "info"
                        ? "bg-accent text-accent-fg !border-accent"
                        : "bg-surface/90 text-muted hover:text-fg"
                    }`}
                    title="Tracker progress, status, score, reader mode & lists"
                  >
                    <SlidersHorizontal className="h-3.5 w-3.5" />
                    Info
                  </button>

                  <button
                    onClick={handleTogglePin}
                    className={`pill-btn inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
                      entry.pinned
                        ? "!border-accent/55 bg-accent/15 text-accent"
                        : "bg-surface/90 text-muted hover:text-fg"
                    }`}
                    title={
                      entry.pinned ? "Unpin from top" : "Pin favorite to top"
                    }
                  >
                    {entry.pinned ? (
                      <PinOff className="h-3.5 w-3.5" />
                    ) : (
                      <Pin className="h-3.5 w-3.5" />
                    )}
                    {entry.pinned ? "Pinned" : "Pin"}
                  </button>

                  <button
                    onClick={handleCycleUpscale}
                    className={`pill-btn inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
                      currentUpscale !== "off"
                        ? "!border-accent/55 bg-accent/15 text-accent"
                        : "bg-surface/90 text-muted hover:text-fg"
                    }`}
                    title={
                      currentUpscale === "off"
                        ? "Upscaler OFF (Experimental) — Click to enable Crisp GPU 2× or Real-CUGAN AI 2× for this manga"
                        : currentUpscale === "crisp"
                          ? "Crisp GPU 2× shader ON (Experimental) — Click to switch to Real-CUGAN AI 2×"
                          : "Real-CUGAN AI 2× ON (Experimental) — Click to turn off"
                    }
                  >
                    <Wand2 className="h-3.5 w-3.5" />
                    {currentUpscale === "off"
                      ? "Upscale"
                      : currentUpscale === "crisp"
                        ? "Crisp 2×"
                        : "AI 2×"}
                  </button>

                  {(!entry.localOnly || entry.suwayomi) && (
                    <button
                      onClick={handleTogglePrivate}
                      className={`pill-btn inline-flex items-center gap-1.5 h-9 px-3 text-xs font-medium cursor-pointer ${
                        entry.privateMode
                          ? "!border-danger/50 bg-danger/15 text-danger"
                          : "bg-surface/90 text-muted hover:text-fg"
                      }`}
                      title={
                        entry.privateMode
                          ? "Private mode ON: progress stays on this device"
                          : "Enable Private / Incognito mode for this manga"
                      }
                    >
                      {entry.privateMode ? (
                        <>
                          <Lock className="h-3.5 w-3.5" /> Private
                        </>
                      ) : (
                        <>
                          <Unlock className="h-3.5 w-3.5" /> Syncing
                        </>
                      )}
                    </button>
                  )}

                  {entry.binding &&
                    (entry.binding.mangaUrl.startsWith("http://") ||
                      entry.binding.mangaUrl.startsWith("https://")) && (
                      <button
                        onClick={() =>
                          api
                            .openSiteWebview(
                              entry.binding!.mangaUrl,
                              displayTitle
                            )
                            .catch((e) => setError(String(e)))
                        }
                        className="pill-btn inline-flex items-center justify-center h-9 w-9 px-0 bg-surface/90 text-muted hover:text-fg cursor-pointer"
                        title="Open source page in WebView"
                      >
                        <Globe className="h-3.5 w-3.5" />
                      </button>
                    )}

                  {entry.binding && mode === "chapters" && (
                    <button
                      onClick={() => loadBoundChapters(true)}
                      disabled={chaptersLoading}
                      className="pill-btn inline-flex items-center justify-center h-9 w-9 px-0 bg-surface/90 text-muted hover:text-fg cursor-pointer"
                      title="Refresh chapter list"
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${chaptersLoading ? "animate-spin" : ""}`}
                      />
                    </button>
                  )}
                </div>

                {notice && (
                  <span className="ml-auto inline-flex items-center gap-1 text-xs text-success font-medium">
                    <CheckCircle2 className="h-3.5 w-3.5" />
                    {notice}
                  </span>
                )}
              </div>
            </div>
          </div>
        </div>

        {error && (
          <div className="px-4 py-2 bg-danger/15 border-b border-danger/30 text-xs text-danger shrink-0">
            {error}
          </div>
        )}

        {currentUpscale === "ai" && upscalerStatus && !upscalerStatus.installed && (
          <div className="px-4 py-2 bg-accent/10 border-b border-accent/25 flex flex-wrap items-center justify-between gap-2 text-xs shrink-0">
            <span className="inline-flex items-center gap-2 text-fg/90">
              <Wand2 className="h-3.5 w-3.5 text-accent shrink-0" />
              Real-CUGAN AI 2× engine isn&apos;t installed yet (using built-in Crisp GPU shader until downloaded).
            </span>
            <button
              type="button"
              disabled={installingUpscaler}
              onClick={handleInstallUpscaler}
              className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-accent text-accent-fg font-semibold text-[11px] cursor-pointer disabled:opacity-50"
            >
              {installingUpscaler ? (
                <>
                  <Loader2 className="h-3 w-3 animate-spin" /> Installing…
                </>
              ) : (
                <>
                  <Download className="h-3 w-3" /> Install AI Engine (~{upscalerStatus.downloadSizeMb} MB)
                </>
              )}
            </button>
          </div>
        )}

        {/* Dead-Source Auto-Healer Banner (Opt-In: suggests enabling on failure, or offers 1-click replacement when enabled) */}
        {boundSourceFailing && entry.binding && (
          <div className="px-4 py-2.5 bg-warning/12 border-b border-warning/35 flex flex-wrap items-center justify-between gap-2 text-xs shrink-0">
            <div className="flex items-center gap-2 min-w-0">
              <AlertTriangle className="h-4 w-4 text-warning shrink-0" />
              <span className="truncate">
                <strong>{entry.binding.sourceName}</strong>{" "}
                {boundSourceHealth && boundSourceHealth.errorCount > 0
                  ? `has failed ${boundSourceHealth.errorCount}× recently.`
                  : "failed to load chapters."}
                {!settings?.deadSourceAutoHealer &&
                  " Turn on Dead-Source Auto-Healer to surface replacements automatically?"}
              </span>
            </div>
            <div className="pill-group pill-compact shrink-0">
              {!settings?.deadSourceAutoHealer && onUpdateSettings ? (
                <button
                  onClick={async () => {
                    await onUpdateSettings({ deadSourceAutoHealer: true });
                    setMode("matcher");
                    showTempNotice("Dead-Source Auto-Healer enabled");
                  }}
                  className="pill-btn px-3 bg-accent text-accent-fg !border-accent font-semibold cursor-pointer"
                >
                  Enable &amp; Find Replacement
                </button>
              ) : (
                <button
                  onClick={() => setMode("matcher")}
                  className="pill-btn px-3 bg-accent text-accent-fg !border-accent font-semibold cursor-pointer"
                >
                  Find Replacement
                </button>
              )}
            </div>
          </div>
        )}

        {/* Main 2-Column Workspace */}
        <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-[1fr_285px] overflow-hidden">
          {/* Left / Main Scrollable Area: Chapters OR Cross-Extension Matcher OR Related */}
          <div
            className={`overflow-y-auto p-4 md:p-5 space-y-4 ${
              mode === "info" ? "hidden lg:block" : ""
            }`}
          >
            {/* Editorial AniList Synopsis (Collapsible) */}
            {mediaDetails?.description && (
              <div className="rounded-xl border border-border/75 bg-surface/65 px-4 py-3 text-xs space-y-1.5">
                <p
                  className={`text-fg/85 leading-relaxed whitespace-pre-line ${
                    synopsisExpanded ? "" : "line-clamp-3"
                  }`}
                >
                  {mediaDetails.description}
                </p>
                {mediaDetails.description.length > 220 && (
                  <button
                    onClick={() => setSynopsisExpanded((v) => !v)}
                    className="text-[11px] font-semibold text-accent hover:underline cursor-pointer"
                  >
                    {synopsisExpanded ? "Show less" : "Read full synopsis"}
                  </button>
                )}
              </div>
            )}

            {mode === "cover" ? (
              <div className="space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <h3 className="text-sm font-semibold flex items-center gap-1.5">
                    <ImageIcon className="h-4 w-4 text-accent" />
                    Choose Cover Thumbnail
                  </h3>
                  <div className="flex items-center gap-2">
                    {entry.hasCustomCover && (
                      <button
                        onClick={() => handleSelectCover(null)}
                        className="btn-surface inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-surface text-xs font-medium cursor-pointer"
                      >
                        <RotateCcw className="h-3.5 w-3.5" /> Reset Default
                      </button>
                    )}
                    <button
                      onClick={loadCovers}
                      disabled={coversLoading}
                      className="btn-surface inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-surface text-xs font-medium cursor-pointer"
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${coversLoading ? "animate-spin" : ""}`}
                      />
                      Reload
                    </button>
                  </div>
                </div>

                {/* Custom Image URL Input */}
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (customCoverDraft.trim()) {
                      handleSelectCover(customCoverDraft.trim());
                      setCustomCoverDraft("");
                    }
                  }}
                  className="flex gap-2"
                >
                  <input
                    type="url"
                    value={customCoverDraft}
                    onChange={(e) => setCustomCoverDraft(e.target.value)}
                    placeholder="Or paste custom image URL (https://...)…"
                    className="flex-1 rounded-lg border border-border/80 bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                  />
                  <button
                    type="submit"
                    className="px-3.5 py-1.5 rounded-lg bg-accent text-accent-fg text-xs font-semibold cursor-pointer"
                  >
                    Apply URL
                  </button>
                </form>

                {coversLoading ? (
                  <div className="grid grid-cols-2 sm:grid-cols-4 md:grid-cols-5 gap-3">
                    {[0, 1, 2, 3, 4].map((i) => (
                      <div
                        key={i}
                        className="rounded-xl border border-border/60 bg-surface overflow-hidden"
                      >
                        <div className="skeleton-shimmer aspect-[2/3] w-full" />
                        <div className="p-2">
                          <div className="skeleton-shimmer h-3 w-3/4 rounded" />
                        </div>
                      </div>
                    ))}
                  </div>
                ) : coverCandidates.length === 0 ? (
                  <div className="rounded-xl border border-border/80 bg-surface p-8 text-center text-xs text-muted">
                    No alternate covers found across installed sources.
                  </div>
                ) : (
                  <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-3">
                    {coverCandidates.map((cand) => {
                      const active = entry.coverUrl === cand.coverUrl;
                      return (
                        <button
                          key={cand.coverUrl}
                          onClick={() =>
                            handleSelectCover(
                              cand.isDefaultAnilist ? null : cand.coverUrl
                            )
                          }
                          className={`group rounded-xl overflow-hidden text-left cursor-pointer transition-all ${
                            active ? "surface-card-new" : "surface-card card-lift"
                          }`}
                        >
                          <div className="aspect-[2/3] relative overflow-hidden">
                            <CoverImage
                              src={cand.coverUrl}
                              alt={cand.mangaTitle}
                              className="h-full w-full"
                            />
                            {active && (
                              <span className="absolute top-1.5 right-1.5 px-1.5 py-0.5 rounded bg-accent text-accent-fg text-[10px] font-bold">
                                Active
                              </span>
                            )}
                          </div>
                          <div className="p-2 space-y-0.5">
                            <div className="text-[11px] font-semibold truncate">
                              {cand.sourceName}
                            </div>
                            <div className="text-[10px] text-muted truncate">
                              {cand.mangaTitle}
                            </div>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            ) : mode === "related" && mediaDetails ? (
              <div className="space-y-5">
                {mediaDetails.relations.length > 0 && (
                  <section className="space-y-2.5">
                    <h3 className="text-sm font-semibold">
                      Related Manga (Sequels, Prequels &amp; Spin-offs)
                    </h3>
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                      {mediaDetails.relations.map((rel) => {
                        const inLib = existingAnilistIds.has(rel.anilistId);
                        const busy = addingRelatedId === rel.anilistId;
                        return (
                          <div
                            key={`${rel.relationType}:${rel.anilistId}`}
                            className="surface-card rounded-xl p-3 flex items-center gap-3"
                          >
                            <div className="h-20 w-14 rounded-lg overflow-hidden shrink-0">
                              <CoverImage
                                src={rel.coverUrl}
                                alt={rel.titleEnglish || rel.titleRomaji}
                                className="h-full w-full"
                              />
                            </div>
                            <div className="min-w-0 flex-1 space-y-1">
                              <div className="text-[10px] font-bold uppercase tracking-wider text-accent">
                                {rel.relationType.replace(/_/g, " ")}
                              </div>
                              <div className="text-xs font-semibold line-clamp-2">
                                {rel.titleEnglish || rel.titleRomaji}
                              </div>
                              <div className="text-[11px] text-muted">
                                {rel.status?.toLowerCase().replace(/_/g, " ") ??
                                  "Manga"}
                                {rel.chapters ? ` · ${rel.chapters} ch` : ""}
                              </div>
                            </div>
                            {inLib ? (
                              <span className="px-2.5 py-1 rounded-lg bg-window text-[11px] text-muted font-medium shrink-0">
                                In Library
                              </span>
                            ) : (
                              <button
                                onClick={() => handleAddRelatedToPlanning(rel)}
                                disabled={busy}
                                className="px-2.5 py-1.5 rounded-lg bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer shrink-0 disabled:opacity-50"
                              >
                                {busy ? "Adding..." : "+ Planning"}
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </section>
                )}

                {mediaDetails.recommendations.length > 0 && (
                  <section className="space-y-2.5">
                    <h3 className="text-sm font-semibold">
                      Recommended Similar Manga
                    </h3>
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                      {mediaDetails.recommendations.map((rec) => {
                        const inLib = existingAnilistIds.has(rec.anilistId);
                        const busy = addingRelatedId === rec.anilistId;
                        return (
                          <div
                            key={rec.anilistId}
                            className="surface-card rounded-xl p-3 flex items-center gap-3"
                          >
                            <div className="h-20 w-14 rounded-lg overflow-hidden shrink-0">
                              <CoverImage
                                src={rec.coverUrl}
                                alt={rec.titleEnglish || rec.titleRomaji}
                                className="h-full w-full"
                              />
                            </div>
                            <div className="min-w-0 flex-1 space-y-1">
                              <div className="text-xs font-semibold line-clamp-2">
                                {rec.titleEnglish || rec.titleRomaji}
                              </div>
                              <div className="text-[11px] text-muted flex items-center gap-2">
                                {rec.averageScore && (
                                  <span className="text-warning font-semibold">
                                    ★ {rec.averageScore}%
                                  </span>
                                )}
                                {rec.chapters && (
                                  <span>{rec.chapters} ch</span>
                                )}
                              </div>
                            </div>
                            {inLib ? (
                              <span className="px-2.5 py-1 rounded-lg bg-window text-[11px] text-muted font-medium shrink-0">
                                In Library
                              </span>
                            ) : (
                              <button
                                onClick={() => handleAddRelatedToPlanning(rec)}
                                disabled={busy}
                                className="px-2.5 py-1.5 rounded-lg bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer shrink-0 disabled:opacity-50"
                              >
                                {busy ? "Adding..." : "+ Planning"}
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </section>
                )}
              </div>
            ) : mode === "matcher" ? (
              <div className="space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <h3
                    className="text-sm font-semibold flex items-center gap-1.5"
                    title="Searches installed extensions in parallel using Romaji, English, Native titles & synonyms"
                  >
                    <Sparkles className="h-4 w-4 text-accent" />
                    Source Matcher
                    <span className="text-xs font-normal text-muted">
                      · Next: Ch. {entry.progress + 1}
                    </span>
                  </h3>
                  <form
                    onSubmit={(e) => {
                      e.preventDefault();
                      runMatcher(customQuery.trim() || null);
                    }}
                    className="flex flex-wrap items-center gap-1.5"
                  >
                    <input
                      type="text"
                      value={customQuery}
                      onChange={(e) => setCustomQuery(e.target.value)}
                      placeholder="Title, author, or paste https:// manga URL..."
                      className="w-64 sm:w-72 rounded-lg border border-border/80 bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                    />
                    <button
                      type="button"
                      onClick={handlePasteUrlFromClipboard}
                      disabled={searching}
                      className="btn-surface inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-surface text-xs font-medium text-muted hover:text-fg cursor-pointer disabled:opacity-50"
                      title="Paste a manga URL from clipboard & match directly"
                    >
                      <ClipboardPaste className="h-3.5 w-3.5" />
                      Paste URL
                    </button>
                    <button
                      type="submit"
                      disabled={searching}
                      className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-accent text-accent-fg text-xs font-semibold cursor-pointer disabled:opacity-50"
                    >
                      {searching ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : isUrlQuery ? (
                        <Link2 className="h-3.5 w-3.5" />
                      ) : (
                        <Search className="h-3.5 w-3.5" />
                      )}
                      {isUrlQuery ? "Match URL" : "Search"}
                    </button>
                    <button
                      type="button"
                      onClick={() => setShowUrlHelp((v) => !v)}
                      className={`p-1.5 rounded-lg border cursor-pointer transition-colors ${
                        showUrlHelp
                          ? "border-accent text-accent bg-accent/10"
                          : "border-border/80 bg-surface text-muted hover:text-fg"
                      }`}
                      title="How Direct URL / Paste-to-Bind works"
                    >
                      <HelpCircle className="h-3.5 w-3.5" />
                    </button>
                  </form>
                </div>

                {/* Inline Direct URL / Paste-to-Bind Guide */}
                {showUrlHelp && (
                  <div className="rounded-xl border border-accent/35 bg-accent/8 p-3.5 text-xs space-y-1.5">
                    <div className="font-semibold flex items-center gap-1.5 text-fg">
                      <Link2 className="h-3.5 w-3.5 text-accent" />
                      How to use Direct URL / Paste-to-Bind
                    </div>
                    <ol className="list-decimal list-inside space-y-1 text-muted leading-relaxed">
                      <li>
                        Open the manga page in your browser on any site whose
                        extension you installed (for example:{" "}
                        <code className="text-fg bg-window/80 px-1.5 py-0.5 rounded">
                          https://mangakatana.com/manga/out-makoto-mizuta.21302
                        </code>
                        ).
                      </li>
                      <li>
                        Copy the URL and click <strong>Paste URL</strong> (or
                        paste it into the search box above and hit{" "}
                        <strong>Match URL</strong>). Koosuto automatically detects
                        the matching extension by domain, finds the exact page by
                        URL/slug, and lets you bind it in 1 click.
                      </li>
                    </ol>
                  </div>
                )}

                {!searching && matcherSources.length > 1 && (
                  <div className="flex flex-wrap items-center gap-1.5 text-xs">
                    <button
                      onClick={() => setSourceFilter("all")}
                      className={`px-2.5 py-1 rounded-md font-medium cursor-pointer transition-colors ${
                        sourceFilter === "all"
                          ? "bg-accent text-accent-fg"
                          : "bg-surface text-muted hover:text-fg"
                      }`}
                    >
                      All Sources ({candidates.length})
                    </button>
                    {matcherSources.map(([srcId, info]) => (
                      <button
                        key={srcId}
                        onClick={() => setSourceFilter(srcId)}
                        className={`px-2.5 py-1 rounded-md font-medium cursor-pointer transition-colors ${
                          sourceFilter === srcId
                            ? "bg-accent text-accent-fg"
                            : "bg-surface text-muted hover:text-fg"
                        }`}
                      >
                        {info.name} ({info.count})
                      </button>
                    ))}
                  </div>
                )}

                {searching ? (
                  <div className="space-y-3">
                    <div className="flex items-center gap-2 text-xs text-muted">
                      <Loader2 className="h-4 w-4 animate-spin text-accent" />
                      Searching installed extensions (including deep pages) &amp;
                      validating chapters...
                    </div>
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                      {[0, 1, 2, 3].map((i) => (
                        <div
                          key={i}
                          className="rounded-xl border border-border/60 bg-surface p-3 flex gap-3"
                        >
                          <div className="skeleton-shimmer h-24 w-16 rounded-md shrink-0" />
                          <div className="flex-1 space-y-2 py-1">
                            <div className="skeleton-shimmer h-3 w-1/2 rounded" />
                            <div className="skeleton-shimmer h-4 w-4/5 rounded" />
                            <div className="skeleton-shimmer h-3 w-2/3 rounded" />
                          </div>
                        </div>
                      ))}
                    </div>
                  </div>
                ) : visibleCandidates.length === 0 ? (
                  <div className="rounded-xl border border-border/80 bg-surface p-8 text-center space-y-2 text-xs text-muted">
                    <div className="font-medium text-fg">
                      No matching sources found
                    </div>
                    <p>
                      Install extensions in the Extensions tab, or try searching
                      with an author name or shorter title above.
                    </p>
                  </div>
                ) : (
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                    {visibleCandidates.map((cand) => (
                      <div
                        key={`${cand.sourceId}:${cand.mangaId}`}
                        className="surface-card rounded-xl p-3 flex gap-3 transition-all"
                      >
                        {cand.thumbnailUrl ? (
                          <img
                            src={cand.thumbnailUrl}
                            alt=""
                            className="h-24 w-16 rounded-md object-cover bg-window shrink-0"
                          />
                        ) : (
                          <div className="h-24 w-16 rounded-md bg-window border border-border shrink-0" />
                        )}

                        <div className="flex-1 min-w-0 flex flex-col justify-between gap-2">
                          <div>
                            <div className="flex items-center gap-1.5 text-[11px] text-muted">
                              <span className="font-semibold text-fg truncate">
                                {cand.sourceName}
                              </span>
                              <span className="uppercase px-1.5 py-0.5 leading-none rounded bg-window border border-border">
                                {cand.sourceLang}
                              </span>
                              <span className="ml-auto tabular-nums">
                                {cand.similarityScore >= 0.995 ? (
                                  <span className="px-1.5 py-0.5 rounded bg-accent/20 text-accent font-semibold">
                                    Exact URL
                                  </span>
                                ) : (
                                  `${Math.round(cand.similarityScore * 100)}%`
                                )}
                              </span>
                            </div>
                            <div className="text-xs font-medium line-clamp-2 mt-0.5">
                              {cand.mangaTitle}
                            </div>
                            <div className="flex flex-wrap items-center gap-1.5 mt-1.5 text-[11px]">
                              <span className="px-1.5 py-0.5 rounded bg-window border border-border tabular-nums">
                                Latest:{" "}
                                {cand.latestChapter !== null
                                  ? `Ch. ${cand.latestChapter}`
                                  : "Unknown"}{" "}
                                ({cand.chapterCount})
                              </span>
                              {cand.hasNextUnread ? (
                                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-success/15 text-success font-medium">
                                  <CheckCircle2 className="h-3 w-3" /> Has Ch.{" "}
                                  {entry.progress + 1}
                                </span>
                              ) : (
                                <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-warning/15 text-warning">
                                  <AlertTriangle className="h-3 w-3" /> Behind
                                </span>
                              )}
                            </div>
                          </div>

                          <div className="flex items-center gap-2">
                            <button
                              onClick={() => handleBind(cand)}
                              className="flex-1 inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer"
                            >
                              <Link2 className="h-3.5 w-3.5" /> Bind Source
                            </button>
                            <button
                              onClick={() => handlePreview(cand)}
                              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-accent"
                            >
                              <Eye className="h-3.5 w-3.5" /> Preview
                            </button>
                          </div>
                        </div>
                      </div>
                    ))}
                  </div>
                )}

                {previewCand && (
                  <div className="rounded-xl border border-accent/40 bg-surface p-3.5 space-y-2">
                    <div className="flex items-center justify-between">
                      <div className="text-xs font-semibold">
                        Chapter Preview — {previewCand.sourceName} (
                        {previewCand.mangaTitle})
                      </div>
                      <button
                        onClick={() => setPreviewCand(null)}
                        className="text-xs text-muted hover:text-fg cursor-pointer"
                      >
                        Close preview
                      </button>
                    </div>
                    {previewLoading ? (
                      <div className="text-xs text-muted py-3">
                        Loading chapters...
                      </div>
                    ) : (
                      <div className="max-h-48 overflow-y-auto divide-y divide-border text-xs">
                        {previewChapters.slice(0, 40).map((ch) => (
                          <div
                            key={ch.id}
                            className="py-1.5 flex items-center justify-between gap-2"
                          >
                            <span className="truncate">
                              {ch.chapterNumber !== null
                                ? `Ch. ${ch.chapterNumber} — `
                                : ""}
                              {ch.rawName}
                            </span>
                            <span className="text-[11px] text-muted shrink-0">
                              {ch.scanlator ?? ""}
                            </span>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            ) : (
              /* Rich Chapter List Workspace */
              <div className="space-y-3">
                {/* Chapter Toolbar */}
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <div className="inline-flex rounded-lg border border-border bg-surface p-0.5 text-xs">
                      {(
                        [
                          ["all", `All (${chapters.length})`],
                          ["unread", "Unread"],
                          ["downloaded", "Downloaded"],
                        ] as const
                      ).map(([id, label]) => (
                        <button
                          key={id}
                          onClick={() => setChapterFilter(id)}
                          className={`px-2.5 py-1 rounded-md text-xs font-medium cursor-pointer transition-colors ${
                            chapterFilter === id
                              ? "bg-accent text-accent-fg"
                              : "text-muted hover:text-fg"
                          }`}
                        >
                          {label}
                        </button>
                      ))}
                    </div>

                    {availableScanlators.length > 1 && (
                      <ThemedSelect
                        size="sm"
                        value={entry.scanlatorPreference ?? ""}
                        onChange={async (val) => {
                          await api.setScanlatorPreference(
                            entry.id,
                            val || null
                          );
                          await onLibraryChanged();
                          await loadBoundChapters();
                        }}
                        options={[
                          { value: "", label: "Any Scanlator Group" },
                          ...availableScanlators.map((g) => ({
                            value: g,
                            label: `Prefer: ${g}`,
                          })),
                        ]}
                        title="Prefer releases from a specific scanlator group"
                      />
                    )}

                    <button
                      onClick={() => {
                        setSelectMode((v) => !v);
                        setSelectedChapterIds(new Set());
                        setLastSelectedPos(null);
                      }}
                      className={`btn-surface inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium cursor-pointer ${
                        selectMode
                          ? "bg-accent text-accent-fg !border-accent"
                          : "bg-surface text-muted hover:text-fg"
                      }`}
                      title="Select multiple chapters to batch download or mark read (Shift+Click for ranges)"
                    >
                      <CheckSquare className="h-3.5 w-3.5" />
                      {selectMode ? "Done" : "Select"}
                    </button>
                  </div>

                  <div className="flex items-center gap-2">
                    <div className="relative">
                      <Search className="h-3.5 w-3.5 text-muted absolute left-2.5 top-1/2 -translate-y-1/2" />
                      <input
                        type="text"
                        value={chapterSearch}
                        onChange={(e) => setChapterSearch(e.target.value)}
                        placeholder="Jump to ch..."
                        className="w-36 rounded-lg border border-border bg-surface pl-8 pr-2.5 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                      />
                    </div>
                    <button
                      onClick={() => setSortAsc((v) => !v)}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border bg-surface text-xs font-medium cursor-pointer hover:border-accent"
                      title="Reverse chapter sort order"
                    >
                      <ArrowUpDown className="h-3.5 w-3.5" />
                      {sortAsc ? "1 → N" : "N → 1"}
                    </button>
                  </div>
                </div>

                {/* Batch Multi-Select Action Bar */}
                {selectMode && (
                  <div className="rounded-xl border border-accent/45 bg-accent/10 px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex items-center gap-2">
                      <span className="font-semibold text-fg tabular-nums">
                        {selectedChapterIds.size} selected
                      </span>
                      <span className="text-[11px] text-muted hidden sm:inline">
                        (Shift+Click for range)
                      </span>
                      <button
                        onClick={() =>
                          setSelectedChapterIds(
                            new Set(
                              displayedChapters
                                .filter(({ ch }) => !hasRead(ch))
                                .map(({ ch }) => ch.id)
                            )
                          )
                        }
                        className="underline text-accent cursor-pointer"
                      >
                        Select Unread
                      </button>
                      <button
                        onClick={() => setSelectedChapterIds(new Set())}
                        className="underline text-muted hover:text-fg cursor-pointer"
                      >
                        Clear
                      </button>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {entry.binding?.providerType !== "local" && (
                        <button
                          onClick={handleBatchDownload}
                          disabled={batchBusy || selectedChapterIds.size === 0}
                          className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-accent text-accent-fg font-semibold cursor-pointer disabled:opacity-45"
                        >
                          <Download className="h-3.5 w-3.5" />
                          Download .cbz
                        </button>
                      )}
                      <button
                        onClick={() => handleBatchMarkRead(true)}
                        disabled={selectedChapterIds.size === 0}
                        className="btn-surface px-2.5 py-1.5 rounded-lg bg-surface font-medium cursor-pointer disabled:opacity-45"
                      >
                        Mark Read
                      </button>
                      <button
                        onClick={() => handleBatchMarkRead(false)}
                        disabled={selectedChapterIds.size === 0}
                        className="btn-surface px-2.5 py-1.5 rounded-lg bg-surface font-medium cursor-pointer disabled:opacity-45"
                      >
                        Mark Unread
                      </button>
                    </div>
                  </div>
                )}

                {/* Per-Chapter Fallback Results */}
                {fallbackForChapter !== null && (
                  <div className="rounded-xl border border-accent/40 bg-surface p-3.5 space-y-2">
                    <div className="flex items-center justify-between">
                      <div className="text-xs font-semibold">
                        Fallback Sources for Chapter {fallbackForChapter}
                      </div>
                      <button
                        onClick={() => setFallbackForChapter(null)}
                        className="text-xs text-muted hover:text-fg cursor-pointer"
                      >
                        Close
                      </button>
                    </div>
                    {fallbackLoading ? (
                      <div className="flex items-center gap-2 text-xs text-muted py-2">
                        <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
                        Searching other installed extensions for Ch.{" "}
                        {fallbackForChapter}...
                      </div>
                    ) : fallbackHits.length === 0 ? (
                      <div className="text-xs text-muted">
                        No other installed extension matched Ch.{" "}
                        {fallbackForChapter}.
                      </div>
                    ) : (
                      <div className="divide-y divide-border text-xs">
                        {fallbackHits.map((hit) => (
                          <div
                            key={`${hit.sourceId}:${hit.chapter.id}`}
                            className="py-2 flex items-center justify-between gap-2"
                          >
                            <div className="min-w-0">
                              <span className="font-semibold">
                                {hit.sourceName}
                              </span>{" "}
                              <span className="text-muted">
                                ({hit.sourceLang}) · {hit.chapter.rawName}
                                {hit.chapter.scanlator
                                  ? ` · ${hit.chapter.scanlator}`
                                  : ""}
                              </span>
                            </div>
                            {onOpenReader && (
                              <button
                                onClick={() =>
                                  onOpenReader(
                                    entry,
                                    [hit.chapter],
                                    0,
                                    hit.sourceName
                                  )
                                }
                                className="px-2.5 py-1 rounded bg-accent text-accent-fg text-[11px] font-medium cursor-pointer shrink-0"
                              >
                                Read Fallback
                              </button>
                            )}
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}

                {chaptersLoading ? (
                  <div className="rounded-xl border border-border/75 bg-surface divide-y divide-border/60 overflow-hidden">
                    {[0, 1, 2, 3, 4, 5].map((i) => (
                      <div
                        key={i}
                        className="px-3.5 py-3 flex items-center justify-between gap-3"
                      >
                        <div className="space-y-1.5 flex-1">
                          <div className="skeleton-shimmer h-3.5 w-2/5 rounded" />
                          <div className="skeleton-shimmer h-2.5 w-1/4 rounded" />
                        </div>
                        <div className="skeleton-shimmer h-7 w-16 rounded-md" />
                      </div>
                    ))}
                  </div>
                ) : displayedChapters.length === 0 ? (
                  <div className="rounded-xl border border-border bg-surface p-8 text-center text-xs text-muted">
                    No chapters match this filter.
                  </div>
                ) : (
                  <div className="rounded-xl border border-border/80 bg-surface divide-y divide-border/70 overflow-hidden">
                    {displayedChapters.map(({ ch, idx }, pos) => {
                      const isRead = hasRead(ch);
                      const isResumeTarget = idx === targetResumeIndex;
                      const hist = historyMap[ch.id];
                      const relDate = formatRelativeDate(ch.uploadDate);
                      const showAlts = expandedAltId === ch.id;
                      const isChecked = selectedChapterIds.has(ch.id);
                      const inProgressPct =
                        hist && !isRead && hist.totalPages > 0
                          ? progressPercent(hist.pageIndex + 1, hist.totalPages)
                          : 0;

                      return (
                        <div
                          key={ch.id}
                          ref={isResumeTarget ? focusChapterRef : undefined}
                          className={`transition-colors ${
                            isChecked
                              ? "bg-accent/14"
                              : isResumeTarget
                                ? "bg-accent/10 border-l-3 border-l-accent"
                                : isRead
                                  ? "opacity-60 hover:opacity-90"
                                  : "hover:bg-window/50"
                          }`}
                        >
                          <div className="px-3.5 py-2.5 flex items-center justify-between gap-3 text-xs">
                            {selectMode && (
                              <button
                                onClick={(ev) =>
                                  handleToggleChapterSelect(
                                    ch.id,
                                    pos,
                                    ev.shiftKey
                                  )
                                }
                                className="p-0.5 text-accent cursor-pointer shrink-0"
                                title={
                                  isChecked
                                    ? "Deselect chapter"
                                    : "Select chapter (Shift+Click for range)"
                                }
                              >
                                {isChecked ? (
                                  <CheckSquare className="h-4 w-4" />
                                ) : (
                                  <Square className="h-4 w-4 text-muted" />
                                )}
                              </button>
                            )}
                            <div
                              onClick={(ev) => {
                                if (selectMode) {
                                  handleToggleChapterSelect(
                                    ch.id,
                                    pos,
                                    ev.shiftKey
                                  );
                                } else {
                                  onOpenReader?.(entry, chapters, idx);
                                }
                              }}
                              className="min-w-0 flex-1 cursor-pointer"
                            >
                              <div className="font-semibold truncate flex items-center gap-1.5">
                                {isResumeTarget && (
                                  <span className="px-1.5 py-0.5 rounded bg-accent text-accent-fg text-[10px] font-bold shrink-0">
                                    Next Up
                                  </span>
                                )}
                                <span className="tabular-nums">
                                  {ch.chapterNumber !== null
                                    ? `Ch. ${ch.chapterNumber}`
                                    : "Extra"}
                                </span>
                                <span className="text-muted font-normal truncate">
                                  {ch.rawName}
                                </span>
                                {hist && !isRead && hist.pageIndex > 0 && (
                                  <span className="px-1.5 py-0.5 leading-none rounded bg-accent/15 text-accent text-[10px] font-medium shrink-0">
                                    Page {hist.pageIndex + 1}{hist.totalPages > 0 ? `/${hist.totalPages}` : ""}
                                  </span>
                                )}
                                {ch.isOutlier && (
                                  <span className="text-[10px] px-1.5 py-0.5 leading-none rounded bg-warning/20 text-warning shrink-0">
                                    Outlier
                                  </span>
                                )}
                              </div>
                              <div className="text-[11px] text-muted flex flex-wrap items-center gap-2 mt-0.5">
                                <span className="truncate">
                                  {ch.scanlator ?? "Unknown group"}
                                </span>
                                {relDate && (
                                  <span className="inline-flex items-center gap-0.5 shrink-0">
                                    <Clock className="h-2.5 w-2.5" /> {relDate}
                                  </span>
                                )}
                                {ch.isDownloaded && (
                                  <span className="text-success font-medium">
                                    · Downloaded (.cbz)
                                  </span>
                                )}
                                {ch.alternatives.length > 0 && (
                                  <button
                                    onClick={(ev) => {
                                      ev.stopPropagation();
                                      setExpandedAltId(showAlts ? null : ch.id);
                                    }}
                                    className="inline-flex items-center gap-0.5 px-1.5 py-0.5 leading-none rounded bg-window border border-border hover:border-accent text-fg cursor-pointer"
                                  >
                                    <Layers className="h-2.5 w-2.5" />+
                                    {ch.alternatives.length} group(s)
                                  </button>
                                )}
                              </div>
                              {inProgressPct > 0 && (
                                <div className="mt-1.5 h-1 max-w-[180px] rounded-full bg-window overflow-hidden">
                                  <div
                                    className="h-full bg-accent rounded-full"
                                    style={{ width: `${inProgressPct}%` }}
                                  />
                                </div>
                              )}
                            </div>

                            <div className="pill-group pill-compact shrink-0">
                              {ch.chapterNumber !== null && (
                                <button
                                  onClick={() =>
                                    handleSetProgress(
                                      Math.floor(ch.chapterNumber!)
                                    )
                                  }
                                  className="pill-btn h-[30px] w-[30px] px-0 inline-flex items-center justify-center bg-window text-muted hover:text-success cursor-pointer"
                                  title={`Mark read up to Ch. ${Math.floor(ch.chapterNumber)}`}
                                >
                                  <CheckCheck className="h-3.5 w-3.5" />
                                </button>
                              )}
                              {!ch.isDownloaded &&
                                entry.binding?.providerType !== "local" && (
                                  <button
                                    onClick={async () => {
                                      try {
                                        await api.enqueueChapterDownload(ch.id);
                                        showTempNotice(
                                          `Queued Ch. ${ch.chapterNumber ?? ""} download (.cbz)`
                                        );
                                      } catch (err) {
                                        setError(String(err));
                                      }
                                    }}
                                    className="pill-btn h-[30px] w-[30px] px-0 inline-flex items-center justify-center bg-window text-muted hover:text-fg cursor-pointer"
                                    title="Download chapter as .cbz"
                                  >
                                    <Download className="h-3.5 w-3.5" />
                                  </button>
                                )}
                              {ch.chapterNumber !== null && (
                                <button
                                  onClick={() =>
                                    handleChapterFallback(ch.chapterNumber!)
                                  }
                                  className="pill-btn h-[30px] px-2.5 inline-flex items-center justify-center bg-window text-[11px] font-medium text-muted hover:text-fg cursor-pointer"
                                  title="Find this chapter in other installed extensions"
                                >
                                  Fallback
                                </button>
                              )}
                              <button
                                onClick={() =>
                                  onOpenReader?.(entry, chapters, idx)
                                }
                                disabled={!onOpenReader}
                                className="pill-btn h-[30px] px-2.5 inline-flex items-center justify-center gap-1 bg-accent text-accent-fg !border-accent text-[11px] font-semibold cursor-pointer disabled:opacity-50"
                              >
                                <BookOpen className="h-3 w-3" /> Read
                              </button>
                            </div>
                          </div>

                          {/* Inline Duplicate Scanlator Picker */}
                          {showAlts && ch.alternatives.length > 0 && (
                            <div className="px-4 pb-2.5 pt-1 bg-window/60 border-t border-border/60 space-y-1">
                              <div className="text-[10px] uppercase tracking-wide text-muted font-semibold">
                                Alternative Scanlator Releases
                              </div>
                              {ch.alternatives.map((alt) => (
                                <div
                                  key={alt.id}
                                  className="flex items-center justify-between gap-2 text-[11px] py-1"
                                >
                                  <span className="truncate">
                                    <strong>
                                      {alt.scanlator ?? "Unknown group"}
                                    </strong>{" "}
                                    <span className="text-muted">
                                      · {alt.rawName}
                                    </span>
                                  </span>
                                  <button
                                    onClick={() =>
                                      onOpenReader?.(
                                        entry,
                                        [alt],
                                        0,
                                        `${entry.binding?.sourceName ?? "Source"} (${alt.scanlator ?? "Alt"})`
                                      )
                                    }
                                    className="px-2 py-0.5 rounded bg-surface border border-border hover:border-accent text-[11px] cursor-pointer"
                                  >
                                    Read This Release
                                  </button>
                                </div>
                              ))}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
          </div>

          {/* Right Info & AniList Tracker Rail (also accessible via Info tab on < lg screens) */}
          <aside
            className={`${
              mode === "info" ? "flex" : "hidden lg:flex"
            } flex-col lg:border-l border-border bg-header/40 overflow-y-auto p-4 space-y-4 text-xs`}
          >
            {/* AniList Progress & Metadata Card */}
            <div className="rounded-xl border border-border bg-surface p-3.5 space-y-3">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wide text-muted">
                  {entry.localOnly ? (entry.suwayomi ? "Suwayomi progress" : "Local Progress") : "AniList Tracker"}
                </span>
                {(!entry.localOnly || entry.suwayomi) && (
                  <button
                    onClick={handleTogglePrivate}
                    className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border text-[10px] font-medium cursor-pointer ${
                      entry.privateMode
                        ? "border-danger/40 bg-danger/15 text-danger"
                        : "border-border bg-window text-muted hover:text-fg"
                    }`}
                  >
                    {entry.privateMode ? (
                      <>
                        <Lock className="h-2.5 w-2.5" /> Private
                      </>
                    ) : (
                      <>
                        <Unlock className="h-2.5 w-2.5" /> Syncing
                      </>
                    )}
                  </button>
                )}
              </div>

              {/* Progress Stepper + Bar */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="text-muted">Chapters Read</span>
                  <div className="inline-flex items-center gap-1.5">
                    <button
                      onClick={() => handleSetProgress(entry.progress - 1)}
                      disabled={entry.progress <= 0}
                      className="p-1 rounded border border-border bg-window hover:border-accent cursor-pointer disabled:opacity-40"
                      title="Decrease chapters read"
                    >
                      <Minus className="h-3 w-3" />
                    </button>
                    <span className="font-bold tabular-nums min-w-[46px] text-center">
                      {entry.progress}
                      {latestKnownTotal ? ` / ${latestKnownTotal}` : ""}
                    </span>
                    <button
                      onClick={() => handleSetProgress(entry.progress + 1)}
                      disabled={latestKnownTotal != null && entry.progress + 1 > latestKnownTotal}
                      className="p-1 rounded border border-border bg-window hover:border-accent cursor-pointer disabled:opacity-40"
                      title="Increase chapters read"
                    >
                      <Plus className="h-3 w-3" />
                    </button>
                  </div>
                </div>
                {latestKnownTotal && latestKnownTotal > 0 && (
                  <div className="h-1.5 w-full rounded-full bg-window overflow-hidden">
                    <div
                      className="h-full bg-accent transition-all"
                      style={{ width: `${progressPct}%` }}
                    />
                  </div>
                )}
              </div>

              {/* Status & Score Selectors */}
              {!entry.localOnly && (
                <div className="grid grid-cols-2 gap-2 pt-1">
                  <div className="space-y-1">
                    <div className="text-[11px] text-muted">Status</div>
                    <ThemedSelect
                      size="sm"
                      className="w-full"
                      buttonClassName="!bg-window"
                      value={entry.status}
                      onChange={(val) => handleUpdateMeta(val, null)}
                      options={[
                        { value: "CURRENT", label: "Reading" },
                        { value: "PLANNING", label: "Planning" },
                        { value: "PAUSED", label: "Paused" },
                        { value: "COMPLETED", label: "Completed" },
                        { value: "DROPPED", label: "Dropped" },
                        { value: "REPEATING", label: "Re-reading" },
                      ]}
                    />
                  </div>

                  <div className="space-y-1">
                    <div className="text-[11px] text-muted flex items-center gap-1">
                      <Star className="h-3 w-3 text-warning" /> Score
                    </div>
                    <ThemedSelect
                      size="sm"
                      align="right"
                      className="w-full"
                      buttonClassName="!bg-window"
                      value={entry.score ? String(entry.score) : ""}
                      onChange={(val) =>
                        handleUpdateMeta(null, val ? Number(val) : 0)
                      }
                      options={[
                        { value: "", label: "Unrated" },
                        ...[10, 9.5, 9, 8.5, 8, 7.5, 7, 6.5, 6, 5, 4, 3, 2, 1].map(
                          (s) => ({ value: String(s), label: `★ ${s}` })
                        ),
                      ]}
                    />
                  </div>
                </div>
              )}
              {/* Suwayomi AniList Tracking Link Controls */}
              {entry.suwayomi && suwayomiAnilistConnected && (
                <div className="pt-2 border-t border-border/70 space-y-2">
                  {entry.suwayomi.tracked ? (
                    <div className="flex items-center justify-between gap-1.5">
                      <button
                        type="button"
                        onClick={() => setShowRetrackModal(true)}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-md border border-border bg-window text-[11px] text-muted hover:text-fg hover:border-accent cursor-pointer"
                      >
                        <Link2 className="h-3 w-3 text-accent" />
                        Change Match
                      </button>
                      <button
                        type="button"
                        disabled={unbindingTrack}
                        onClick={async () => {
                          setUnbindingTrack(true);
                          try {
                            await api.suwayomiUnbindAnilistTrack(entry.id);
                            await onLibraryChanged();
                            showTempNotice("Unlinked AniList tracking on Suwayomi");
                          } catch (err) {
                            showTempNotice(`Unlink failed: ${err}`);
                          } finally {
                            setUnbindingTrack(false);
                          }
                        }}
                        className="text-[11px] text-muted hover:text-danger underline cursor-pointer disabled:opacity-45"
                      >
                        {unbindingTrack ? "Unlinking…" : "Unlink"}
                      </button>
                    </div>
                  ) : (
                    <div className="space-y-1.5">
                      <div className="text-[11px] text-muted">
                        {entry.suwayomi.trackIgnored
                          ? "Marked as not on AniList (skipped during Retrack)."
                          : "Not linked to AniList on Suwayomi — progress stays on server only."}
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() => setShowRetrackModal(true)}
                          className="flex-1 inline-flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer hover:opacity-92"
                        >
                          <Link2 className="h-3 w-3" />
                          Track on AniList
                        </button>
                        <button
                          type="button"
                          onClick={async () => {
                            const nextIgnored = !entry.suwayomi?.trackIgnored;
                            await api.suwayomiSetTrackIgnored(entry.id, nextIgnored);
                            await onLibraryChanged();
                            showTempNotice(
                              nextIgnored
                                ? "Marked as not on AniList"
                                : "Restored to Retrack queue"
                            );
                          }}
                          className="px-2 py-1.5 rounded-lg border border-border bg-window text-[11px] text-muted hover:text-fg cursor-pointer"
                          title={
                            entry.suwayomi.trackIgnored
                              ? "Include this manga in Retrack scans again"
                              : "Skip this manga during Retrack (not on AniList)"
                          }
                        >
                          {entry.suwayomi.trackIgnored ? "Un-skip" : "Not on AniList"}
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* Per-Manga Reader Mode Override */}
            <div className="rounded-xl border border-border bg-surface p-3.5 space-y-2">
              <div className="text-[11px] font-semibold uppercase tracking-wide text-muted">
                Reader Mode (This Manga)
              </div>
              <ThemedSelect
                size="sm"
                className="w-full"
                buttonClassName="!bg-window"
                value={entry.readerModeOverride ?? ""}
                onChange={async (val) => {
                  await api.setEntryReaderMode(entry.id, val || null);
                  await onLibraryChanged();
                  showTempNotice("Updated reader mode for this title");
                }}
                options={[
                  { value: "", label: "Use Global Default" },
                  { value: "long-strip", label: "Scroll Down" },
                  { value: "single-ltr", label: "Single (Right = Next)" },
                  { value: "spread-ltr", label: "Spread (Right = Next)" },
                  { value: "single-rtl", label: "Single (RTL Flip)" },
                  { value: "spread-rtl", label: "Spread (RTL Flip)" },
                ]}
              />
            </div>

            {/* Custom AniList Lists Manager */}
            {directAniList && !entry.localOnly && (
              <div className="rounded-xl border border-border bg-surface p-3.5 space-y-2.5">
                <div className="text-[11px] font-semibold uppercase tracking-wide text-muted">
                  Custom Lists
                </div>
                {(() => {
                  const merged = Array.from(
                    new Set([...availableCustomLists, ...entry.customLists])
                  ).sort();
                  return merged.length > 0 ? (
                    <div className="flex flex-wrap gap-1.5">
                      {merged.map((name) => {
                        const active = entry.customLists.includes(name);
                        return (
                          <button
                            key={name}
                            disabled={savingCustomLists}
                            onClick={() => handleToggleCustomList(name)}
                            className={`px-2.5 py-1 rounded-full border text-[11px] font-medium cursor-pointer transition-colors disabled:opacity-50 ${
                              active
                                ? "bg-accent text-accent-fg border-accent"
                                : "bg-window text-muted hover:text-fg border-border"
                            }`}
                          >
                            {name}
                          </button>
                        );
                      })}
                    </div>
                  ) : (
                    <div className="text-[11px] text-muted">
                      No custom lists yet.
                    </div>
                  );
                })()}
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (!newCustomListDraft.trim()) return;
                    const name = newCustomListDraft.trim();
                    setNewCustomListDraft("");
                    handleToggleCustomList(name);
                  }}
                  className="flex gap-1.5"
                >
                  <input
                    type="text"
                    value={newCustomListDraft}
                    onChange={(e) => setNewCustomListDraft(e.target.value)}
                    placeholder="Add custom list…"
                    className="flex-1 min-w-0 rounded-full border border-border bg-window px-2.5 py-1 text-[11px] text-fg focus:outline-none focus:border-accent"
                  />
                  <button
                    type="submit"
                    disabled={savingCustomLists || !newCustomListDraft.trim()}
                    className="px-2.5 py-1 rounded-full bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer disabled:opacity-45"
                    title="Add custom list"
                  >
                    +
                  </button>
                </form>
              </div>
            )}

            {/* Secondary Trackers (MyAnimeList & MangaUpdates) */}
            <div className="rounded-xl border border-border bg-surface p-3.5 space-y-2.5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wide text-muted">
                  Secondary Trackers
                </span>
                {secLinks.length > 0 && !entry.privateMode && (
                  <button
                    disabled={secBusy}
                    onClick={async () => {
                      setSecBusy(true);
                      try {
                        const reports = await api.syncEntrySecondaryTrackers(
                          entry.id
                        );
                        const ok = reports.filter((r) => r.synced).length;
                        showTempNotice(
                          ok > 0
                            ? `Mirrored to ${ok} secondary tracker(s)`
                            : reports[0]?.message ?? "No enabled tracker accounts"
                        );
                      } finally {
                        setSecBusy(false);
                      }
                    }}
                    className="text-[11px] text-accent hover:underline cursor-pointer"
                  >
                    Sync Now
                  </button>
                )}
              </div>

              {(
                [
                  ["mal", "MyAnimeList"],
                  ["mangaupdates", "MangaUpdates"],
                ] as const
              ).map(([prov, label]) => {
                const link = secLinks.find((l) => l.provider === prov);
                const acct = secAccounts.find((a) => a.provider === prov);
                return (
                  <div
                    key={prov}
                    className="rounded-lg border border-border/80 bg-window px-2.5 py-2 space-y-1"
                  >
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="font-medium text-[11px]">{label}</span>
                      {link ? (
                        <div className="flex items-center gap-1.5">
                          {link.remoteUrl && (
                            <button
                              onClick={() =>
                                api
                                  .openExternalUrl(link.remoteUrl!)
                                  .catch(() => {})
                              }
                              className="text-muted hover:text-accent cursor-pointer"
                              title={`Open on ${label}`}
                            >
                              <ExternalLink className="h-3 w-3" />
                            </button>
                          )}
                          <button
                            onClick={async () => {
                              await api.unlinkSecondaryTracker(entry.id, prov);
                              setSecLinks(
                                await api.getEntrySecondaryLinks(entry.id)
                              );
                            }}
                            className="text-[10px] text-muted hover:text-danger cursor-pointer"
                          >
                            Unlink
                          </button>
                        </div>
                      ) : (
                        <button
                          disabled={secBusy}
                          onClick={() => handleSearchSecondary(prov)}
                          className="text-[11px] text-accent hover:underline cursor-pointer"
                        >
                          Link
                        </button>
                      )}
                    </div>
                    {link ? (
                      <div className="text-[10px] text-muted truncate">
                        #{link.remoteId} · {link.remoteTitle}
                        {link.lastSyncedChapter !== null
                          ? ` · Ch. ${link.lastSyncedChapter}`
                          : ""}
                      </div>
                    ) : (
                      <div className="text-[10px] text-muted/75">
                        {acct
                          ? `Signed in as ${acct.username}`
                          : "Connect in Settings → Sync"}
                      </div>
                    )}
                  </div>
                );
              })}

              {secSearchProv && (
                <div className="rounded-lg border border-accent/40 bg-window p-2 space-y-1.5">
                  <div className="flex items-center justify-between text-[10px] text-muted">
                    <span>
                      Pick {secSearchProv === "mal" ? "MAL" : "MangaUpdates"}{" "}
                      match
                    </span>
                    <button
                      onClick={() => {
                        setSecSearchProv(null);
                        setSecHits([]);
                      }}
                      className="hover:text-fg cursor-pointer"
                    >
                      Close
                    </button>
                  </div>
                  {secBusy ? (
                    <div className="text-[11px] text-muted py-1 flex items-center gap-1.5">
                      <Loader2 className="h-3 w-3 animate-spin text-accent" />
                      Searching…
                    </div>
                  ) : secHits.length === 0 ? (
                    <div className="text-[11px] text-muted">No matches.</div>
                  ) : (
                    <div className="space-y-1 max-h-40 overflow-y-auto">
                      {secHits.map((hit) => (
                        <button
                          key={hit.remoteId}
                          onClick={async () => {
                            await api.linkSecondaryTracker({
                              entryId: entry.id,
                              provider: hit.provider,
                              remoteId: hit.remoteId,
                              remoteTitle: hit.title,
                              remoteUrl: hit.remoteUrl,
                            });
                            setSecLinks(
                              await api.getEntrySecondaryLinks(entry.id)
                            );
                            setSecSearchProv(null);
                            setSecHits([]);
                            showTempNotice(`Linked to ${hit.title}`);
                          }}
                          className="w-full text-left px-2 py-1 rounded hover:bg-surface text-[11px] truncate cursor-pointer"
                        >
                          {hit.title}
                          {hit.year ? ` (${hit.year})` : ""}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* Bound Source Card */}
            {entry.binding && (
              <div className="rounded-xl border border-border bg-surface p-3.5 space-y-2">
                <div className="text-[11px] font-semibold uppercase tracking-wide text-muted">
                  Bound Source
                </div>
                <div className="font-semibold truncate">
                  {entry.binding.sourceName}
                </div>
                <div className="text-[11px] text-muted truncate">
                  {entry.binding.mangaTitle}
                </div>
                <div className="flex gap-2 pt-1">
                  <button
                    onClick={() => setMode("matcher")}
                    className="flex-1 py-1.5 rounded-md border border-border bg-window hover:border-accent text-[11px] font-medium cursor-pointer"
                  >
                    Migrate
                  </button>
                  <button
                    onClick={async () => {
                      await api.unbindMangaSource(entry.id);
                      await onLibraryChanged();
                      setMode("matcher");
                    }}
                    className="inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-md border border-border bg-window hover:border-danger hover:text-danger text-[11px] cursor-pointer"
                    title="Unbind source"
                  >
                    <Unlink className="h-3 w-3" />
                  </button>
                </div>
              </div>
            )}

            {/* Synonyms */}
            {entry.synonyms.length > 0 && (
              <div className="rounded-xl border border-border bg-surface p-3.5 space-y-2">
                <div className="text-[11px] font-semibold uppercase tracking-wide text-muted">
                  Alternative Titles
                </div>
                <div className="flex flex-wrap gap-1">
                  {entry.synonyms.slice(0, 6).map((s) => (
                    <span
                      key={s}
                      className="px-2 py-0.5 rounded bg-window border border-border text-[10px] text-muted"
                    >
                      {s}
                    </span>
                  ))}
                </div>
              </div>
            )}
          </aside>
        </div>
      </div>

      <RetrackUntrackedModal
        open={showRetrackModal}
        entries={[entry]}
        focusEntry={entry}
        titleLanguage={titleLanguage}
        onClose={() => setShowRetrackModal(false)}
        onUpdated={async () => {
          await onLibraryChanged();
          showTempNotice("Updated AniList tracking on Suwayomi");
        }}
      />

      {/* Shared-Element Cover Morph Floating Portal Clone */}
      {morphClone &&
        createPortal(
          <img
            src={morphClone.src}
            alt=""
            className="fixed z-[9999] object-cover pointer-events-none shadow-2xl"
            style={{
              left: morphClone.to.left,
              top: morphClone.to.top,
              width: morphClone.to.width,
              height: morphClone.to.height,
              borderRadius: morphClone.active ? 12 : 10,
              transformOrigin: "top left",
              transform: morphClone.active
                ? "translate3d(0px, 0px, 0px) scale(1, 1)"
                : `translate3d(${morphClone.from.left - morphClone.to.left}px, ${morphClone.from.top - morphClone.to.top}px, 0px) scale(${morphClone.from.width / morphClone.to.width}, ${morphClone.from.height / morphClone.to.height})`,
              transition:
                "transform 220ms cubic-bezier(0.22, 1, 0.36, 1), border-radius 220ms ease",
              willChange: "transform",
            }}
          />,
          document.body
        )}
    </div>
  );
}
