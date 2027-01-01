import { useEffect, useState, useCallback } from "react";
import { hasReadChapter } from "@/features/library/progress";
import {
  FolderOpen,
  HardDrive,
  Pin,
  PinOff,
  Trash2,
  BookOpen,
  RefreshCw,
  Sparkles,
  Archive,
  Download,
  Luggage,
  Loader2,
  Link2,
  Search,
  CheckCircle2,
} from "lucide-react";
import {
  api,
  type AniListSearchHit,
  type AppInfo,
  type AppSettings,
  type CacheStats,
  type DownloadedCbzItem,
  type DownloadQueueStatus,
  type LibraryEntry,
  type LocalSeriesSummary,
  type NormalizedChapter,
} from "@/api/commands";
import type { ReaderSession } from "@/features/reader/MangaReaderView";

interface DownloadsAndLocalViewProps {
  appInfo: AppInfo | null;
  settings: AppSettings | null;
  entries?: LibraryEntry[];
  onLibraryChanged?: () => Promise<void>;
  onOpenReader: (session: ReaderSession) => void;
}

function fmtSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function DownloadsAndLocalView({
  appInfo,
  settings,
  entries = [],
  onLibraryChanged,
  onOpenReader,
}: DownloadsAndLocalViewProps) {
  const [cacheStats, setCacheStats] = useState<CacheStats | null>(null);
  const [downloads, setDownloads] = useState<DownloadedCbzItem[]>([]);
  const [queueStatus, setQueueStatus] = useState<DownloadQueueStatus | null>(
    null
  );
  const [localSeries, setLocalSeries] = useState<LocalSeriesSummary[]>([]);
  const [selectedLocal, setSelectedLocal] = useState<LocalSeriesSummary | null>(
    null
  );
  const [localChapters, setLocalChapters] = useState<NormalizedChapter[]>([]);
  const [message, setMessage] = useState<string | null>(null);

  // Offline Travel Pack state
  const [travelCount, setTravelCount] = useState<number>(5);
  const [travelScanning, setTravelScanning] = useState(false);
  const [travelQueueing, setTravelQueueing] = useState(false);
  const [travelPlan, setTravelPlan] = useState<{
    chapterIds: string[];
    seriesCount: number;
    estimatedMb: number;
  } | null>(null);

  // Local .cbz -> AniList Metadata Matcher state
  const [matchingLocal, setMatchingLocal] = useState<LocalSeriesSummary | null>(
    null
  );
  const [matchQuery, setMatchQuery] = useState("");
  const [matchHits, setMatchHits] = useState<AniListSearchHit[]>([]);
  const [matchSearching, setMatchSearching] = useState(false);
  const [matchBindingId, setMatchBindingId] = useState<number | null>(null);

  const loadAll = useCallback(async () => {
    const [stats, dls, locals, queue] = await Promise.all([
      api.getCacheStats(),
      api.listDownloadedCbz(),
      api.scanLocalLibrary(),
      api.getDownloadQueueStatus().catch(() => null),
    ]);
    setCacheStats(stats);
    setDownloads(dls);
    setLocalSeries(locals);
    setQueueStatus(queue);
  }, []);

  useEffect(() => {
    loadAll().catch((e) => setMessage(String(e)));
  }, [loadAll]);

  // Auto-refresh whenever files/folders are dropped into ./data/local/
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    api
      .onLocalLibraryChanged(() => {
        loadAll().catch(() => {});
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, [loadAll]);

  const boundReadingEntries = entries.filter(
    (e) =>
      !e.localOnly &&
      (e.status === "CURRENT" || e.status === "REPEATING") &&
      e.binding &&
      e.binding.providerType !== "local"
  );

  const handleEstimateTravelPack = async () => {
    if (boundReadingEntries.length === 0) {
      setMessage("No bound Reading manga found to pack.");
      return;
    }
    setTravelScanning(true);
    setTravelPlan(null);
    const chapterIds: string[] = [];
    let seriesCount = 0;
    let totalPagesEst = 0;
    try {
      for (const e of boundReadingEntries) {
        try {
          const chs = await api.fetchMangaChapters(
            e.binding!.mangaId,
            e.binding!.providerType,
            e.totalChapters,
            e.scanlatorPreference
          );
          const history = Object.fromEntries((await api.getEntryChapterHistory(e.id)).map(h => [h.chapterId, h]));
          const unread = chs
            .filter(
              (c) =>
                !c.isOutlier &&
                !c.isDownloaded &&
                c.chapterNumber !== null &&
                !hasReadChapter(c, e.progress, history)
            )
            .sort((a, b) => (a.chapterNumber ?? 0) - (b.chapterNumber ?? 0))
            .slice(0, travelCount);
          if (unread.length > 0) {
            seriesCount += 1;
            for (const c of unread) {
              chapterIds.push(c.id);
              totalPagesEst += c.pageCount && c.pageCount > 0 ? c.pageCount : 24;
            }
          }
        } catch {
          // skip unreachable source
        }
      }
      // ~0.42 MB/page average compressed webp/jpg inside .cbz
      const estimatedMb = Math.max(1, Math.round(totalPagesEst * 0.42));
      setTravelPlan({ chapterIds, seriesCount, estimatedMb });
    } finally {
      setTravelScanning(false);
    }
  };

  const handleQueueTravelPack = async () => {
    if (!travelPlan || travelPlan.chapterIds.length === 0) return;
    setTravelQueueing(true);
    let ok = 0;
    try {
      for (const cid of travelPlan.chapterIds) {
        try {
          await api.enqueueChapterDownload(cid);
          ok += 1;
        } catch {
          // continue
        }
      }
      setMessage(
        `Travel Pack queued ${ok} chapter(s) across ${travelPlan.seriesCount} series (~${travelPlan.estimatedMb} MB est.).`
      );
      setTravelPlan(null);
      await loadAll();
    } finally {
      setTravelQueueing(false);
    }
  };

  const openLocalAnilistMatcher = async (series: LocalSeriesSummary) => {
    setMatchingLocal(series);
    setMatchQuery(series.title);
    setMatchSearching(true);
    setMatchHits([]);
    try {
      const hits = await api.searchAnilistManga(series.title);
      setMatchHits(hits);
    } catch (e) {
      setMessage(String(e));
    } finally {
      setMatchSearching(false);
    }
  };

  // Auto-poll live Suwayomi download queue progress while active
  useEffect(() => {
    if (!queueStatus || queueStatus.queue.length === 0) return;
    const timer = window.setInterval(() => {
      api
        .getDownloadQueueStatus()
        .then((q) => {
          setQueueStatus(q);
          if (q.queue.length === 0) {
            loadAll().catch(() => {});
          }
        })
        .catch(() => {});
    }, 2500);
    return () => window.clearInterval(timer);
  }, [queueStatus?.queue.length, loadAll]);

  const openLocalSeries = async (series: LocalSeriesSummary) => {
    setSelectedLocal(series);
    const chs = await api.fetchLocalChapters(series.path);
    setLocalChapters(chs);
  };

  const openSingleCbz = async (item: DownloadedCbzItem) => {
    const chs = await api.fetchLocalChapters(item.path);
    if (chs.length > 0) {
      onOpenReader({
        entry: null,
        title: `${item.seriesName} — ${item.fileName}`,
        providerType: "local",
        sourceId: "koosuto-downloads",
        sourceName: "Downloaded CBZ",
        chapters: chs,
        chapterIndex: 0,
      });
    }
  };

  return (
    <div className="max-w-5xl mx-auto space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1
          className="text-2xl font-bold tracking-tight"
          title="Uniform .cbz downloads, expiring page cache with Pin protection, and native Rust local CBZ/folder reader"
        >
          Downloads &amp; Local
        </h1>
        <button
          onClick={loadAll}
          className="btn-surface inline-flex items-center gap-2 px-3.5 py-2 rounded-full bg-surface text-[13px] font-medium cursor-pointer"
        >
          <RefreshCw className="h-4 w-4" /> Refresh
        </button>
      </div>

      {message && (
        <div className="flex items-center justify-between gap-3 rounded-lg border border-border bg-surface px-3.5 py-2 text-xs">
          <span>{message}</span>
          <button
            onClick={() => setMessage(null)}
            className="text-muted hover:text-fg cursor-pointer text-base leading-none shrink-0"
            title="Dismiss"
          >
            ×
          </button>
        </div>
      )}

      {/* Live Suwayomi Download Queue */}
      {queueStatus && queueStatus.queue.length > 0 && (
        <section className="rounded-xl border border-accent/40 bg-surface p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <Download className="h-4 w-4 text-accent animate-pulse" />
              <div>
                <h2 className="text-sm font-semibold">
                  Active Download Queue ({queueStatus.queue.length})
                </h2>
                <p className="text-xs text-muted">
                  State: {queueStatus.state} · Saving uniformly as{" "}
                  <code>.cbz</code>
                </p>
              </div>
            </div>
            <button
              onClick={async () => {
                await api.clearDownloadQueue();
                await loadAll();
                setMessage("Cleared Suwayomi download queue.");
              }}
              className="btn-surface px-2.5 py-1.5 rounded-lg bg-window text-xs font-medium text-muted hover:text-danger cursor-pointer"
            >
              Clear Queue
            </button>
          </div>
          <div className="space-y-2">
            {queueStatus.queue.slice(0, 12).map((item) => {
              const pct = Math.min(100, Math.round(item.progress * 100));
              return (
                <div
                  key={item.chapterId}
                  className="rounded-lg border border-border/70 bg-window px-3 py-2 text-xs space-y-1.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium truncate">
                      {item.mangaTitle} ·{" "}
                      {item.chapterNumber !== null
                        ? `Ch. ${item.chapterNumber}`
                        : item.chapterName}
                    </span>
                    <span className="text-[11px] text-muted tabular-nums shrink-0">
                      {item.state} · {pct}%
                    </span>
                  </div>
                  <div className="h-1 w-full rounded-full bg-surface overflow-hidden">
                    <div
                      className="h-full bg-accent rounded-full transition-all"
                      style={{ width: `${pct}%` }}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      )}

      {/* Offline Travel Pack (Download Next N Unread Across All Reading Manga) */}
      <section className="rounded-xl border border-border bg-surface p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <Luggage className="h-4 w-4 text-accent" />
            <div>
              <h2 className="text-sm font-semibold">Offline Travel Pack</h2>
              <p className="text-xs text-muted">
                Queue the next unread chapters across all{" "}
                <strong>{boundReadingEntries.length}</strong> bound Reading
                manga before going offline.
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <div className="pill-group pill-compact">
              {[3, 5, 10].map((n) => (
                <button
                  key={n}
                  onClick={() => {
                    setTravelCount(n);
                    setTravelPlan(null);
                  }}
                  className={`pill-btn px-2.5 text-xs font-medium cursor-pointer ${
                    travelCount === n
                      ? "bg-accent text-accent-fg !border-accent"
                      : "bg-window text-muted hover:text-fg"
                  }`}
                >
                  Next {n}
                </button>
              ))}
            </div>
            <button
              disabled={travelScanning || boundReadingEntries.length === 0}
              onClick={handleEstimateTravelPack}
              className="btn-surface inline-flex items-center gap-1.5 h-8 px-3 rounded-full bg-window text-xs font-semibold text-fg cursor-pointer disabled:opacity-45"
            >
              {travelScanning ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
              ) : (
                <Sparkles className="h-3.5 w-3.5 text-accent" />
              )}
              Estimate
            </button>
          </div>
        </div>

        {travelPlan && (
          <div className="rounded-lg border border-accent/40 bg-accent/10 px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
            <div>
              <strong>{travelPlan.chapterIds.length}</strong> unread chapter(s)
              across <strong>{travelPlan.seriesCount}</strong> series · Est.{" "}
              <strong>~{travelPlan.estimatedMb} MB</strong> disk space
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <button
                onClick={() => setTravelPlan(null)}
                className="text-muted hover:text-fg underline cursor-pointer"
              >
                Cancel
              </button>
              <button
                disabled={travelQueueing || travelPlan.chapterIds.length === 0}
                onClick={handleQueueTravelPack}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-accent text-accent-fg font-semibold cursor-pointer disabled:opacity-45"
              >
                {travelQueueing ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Download className="h-3.5 w-3.5" />
                )}
                Queue Travel Pack
              </button>
            </div>
          </div>
        )}
      </section>

      {/* Expiring Cache Overview */}
      <section className="rounded-lg border border-border bg-surface p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <HardDrive className="h-4 w-4 text-accent" />
            <div>
              <h2 className="text-sm font-semibold">Expiring Page Cache</h2>
              <p className="text-xs text-muted">
                Policy: Prune unpinned cache after {settings?.cacheTtlDays ?? 14}d
                ({settings?.cacheReadTtlDays ?? 3}d after read) · Cap{" "}
                {settings?.cacheMaxGb ?? 4} GB
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              onClick={async () => {
                const r = await api.pruneCacheNow();
                setMessage(
                  `Pruned ${r.removedFiles} expired cache file(s), freed ${fmtSize(r.freedBytes)}.`
                );
                await loadAll();
              }}
              className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-accent"
            >
              <Sparkles className="h-3.5 w-3.5 text-accent" /> Prune Expired
            </button>
            <button
              onClick={async () => {
                const r = await api.clearUnpinnedCache();
                setMessage(
                  `Cleared ${r.removedFiles} unpinned cache file(s), freed ${fmtSize(r.freedBytes)}.`
                );
                await loadAll();
              }}
              className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md border border-border bg-window text-xs font-medium cursor-pointer hover:border-danger hover:text-danger"
            >
              <Trash2 className="h-3.5 w-3.5" /> Clear Unpinned
            </button>
          </div>
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-xs">
          <div className="rounded-md border border-border bg-window p-2.5">
            <div className="text-muted">Cached Pages</div>
            <div className="text-sm font-semibold mt-0.5">
              {fmtSize(cacheStats?.totalBytes ?? 0)}{" "}
              <span className="text-[11px] font-normal text-muted">
                ({cacheStats?.entryCount ?? 0})
              </span>
            </div>
          </div>
          <div className="rounded-md border border-border bg-window p-2.5">
            <div className="text-muted">Pinned Protected</div>
            <div className="text-sm font-semibold mt-0.5">
              {fmtSize(cacheStats?.pinnedBytes ?? 0)}
            </div>
          </div>
          <div className="rounded-md border border-border bg-window p-2.5">
            <div className="text-muted">Downloaded CBZ</div>
            <div className="text-sm font-semibold mt-0.5">
              {fmtSize(cacheStats?.downloadedCbzBytes ?? 0)}{" "}
              <span className="text-[11px] font-normal text-muted">
                ({cacheStats?.downloadedCbzCount ?? 0})
              </span>
            </div>
          </div>
          <div className="rounded-md border border-border bg-window p-2.5">
            <div className="text-muted">Local Series</div>
            <div className="text-sm font-semibold mt-0.5">
              {localSeries.length}
            </div>
          </div>
        </div>
      </section>

      {/* Downloaded .cbz Archives */}
      <section className="rounded-lg border border-border bg-surface p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <Archive className="h-4 w-4 text-accent shrink-0" />
            <div className="min-w-0">
              <h2 className="text-sm font-semibold">Downloaded Chapters (.cbz)</h2>
              <p className="text-xs text-muted font-mono truncate">
                {appInfo?.paths.downloadsDir ?? "./data/downloads"}
              </p>
            </div>
          </div>
          {appInfo && (
            <button
              onClick={() =>
                api
                  .openPathInExplorer(appInfo.paths.downloadsDir)
                  .catch((e) => setMessage(String(e)))
              }
              className="btn-surface inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-window text-xs font-medium text-muted hover:text-fg cursor-pointer shrink-0"
              title="Open downloads folder in file explorer"
            >
              <FolderOpen className="h-3.5 w-3.5" /> Open Folder
            </button>
          )}
        </div>

        {downloads.length === 0 ? (
          <div className="rounded-md border border-border bg-window p-6 text-center text-xs text-muted">
            No downloaded <code>.cbz</code> chapters yet. Click Download on any
            chapter in Library to save offline.
          </div>
        ) : (
          <div className="rounded-md border border-border bg-window divide-y divide-border max-h-64 overflow-y-auto">
            {downloads.map((dl) => (
              <div
                key={dl.path}
                className="px-3 py-2 flex items-center justify-between gap-2 text-xs"
              >
                <div className="min-w-0">
                  <div className="font-medium truncate">
                    {dl.seriesName} · {dl.fileName}
                  </div>
                  <div className="text-[11px] text-muted">
                    {fmtSize(dl.sizeBytes)}
                    {dl.pinned ? " · Pinned (protected from auto-pruning)" : ""}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    onClick={() => openSingleCbz(dl)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-accent text-accent-fg text-[11px] font-medium cursor-pointer"
                  >
                    <BookOpen className="h-3 w-3" /> Read
                  </button>
                  <button
                    onClick={async () => {
                      await api.setDownloadPinned(dl.path, !dl.pinned);
                      await loadAll();
                    }}
                    className={`p-1.5 rounded border cursor-pointer ${
                      dl.pinned
                        ? "border-accent bg-accent/15 text-accent"
                        : "border-border bg-surface text-muted hover:text-fg"
                    }`}
                    title={dl.pinned ? "Unpin" : "Pin to protect from pruning"}
                  >
                    {dl.pinned ? (
                      <Pin className="h-3.5 w-3.5" />
                    ) : (
                      <PinOff className="h-3.5 w-3.5" />
                    )}
                  </button>
                  <button
                    onClick={async () => {
                      await api.deleteDownloadedCbz(dl.path);
                      await loadAll();
                    }}
                    className="p-1.5 rounded border border-border bg-surface text-muted hover:text-danger hover:border-danger cursor-pointer"
                    title="Delete downloaded .cbz"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Built-in Local CBZ / Folder Library */}
      <section className="rounded-lg border border-border bg-surface p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <FolderOpen className="h-4 w-4 text-accent shrink-0" />
            <div className="min-w-0">
              <h2 className="text-sm font-semibold">
                Built-in Local CBZ &amp; Folder Reader
              </h2>
              <p className="text-xs text-muted">
                Drop <code>.cbz</code> files or manga folders into{" "}
                <code className="select-all">
                  {appInfo?.paths.localLibraryDir ?? "./data/local"}
                </code>{" "}
                to read directly without any extension.
              </p>
            </div>
          </div>
          {appInfo && (
            <button
              onClick={() =>
                api
                  .openPathInExplorer(appInfo.paths.localLibraryDir)
                  .catch((e) => setMessage(String(e)))
              }
              className="btn-surface inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-window text-xs font-medium text-muted hover:text-fg cursor-pointer shrink-0"
              title="Open local library folder in file explorer"
            >
              <FolderOpen className="h-3.5 w-3.5" /> Open Folder
            </button>
          )}
        </div>

        {localSeries.length === 0 ? (
          <div className="rounded-md border border-border bg-window p-6 text-center text-xs text-muted">
            No local <code>.cbz</code> archives or image folders detected yet.
          </div>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
            {localSeries.map((s) => (
              <div
                key={s.id}
                className={`rounded-lg border p-3 flex flex-col justify-between gap-2 transition-colors ${
                  selectedLocal?.id === s.id
                    ? "border-accent bg-accent/10"
                    : "border-border bg-window hover:border-accent"
                }`}
              >
                <button
                  onClick={() => openLocalSeries(s)}
                  className="text-left cursor-pointer"
                >
                  <div className="text-xs font-semibold truncate">{s.title}</div>
                  <div className="text-[11px] text-muted mt-0.5">
                    {s.chapterCount} chapter(s) ·{" "}
                    {s.isSingleArchive ? "CBZ Archive" : "Series Folder"}
                  </div>
                </button>
                <div className="flex items-center justify-between gap-2 pt-1 border-t border-border/60">
                  <button
                    onClick={() => openLocalSeries(s)}
                    className="text-[11px] text-accent font-medium hover:underline cursor-pointer"
                  >
                    Chapters
                  </button>
                  <button
                    onClick={() => openLocalAnilistMatcher(s)}
                    className="inline-flex items-center gap-1 text-[11px] text-muted hover:text-fg cursor-pointer"
                    title="Pull official AniList cover & metadata and add to Library while reading local .cbz files"
                  >
                    <Link2 className="h-3 w-3" /> Match AniList
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        {/* Inline AniList Metadata Matcher for Local .cbz / Folders */}
        {matchingLocal && (
          <div className="rounded-xl border border-accent/45 bg-window p-3.5 space-y-3 text-xs">
            <div className="flex items-center justify-between gap-2">
              <div className="font-semibold flex items-center gap-1.5">
                <Link2 className="h-3.5 w-3.5 text-accent" />
                Match &ldquo;{matchingLocal.title}&rdquo; to AniList Metadata
              </div>
              <button
                onClick={() => setMatchingLocal(null)}
                className="text-muted hover:text-fg cursor-pointer"
              >
                Close
              </button>
            </div>
            <form
              onSubmit={async (e) => {
                e.preventDefault();
                if (!matchQuery.trim()) return;
                setMatchSearching(true);
                try {
                  setMatchHits(await api.searchAnilistManga(matchQuery.trim()));
                } finally {
                  setMatchSearching(false);
                }
              }}
              className="flex gap-2"
            >
              <input
                type="text"
                value={matchQuery}
                onChange={(e) => setMatchQuery(e.target.value)}
                className="flex-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
              />
              <button
                type="submit"
                disabled={matchSearching}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent text-accent-fg font-semibold cursor-pointer"
              >
                <Search className="h-3.5 w-3.5" /> Search
              </button>
            </form>

            {matchSearching ? (
              <div className="flex items-center gap-2 text-muted py-2">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
                Searching AniList…
              </div>
            ) : matchHits.length === 0 ? (
              <div className="text-muted py-1">No AniList matches found.</div>
            ) : (
              <div className="divide-y divide-border max-h-64 overflow-y-auto rounded-lg border border-border bg-surface">
                {matchHits.map((hit) => (
                  <div
                    key={hit.anilistId}
                    className="p-2.5 flex items-center justify-between gap-3"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      {hit.coverUrl && (
                        <img
                          src={hit.coverUrl}
                          alt=""
                          className="h-12 w-8 rounded object-cover shrink-0"
                        />
                      )}
                      <div className="min-w-0">
                        <div className="font-semibold truncate">
                          {hit.titleEnglish || hit.titleRomaji}
                        </div>
                        <div className="text-[11px] text-muted truncate">
                          {hit.countryOfOrigin ?? "?"}
                          {hit.chapters ? ` · ${hit.chapters} ch` : ""}
                          {hit.status ? ` · ${hit.status}` : ""}
                        </div>
                      </div>
                    </div>
                    <button
                      disabled={matchBindingId === hit.anilistId}
                      onClick={async () => {
                        setMatchBindingId(hit.anilistId);
                        try {
                          await api.matchLocalSeriesToAnilist({
                            localPath: matchingLocal.path,
                            seriesTitle: matchingLocal.title,
                            anilistId: hit.anilistId,
                            titleRomaji: hit.titleRomaji,
                            titleEnglish: hit.titleEnglish,
                            coverUrl: hit.coverUrl,
                            chapters: hit.chapters,
                            countryOfOrigin: hit.countryOfOrigin,
                            isAdult: hit.isAdult,
                          });
                          await onLibraryChanged?.();
                          setMessage(
                            `Bound local "${matchingLocal.title}" to AniList "${hit.titleEnglish || hit.titleRomaji}" in Library!`
                          );
                          setMatchingLocal(null);
                        } catch (err) {
                          setMessage(String(err));
                        } finally {
                          setMatchBindingId(null);
                        }
                      }}
                      className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer shrink-0 disabled:opacity-45"
                    >
                      <CheckCircle2 className="h-3 w-3" />
                      Bind to Library
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {selectedLocal && localChapters.length > 0 && (
          <div className="rounded-md border border-accent/40 bg-window divide-y divide-border">
            <div className="px-3 py-2 text-xs font-semibold flex items-center justify-between">
              <span>{selectedLocal.title} — Chapters</span>
              <button
                onClick={() => setSelectedLocal(null)}
                className="text-muted hover:text-fg cursor-pointer"
              >
                Close
              </button>
            </div>
            {localChapters.map((ch, idx) => (
              <div
                key={ch.id}
                className="px-3 py-2 flex items-center justify-between gap-2 text-xs"
              >
                <span className="truncate">
                  {ch.chapterNumber !== null ? `Ch. ${ch.chapterNumber} — ` : ""}
                  {ch.rawName}
                  {ch.pageCount ? ` (${ch.pageCount} pages)` : ""}
                </span>
                <button
                  onClick={() =>
                    onOpenReader({
                      entry: entries.find(e => e.binding?.providerType === "local" &&
                        e.binding.mangaId === selectedLocal.path) ?? null,
                      title: selectedLocal.title,
                      providerType: "local",
                      sourceId: "koosuto-local",
                      sourceName: "Local CBZ",
                      chapters: localChapters,
                      chapterIndex: idx,
                    })
                  }
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded bg-accent text-accent-fg text-[11px] font-medium cursor-pointer"
                >
                  <BookOpen className="h-3 w-3" /> Read
                </button>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
