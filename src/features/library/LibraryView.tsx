import { useEffect, useMemo, useRef, useState } from "react";
import {
  RefreshCw,
  Search,
  Lock,
  CloudUpload,
  Plus,
  Link2,
  EyeOff,
  CheckCircle2,
  Sparkles,
  Loader2,
  BookOpen,
  LayoutGrid,
  List,
  Play,
  ArrowUpDown,
  Image as ImageIcon,
  Columns2,
  Star,
  ArrowLeftRight,
  Unlock,
  Pin,
  PinOff,
  Globe,
} from "lucide-react";
import {
  api,
  type AppSettings,
  type ContinueReadingItem,
  type LibraryEntry,
  type SuwayomiLibrary,
  type TrackerAccount,
  type UpdateFeedItem,
} from "@/api/commands";
import type { ReaderSession } from "@/features/reader/MangaReaderView";
import { pickEntryTitle } from "@/presets";
import { ThemedSelect } from "@/components/ThemedSelect";
import { CoverImage } from "@/components/CoverImage";
import { AutoMatchModal } from "@/features/matcher/AutoMatchModal";
import { useFlipLayout } from "@/hooks/useFlipLayout";

const STATUS_TABS = [
  { id: "CURRENT", label: "Reading" },
  { id: "PLANNING", label: "Planning" },
  { id: "PAUSED", label: "Paused" },
  { id: "COMPLETED", label: "Completed" },
  { id: "DROPPED", label: "Dropped" },
  { id: "LOCAL", label: "Local / Untracked" },
] as const;

type SortKey = "updated" | "unread" | "title" | "progress" | "score";

interface LibraryViewProps {
  remoteConfigured: boolean;
  serverLibrary: SuwayomiLibrary | null;
  syncingServer: boolean;
  onSyncServer: (retry: boolean) => Promise<SuwayomiLibrary>;
  entries: LibraryEntry[];
  continueItems: ContinueReadingItem[];
  account: TrackerAccount | null;
  settings: AppSettings | null;
  pendingSyncs: number;
  updatesByEntry: Record<number, UpdateFeedItem>;
  checkingUpdates: boolean;
  onCheckUpdates: (checkBetterSources: boolean) => Promise<void>;
  onUpdateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  onRefresh: () => Promise<void>;
  onOpenSetup: () => void;
  onSearchExtensions?: (query: string) => void;
  onSelectEntry: (
    entry: LibraryEntry,
    initialMode?: "chapters" | "matcher"
  ) => void;
  onOpenReader: (session: ReaderSession) => void;
}

