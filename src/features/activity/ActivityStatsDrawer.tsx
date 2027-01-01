import { useEffect, useMemo, useState, useCallback } from "react";
import {
  X,
  History,
  Bookmark,
  BarChart3,
  RefreshCw,
  Play,
  Trash2,
  Loader2,
  BookOpen,
  Star,
  Globe,
  HardDrive,
  Cloud,
  Flame,
  Clock,
  Calendar,
} from "lucide-react";
import {
  api,
  type ContinueReadingItem,
  type LibraryEntry,
  type PageBookmark,
  type StatsDashboardPayload,
  type TrackerAccount,
} from "@/api/commands";
import type { ReaderSession } from "@/features/reader/MangaReaderView";
import { pickEntryTitle } from "@/presets";

type DrawerTab = "stats" | "history" | "bookmarks";

interface ActivityStatsDrawerProps {
  open: boolean;
  initialTab?: DrawerTab;
  account: TrackerAccount | null;
  library: LibraryEntry[];
  titleLanguage?: string;
  onClose: () => void;
  onOpenReader: (session: ReaderSession) => void;
  onHistoryChanged?: () => void;
}

function dateBucketLabel(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "Earlier";
  const now = new Date();
  const startOfToday = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate()
  ).getTime();
  const startOfItem = new Date(
    d.getFullYear(),
    d.getMonth(),
    d.getDate()
  ).getTime();
  const diffDays = Math.round((startOfToday - startOfItem) / 86_400_000);
  if (diffDays <= 0) return "Today";
  if (diffDays === 1) return "Yesterday";
  if (diffDays < 7) return "This Week";
  return "Earlier";
}

function formatShortTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function prettyStatus(status: string): string {
  switch (status) {
    case "CURRENT":
      return "Reading";
    case "PLANNING":
      return "Planning";
    case "COMPLETED":
      return "Completed";
    case "PAUSED":
      return "Paused";
    case "DROPPED":
      return "Dropped";
    case "REPEATING":
      return "Re-reading";
    default:
      return status;
  }
}

function formatDuration(totalSeconds: number): string {
  if (!totalSeconds || totalSeconds < 60) return `${Math.max(0, totalSeconds)}s`;
  const mins = Math.floor(totalSeconds / 60);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem > 0 ? `${hrs}h ${rem}m` : `${hrs}h`;
}

