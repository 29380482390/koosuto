import { useEffect, useState, useCallback } from "react";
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
} from "lucide-react";
import {
  api,
  type AppInfo,
  type AppSettings,
  type CacheStats,
  type DownloadedCbzItem,
  type DownloadQueueStatus,
  type LocalSeriesSummary,
  type NormalizedChapter,
} from "@/api/commands";
import type { ReaderSession } from "@/features/reader/MangaReaderView";

interface DownloadsAndLocalViewProps {
  appInfo: AppInfo | null;
  settings: AppSettings | null;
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
        <div className="rounded-md border border-border bg-surface px-3 py-2 text-xs">
          {message}
        </div>
      )}

      {/* Live Suwayomi Download Queue */}
      {queueStatus && queueStatus.queue.length > 0 && (
        <section className="rounded-xl border border-accent/40 bg-surface p-4 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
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

      {/* Expiring Cache Overview */}
      <section className="rounded-lg border border-border bg-surface p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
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

          <div className="flex items-center gap-2">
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
        <div className="flex items-center gap-2">
          <Archive className="h-4 w-4 text-accent" />
          <div>
            <h2 className="text-sm font-semibold">Downloaded Chapters (.cbz)</h2>
            <p className="text-xs text-muted font-mono">
              {appInfo?.paths.downloadsDir ?? "./data/downloads"}
            </p>
          </div>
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
        <div className="flex items-center gap-2">
          <FolderOpen className="h-4 w-4 text-accent" />
          <div>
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

        {localSeries.length === 0 ? (
          <div className="rounded-md border border-border bg-window p-6 text-center text-xs text-muted">
            No local <code>.cbz</code> archives or image folders detected yet.
          </div>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
            {localSeries.map((s) => (
              <button
                key={s.id}
                onClick={() => openLocalSeries(s)}
                className={`rounded-md border p-3 text-left cursor-pointer transition-colors ${
                  selectedLocal?.id === s.id
                    ? "border-accent bg-accent/10"
                    : "border-border bg-window hover:border-accent"
                }`}
              >
                <div className="text-xs font-semibold truncate">{s.title}</div>
                <div className="text-[11px] text-muted mt-0.5">
                  {s.chapterCount} chapter(s) ·{" "}
                  {s.isSingleArchive ? "CBZ Archive" : "Series Folder"}
                </div>
              </button>
            ))}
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
                      entry: null,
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