export function LibraryView({
  remoteConfigured,
  serverLibrary,
  syncingServer,
  onSyncServer,
  entries,
  continueItems,
  account,
  settings,
  pendingSyncs,
  updatesByEntry,
  checkingUpdates,
  onCheckUpdates,
  onUpdateSettings,
  onRefresh,
  onOpenSetup,
  onSearchExtensions,
  onSelectEntry,
  onOpenReader,
}: LibraryViewProps) {
  const [groupByServer, setGroupByServer] = useState(() => {
    try { return localStorage.getItem("koosuto:library-group") !== "anilist"; }
    catch { return true; }
  });
  const useCategories = remoteConfigured && groupByServer;
  const [statusTab, setStatusTab] = useState("CURRENT");
  const [categoryTab, setCategoryTab] = useState("ALL");
  const tabs = useMemo(() => {
    if (!useCategories) return STATUS_TABS;
    const categories = serverLibrary?.categories ?? [];
    const result = [
      { id: "ALL", label: "All" },
      ...categories.map((c) => ({
        id: `category:${c.id}`,
        label: c.name.trim() || (c.isDefaultCategory ? "Default" : "Untitled"),
      })),
    ];
    if (entries.some((e) => !e.suwayomi)) {
      result.push({ id: "OTHER", label: "Outside server" });
    }
    return result;
  }, [useCategories, entries, serverLibrary]);
  const activeTab = useCategories
    ? (tabs.some((t) => t.id === categoryTab) ? categoryTab : "ALL")
    : statusTab;
  const setActiveTab = useCategories ? setCategoryTab : setStatusTab;
  const [customListFilter, setCustomListFilter] = useState<string>("all");
  const [quickFilter, setQuickFilter] = useState<
    "all" | "pinned" | "unbound" | "private" | "adult"
  >("all");
  // Moku-inspired per-tab independent sort memory
  const [sortByTab, setSortByTab] = useState<Record<string, SortKey>>(() => {
    try {
      const raw = localStorage.getItem("koosuto:sort-by-tab");
      return raw ? (JSON.parse(raw) as Record<string, SortKey>) : {};
    } catch {
      return {};
    }
  });
  const sortBy: SortKey = sortByTab[activeTab] ?? "updated";
  const setSortBy = (next: SortKey) => {
    setSortByTab((prev) => {
      const updated = { ...prev, [activeTab]: next };
      try {
        localStorage.setItem("koosuto:sort-by-tab", JSON.stringify(updated));
      } catch {
        // ignore storage quota errors
      }
      return updated;
    });
  };
  const [onlyNewChapters, setOnlyNewChapters] = useState(false);
  const [search, setSearch] = useState("");
  const [syncing, setSyncing] = useState(false);
  const [resumingId, setResumingId] = useState<number | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [showAddLocal, setShowAddLocal] = useState(false);
  const [showAutoMatch, setShowAutoMatch] = useState(false);
  const [localTitle, setLocalTitle] = useState("");
  const [contextMenu, setContextMenu] = useState<{
    entry: LibraryEntry;
    x: number;
    y: number;
  } | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const libraryGridRef = useRef<HTMLDivElement | null>(null);

  // Close right-click context menu on Escape, click-outside, or scroll
  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [contextMenu]);

  const openContextMenu = (ev: React.MouseEvent, entry: LibraryEntry) => {
    ev.preventDefault();
    ev.stopPropagation();
    const menuW = 248;
    const menuH = 310;
    const x = Math.max(12, Math.min(ev.clientX, window.innerWidth - menuW - 12));
    const y = Math.max(12, Math.min(ev.clientY, window.innerHeight - menuH - 12));
    setContextMenu({ entry, x, y });
  };

  const handleQuickMoveStatus = async (entry: LibraryEntry, status: string) => {
    try {
      const res = await api.updateEntryMetadata(entry.id, status, null);
      await onRefresh();
      setToast(
        res.syncedRemote
          ? `Moved "${pickEntryTitle(entry, titleLang)}" to ${status} (synced).`
          : `Moved "${pickEntryTitle(entry, titleLang)}" to ${status}.`
      );
    } catch (err) {
      setToast(String(err));
    }
  };

  const handleContextTogglePrivate = async (entry: LibraryEntry) => {
    try {
      const next = !entry.privateMode;
      await api.setEntryPrivateMode(entry.id, next);
      await onRefresh();
      setToast(
        next
          ? `Private mode ON for "${pickEntryTitle(entry, titleLang)}".`
          : `Progress sync resumed for "${pickEntryTitle(entry, titleLang)}".`
      );
    } catch (err) {
      setToast(String(err));
    }
  };

  const handleContextTogglePin = async (entry: LibraryEntry) => {
    try {
      const next = !entry.pinned;
      await api.setEntryPinned(entry.id, next);
      await onRefresh();
      setToast(
        next
          ? `Pinned "${pickEntryTitle(entry, titleLang)}" to top.`
          : `Unpinned "${pickEntryTitle(entry, titleLang)}".`
      );
    } catch (err) {
      setToast(String(err));
    }
  };

  // `/` focuses Library search immediately (Ctrl+K opens the global Quick-Jump Spotlight)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }
      if (e.key === "/") {
        e.preventDefault();
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const layout = settings?.libraryLayout ?? "comfortable";
  const titleLang = settings?.titleLanguage ?? "english";

  const customLists = useMemo(() => {
    const set = new Set<string>();
    entries.forEach((e) => e.customLists.forEach((l) => set.add(l)));
    return Array.from(set).sort();
  }, [entries]);

  const groups = useMemo(() => {
    const byTab = new Map<string, LibraryEntry[]>();
    const add = (tab: string, entry: LibraryEntry) => {
      if (!byTab.has(tab)) byTab.set(tab, []);
      byTab.get(tab)!.push(entry);
    };
    for (const e of entries) {
      add("ALL", e);
      if (!e.suwayomi) add("OTHER", e);
      e.suwayomi?.categoryIds.forEach((id) => add(`category:${id}`, e));
      add(e.localOnly ? "LOCAL" : e.status === "REPEATING" ? "CURRENT" : e.status, e);
    }
    return byTab;
  }, [entries]);
  const inTab = useMemo(() => groups.get(activeTab) ?? [], [groups, activeTab]);
  const totalWithNew = useMemo(() => inTab.filter((entry) =>
    (updatesByEntry[entry.id]?.unreadCount ?? entry.suwayomi?.unread ?? 0) > 0
  ).length, [inTab, updatesByEntry]);
  const unboundInTab = useMemo(() => inTab.filter((e) => !e.binding), [inTab]);

  const quickCounts = useMemo(() => {
    return {
      pinned: inTab.filter((e) => e.pinned).length,
      unbound: inTab.filter((e) => !e.binding).length,
      privateCount: inTab.filter((e) => e.privateMode).length,
      adult: inTab.filter((e) => e.isAdult).length,
    };
  }, [inTab]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = inTab.filter((e) => {
      if (quickFilter === "pinned" && !e.pinned) return false;
      if (quickFilter === "unbound" && e.binding) return false;
      if (quickFilter === "private" && !e.privateMode) return false;
      if (quickFilter === "adult" && !e.isAdult) return false;
      if (onlyNewChapters) {
        const upd = updatesByEntry[e.id];
        if (!(upd?.unreadCount ?? e.suwayomi?.unread)) return false;
      }
      if (
        !useCategories && customListFilter !== "all" &&
        !e.customLists.includes(customListFilter)
      ) {
        return false;
      }
      if (q) {
        const hay = [
          e.titleRomaji,
          e.titleEnglish ?? "",
          e.titleNative ?? "",
          ...e.synonyms,
        ]
          .join(" ")
          .toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    return [...list].sort((a, b) => {
      // Pinned favorites always float first
      if (Boolean(b.pinned) !== Boolean(a.pinned)) {
        return b.pinned ? 1 : -1;
      }
      // Float newly updated chapters to top next
      const ua = updatesByEntry[a.id]?.unreadCount ?? 0;
      const ub = updatesByEntry[b.id]?.unreadCount ?? 0;
      if ((ub > 0) !== (ua > 0)) return ub > 0 ? 1 : -1;

      if (sortBy === "unread") {
        const unreadOf = (e: LibraryEntry) => {
          const checked = updatesByEntry[e.id]?.unreadCount ?? e.suwayomi?.unread;
          if (checked !== undefined) return checked;
          if (e.totalChapters && e.totalChapters > e.progress) {
            return e.totalChapters - e.progress;
          }
          return 0;
        };
        const diff = unreadOf(b) - unreadOf(a);
        if (diff !== 0) return diff;
      }
      if (sortBy === "title") {
        return pickEntryTitle(a, titleLang).localeCompare(
          pickEntryTitle(b, titleLang)
        );
      }
      if (sortBy === "progress") {
        return b.progress - a.progress;
      }
      if (sortBy === "score") {
        return (b.score ?? 0) - (a.score ?? 0);
      }
      return 0;
    });
  }, [
    inTab,
    useCategories,
    quickFilter,
    onlyNewChapters,
    customListFilter,
    search,
    updatesByEntry,
    sortBy,
    titleLang,
  ]);

  const handlePullAndFlush = async () => {
    setSyncing(true);
    setToast(null);
    try {
      const messages: string[] = [];
      if (remoteConfigured) {
        const report = await onSyncServer(true);
        messages.push(`${report.total} server manga · ${report.tracked} linked to AniList`);
        if (report.pending) messages.push(`${report.pending} AniList updates still pending`);
      }
      if (account) {
        if (pendingSyncs > 0 && !settings?.incognitoMode) await api.flushAnilistSyncQueue();
        const count = await api.anilistPullLibrary();
        await onRefresh();
        messages.push(`${count} manga from AniList`);
      }
      setToast(messages.join(" · "));
    } catch (err) {
      setToast(`Sync failed: ${err}`);
    } finally {
      setSyncing(false);
    }
  };

  const handleResumeContinue = async (item: ContinueReadingItem) => {
    const entry = entries.find((e) => e.id === item.entryId) ?? null;
    if (!entry) return;
    setResumingId(item.entryId);
    setToast(null);
    try {
      const chapters = await api.fetchMangaChapters(
        item.mangaId,
        item.providerType,
        entry.totalChapters,
        entry.scanlatorPreference
      );
      let idx = chapters.findIndex((c) => c.id === item.chapterId);
      if (idx < 0) {
        // The last read scanlation can be a non-primary edition.
        idx = chapters.findIndex((c) => c.alternatives.some((a) => a.id === item.chapterId));
        if (idx < 0) {
          onSelectEntry(entry);
          return;
        }
        const primary = chapters[idx];
        const edition = primary.alternatives.find((a) => a.id === item.chapterId)!;
        chapters[idx] = { ...edition, alternatives: [
          { ...primary, alternatives: [] },
          ...primary.alternatives.filter((a) => a.id !== item.chapterId),
        ] };
      }
      let initialPage: number | undefined = item.completed
        ? 0
        : item.pageIndex;

      // If the last chapter was completed and a newer chapter exists, jump straight to the next chapter!
      if (item.completed && idx > 0) {
        idx = idx - 1;
        initialPage = 0;
      }

      onOpenReader({
        entry,
        title: pickEntryTitle(entry, titleLang),
        providerType: item.providerType === "local" ? "local" : "suwayomi",
        sourceId: item.sourceId,
        sourceName: item.sourceName,
        chapters,
        chapterIndex: idx,
        initialPage,
      });
    } catch (err) {
      setToast(`Could not resume: ${err}`);
    } finally {
      setResumingId(null);
    }
  };

  const handleIncrementProgress = async (entry: LibraryEntry) => {
    try {
      const res = await api.updateEntryProgress(entry.id, entry.progress + 1);
      await onRefresh();
      if (res.syncedRemote) {
        setToast(
          `Synced ${pickEntryTitle(entry, titleLang)} Ch. ${res.appliedProgress} to AniList.`
        );
      } else if (res.queuedOffline) {
        setToast(`Saved Ch. ${res.appliedProgress} locally (queued for AniList).`);
      } else if (res.skippedReason) {
        setToast(`${pickEntryTitle(entry, titleLang)}: ${res.skippedReason}`);
      }
    } catch (err) {
      setToast(String(err));
    }
  };

  const handleCreateLocal = async () => {
    if (!localTitle.trim()) return;
    await api.addLocalLibraryEntry(localTitle.trim());
    setLocalTitle("");
    setShowAddLocal(false);
    setActiveTab(useCategories ? "OTHER" : "LOCAL");
    await onRefresh();
  };

  const openNextUnreadFromUpdate = (
    entry: LibraryEntry,
    upd: UpdateFeedItem
  ) => {
    if (!upd.allChapters.length) {
      onSelectEntry(entry);
      return;
    }
    let targetIdx = 0;
    for (let i = upd.allChapters.length - 1; i >= 0; i--) {
      const ch = upd.allChapters[i];
      if (
        !ch.isOutlier &&
        ch.chapterNumber !== null &&
        ch.chapterNumber > entry.progress + 0.01
      ) {
        targetIdx = i;
        break;
      }
    }
    onOpenReader({
      entry,
      title: pickEntryTitle(entry, titleLang),
      providerType:
        entry.binding?.providerType === "local" ? "local" : "suwayomi",
      sourceId: entry.binding?.sourceId ?? "suwayomi",
      sourceName: upd.boundSourceName,
      chapters: upd.allChapters,
      chapterIndex: targetIdx,
    });
  };

  const gridClass =
    layout === "compact"
      ? "grid grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 xl:grid-cols-7 min-[1960px]:grid-cols-8 gap-3.5"
      : layout === "large"
        ? "grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-3 min-[1850px]:grid-cols-4 gap-6"
        : "grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-5 min-[1960px]:grid-cols-6 gap-4.5";

  const flipOrderKey = useMemo(
    () => filtered.map((e) => e.id).join(","),
    [filtered]
  );

  // Smooth GPU FLIP animations when cards move, reorder (sort/pin/filter), change layout, or reflow on resize
  useFlipLayout(libraryGridRef, [layout, flipOrderKey]);

  return (
    <div className="space-y-6">
      {/* Header Bar */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-3">
          <h1 className="text-2xl font-bold tracking-tight flex items-center gap-2.5">
            Library
            {settings?.incognitoMode && (
              <span
                className="inline-flex items-center gap-1.5 text-xs font-medium px-2.5 py-1 rounded-full bg-accent/15 text-accent border border-accent/30"
                title="Local history & AniList sync are paused"
              >
                <EyeOff className="h-3.5 w-3.5" /> Incognito
              </span>
            )}
          </h1>
          {remoteConfigured && serverLibrary?.connected ? (
            <span className="text-xs text-muted inline-flex items-center gap-1.5">
              <CheckCircle2 className="h-3.5 w-3.5 text-success" />
              AniList via Suwayomi · {serverLibrary.tracked} linked
            </span>
          ) : !account && !remoteConfigured && (
            <button
              onClick={onOpenSetup}
              className="text-xs text-accent hover:underline cursor-pointer"
            >
              Connect AniList
            </button>
          )}
        </div>

        <div className="pill-group">
          <button
            onClick={() => onCheckUpdates(false)}
            disabled={checkingUpdates}
            className="pill-btn inline-flex items-center gap-2 px-3.5 py-2 bg-surface text-[13px] font-medium cursor-pointer disabled:opacity-50"
            title="Check bound Reading manga for newly released chapters"
          >
            {checkingUpdates ? (
              <Loader2 className="h-4 w-4 animate-spin text-accent" />
            ) : (
              <Sparkles className="h-4 w-4 text-accent" />
            )}
            Updates
            {totalWithNew > 0 && (
              <span className="ml-0.5 px-1.5 py-0.5 rounded-full bg-accent text-accent-fg text-[11px] font-bold leading-none">
                {totalWithNew}
              </span>
            )}
          </button>

          {account || remoteConfigured ? (
            <button
              onClick={handlePullAndFlush}
              disabled={syncing || syncingServer}
              className="pill-btn inline-flex items-center gap-2 px-4 py-2 bg-accent text-accent-fg !border-accent text-[13px] font-semibold cursor-pointer hover:opacity-92 disabled:opacity-50"
              title={remoteConfigured ? "Sync Suwayomi library, categories and AniList tracking" : "Sync AniList"}
            >
              <RefreshCw
                className={`h-4 w-4 ${syncing || syncingServer ? "animate-spin" : ""}`}
              />
              {syncing || syncingServer ? "Syncing…" : "Sync"}
              {pendingSyncs > 0 && (
                <span className="inline-flex items-center gap-0.5 ml-0.5 px-1.5 py-0.5 rounded-full bg-window/25 text-[11px] leading-none">
                  <CloudUpload className="h-3 w-3" /> {pendingSyncs}
                </span>
              )}
            </button>
          ) : (
            <button
              onClick={onOpenSetup}
              className="pill-btn inline-flex items-center gap-2 px-4 py-2 bg-accent text-accent-fg !border-accent text-[13px] font-semibold cursor-pointer"
            >
              Connect AniList
            </button>
          )}

          <button
            onClick={() => setShowAddLocal((v) => !v)}
            className="pill-btn inline-flex items-center gap-1.5 px-3.5 py-2 bg-surface text-[13px] font-medium cursor-pointer"
            title="Add a local / untracked manga entry (never synced to AniList)"
          >
            <Plus className="h-4 w-4" /> Local
          </button>
        </div>
      </div>

      {toast && (
        <div className="flex items-center justify-between gap-3 rounded-lg border border-border/80 bg-surface px-4 py-2.5 text-[13px]">
          <span className="flex items-center gap-2">
            <CheckCircle2 className="h-4 w-4 text-accent shrink-0" />
            {toast}
          </span>
          <button
            onClick={() => setToast(null)}
            className="text-muted hover:text-fg cursor-pointer text-base leading-none"
          >
            ×
          </button>
        </div>
      )}

      {/* Cinematic Continue Reading Spotlight Shelf (Blurred Cover Backdrop + Exact Page Resume!) */}
      {(settings?.showContinueShelf ?? true) && continueItems.length > 0 && (
        <section className="space-y-3">
          <div className="text-xs font-semibold uppercase tracking-wider text-muted flex items-center gap-1.5">
            <Play className="h-3.5 w-3.5 text-accent" />
            Continue Reading
          </div>
          <div
            className={
              continueItems.length === 1
                ? "grid grid-cols-1 max-w-2xl"
                : continueItems.length === 2
                  ? "grid grid-cols-1 md:grid-cols-2 gap-4"
                  : "grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4"
            }
          >
            {continueItems.slice(0, 3).map((item) => {
              const title = pickEntryTitle(item, titleLang);
              const pct =
                item.totalPages > 0
                  ? Math.min(
                      100,
                      Math.round(((item.pageIndex + 1) / item.totalPages) * 100)
                    )
                  : 0;
              const isBusy = resumingId === item.entryId;
              return (
                <button
                  key={`${item.entryId}:${item.chapterId}`}
                  onClick={() => handleResumeContinue(item)}
                  disabled={isBusy}
                  className="surface-card card-lift group relative overflow-hidden rounded-2xl p-4 flex items-center gap-4 text-left cursor-pointer disabled:opacity-60"
                >
                  {/* Smooth Blurred Backdrop (Last-Read Manga Panel -> Cover Fallback) */}
                  {(item.lastPageUrl || item.coverUrl) && (
                    <img
                      src={item.lastPageUrl || item.coverUrl || ""}
                      alt=""
                      onError={(ev) => {
                        if (
                          item.coverUrl &&
                          ev.currentTarget.src !== item.coverUrl
                        ) {
                          ev.currentTarget.src = item.coverUrl;
                        } else {
                          ev.currentTarget.style.display = "none";
                        }
                      }}
                      className="absolute inset-0 h-full w-full object-cover object-center scale-115 blur-xl opacity-45 group-hover:opacity-55 transition-opacity duration-300 pointer-events-none"
                    />
                  )}
                  <div className="absolute inset-0 bg-gradient-to-r from-surface/88 via-surface/68 to-surface/35 pointer-events-none" />

                  <div className="relative z-10 h-22 w-15 rounded-xl overflow-hidden shrink-0 shadow-lg ring-1 ring-white/12">
                    <CoverImage
                      src={item.coverUrl}
                      alt={title}
                      eager
                      className="h-full w-full"
                    />
                  </div>

                  <div className="relative z-10 min-w-0 flex-1 space-y-2">
                    <div className="space-y-0.5">
                      <div className="text-[11px] font-semibold text-accent uppercase tracking-wider truncate">
                        {item.sourceName}
                      </div>
                      <div className="text-[15px] font-bold truncate group-hover:text-accent transition-colors">
                        {title}
                      </div>
                      <div className="text-xs text-fg/75 truncate">
                        {item.chapterNumber !== null
                          ? `Ch. ${item.chapterNumber}`
                          : item.chapterTitle}
                        {" · "}
                        {item.completed
                          ? "Finished — Next Ch."
                          : `Page ${item.pageIndex + 1} / ${Math.max(1, item.totalPages)}`}
                      </div>
                    </div>

                    <div className="flex items-center gap-2.5">
                      <div className="h-1.5 flex-1 rounded-full bg-window/85 overflow-hidden">
                        <div
                          className="h-full bg-accent rounded-full transition-all"
                          style={{ width: `${item.completed ? 100 : pct}%` }}
                        />
                      </div>
                      <span className="text-[11px] font-semibold tabular-nums text-fg/75 shrink-0">
                        {item.completed ? "100%" : `${pct}%`}
                      </span>
                    </div>
                  </div>

                  <div className="relative z-10 px-4 py-2.5 rounded-full bg-accent text-accent-fg text-xs font-semibold inline-flex items-center gap-1.5 shadow-md group-hover:brightness-108 transition-all shrink-0">
                    {isBusy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Play className="h-3.5 w-3.5 fill-current" />
                    )}
                    <span className="hidden sm:inline">Resume</span>
                  </div>
                </button>
              );
            })}
          </div>
        </section>
      )}

      {showAddLocal && (
        <div className="flex gap-2.5 rounded-xl border border-border/80 bg-surface p-3.5">
          <input
            type="text"
            value={localTitle}
            onChange={(e) => setLocalTitle(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") handleCreateLocal();
            }}
            placeholder="Title for Local / Untracked manga (never synced to AniList)..."
            className="flex-1 rounded-lg border border-border/80 bg-window px-3.5 py-2 text-sm text-fg focus:outline-none focus:border-accent"
          />
          <button
            onClick={handleCreateLocal}
            className="px-4 py-2 rounded-lg bg-accent text-accent-fg text-[13px] font-semibold cursor-pointer"
          >
            Add
          </button>
        </div>
      )}

      {/* Status Tabs + Sort + Density + Search */}
      {remoteConfigured && (
        <div className="flex items-center flex-wrap gap-3 text-xs">
          <span className="text-muted">Group by</span>
          <div className="pill-group pill-compact" role="group" aria-label="Library grouping">
            {["Suwayomi categories", "AniList status"].map((label, index) => {
              const server = index === 0;
              return (
                <button
                  key={label}
                  aria-pressed={useCategories === server}
                  onClick={() => {
                    setGroupByServer(server);
                    setOnlyNewChapters(false);
                    setQuickFilter("all");
                    setCustomListFilter("all");
                    try { localStorage.setItem("koosuto:library-group", server ? "server" : "anilist"); }
                    catch { /* The switch still works without web storage. */ }
                  }}
                  className={`pill-btn px-3 py-1.5 font-medium cursor-pointer ${
                    useCategories === server
                      ? "bg-accent text-accent-fg !border-accent"
                      : "bg-surface text-muted hover:text-fg"
                  }`}
                >{label}</button>
              );
            })}
          </div>
          {serverLibrary && (
            <span className="ml-auto text-muted">
              {serverLibrary.total} server manga · Last synced {new Date(serverLibrary.syncedAt).toLocaleString()}
              {serverLibrary.pending > 0 && ` · ${serverLibrary.pending} pending`}
            </span>
          )}
        </div>
      )}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border/80 pb-3.5">
        <div className="flex flex-wrap items-center gap-2">
          <div className="pill-group flex-wrap">
            {tabs.map((t) => {
              const active = activeTab === t.id;
              return (
                <button
                  key={t.id}
                  onClick={() => {
                    setActiveTab(t.id);
                    setQuickFilter("all");
                    setOnlyNewChapters(false);
                  }}
                  className={`pill-btn px-3.5 py-2 text-[13px] font-medium cursor-pointer ${
                    active
                      ? "bg-accent text-accent-fg !border-accent"
                      : "bg-surface/70 text-muted hover:text-fg"
                  }`}
                >
                  {t.label}
                  <span className="ml-1.5 opacity-75 tabular-nums">
                    {groups.get(t.id)?.length ?? 0}
                  </span>
                </button>
              );
            })}
          </div>

          {(remoteConfigured || activeTab === "CURRENT") && (totalWithNew > 0 || onlyNewChapters) && (
            <button
              onClick={() => setOnlyNewChapters((v) => !v)}
              className={`inline-flex items-center gap-1.5 px-3 py-2 rounded-full text-[13px] font-semibold border cursor-pointer transition-colors ${
                onlyNewChapters
                  ? "bg-accent/20 text-accent border-accent/60"
                  : "border-accent/40 text-accent hover:bg-accent/10"
              }`}
              title="Show titles with unread chapters"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {remoteConfigured ? "Unread" : "New"} ({totalWithNew})
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          {!useCategories && customLists.length > 0 && (
            <ThemedSelect
              value={customListFilter}
              onChange={setCustomListFilter}
              options={[
                { value: "all", label: "All Lists" },
                ...customLists.map((name) => ({ value: name, label: name })),
              ]}
              align="right"
            />
          )}

          <ThemedSelect
            value={sortBy}
            onChange={(v) => setSortBy(v as SortKey)}
            prefixIcon={<ArrowUpDown className="h-3.5 w-3.5 text-muted" />}
            options={[
              { value: "updated", label: "Updated" },
              { value: "unread", label: "Unread Chapters" },
              { value: "title", label: "Title A–Z" },
              { value: "progress", label: "Progress" },
              { value: "score", label: "Score" },
            ]}
            align="right"
            title="Sort library"
          />

          <div className="pill-group pill-compact">
            <button
              onClick={() =>
                onUpdateSettings({
                  libraryLayout:
                    layout === "comfortable"
                      ? "compact"
                      : layout === "compact"
                        ? "large"
                        : "comfortable",
                })
              }
              className={`pill-btn p-2 cursor-pointer ${
                layout === "comfortable" ||
                layout === "compact" ||
                layout === "large"
                  ? "bg-accent text-accent-fg !border-accent"
                  : "bg-surface text-muted hover:text-fg"
              }`}
              title={`Card Grid — click to cycle density (${layout})`}
            >
              <LayoutGrid className="h-4 w-4" />
            </button>
            <button
              onClick={() => onUpdateSettings({ libraryLayout: "poster" })}
              className={`pill-btn p-2 cursor-pointer ${
                layout === "poster"
                  ? "bg-accent text-accent-fg !border-accent"
                  : "bg-surface text-muted hover:text-fg"
              }`}
              title="Cover Wall"
            >
              <ImageIcon className="h-4 w-4" />
            </button>
            <button
              onClick={() => onUpdateSettings({ libraryLayout: "detailed" })}
              className={`pill-btn p-2 cursor-pointer ${
                layout === "detailed"
                  ? "bg-accent text-accent-fg !border-accent"
                  : "bg-surface text-muted hover:text-fg"
              }`}
              title="Wide Cards"
            >
              <Columns2 className="h-4 w-4" />
            </button>
            <button
              onClick={() => onUpdateSettings({ libraryLayout: "list" })}
              className={`pill-btn p-2 cursor-pointer ${
                layout === "list"
                  ? "bg-accent text-accent-fg !border-accent"
                  : "bg-surface text-muted hover:text-fg"
              }`}
              title="List"
            >
              <List className="h-4 w-4" />
            </button>
          </div>

          <div className="relative">
            <Search className="h-4 w-4 text-muted absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              ref={searchInputRef}
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filter library (/)..."
              className="h-9 w-48 sm:w-64 rounded-full border border-border/80 bg-surface pl-9.5 pr-4 text-[13px] text-fg focus:outline-none focus:border-accent/70 transition-colors"
            />
          </div>
        </div>
      </div>

      {/* Quick-Filter Pills (Linked Pill Group — only visible when relevant) */}
      {(quickCounts.pinned > 0 ||
        quickCounts.unbound > 0 ||
        quickCounts.privateCount > 0 ||
        quickCounts.adult > 0 ||
        quickFilter !== "all") && (
        <div className="flex flex-wrap items-center gap-2 -mt-2 text-xs">
          <span className="text-[11px] text-muted">Filter</span>
          <div className="pill-group pill-compact">
            {(
              [
                ["all", "All", null],
                ["pinned", "Pinned", quickCounts.pinned],
                ["unbound", "Unbound", quickCounts.unbound],
                ["private", "Private", quickCounts.privateCount],
                ["adult", "18+", quickCounts.adult],
              ] as const
            )
              .filter(([id, , count]) => id === "all" || (count ?? 0) > 0 || quickFilter === id)
              .map(([id, label, count]) => (
                <button
                  key={id}
                  onClick={() => setQuickFilter(id)}
                  className={`pill-btn px-3 py-1 font-medium cursor-pointer ${
                    quickFilter === id
                      ? "bg-accent/20 text-accent !border-accent/55"
                      : "bg-surface/80 text-muted hover:text-fg"
                  }`}
                >
                  {label}
                  {count !== null && (
                    <span className="ml-1 opacity-75 tabular-nums">{count}</span>
                  )}
                </button>
              ))}
          </div>

          {unboundInTab.length > 0 && (
            <button
              onClick={() => setShowAutoMatch(true)}
              className="btn-surface inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-surface text-xs font-medium text-accent cursor-pointer ml-auto"
              title="Scan all unbound titles in this tab across installed extensions and bind them in one click"
            >
              <Sparkles className="h-3.5 w-3.5" />
              Auto-Match Unbound ({unboundInTab.length})
            </button>
          )}
        </div>
      )}

      {/* Manga Grid OR High-Speed List View */}
      {filtered.length === 0 ? (
        <div className="rounded-xl border border-border/80 bg-surface p-10 text-center space-y-3">
          <div className="text-sm font-medium">
            {syncingServer && !entries.length ? "Loading your Suwayomi library…" : search.trim()
              ? `No titles matching "${search.trim()}" in this tab`
              : "Nothing here yet"}
          </div>
          {search.trim().length >= 2 && onSearchExtensions ? (
            <button
              onClick={() => onSearchExtensions(search.trim())}
              className="inline-flex items-center gap-2 px-4 py-2 rounded-full bg-accent text-accent-fg text-xs font-semibold cursor-pointer"
            >
              <Globe className="h-3.5 w-3.5" />
              Search Extensions for &ldquo;{search.trim()}&rdquo;
            </button>
          ) : null}
        </div>
      ) : (
        <div ref={libraryGridRef}>
          {layout === "list" ? (
        <div className="rounded-xl border border-border bg-surface divide-y divide-border overflow-hidden">
          {filtered.map((entry) => {
            const displayTitle = pickEntryTitle(entry, titleLang);
            const upd = updatesByEntry[entry.id];
            const hasNew = (upd?.unreadCount ?? 0) > 0;
            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={() => onSelectEntry(entry)}
                onContextMenu={(ev) => openContextMenu(ev, entry)}
                className={`px-3 py-2 flex items-center justify-between gap-3 hover:bg-window/60 cursor-pointer transition-colors ${
                  hasNew ? "border-l-2 border-l-accent bg-accent/5" : ""
                }`}
              >
                <div className="flex items-center gap-3 min-w-0 flex-1">
                  {entry.coverUrl ? (
                    <img
                      src={entry.coverUrl}
                      alt=""
                      loading="lazy"
                      className="h-11 w-8 rounded object-cover border border-border shrink-0"
                    />
                  ) : (
                    <div className="h-11 w-8 rounded bg-window border border-border shrink-0" />
                  )}
                  <div className="min-w-0">
                    <div className="text-xs font-semibold truncate flex items-center gap-1.5">
                      <span className="truncate">{displayTitle}</span>
                      {hasNew && upd && (
                        <button
                          onClick={(ev) => {
                            ev.stopPropagation();
                            openNextUnreadFromUpdate(entry, upd);
                          }}
                          className="px-1.5 py-0.2 rounded bg-accent text-accent-fg text-[10px] font-bold shrink-0 cursor-pointer"
                        >
                          +{upd.unreadCount} NEW
                        </button>
                      )}
                    </div>
                    <div className="text-[11px] text-muted truncate">
                      {entry.binding
                        ? entry.binding.sourceName
                        : "Unbound — click to match"}
                      {entry.countryOfOrigin &&
                      (settings?.showCountryBadges ?? true)
                        ? ` · ${entry.countryOfOrigin}`
                        : ""}
                      {entry.privateMode ? " · Private" : ""}
                    </div>
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0 text-xs">
                  <span className="tabular-nums font-medium">
                    Ch. {entry.progress}
                    {upd?.latestValidatedChapter
                      ? ` / ${upd.latestValidatedChapter}`
                      : entry.totalChapters
                        ? ` / ${entry.totalChapters}`
                        : ""}
                  </span>
                  <button
                    onClick={(ev) => {
                      ev.stopPropagation();
                      handleIncrementProgress(entry);
                    }}
                    className="px-2 py-1 rounded bg-accent text-accent-fg text-[10px] font-semibold cursor-pointer"
                  >
                    +1
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      ) : layout === "poster" ? (
        /* Layout: Cover Wall (Borderless Full-Bleed Poster Art) */
        <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-6 min-[1960px]:grid-cols-7 gap-4">
          {filtered.map((entry) => {
            const displayTitle = pickEntryTitle(entry, titleLang);
            const upd = updatesByEntry[entry.id];
            const hasNew = (upd?.unreadCount ?? 0) > 0;
            const totalCap =
              upd?.latestValidatedChapter ?? entry.totalChapters ?? null;
            const progressPct =
              totalCap && totalCap > 0
                ? Math.min(100, Math.round((entry.progress / totalCap) * 100))
                : 0;

            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={() => onSelectEntry(entry)}
                onContextMenu={(ev) => openContextMenu(ev, entry)}
                className={`library-card-perf card-lift group relative aspect-[2/3] rounded-xl overflow-hidden cursor-pointer ${
                  hasNew ? "surface-card-new" : "surface-card"
                }`}
              >
                <CoverImage
                  src={entry.coverUrl}
                  alt={displayTitle}
                  className="h-full w-full"
                  imgClassName="group-hover:brightness-108"
                />

                {/* Top Left Badges */}
                <div className="absolute top-2 left-2 flex flex-wrap items-center gap-1.5 max-w-[85%]">
                  {entry.pinned && (
                    <span
                      className="inline-flex items-center p-1 rounded-md bg-black/70 text-accent shadow-sm"
                      title="Pinned favorite"
                    >
                      <Pin className="h-3 w-3 fill-current" />
                    </span>
                  )}
                  {hasNew && upd && (
                    <button
                      onClick={(ev) => {
                        ev.stopPropagation();
                        openNextUnreadFromUpdate(entry, upd);
                      }}
                      title={`Read next new chapter (${upd.unreadCount} unread)`}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-bold shadow-md cursor-pointer hover:opacity-90"
                    >
                      <BookOpen className="h-3 w-3" />+{upd.unreadCount} NEW
                    </button>
                  )}
                  {(settings?.showCountryBadges ?? true) &&
                    entry.countryOfOrigin && (
                      <span className="px-1.5 py-0.5 rounded bg-black/70 text-white text-[10px] font-semibold">
                        {entry.countryOfOrigin}
                      </span>
                    )}
                  {entry.isAdult && (
                    <span className="px-1.5 py-0.5 rounded bg-danger/90 text-white text-[10px] font-semibold">
                      18+
                    </span>
                  )}
                </div>

                {/* Hover +1 Quick Action (top-right, unobtrusive) */}
                <button
                  onClick={(ev) => {
                    ev.stopPropagation();
                    handleIncrementProgress(entry);
                  }}
                  className="absolute top-2 right-2 px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-bold shadow-md opacity-0 group-hover:opacity-100 transition-opacity cursor-pointer"
                  title="Mark next chapter read"
                >
                  +1
                </button>

                {/* Seamless Bottom Vignette with Title, Source & Progress */}
                <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/92 via-black/65 to-transparent px-3 pt-12 pb-3 text-white space-y-1.5">
                  <div
                    className="text-[13px] font-semibold leading-snug line-clamp-2 drop-shadow-sm"
                    title={displayTitle}
                  >
                    {displayTitle}
                  </div>
                  <div className="flex items-center justify-between gap-2 text-[11px] text-white/80">
                    <span className="truncate flex items-center gap-1">
                      {entry.privateMode && (
                        <Lock className="h-2.5 w-2.5 text-danger shrink-0" />
                      )}
                      <span className="truncate">
                        {entry.binding ? entry.binding.sourceName : "Unbound"}
                      </span>
                    </span>
                    <span className="font-semibold tabular-nums shrink-0 text-white">
                      Ch. {entry.progress}
                      {totalCap ? `/${totalCap}` : ""}
                    </span>
                  </div>
                  {(settings?.showProgressBars ?? true) && totalCap && (
                    <div className="h-1 w-full rounded-full bg-white/20 overflow-hidden">
                      <div
                        className="h-full bg-accent rounded-full"
                        style={{ width: `${progressPct}%` }}
                      />
                    </div>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      ) : layout === "detailed" ? (
        /* Layout: Wide Editorial Cards (Rich Desktop Metadata View) */
        <div className="grid grid-cols-1 lg:grid-cols-2 2xl:grid-cols-3 gap-4">
          {filtered.map((entry) => {
            const displayTitle = pickEntryTitle(entry, titleLang);
            const subtitle =
              entry.titleRomaji !== displayTitle
                ? entry.titleRomaji
                : entry.titleNative;
            const upd = updatesByEntry[entry.id];
            const hasNew = (upd?.unreadCount ?? 0) > 0;
            const totalCap =
              upd?.latestValidatedChapter ?? entry.totalChapters ?? null;
            const progressPct =
              totalCap && totalCap > 0
                ? Math.min(100, Math.round((entry.progress / totalCap) * 100))
                : 0;

            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={() => onSelectEntry(entry)}
                onContextMenu={(ev) => openContextMenu(ev, entry)}
                className={`library-card-perf card-lift group rounded-xl p-3.5 flex gap-4 cursor-pointer ${
                  hasNew ? "surface-card-new" : "surface-card"
                }`}
              >
                {/* Left Poster Thumbnail */}
                <div className="relative h-36 w-24 rounded-lg overflow-hidden bg-window shrink-0 shadow-sm">
                  <CoverImage
                    src={entry.coverUrl}
                    alt={displayTitle}
                    className="h-full w-full"
                  />
                  {entry.pinned && (
                    <span className="absolute bottom-1.5 right-1.5 p-1 rounded bg-black/75 text-accent">
                      <Pin className="h-2.5 w-2.5 fill-current" />
                    </span>
                  )}
                  {hasNew && upd && (
                    <button
                      onClick={(ev) => {
                        ev.stopPropagation();
                        openNextUnreadFromUpdate(entry, upd);
                      }}
                      className="absolute top-1.5 left-1.5 px-1.5 py-0.5 rounded bg-accent text-accent-fg text-[10px] font-bold shadow cursor-pointer"
                    >
                      +{upd.unreadCount} NEW
                    </button>
                  )}
                </div>

                {/* Right Rich Metadata & Actions */}
                <div className="min-w-0 flex-1 flex flex-col justify-between gap-2.5">
                  <div className="space-y-1">
                    <div className="flex items-start justify-between gap-2">
                      <div
                        className="text-sm font-semibold leading-snug line-clamp-2 group-hover:text-accent transition-colors"
                        title={displayTitle}
                      >
                        {displayTitle}
                      </div>
                      {entry.score !== null && entry.score > 0 && (
                        <span className="inline-flex items-center gap-0.5 text-xs font-semibold text-warning shrink-0 tabular-nums">
                          <Star className="h-3.5 w-3.5" />
                          {entry.score}
                        </span>
                      )}
                    </div>

                    {subtitle && (
                      <div className="text-xs text-muted truncate">
                        {subtitle}
                      </div>
                    )}

                    <div className="flex flex-wrap items-center gap-1.5 pt-0.5 text-[11px]">
                      <span
                        className={`inline-flex items-center gap-1.5 truncate max-w-[180px] ${
                          entry.binding ? "text-fg/80 font-medium" : "text-muted/70"
                        }`}
                      >
                        {entry.binding ? (
                          <span className="h-1.5 w-1.5 rounded-full bg-accent shrink-0" />
                        ) : (
                          <Link2 className="h-3 w-3 shrink-0 opacity-70" />
                        )}
                        <span className="truncate">
                          {entry.binding
                            ? entry.binding.sourceName
                            : "Unbound"}
                        </span>
                      </span>
                      {(settings?.showCountryBadges ?? true) &&
                        entry.countryOfOrigin && (
                          <span className="px-1.5 py-0.2 rounded bg-window text-muted font-medium">
                            {entry.countryOfOrigin}
                          </span>
                        )}
                      {entry.privateMode && (
                        <span className="inline-flex items-center gap-0.5 px-1.5 py-0.2 rounded bg-danger/15 text-danger font-medium">
                          <Lock className="h-2.5 w-2.5" /> Private
                        </span>
                      )}
                      {entry.isAdult && (
                        <span className="px-1.5 py-0.2 rounded bg-danger/20 text-danger font-semibold">
                          18+
                        </span>
                      )}
                    </div>
                  </div>

                  {/* Bottom Progress Bar + Quick Controls */}
                  <div className="space-y-2">
                    <div className="space-y-1.5">
                      <div className="flex items-center justify-between text-xs">
                        <span className="font-semibold tabular-nums">
                          Ch. {entry.progress}
                          {totalCap ? ` / ${totalCap}` : ""}
                        </span>
                        {totalCap ? (
                          <span className="text-[11px] text-muted tabular-nums">
                            {progressPct}%
                          </span>
                        ) : null}
                      </div>
                      {(settings?.showProgressBars ?? true) &&
                        (totalCap || entry.progress > 0) && (
                          <div className="h-1.5 w-full rounded-full bg-window overflow-hidden">
                            <div
                              className="h-full bg-accent rounded-full transition-all"
                              style={{
                                width: `${totalCap ? progressPct : 18}%`,
                              }}
                            />
                          </div>
                        )}
                    </div>

                    <div className="flex items-center justify-between gap-2">
                      {upd?.betterSourceHint ? (
                        <span className="inline-flex items-center gap-1 text-[11px] text-warning truncate">
                          <Sparkles className="h-3 w-3 shrink-0" />
                          <span className="truncate">
                            {upd.betterSourceHint.sourceName}: Ch.{" "}
                            {upd.betterSourceHint.latestChapter}
                          </span>
                        </span>
                      ) : (
                        <span className="text-[11px] text-muted/75">
                          {entry.binding ? "Chapters" : "Click to match"}
                        </span>
                      )}
                      <div className="pill-group pill-compact shrink-0">
                        <button
                          onClick={(ev) => {
                            ev.stopPropagation();
                            handleIncrementProgress(entry);
                          }}
                          className="pill-btn px-2.5 py-1 bg-window text-xs font-semibold cursor-pointer"
                          title="Mark next chapter read"
                        >
                          +1
                        </button>
                        {hasNew && upd && (
                          <button
                            onClick={(ev) => {
                              ev.stopPropagation();
                              openNextUnreadFromUpdate(entry, upd);
                            }}
                            className="pill-btn inline-flex items-center gap-1 px-3 py-1 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer"
                          >
                            <Play className="h-3 w-3 fill-current" /> Read
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      ) : (
        <div className={gridClass}>
          {filtered.map((entry) => {
            const displayTitle = pickEntryTitle(entry, titleLang);
            const upd = updatesByEntry[entry.id];
            const hasNew = (upd?.unreadCount ?? 0) > 0;
            const totalCap =
              upd?.latestValidatedChapter ?? entry.totalChapters ?? null;
            const progressPct =
              totalCap && totalCap > 0
                ? Math.min(100, Math.round((entry.progress / totalCap) * 100))
                : 0;

            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={() => onSelectEntry(entry)}
                onContextMenu={(ev) => openContextMenu(ev, entry)}
                className={`library-card-perf card-lift group rounded-xl overflow-hidden flex flex-col cursor-pointer ${
                  hasNew ? "surface-card-new" : "surface-card"
                }`}
              >
                <div className="relative aspect-[2/3] bg-window overflow-hidden">
                  <CoverImage
                    src={entry.coverUrl}
                    alt={displayTitle}
                    className="h-full w-full"
                    imgClassName="group-hover:brightness-105"
                  />

                  {/* Top Left Badges */}
                  <div className="absolute top-2 left-2 flex flex-wrap items-center gap-1.5 max-w-[85%]">
                    {entry.pinned && (
                      <span
                        className="inline-flex items-center p-1 rounded-md bg-black/70 text-accent shadow-sm"
                        title="Pinned favorite"
                      >
                        <Pin className="h-3 w-3 fill-current" />
                      </span>
                    )}
                    {hasNew && upd && (
                      <button
                        onClick={(ev) => {
                          ev.stopPropagation();
                          openNextUnreadFromUpdate(entry, upd);
                        }}
                        title={`Read next new chapter (${upd.unreadCount} unread)`}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-bold shadow-md cursor-pointer hover:opacity-90"
                      >
                        <BookOpen className="h-3 w-3" />+{upd.unreadCount} NEW
                      </button>
                    )}
                    {(settings?.showCountryBadges ?? true) &&
                      entry.countryOfOrigin && (
                        <span className="px-1.5 py-0.5 rounded bg-black/70 text-white text-[10px] font-semibold">
                          {entry.countryOfOrigin}
                        </span>
                      )}
                    {entry.isAdult && (
                      <span className="px-1.5 py-0.5 rounded bg-danger/90 text-white text-[10px] font-semibold">
                        18+
                      </span>
                    )}
                  </div>

                  {/* Bottom Progress Overlay */}
                  <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/85 via-black/55 to-transparent px-3 pt-8 pb-2.5 flex items-end justify-between text-white">
                    <span className="text-[13px] font-semibold tabular-nums">
                      Ch. {entry.progress}
                      {totalCap ? ` / ${totalCap}` : ""}
                    </span>
                    <button
                      onClick={(ev) => {
                        ev.stopPropagation();
                        handleIncrementProgress(entry);
                      }}
                      className="px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer hover:opacity-90"
                      title="Mark next chapter read"
                    >
                      +1
                    </button>
                  </div>
                </div>

                {/* Optional Slim Progress Bar */}
                {(settings?.showProgressBars ?? true) && totalCap && (
                  <div className="h-1 w-full bg-window">
                    <div
                      className="h-full bg-accent transition-all"
                      style={{ width: `${progressPct}%` }}
                    />
                  </div>
                )}

                <div
                  className={`flex-1 flex flex-col justify-between ${
                    layout === "large" ? "p-4 gap-2.5" : "p-3 gap-2"
                  }`}
                >
                  <div className="space-y-1">
                    <div className="flex items-start justify-between gap-2">
                      <div
                        className={`font-semibold line-clamp-2 leading-snug ${
                          layout === "compact"
                            ? "text-xs"
                            : layout === "large"
                              ? "text-[15px] font-bold"
                              : "text-[13px]"
                        }`}
                        title={displayTitle}
                      >
                        {displayTitle}
                      </div>
                      {layout === "large" &&
                        entry.score !== null &&
                        entry.score > 0 && (
                          <span className="inline-flex items-center gap-0.5 text-xs font-semibold text-warning shrink-0 tabular-nums">
                            <Star className="h-3.5 w-3.5" />
                            {entry.score}
                          </span>
                        )}
                    </div>
                    {layout === "large" &&
                      (entry.titleRomaji !== displayTitle ||
                        entry.titleNative) && (
                        <div className="text-xs text-muted truncate">
                          {entry.titleRomaji !== displayTitle
                            ? entry.titleRomaji
                            : entry.titleNative}
                        </div>
                      )}
                  </div>
                  <div className="space-y-1">
                    <div className="flex items-center justify-between gap-2 text-xs text-muted">
                      <div className="flex items-center gap-1.5 min-w-0">
                        {entry.privateMode ? (
                          <Lock
                            className="h-3.5 w-3.5 shrink-0 text-danger"
                            aria-label="Private mode"
                          />
                        ) : (
                          <Link2 className="h-3.5 w-3.5 shrink-0" />
                        )}
                        <span className="truncate">
                          {entry.binding
                            ? entry.binding.sourceName
                            : "Click to match source"}
                        </span>
                      </div>
                      {layout === "large" && totalCap ? (
                        <span className="text-[11px] font-medium tabular-nums shrink-0">
                          {progressPct}%
                        </span>
                      ) : null}
                    </div>
                    {upd?.betterSourceHint && (
                      <div className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded bg-warning/15 text-warning truncate max-w-full">
                        <Sparkles className="h-3 w-3 shrink-0" />
                        <span className="truncate">
                          {upd.betterSourceHint.sourceName}: Ch.{" "}
                          {upd.betterSourceHint.latestChapter}
                        </span>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
        </div>
      )}

      {/* Native-feeling Right-Click Context Menu */}
      {contextMenu &&
        (() => {
          const entry = contextMenu.entry;
          const upd = updatesByEntry[entry.id];
          const title = pickEntryTitle(entry, titleLang);
          return (
            <div
              style={{ left: contextMenu.x, top: contextMenu.y }}
              onClick={(ev) => ev.stopPropagation()}
              className="animate-fade-soft fixed z-50 w-62 rounded-xl border border-border bg-surface/98 text-fg shadow-2xl backdrop-blur-md p-1.5 text-xs space-y-1"
            >
              <div className="px-2.5 py-1.5 border-b border-border/70">
                <div className="font-semibold truncate">{title}</div>
                <div className="text-[11px] text-muted truncate">
                  Ch. {entry.progress}
                  {entry.totalChapters ? ` / ${entry.totalChapters}` : ""} ·{" "}
                  {entry.binding ? entry.binding.sourceName : "Unbound"}
                </div>
              </div>

              <button
                onClick={() => {
                  setContextMenu(null);
                  onSelectEntry(entry, "chapters");
                }}
                className="w-full px-2.5 py-2 rounded-lg hover:bg-window flex items-center gap-2 text-left cursor-pointer"
              >
                <BookOpen className="h-3.5 w-3.5 text-accent" />
                Open Details &amp; Chapters
              </button>

              {upd && upd.unreadCount > 0 && (
                <button
                  onClick={() => {
                    setContextMenu(null);
                    openNextUnreadFromUpdate(entry, upd);
                  }}
                  className="w-full px-2.5 py-2 rounded-lg hover:bg-window flex items-center gap-2 text-left text-accent font-medium cursor-pointer"
                >
                  <Play className="h-3.5 w-3.5" />
                  Read Next New Chapter (+{upd.unreadCount})
                </button>
              )}

              <button
                onClick={() => {
                  setContextMenu(null);
                  handleIncrementProgress(entry);
                }}
                className="w-full px-2.5 py-2 rounded-lg hover:bg-window flex items-center gap-2 text-left cursor-pointer"
              >
                <Plus className="h-3.5 w-3.5 text-accent" />
                Mark Ch. {entry.progress + 1} Read (+1)
              </button>

              <button
                onClick={() => {
                  setContextMenu(null);
                  handleContextTogglePin(entry);
                }}
                className="w-full px-2.5 py-2 rounded-lg hover:bg-window flex items-center gap-2 text-left cursor-pointer"
              >
                {entry.pinned ? (
                  <>
                    <PinOff className="h-3.5 w-3.5 text-muted" />
                    Unpin from Top
                  </>
                ) : (
                  <>
                    <Pin className="h-3.5 w-3.5 text-accent" />
                    Pin Favorite to Top
                  </>
                )}
              </button>

              <button
                onClick={() => {
                  setContextMenu(null);
                  onSelectEntry(entry, "matcher");
                }}
                className="w-full px-2.5 py-2 rounded-lg hover:bg-window flex items-center gap-2 text-left cursor-pointer"
              >
                <ArrowLeftRight className="h-3.5 w-3.5 text-muted" />
                {entry.binding ? "Switch / Migrate Source" : "Match Source"}
              </button>

              {(!entry.localOnly || entry.suwayomi) && (
                  <button
                    onClick={() => {
                      setContextMenu(null);
                      handleContextTogglePrivate(entry);
                    }}
                    className="w-full px-2.5 py-2 rounded-lg hover:bg-window flex items-center gap-2 text-left cursor-pointer"
                  >
                    {entry.privateMode ? (
                      <>
                        <Unlock className="h-3.5 w-3.5 text-success" />
                        Resume Progress Sync
                      </>
                    ) : (
                      <>
                        <Lock className="h-3.5 w-3.5 text-danger" />
                        Set Private (Do Not Sync)
                      </>
                    )}
                  </button>
              )}
              {!entry.localOnly && (
                  <div className="border-t border-border/70 pt-1.5 px-2 pb-1 space-y-1.5">
                    <div className="text-[10px] uppercase tracking-wider text-muted font-semibold">
                      Move Status
                    </div>
                    <div className="flex flex-wrap gap-1">
                      {(
                        [
                          ["CURRENT", "Reading"],
                          ["PLANNING", "Planning"],
                          ["PAUSED", "Paused"],
                          ["COMPLETED", "Done"],
                          ["DROPPED", "Dropped"],
                        ] as const
                      ).map(([code, label]) => (
                        <button
                          key={code}
                          onClick={() => {
                            setContextMenu(null);
                            handleQuickMoveStatus(entry, code);
                          }}
                          className={`px-2 py-1 rounded-md text-[11px] font-medium cursor-pointer transition-colors ${
                            entry.status === code
                              ? "bg-accent text-accent-fg"
                              : "bg-window text-muted hover:text-fg"
                          }`}
                        >
                          {label}
                        </button>
                      ))}
                    </div>
                  </div>
              )}
            </div>
          );
        })()}
      <AutoMatchModal
        open={showAutoMatch}
        unboundEntries={unboundInTab}
        titleLanguage={titleLang}
        onClose={() => setShowAutoMatch(false)}
        onCompleted={async () => {
          await onRefresh();
          setToast("Finished batch source binding.");
        }}
      />
    </div>
  );
}