export function ActivityStatsDrawer({
  open,
  initialTab = "stats",
  account,
  library,
  titleLanguage = "english",
  onClose,
  onOpenReader,
  onHistoryChanged,
}: ActivityStatsDrawerProps) {
  const [activeTab, setActiveTab] = useState<DrawerTab>(initialTab);
  const [stats, setStats] = useState<StatsDashboardPayload | null>(null);
  const [history, setHistory] = useState<ContinueReadingItem[]>([]);
  const [bookmarks, setBookmarks] = useState<PageBookmark[]>([]);
  const [loading, setLoading] = useState(false);
  const [refreshingStats, setRefreshingStats] = useState(false);
  const [openingId, setOpeningId] = useState<string | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadAll = useCallback(async (forceStatsRefresh = false) => {
    setError(null);
    if (forceStatsRefresh) setRefreshingStats(true);
    else setLoading(true);
    try {
      const [st, hist, bms] = await Promise.all([
        api.getAnilistMangaStats(forceStatsRefresh),
        api.getReadingHistory(100),
        api.listPageBookmarks(null),
      ]);
      setStats(st);
      setHistory(hist);
      setBookmarks(bms);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
      setRefreshingStats(false);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    setActiveTab(initialTab);
    setConfirmClear(false);
    loadAll(false);
  }, [open, initialTab, loadAll]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const groupedHistory = useMemo(() => {
    const order = ["Today", "Yesterday", "This Week", "Earlier"];
    const map = new Map<string, ContinueReadingItem[]>();
    for (const item of history) {
      const key = dateBucketLabel(item.readAt);
      const list = map.get(key) ?? [];
      list.push(item);
      map.set(key, list);
    }
    return order
      .filter((k) => (map.get(k)?.length ?? 0) > 0)
      .map((label) => ({ label, items: map.get(label)! }));
  }, [history]);

  const handleOpenHistoryItem = async (item: ContinueReadingItem) => {
    const entry = library.find((e) => e.id === item.entryId) ?? null;
    if (!item.mangaId) {
      setError("This title is no longer bound to a source.");
      return;
    }
    const key = `h:${item.entryId}:${item.chapterId}`;
    setOpeningId(key);
    setError(null);
    try {
      const chapters = await api.fetchMangaChapters(
        item.mangaId,
        item.providerType,
        entry?.totalChapters ?? null,
        entry?.scanlatorPreference ?? null
      );
      let idx = chapters.findIndex((c) => c.id === item.chapterId);
      if (idx < 0 && item.chapterNumber !== null) {
        idx = chapters.findIndex(
          (c) =>
            c.chapterNumber !== null &&
            Math.abs(c.chapterNumber - item.chapterNumber!) < 0.05
        );
      }
      if (idx < 0) idx = 0;

      onClose();
      onOpenReader({
        entry,
        title: pickEntryTitle(item, titleLanguage),
        providerType: item.providerType === "local" ? "local" : "suwayomi",
        sourceId: item.sourceId,
        sourceName: item.sourceName,
        chapters,
        chapterIndex: idx,
        initialPage: item.completed ? 0 : item.pageIndex,
      });
    } catch (e) {
      setError(`Could not open chapter: ${e}`);
    } finally {
      setOpeningId(null);
    }
  };

  const handleOpenBookmark = async (bm: PageBookmark) => {
    const entry = bm.entryId
      ? library.find((e) => e.id === bm.entryId) ?? null
      : null;
    const key = `b:${bm.id}`;
    setOpeningId(key);
    setError(null);
    try {
      const chapters = await api.fetchMangaChapters(
        bm.mangaId,
        bm.providerType,
        entry?.totalChapters ?? null,
        entry?.scanlatorPreference ?? null
      );
      let idx = chapters.findIndex((c) => c.id === bm.chapterId);
      if (idx < 0 && bm.chapterNumber !== null) {
        idx = chapters.findIndex(
          (c) =>
            c.chapterNumber !== null &&
            Math.abs(c.chapterNumber - bm.chapterNumber!) < 0.05
        );
      }
      if (idx < 0) idx = 0;

      onClose();
      onOpenReader({
        entry,
        title: bm.mangaTitle,
        providerType: bm.providerType === "local" ? "local" : "suwayomi",
        sourceId: bm.sourceId,
        sourceName: bm.sourceName,
        chapters,
        chapterIndex: idx,
        initialPage: bm.pageIndex,
      });
    } catch (e) {
      setError(`Could not open bookmark: ${e}`);
    } finally {
      setOpeningId(null);
    }
  };

  if (!open) return null;

  const maxGenreCount = Math.max(
    1,
    ...(stats?.anilist?.genres.map((g) => g.count) ?? [1])
  );

  return (
    <div
      onClick={onClose}
      className="animate-modal-backdrop fixed inset-0 z-50 bg-black/60 backdrop-blur-xs flex justify-end"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="animate-drawer-in w-full max-w-xl h-full bg-window border-l border-border/80 shadow-2xl flex flex-col overflow-hidden"
      >
        {/* Drawer Header */}
        <div className="px-5 py-4 border-b border-border/80 bg-header flex items-center justify-between gap-3 shrink-0">
          <h2
            className="text-base font-bold tracking-tight"
            title="Cloud-synced AniList stats plus portable local reading history and page bookmarks"
          >
            Stats &amp; History
          </h2>
          <button
            onClick={onClose}
            className="btn-surface p-2 rounded-full bg-window/70 text-muted hover:text-fg cursor-pointer"
            title="Close (Esc)"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Drawer Tab Switcher */}
        <div className="px-5 pt-3.5 pb-3 border-b border-border/80 flex flex-wrap items-center justify-between gap-2 shrink-0">
          <div className="pill-group flex-wrap">
            {(
              [
                ["stats", "AniList Stats", BarChart3],
                ["history", `History (${history.length})`, History],
                ["bookmarks", `Bookmarks (${bookmarks.length})`, Bookmark],
              ] as const
            ).map(([id, label, Icon]) => (
              <button
                key={id}
                onClick={() => setActiveTab(id)}
                className={`pill-btn inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium cursor-pointer ${
                  activeTab === id
                    ? "bg-accent text-accent-fg !border-accent"
                    : "bg-surface text-muted hover:text-fg"
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
                {label}
              </button>
            ))}
          </div>

          {activeTab === "stats" &&
            account &&
            (account.source !== "suwayomi" || account.viewerId > 0) && (
            <button
              onClick={() => loadAll(true)}
              disabled={refreshingStats}
              className="btn-surface inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-surface text-xs font-medium cursor-pointer disabled:opacity-50"
              title="Refresh cloud stats from AniList"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${refreshingStats ? "animate-spin" : ""}`}
              />
              Sync
            </button>
          )}
        </div>

        {error && (
          <div className="px-5 py-2.5 bg-danger/15 border-b border-danger/30 text-xs text-danger shrink-0">
            {error}
          </div>
        )}

        {/* Drawer Body */}
        <div className="flex-1 overflow-y-auto p-5 space-y-5">
          {loading ? (
            <div className="py-16 flex items-center justify-center gap-2 text-xs text-muted">
              <Loader2 className="h-4 w-4 animate-spin text-accent" />
              Loading activity &amp; stats...
            </div>
          ) : activeTab === "stats" ? (
            <div className="space-y-5">
              {/* Cloud-Synced AniList Manga Stats */}
              {stats?.anilist ? (
                <section className="space-y-4">
                  <div className="flex items-center justify-between text-xs">
                    <span className="inline-flex items-center gap-1.5 font-semibold text-fg">
                      <Cloud className="h-4 w-4 text-accent" />
                      AniList Cloud Stats · {stats.anilist.username}
                    </span>
                    <span className="text-[11px] text-muted">
                      Synced across all devices
                    </span>
                  </div>

                  {/* Primary KPI Grid */}
                  <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[11px] text-muted">Total Manga</div>
                      <div className="text-xl font-bold tabular-nums mt-0.5">
                        {stats.anilist.count.toLocaleString()}
                      </div>
                    </div>
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[11px] text-muted">Chapters Read</div>
                      <div className="text-xl font-bold tabular-nums mt-0.5 text-accent">
                        {stats.anilist.chaptersRead.toLocaleString()}
                      </div>
                    </div>
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[11px] text-muted">Volumes</div>
                      <div className="text-xl font-bold tabular-nums mt-0.5">
                        {stats.anilist.volumesRead.toLocaleString()}
                      </div>
                    </div>
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[11px] text-muted flex items-center gap-1">
                        <Star className="h-3 w-3 text-warning" /> Mean Score
                      </div>
                      <div className="text-xl font-bold tabular-nums mt-0.5">
                        {stats.anilist.meanScore > 0
                          ? stats.anilist.meanScore.toFixed(1)
                          : "—"}
                      </div>
                    </div>
                  </div>

                  {/* Top Genres Bar Breakdown */}
                  {stats.anilist.genres.length > 0 && (
                    <div className="surface-card rounded-xl p-4 space-y-3">
                      <div className="text-xs font-semibold">Top Genres</div>
                      <div className="space-y-2.5">
                        {stats.anilist.genres.slice(0, 8).map((g) => {
                          const widthPct = Math.max(
                            8,
                            Math.round((g.count / maxGenreCount) * 100)
                          );
                          return (
                            <div key={g.genre} className="space-y-1 text-xs">
                              <div className="flex items-center justify-between gap-2">
                                <span className="font-medium">{g.genre}</span>
                                <span className="text-[11px] text-muted tabular-nums">
                                  {g.count} titles ·{" "}
                                  {g.chaptersRead.toLocaleString()} ch
                                  {g.meanScore > 0
                                    ? ` · ★ ${g.meanScore.toFixed(0)}`
                                    : ""}
                                </span>
                              </div>
                              <div className="h-1.5 w-full rounded-full bg-window overflow-hidden">
                                <div
                                  className="h-full bg-accent rounded-full"
                                  style={{ width: `${widthPct}%` }}
                                />
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {/* Status & Country Breakdown */}
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    {stats.anilist.statuses.length > 0 && (
                      <div className="surface-card rounded-xl p-3.5 space-y-2">
                        <div className="text-xs font-semibold">By Status</div>
                        <div className="space-y-1.5 text-xs">
                          {stats.anilist.statuses.map((s) => (
                            <div
                              key={s.status}
                              className="flex items-center justify-between"
                            >
                              <span className="text-muted">
                                {prettyStatus(s.status)}
                              </span>
                              <span className="font-semibold tabular-nums">
                                {s.count}
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}

                    {stats.anilist.countries.length > 0 && (
                      <div className="surface-card rounded-xl p-3.5 space-y-2">
                        <div className="text-xs font-semibold flex items-center gap-1.5">
                          <Globe className="h-3.5 w-3.5 text-accent" />
                          By Origin
                        </div>
                        <div className="space-y-1.5 text-xs">
                          {stats.anilist.countries.map((c) => (
                            <div
                              key={c.country}
                              className="flex items-center justify-between"
                            >
                              <span className="text-muted">{c.country}</span>
                              <span className="font-semibold tabular-nums">
                                {c.count} titles · {c.chaptersRead} ch
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}
                  </div>
                </section>
              ) : (
                <div className="surface-card rounded-xl p-5 text-center space-y-2 text-xs text-muted">
                  <Cloud className="h-6 w-6 text-accent mx-auto" />
                  <div className="text-sm font-semibold text-fg">
                    AniList Cloud Stats Unavailable
                  </div>
                  <p>
                    Sign in to AniList to pull your cross-device manga
                    statistics (chapters read, mean score, top genres, and
                    country breakdown).
                  </p>
                </div>
              )}

              {/* Portable Local Activity, Streaks & 14-Day Sparkline */}
              {stats?.local && (
                <section className="surface-card rounded-xl p-4 space-y-3.5">
                  <div className="flex items-center justify-between text-xs">
                    <span className="inline-flex items-center gap-1.5 font-semibold">
                      <HardDrive className="h-4 w-4 text-accent" />
                      Portable Local Activity
                    </span>
                    <span className="text-[11px] text-muted">
                      ./data/app.db
                    </span>
                  </div>
                  <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-xs">
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted flex items-center gap-1">
                        <Flame className="h-3 w-3 text-warning" /> Streak
                      </div>
                      <div className="text-base font-bold tabular-nums mt-0.5">
                        {stats.local.currentStreakDays}d
                        <span className="text-[10px] font-normal text-muted ml-1">
                          (best {stats.local.longestStreakDays}d)
                        </span>
                      </div>
                    </div>
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted">Last 7 Days</div>
                      <div className="text-base font-bold tabular-nums mt-0.5">
                        {stats.local.chaptersLast7Days} ch
                      </div>
                    </div>
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted">Logged Ch.</div>
                      <div className="text-base font-bold tabular-nums mt-0.5">
                        {stats.local.chaptersCompleted} /{" "}
                        {stats.local.chaptersLogged}
                      </div>
                    </div>
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted">Bookmarks</div>
                      <div className="text-base font-bold tabular-nums mt-0.5">
                        {stats.local.bookmarksCount}
                      </div>
                    </div>
                  </div>

                  {/* Active Reading Time & Pace Strip */}
                  <div className="grid grid-cols-3 gap-2.5 text-xs">
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted flex items-center gap-1">
                        <Clock className="h-3 w-3 text-accent" /> Total Time
                      </div>
                      <div className="text-sm font-bold tabular-nums mt-0.5">
                        {formatDuration(stats.local.totalReadingSeconds ?? 0)}
                      </div>
                    </div>
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted">Time (7d)</div>
                      <div className="text-sm font-bold tabular-nums mt-0.5">
                        {formatDuration(
                          stats.local.readingSecondsLast7Days ?? 0
                        )}
                      </div>
                    </div>
                    <div className="rounded-lg bg-window p-2.5">
                      <div className="text-[11px] text-muted">Avg Pace</div>
                      <div className="text-sm font-bold tabular-nums mt-0.5">
                        {(stats.local.avgPagesPerMinute ?? 0) > 0
                          ? `${stats.local.avgPagesPerMinute.toFixed(1)} pg/m`
                          : "—"}
                      </div>
                    </div>
                  </div>

                  {/* 365-Day Reading Activity Heatmap */}
                  {stats.local.heatmap365 &&
                    stats.local.heatmap365.length > 0 &&
                    (() => {
                      const days = stats.local.heatmap365;
                      const activeCount = days.filter(
                        (d) => d.chapters > 0 || d.activeMinutes > 0
                      ).length;
                      const weeks: typeof days[] = [];
                      for (let i = 0; i < days.length; i += 7) {
                        weeks.push(days.slice(i, i + 7));
                      }
                      const levelClass = (ch: number, mins: number) => {
                        const score = ch * 2 + Math.floor(mins / 10);
                        if (score <= 0) return "bg-surface";
                        if (score <= 2) return "bg-accent/30";
                        if (score <= 5) return "bg-accent/55";
                        if (score <= 10) return "bg-accent/80";
                        return "bg-accent";
                      };
                      return (
                        <div className="space-y-1.5 pt-1">
                          <div className="flex items-center justify-between text-[11px] text-muted">
                            <span className="inline-flex items-center gap-1">
                              <Calendar className="h-3 w-3 text-accent" />
                              365-Day Reading Heatmap
                            </span>
                            <span className="tabular-nums">
                              {activeCount} active day
                              {activeCount === 1 ? "" : "s"}
                            </span>
                          </div>
                          <div className="rounded-lg bg-window/85 p-2.5 overflow-x-auto">
                            <div className="inline-flex gap-[3px]">
                              {weeks.map((wk, wi) => (
                                <div
                                  key={wi}
                                  className="flex flex-col gap-[3px]"
                                >
                                  {wk.map((d) => (
                                    <div
                                      key={d.date}
                                      title={`${d.date}: ${d.chapters} ch · ${d.activeMinutes}m`}
                                      className={`h-[9px] w-[9px] rounded-[2px] ${levelClass(d.chapters, d.activeMinutes)}`}
                                    />
                                  ))}
                                </div>
                              ))}
                            </div>
                          </div>
                        </div>
                      );
                    })()}

                  {/* 14-Day Activity Sparkline */}
                  {stats.local.dailyActivity &&
                    stats.local.dailyActivity.length > 0 &&
                    (() => {
                      const maxDay = Math.max(
                        1,
                        ...stats.local.dailyActivity.map((d) => d.chapters)
                      );
                      return (
                        <div className="space-y-1.5 pt-1">
                          <div className="flex items-center justify-between text-[11px] text-muted">
                            <span>Last 14 Days</span>
                            <span>
                              {stats.local.dailyActivity.reduce(
                                (sum, d) => sum + d.chapters,
                                0
                              )}{" "}
                              chapters
                            </span>
                          </div>
                          <div className="h-14 flex items-end gap-1.5 rounded-lg bg-window/85 px-2.5 pt-2.5 pb-2">
                            {stats.local.dailyActivity.map((pt) => {
                              const pct =
                                pt.chapters > 0
                                  ? Math.max(
                                      18,
                                      Math.round((pt.chapters / maxDay) * 100)
                                    )
                                  : 6;
                              return (
                                <div
                                  key={pt.date}
                                  title={`${pt.date} (${pt.label}): ${pt.chapters} chapter(s)`}
                                  className="flex-1 h-full flex items-end"
                                >
                                  <div
                                    className={`w-full rounded-sm transition-all ${
                                      pt.chapters > 0
                                        ? "bg-accent"
                                        : "bg-surface"
                                    }`}
                                    style={{ height: `${pct}%` }}
                                  />
                                </div>
                              );
                            })}
                          </div>
                        </div>
                      );
                    })()}
                </section>
              )}
            </div>
          ) : activeTab === "history" ? (
            <div className="space-y-4">
              {history.length > 0 && (
                <div className="flex items-center justify-between text-xs">
                  <span className="text-muted">
                    Click any entry to jump back to your exact page.
                  </span>
                  {confirmClear ? (
                    <div className="inline-flex items-center gap-1.5">
                      <button
                        onClick={async () => {
                          await api.clearReadingHistory();
                          setHistory([]);
                          setConfirmClear(false);
                          onHistoryChanged?.();
                        }}
                        className="px-2.5 py-1 rounded-md bg-danger text-white text-[11px] font-semibold cursor-pointer"
                      >
                        Confirm Clear
                      </button>
                      <button
                        onClick={() => setConfirmClear(false)}
                        className="px-2 py-1 rounded-md bg-surface text-muted text-[11px] cursor-pointer"
                      >
                        Cancel
                      </button>
                    </div>
                  ) : (
                    <button
                      onClick={() => setConfirmClear(true)}
                      className="inline-flex items-center gap-1 text-muted hover:text-danger cursor-pointer"
                    >
                      <Trash2 className="h-3.5 w-3.5" /> Clear
                    </button>
                  )}
                </div>
              )}

              {groupedHistory.length === 0 ? (
                <div className="surface-card rounded-xl p-8 text-center space-y-2 text-xs text-muted">
                  <History className="h-6 w-6 mx-auto text-muted" />
                  <div className="text-sm font-semibold text-fg">
                    No reading history yet
                  </div>
                  <p>
                    Chapters you open (outside Incognito mode) will appear here
                    with exact page resume.
                  </p>
                </div>
              ) : (
                groupedHistory.map((group) => (
                  <div key={group.label} className="space-y-2">
                    <div className="text-[11px] font-semibold uppercase tracking-wider text-muted">
                      {group.label}
                    </div>
                    <div className="space-y-2">
                      {group.items.map((item) => {
                        const key = `h:${item.entryId}:${item.chapterId}`;
                        const busy = openingId === key;
                        return (
                          <button
                            key={key}
                            onClick={() => handleOpenHistoryItem(item)}
                            disabled={busy}
                            className="surface-card w-full rounded-xl p-3 flex items-center gap-3 text-left cursor-pointer disabled:opacity-60"
                          >
                            {item.coverUrl ? (
                              <img
                                src={item.coverUrl}
                                alt=""
                                className="h-14 w-10 rounded-md object-cover shrink-0"
                              />
                            ) : (
                              <div className="h-14 w-10 rounded-md bg-window shrink-0" />
                            )}
                            <div className="min-w-0 flex-1 space-y-0.5">
                              <div className="text-[13px] font-semibold truncate">
                                {pickEntryTitle(item, titleLanguage)}
                              </div>
                              <div className="text-xs text-muted truncate">
                                {item.chapterNumber !== null
                                  ? `Ch. ${item.chapterNumber}`
                                  : item.chapterTitle}
                                {" · "}
                                {item.completed
                                  ? "Finished"
                                  : `Page ${item.pageIndex + 1} / ${Math.max(1, item.totalPages)}`}
                              </div>
                              <div className="text-[11px] text-muted/80">
                                {item.sourceName} ·{" "}
                                {formatShortTime(item.readAt)}
                              </div>
                            </div>
                            <div className="p-2 rounded-lg bg-accent/15 text-accent shrink-0">
                              {busy ? (
                                <Loader2 className="h-4 w-4 animate-spin" />
                              ) : (
                                <Play className="h-4 w-4" />
                              )}
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                ))
              )}
            </div>
          ) : (
            /* Bookmarks Tab */
            <div className="space-y-3">
              {bookmarks.length === 0 ? (
                <div className="surface-card rounded-xl p-8 text-center space-y-2 text-xs text-muted">
                  <Bookmark className="h-6 w-6 mx-auto text-accent" />
                  <div className="text-sm font-semibold text-fg">
                    No page bookmarks yet
                  </div>
                  <p>
                    Press <code>B</code> (or click the Bookmark button in the
                    reader top bar) while reading any chapter to save your
                    favorite panels or pages with an optional note.
                  </p>
                </div>
              ) : (
                bookmarks.map((bm) => {
                  const key = `b:${bm.id}`;
                  const busy = openingId === key;
                  return (
                    <div
                      key={bm.id}
                      className="surface-card rounded-xl p-3.5 flex items-start gap-3"
                    >
                      {bm.coverUrl ? (
                        <img
                          src={bm.coverUrl}
                          alt=""
                          className="h-16 w-11 rounded-md object-cover shrink-0"
                        />
                      ) : (
                        <div className="h-16 w-11 rounded-md bg-window shrink-0 flex items-center justify-center">
                          <BookOpen className="h-4 w-4 text-muted" />
                        </div>
                      )}
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="text-[13px] font-semibold truncate">
                          {bm.mangaTitle}
                        </div>
                        <div className="text-xs text-accent font-medium">
                          {bm.chapterNumber !== null
                            ? `Ch. ${bm.chapterNumber}`
                            : bm.chapterTitle}
                          {" · "}Page {bm.pageIndex + 1}
                          {bm.totalPages > 0 ? ` / ${bm.totalPages}` : ""}
                        </div>
                        {bm.note && (
                          <div className="text-xs text-fg/90 bg-window rounded-md px-2.5 py-1.5 border border-border/60">
                            {bm.note}
                          </div>
                        )}
                        <div className="text-[11px] text-muted">
                          {bm.sourceName} · {formatShortTime(bm.createdAt)}
                        </div>
                      </div>
                      <div className="flex flex-col gap-1.5 shrink-0">
                        <button
                          onClick={() => handleOpenBookmark(bm)}
                          disabled={busy}
                          className="px-2.5 py-1.5 rounded-lg bg-accent text-accent-fg text-xs font-semibold inline-flex items-center gap-1 cursor-pointer disabled:opacity-60"
                        >
                          {busy ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Play className="h-3.5 w-3.5" />
                          )}
                          Jump
                        </button>
                        <button
                          onClick={async () => {
                            await api.deletePageBookmark(bm.id);
                            setBookmarks((prev) =>
                              prev.filter((item) => item.id !== bm.id)
                            );
                          }}
                          className="p-1.5 rounded-lg border border-border/80 bg-window text-muted hover:text-danger hover:border-danger/60 inline-flex items-center justify-center cursor-pointer"
                          title="Delete bookmark"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
