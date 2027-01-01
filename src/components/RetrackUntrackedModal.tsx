import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertCircle,
  Check,
  CheckCircle2,
  ExternalLink,
  EyeOff,
  Link2,
  Loader2,
  RefreshCw,
  RotateCcw,
  Search,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import {
  api,
  type LibraryEntry,
  type SuwayomiTrackSearchHit,
} from "@/api/commands";
import { CoverImage } from "@/components/CoverImage";
import { pickEntryTitle } from "@/presets";

interface RetrackUntrackedModalProps {
  open: boolean;
  entries: LibraryEntry[];
  focusEntry?: LibraryEntry | null;
  titleLanguage?: string;
  onClose: () => void;
  onUpdated: () => Promise<void>;
}

type RowStatus =
  | "idle"
  | "searching"
  | "matched"
  | "review"
  | "not_found"
  | "error"
  | "bound";

interface RowState {
  status: RowStatus;
  hits: SuwayomiTrackSearchHit[];
  selectedHit: SuwayomiTrackSearchHit | null;
  checked: boolean;
  customQuery: string;
  showSearch: boolean;
  error?: string;
}

type FilterBucket = "all" | "matched" | "review" | "not_found" | "skipped";

export function RetrackUntrackedModal({
  open,
  entries,
  focusEntry = null,
  titleLanguage = "english",
  onClose,
  onUpdated,
}: RetrackUntrackedModalProps) {
  const isSingle = !!focusEntry;
  const [rows, setRows] = useState<Record<number, RowState>>({});
  const [filter, setFilter] = useState<FilterBucket>("all");
  const [showSkipped, setShowSkipped] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [scanProgress, setScanProgress] = useState<{ done: number; total: number } | null>(null);
  const [binding, setBinding] = useState(false);
  const [bindProgress, setBindProgress] = useState<{ done: number; total: number } | null>(null);
  const [bindingId, setBindingId] = useState<number | null>(null);
  const [summaryMsg, setSummaryMsg] = useState<string | null>(null);
  const [globalError, setGlobalError] = useState<string | null>(null);
  const cancelScanRef = useRef(false);

  const targetEntries = useMemo(() => {
    if (focusEntry) return [focusEntry];
    return entries.filter((e) => {
      if (!e.suwayomi || e.suwayomi.tracked) return false;
      if (!showSkipped && e.suwayomi.trackIgnored) return false;
      return true;
    });
  }, [entries, focusEntry, showSkipped]);

  const skippedCount = useMemo(
    () =>
      entries.filter((e) => e.suwayomi && !e.suwayomi.tracked && e.suwayomi.trackIgnored)
        .length,
    [entries]
  );

  const untrackedActiveCount = useMemo(
    () =>
      entries.filter((e) => e.suwayomi && !e.suwayomi.tracked && !e.suwayomi.trackIgnored)
        .length,
    [entries]
  );

  const getRow = useCallback(
    (entry: LibraryEntry): RowState => {
      const existing = rows[entry.id];
      if (existing) return existing;
      return {
        status: "idle",
        hits: [],
        selectedHit: null,
        checked: false,
        customQuery: pickEntryTitle(entry, titleLanguage),
        showSearch: isSingle,
      };
    },
    [rows, titleLanguage, isSingle]
  );

  const searchOne = useCallback(
    async (entry: LibraryEntry, overrideQuery?: string) => {
      const refTitle = pickEntryTitle(entry, titleLanguage);
      const query = (overrideQuery ?? rows[entry.id]?.customQuery ?? refTitle).trim();
      if (!query) return;

      setRows((prev) => ({
        ...prev,
        [entry.id]: {
          ...(prev[entry.id] ?? {
            hits: [],
            selectedHit: null,
            checked: false,
            showSearch: isSingle,
          }),
          status: "searching",
          customQuery: query,
          error: undefined,
        },
      }));

      try {
        const hits = await api.suwayomiSearchAnilistTracker(query, refTitle);
        const top = hits[0] ?? null;
        const secondExact = hits[1]?.exactMatch ?? false;
        const highConfidence = !!top && top.exactMatch && !secondExact;

        setRows((prev) => ({
          ...prev,
          [entry.id]: {
            status:
              hits.length === 0
                ? "not_found"
                : highConfidence
                  ? "matched"
                  : "review",
            hits,
            selectedHit: highConfidence ? top : null,
            checked: highConfidence,
            customQuery: query,
            showSearch: isSingle || !highConfidence,
          },
        }));
      } catch (err) {
        setRows((prev) => ({
          ...prev,
          [entry.id]: {
            ...(prev[entry.id] ?? {
              hits: [],
              selectedHit: null,
              checked: false,
              showSearch: true,
            }),
            status: "error",
            customQuery: query,
            showSearch: true,
            error: String(err),
          },
        }));
      }
    },
    [rows, titleLanguage, isSingle]
  );

  // Reset state when modal opens/closes; auto-search immediately in single-entry mode
  useEffect(() => {
    if (!open) {
      cancelScanRef.current = true;
      setScanning(false);
      setScanProgress(null);
      setBinding(false);
      setBindProgress(null);
      setSummaryMsg(null);
      setGlobalError(null);
      return;
    }
    setRows({});
    setFilter("all");
    setSummaryMsg(null);
    setGlobalError(null);
    if (focusEntry) {
      const initialTitle = pickEntryTitle(focusEntry, titleLanguage);
      void searchOne(focusEntry, initialTitle);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, focusEntry?.id]);

  // Escape closes modal when idle
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !binding) {
        cancelScanRef.current = true;
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, binding, onClose]);

  const handleAutoScanAll = async () => {
    const toScan = targetEntries.filter((e) => !e.suwayomi?.trackIgnored);
    if (toScan.length === 0) return;
    cancelScanRef.current = false;
    setScanning(true);
    setGlobalError(null);
    setSummaryMsg(null);
    setScanProgress({ done: 0, total: toScan.length });

    try {
      for (let i = 0; i < toScan.length; i++) {
        if (cancelScanRef.current) break;
        const entry = toScan[i];
        await searchOne(entry);
        setScanProgress({ done: i + 1, total: toScan.length });
        if (i + 1 < toScan.length && !cancelScanRef.current) {
          // Polite delay to avoid AniList GraphQL rate limiting during bulk scans
          await new Promise((r) => window.setTimeout(r, 650));
        }
      }
    } finally {
      setScanning(false);
    }
  };

  const handleBindSingle = async (
    entry: LibraryEntry,
    hit: SuwayomiTrackSearchHit
  ) => {
    setBindingId(entry.id);
    setGlobalError(null);
    try {
      await api.suwayomiBindAnilistTrack(entry.id, hit.remoteId);
      setRows((prev) => ({
        ...prev,
        [entry.id]: {
          ...getRow(entry),
          status: "bound",
          selectedHit: hit,
          checked: false,
          showSearch: false,
        },
      }));
      await onUpdated();
      if (isSingle) {
        onClose();
      } else {
        setSummaryMsg(`Tracked "${pickEntryTitle(entry, titleLanguage)}" → "${hit.title}" on AniList.`);
      }
    } catch (err) {
      setGlobalError(`Failed to bind "${pickEntryTitle(entry, titleLanguage)}": ${err}`);
    } finally {
      setBindingId(null);
    }
  };

  const handleToggleIgnored = async (entry: LibraryEntry, ignored: boolean) => {
    setGlobalError(null);
    try {
      await api.suwayomiSetTrackIgnored(entry.id, ignored);
      if (ignored) {
        setRows((prev) => {
          const cur = prev[entry.id];
          if (!cur) return prev;
          return { ...prev, [entry.id]: { ...cur, checked: false } };
        });
      }
      await onUpdated();
      if (isSingle && ignored) {
        onClose();
      }
    } catch (err) {
      setGlobalError(String(err));
    }
  };

  const selectedToBind = useMemo(() => {
    return targetEntries
      .map((entry) => {
        const st = rows[entry.id];
        if (!st || !st.checked || !st.selectedHit || st.status === "bound") {
          return null;
        }
        return { entry, hit: st.selectedHit };
      })
      .filter((x): x is { entry: LibraryEntry; hit: SuwayomiTrackSearchHit } => x !== null);
  }, [targetEntries, rows]);

  const handleBindSelected = async () => {
    if (selectedToBind.length === 0) return;
    setBinding(true);
    setGlobalError(null);
    setSummaryMsg(null);
    setBindProgress({ done: 0, total: selectedToBind.length });

    let okCount = 0;
    const errs: string[] = [];

    try {
      for (let i = 0; i < selectedToBind.length; i++) {
        const { entry, hit } = selectedToBind[i];
        try {
          await api.suwayomiBindAnilistTrack(entry.id, hit.remoteId);
          okCount += 1;
          setRows((prev) => ({
            ...prev,
            [entry.id]: {
              ...getRow(entry),
              status: "bound",
              selectedHit: hit,
              checked: false,
              showSearch: false,
            },
          }));
        } catch (err) {
          errs.push(`${pickEntryTitle(entry, titleLanguage)}: ${err}`);
        }
        setBindProgress({ done: i + 1, total: selectedToBind.length });
        if (i + 1 < selectedToBind.length) {
          await new Promise((r) => window.setTimeout(r, 450));
        }
      }
      await onUpdated();
      if (okCount > 0) {
        setSummaryMsg(
          `Tracked ${okCount} manga on AniList through Suwayomi.${errs.length ? ` ${errs.length} failed.` : ""}`
        );
      }
      if (errs.length > 0) {
        setGlobalError(errs.slice(0, 3).join(" · "));
      }
    } finally {
      setBinding(false);
      setBindProgress(null);
    }
  };

  const visibleEntries = useMemo(() => {
    if (isSingle) return targetEntries;
    return targetEntries.filter((entry) => {
      const ignored = !!entry.suwayomi?.trackIgnored;
      const st = rows[entry.id];
      if (filter === "skipped") return ignored;
      if (ignored) return showSkipped && filter === "all";
      if (filter === "matched") return st?.status === "matched" || !!st?.selectedHit;
      if (filter === "review") return st?.status === "review" && !st.selectedHit;
      if (filter === "not_found")
        return st?.status === "not_found" || st?.status === "error";
      return true;
    });
  }, [isSingle, targetEntries, rows, filter, showSkipped]);

  const bucketCounts = useMemo(() => {
    let matched = 0;
    let review = 0;
    let notFound = 0;
    for (const entry of targetEntries) {
      if (entry.suwayomi?.trackIgnored) continue;
      const st = rows[entry.id];
      if (!st) continue;
      if (st.status === "matched" || st.selectedHit) matched += 1;
      else if (st.status === "review") review += 1;
      else if (st.status === "not_found" || st.status === "error") notFound += 1;
    }
    return { matched, review, notFound };
  }, [targetEntries, rows]);

  if (!open) return null;

  return createPortal(
    <div
      onClick={(e) => {
        e.stopPropagation();
        if (!binding) {
          cancelScanRef.current = true;
          onClose();
        }
      }}
      className="animate-modal-backdrop fixed inset-0 z-[60] bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="animate-modal-surface w-full max-w-4xl max-h-[88vh] flex flex-col rounded-2xl border border-border bg-surface shadow-2xl overflow-hidden"
      >
        {/* Header */}
        <div className="px-5 py-4 border-b border-border flex items-start justify-between gap-3 shrink-0">
          <div>
            <h2 className="text-base font-semibold flex items-center gap-2">
              <Link2 className="h-4 w-4 text-accent" />
              {isSingle
                ? focusEntry?.suwayomi?.tracked
                  ? "Change AniList Match"
                  : "Track on AniList"
                : "Retrack Untracked Suwayomi Manga"}
            </h2>
            <p className="text-xs text-muted mt-0.5">
              {isSingle
                ? "Search AniList by title, alternate name, or paste an AniList URL / ID (e.g. anilist.co/manga/30002)."
                : "Link untracked manga on your Suwayomi server to AniList. Only exact matches are pre-selected; search alternate names or mark titles not on AniList to skip them."}
            </p>
          </div>
          <button
            type="button"
            disabled={binding}
            onClick={() => {
              cancelScanRef.current = true;
              onClose();
            }}
            className="p-1.5 rounded-lg text-muted hover:text-fg hover:bg-window cursor-pointer disabled:opacity-40"
            title="Close (Esc)"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Bulk Action & Filter Toolbar */}
        {!isSingle && (
          <div className="px-5 py-3 border-b border-border/80 bg-header/40 flex flex-wrap items-center justify-between gap-2.5 text-xs shrink-0">
            <div className="flex flex-wrap items-center gap-2">
              {scanning ? (
                <button
                  type="button"
                  onClick={() => {
                    cancelScanRef.current = true;
                  }}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-danger/50 bg-danger/15 text-danger font-semibold cursor-pointer"
                >
                  <Square className="h-3 w-3 fill-current" />
                  Stop ({scanProgress?.done ?? 0}/{scanProgress?.total ?? 0})
                </button>
              ) : (
                <button
                  type="button"
                  disabled={binding || untrackedActiveCount === 0}
                  onClick={handleAutoScanAll}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-accent text-accent-fg font-semibold cursor-pointer hover:opacity-92 disabled:opacity-45"
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  Auto-Scan Untracked ({untrackedActiveCount})
                </button>
              )}

              <div className="flex flex-wrap items-center gap-1">
                {(
                  [
                    ["all", `All (${targetEntries.length})`],
                    ["matched", `Ready (${bucketCounts.matched})`],
                    ["review", `Needs Review (${bucketCounts.review})`],
                    ["not_found", `Not Found (${bucketCounts.notFound})`],
                  ] as const
                ).map(([key, label]) => (
                  <button
                    key={key}
                    type="button"
                    onClick={() => setFilter(key)}
                    className={`px-2.5 py-1 rounded-full text-[11px] font-medium border cursor-pointer transition-colors ${
                      filter === key
                        ? "border-accent bg-accent/15 text-fg"
                        : "border-border bg-surface text-muted hover:text-fg"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            {skippedCount > 0 && (
              <label className="inline-flex items-center gap-1.5 text-[11px] text-muted cursor-pointer">
                <input
                  type="checkbox"
                  checked={showSkipped}
                  onChange={(e) => setShowSkipped(e.target.checked)}
                />
                Show skipped ({skippedCount})
              </label>
            )}
          </div>
        )}

        {/* Banners */}
        {(summaryMsg || globalError) && (
          <div className="px-5 pt-3 space-y-2 shrink-0">
            {summaryMsg && (
              <div className="rounded-lg border border-success/40 bg-success/10 px-3 py-2 text-xs text-success flex items-center gap-2">
                <CheckCircle2 className="h-4 w-4 shrink-0" />
                <span>{summaryMsg}</span>
              </div>
            )}
            {globalError && (
              <div className="rounded-lg border border-danger/40 bg-danger/10 px-3 py-2 text-xs text-danger flex items-center gap-2">
                <AlertCircle className="h-4 w-4 shrink-0" />
                <span>{globalError}</span>
              </div>
            )}
          </div>
        )}

        {/* Entry List */}
        <div className="flex-1 overflow-y-auto app-scroll-area p-5 space-y-3">
          {visibleEntries.length === 0 ? (
            <div className="py-12 text-center space-y-2 text-xs text-muted">
              <CheckCircle2 className="h-7 w-7 text-success mx-auto" />
              <div className="text-sm font-medium text-fg">
                {untrackedActiveCount === 0
                  ? "Every remote Suwayomi manga is tracked (or marked Not on AniList)!"
                  : "No entries match this filter."}
              </div>
              {skippedCount > 0 && !showSkipped && (
                <button
                  type="button"
                  onClick={() => setShowSkipped(true)}
                  className="text-accent hover:underline cursor-pointer"
                >
                  Show {skippedCount} skipped title{skippedCount === 1 ? "" : "s"}
                </button>
              )}
            </div>
          ) : (
            visibleEntries.map((entry) => {
              const title = pickEntryTitle(entry, titleLanguage);
              const st = getRow(entry);
              const ignored = !!entry.suwayomi?.trackIgnored;
              const isBusyRow = bindingId === entry.id || st.status === "searching";

              return (
                <div
                  key={entry.id}
                  className={`rounded-xl border p-3.5 space-y-3 transition-colors ${
                    st.status === "bound"
                      ? "border-success/40 bg-success/8"
                      : ignored
                        ? "border-border/60 bg-window/50 opacity-80"
                        : st.checked
                          ? "border-accent/55 bg-window"
                          : "border-border bg-window"
                  }`}
                >
                  {/* Top Row: Manga info + Status + Primary Actions */}
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="flex items-center gap-3 min-w-0 flex-1">
                      {!isSingle && !ignored && st.selectedHit && st.status !== "bound" && (
                        <input
                          type="checkbox"
                          checked={st.checked}
                          onChange={(e) =>
                            setRows((prev) => ({
                              ...prev,
                              [entry.id]: { ...st, checked: e.target.checked },
                            }))
                          }
                          title="Include in Track Selected"
                        />
                      )}
                      <div className="h-12 w-8.5 rounded-md overflow-hidden border border-border shrink-0 bg-surface">
                        <CoverImage src={entry.coverUrl} alt={title} />
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="text-sm font-semibold truncate">{title}</div>
                        <div className="text-[11px] text-muted flex flex-wrap items-center gap-2 mt-0.5">
                          <span>Ch. {entry.progress} read</span>
                          {entry.binding?.sourceName && (
                            <span>· {entry.binding.sourceName}</span>
                          )}
                          {ignored && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-surface border border-border text-[10px]">
                              <EyeOff className="h-2.5 w-2.5" /> Not on AniList (Skipped)
                            </span>
                          )}
                          {st.status === "bound" && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-success/15 text-success text-[10px] font-semibold">
                              <Check className="h-2.5 w-2.5" /> Tracked on AniList
                            </span>
                          )}
                          {!ignored && st.status === "matched" && st.selectedHit && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-success/15 text-success text-[10px] font-semibold">
                              Exact Match
                            </span>
                          )}
                          {!ignored && st.status === "review" && !st.selectedHit && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-warning/15 text-warning text-[10px] font-semibold">
                              Needs Review
                            </span>
                          )}
                          {!ignored && st.status === "not_found" && (
                            <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-danger/15 text-danger text-[10px] font-semibold">
                              No AniList Match
                            </span>
                          )}
                        </div>
                      </div>
                    </div>

                    {/* Row Controls */}
                    <div className="flex flex-wrap items-center gap-1.5 text-xs">
                      {ignored ? (
                        <button
                          type="button"
                          onClick={() => handleToggleIgnored(entry, false)}
                          className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border bg-surface text-muted hover:text-fg cursor-pointer"
                        >
                          <RotateCcw className="h-3 w-3" /> Un-skip
                        </button>
                      ) : st.status === "bound" ? null : (
                        <>
                          {!isSingle && (
                            <button
                              type="button"
                              disabled={isBusyRow || binding}
                              onClick={() => {
                                if (st.status === "idle") {
                                  void searchOne(entry);
                                } else {
                                  setRows((prev) => ({
                                    ...prev,
                                    [entry.id]: { ...st, showSearch: !st.showSearch },
                                  }));
                                }
                              }}
                              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border bg-surface text-muted hover:text-fg cursor-pointer disabled:opacity-45"
                            >
                              {st.status === "searching" ? (
                                <Loader2 className="h-3 w-3 animate-spin" />
                              ) : (
                                <Search className="h-3 w-3" />
                              )}
                              {st.status === "idle"
                                ? "Search"
                                : st.showSearch
                                  ? "Hide Search"
                                  : "Different Name"}
                            </button>
                          )}
                          <button
                            type="button"
                            disabled={binding}
                            onClick={() => handleToggleIgnored(entry, true)}
                            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-border bg-surface text-muted hover:text-fg cursor-pointer disabled:opacity-45"
                            title="Mark as not on AniList so future Retrack runs skip it"
                          >
                            <EyeOff className="h-3 w-3" /> Not on AniList
                          </button>
                        </>
                      )}
                    </div>
                  </div>

                  {/* Selected Match Preview (for Bulk Matched rows) */}
                  {!isSingle && !ignored && st.selectedHit && st.status !== "bound" && (
                    <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-accent/35 bg-surface px-3 py-2 text-xs">
                      <div className="flex items-center gap-2.5 min-w-0">
                        {st.selectedHit.coverUrl && (
                          <img
                            src={st.selectedHit.coverUrl}
                            alt=""
                            className="h-10 w-7 rounded object-cover shrink-0 border border-border/50"
                          />
                        )}
                        <div className="min-w-0">
                          <div className="font-medium truncate">
                            → {st.selectedHit.title}
                          </div>
                          <div className="text-[11px] text-muted flex items-center gap-1.5">
                            <span>AniList #{st.selectedHit.remoteId}</span>
                            {st.selectedHit.publishingType && (
                              <span>· {st.selectedHit.publishingType}</span>
                            )}
                            {st.selectedHit.startDate && (
                              <span>· {st.selectedHit.startDate}</span>
                            )}
                            {st.selectedHit.totalChapters && (
                              <span>· {st.selectedHit.totalChapters} ch</span>
                            )}
                          </div>
                        </div>
                      </div>
                      <button
                        type="button"
                        disabled={bindingId !== null || binding}
                        onClick={() => handleBindSingle(entry, st.selectedHit!)}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent text-accent-fg font-semibold cursor-pointer disabled:opacity-45"
                      >
                        {bindingId === entry.id ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Check className="h-3 w-3" />
                        )}
                        Track Now
                      </button>
                    </div>
                  )}

                  {/* Inline Alternate-Name / AniList URL Search + Candidates */}
                  {!ignored && st.showSearch && st.status !== "bound" && (
                    <div className="space-y-2.5 pt-1 border-t border-border/60">
                      <form
                        onSubmit={(e) => {
                          e.preventDefault();
                          void searchOne(entry, st.customQuery);
                        }}
                        className="flex flex-wrap gap-2"
                      >
                        <input
                          type="text"
                          value={st.customQuery}
                          onChange={(e) =>
                            setRows((prev) => ({
                              ...prev,
                              [entry.id]: { ...st, customQuery: e.target.value },
                            }))
                          }
                          placeholder="Search alternate title (Romaji/English/JP) or paste AniList URL / ID…"
                          className="flex-1 min-w-0 rounded-lg border border-border bg-surface px-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                        />
                        <button
                          type="submit"
                          disabled={st.status === "searching" || !st.customQuery.trim()}
                          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-accent-fg text-xs font-semibold cursor-pointer disabled:opacity-45"
                        >
                          {st.status === "searching" ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Search className="h-3.5 w-3.5" />
                          )}
                          Search
                        </button>
                      </form>

                      {st.error && (
                        <div className="text-[11px] text-danger">{st.error}</div>
                      )}

                      {st.status === "not_found" && (
                        <div className="text-[11px] text-muted">
                          No results on AniList for “{st.customQuery}”. Try an alternate
                          title, paste the manga’s AniList URL (e.g.{" "}
                          <code>https://anilist.co/manga/30002</code>), or click{" "}
                          <strong>Not on AniList</strong> to skip it.
                        </div>
                      )}

                      {st.hits.length > 0 && (
                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 max-h-60 overflow-y-auto app-scroll-area pr-0.5">
                          {st.hits.slice(0, 8).map((hit) => {
                            const isPicked = st.selectedHit?.remoteId === hit.remoteId;
                            return (
                              <div
                                key={hit.remoteId}
                                className={`rounded-lg border p-2 flex items-center justify-between gap-2 text-xs transition-colors ${
                                  isPicked
                                    ? "border-accent bg-accent/12"
                                    : "border-border bg-surface hover:border-accent/50"
                                }`}
                              >
                                <div className="flex items-center gap-2 min-w-0">
                                  {hit.coverUrl ? (
                                    <img
                                      src={hit.coverUrl}
                                      alt=""
                                      className="h-11 w-8 rounded object-cover shrink-0 border border-border/50"
                                    />
                                  ) : (
                                    <div className="h-11 w-8 rounded bg-window border border-border shrink-0" />
                                  )}
                                  <div className="min-w-0">
                                    <div className="font-medium leading-snug line-clamp-2">
                                      {hit.title}
                                    </div>
                                    <div className="text-[10px] text-muted flex flex-wrap items-center gap-1 mt-0.5">
                                      <span>#{hit.remoteId}</span>
                                      {hit.publishingType && (
                                        <span>· {hit.publishingType}</span>
                                      )}
                                      {hit.startDate && <span>· {hit.startDate}</span>}
                                      {hit.totalChapters && (
                                        <span>· {hit.totalChapters} ch</span>
                                      )}
                                    </div>
                                  </div>
                                </div>

                                <div className="flex flex-col items-end gap-1 shrink-0">
                                  <button
                                    type="button"
                                    disabled={bindingId !== null || binding}
                                    onClick={() => {
                                      if (isSingle) {
                                        void handleBindSingle(entry, hit);
                                      } else {
                                        setRows((prev) => ({
                                          ...prev,
                                          [entry.id]: {
                                            ...st,
                                            selectedHit: hit,
                                            checked: true,
                                            status: "matched",
                                            showSearch: false,
                                          },
                                        }));
                                      }
                                    }}
                                    className="px-2.5 py-1 rounded-md bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer disabled:opacity-45"
                                  >
                                    {bindingId === entry.id ? (
                                      <Loader2 className="h-3 w-3 animate-spin" />
                                    ) : isSingle ? (
                                      "Track"
                                    ) : isPicked ? (
                                      "Picked"
                                    ) : (
                                      "Select"
                                    )}
                                  </button>
                                  {hit.trackingUrl && (
                                    <button
                                      type="button"
                                      onClick={() =>
                                        api
                                          .openExternalUrl(hit.trackingUrl!)
                                          .catch(() => {})
                                      }
                                      className="inline-flex items-center gap-0.5 text-[10px] text-muted hover:text-accent cursor-pointer"
                                      title="Open on AniList"
                                    >
                                      AniList <ExternalLink className="h-2.5 w-2.5" />
                                    </button>
                                  )}
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>

        {/* Footer (Bulk Mode) */}
        {!isSingle && (
          <div className="px-5 py-3.5 border-t border-border bg-header/40 flex flex-wrap items-center justify-between gap-3 text-xs shrink-0">
            <div className="text-muted">
              {bindProgress
                ? `Tracking ${bindProgress.done} / ${bindProgress.total} on AniList…`
                : `${selectedToBind.length} selected to track · ${untrackedActiveCount} untracked remaining`}
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={binding}
                onClick={() => {
                  cancelScanRef.current = true;
                  onClose();
                }}
                className="px-3.5 py-1.5 rounded-lg border border-border bg-surface text-muted hover:text-fg font-medium cursor-pointer disabled:opacity-45"
              >
                Close
              </button>
              <button
                type="button"
                disabled={binding || scanning || selectedToBind.length === 0}
                onClick={handleBindSelected}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-accent text-accent-fg font-semibold cursor-pointer hover:opacity-92 disabled:opacity-45"
              >
                {binding ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <RefreshCw className="h-3.5 w-3.5" />
                )}
                Track Selected ({selectedToBind.length})
              </button>
            </div>
          </div>
        )}
      </div>
    </div>,
    document.body
  );
}
