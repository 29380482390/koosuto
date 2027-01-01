import { useEffect, useRef, useState } from "react";
import {
  X,
  Sparkles,
  Loader2,
  CheckCircle2,
  AlertCircle,
  Link2,
  CheckSquare,
  Square,
} from "lucide-react";
import {
  api,
  type LibraryEntry,
  type SourceMatchCandidate,
} from "@/api/commands";
import { pickEntryTitle } from "@/presets";
import { CoverImage } from "@/components/CoverImage";
import { ThemedSelect } from "@/components/ThemedSelect";

interface MatchRow {
  entry: LibraryEntry;
  status: "pending" | "searching" | "matched" | "none" | "error";
  candidates: SourceMatchCandidate[];
  selectedIdx: number;
  checked: boolean;
  error?: string;
}

interface AutoMatchModalProps {
  open: boolean;
  unboundEntries: LibraryEntry[];
  titleLanguage?: string;
  onClose: () => void;
  onCompleted: () => Promise<void>;
}

export function AutoMatchModal({
  open,
  unboundEntries,
  titleLanguage = "english",
  onClose,
  onCompleted,
}: AutoMatchModalProps) {
  const [rows, setRows] = useState<MatchRow[]>([]);
  const [running, setRunning] = useState(false);
  const [binding, setBinding] = useState(false);
  const [doneCount, setDoneCount] = useState(0);
  const cancelRef = useRef(false);

  useEffect(() => {
    if (!open) return;
    cancelRef.current = false;
    const initial: MatchRow[] = unboundEntries.map((entry) => ({
      entry,
      status: "pending",
      candidates: [],
      selectedIdx: 0,
      checked: false,
    }));
    setRows(initial);
    setDoneCount(0);
    setRunning(true);

    // Bounded 3-at-a-time parallel scan so we stay fast without overloading extensions
    const runBatch = async () => {
      let cursor = 0;
      const concurrency = 3;

      const worker = async () => {
        while (!cancelRef.current) {
          const idx = cursor++;
          if (idx >= unboundEntries.length) break;
          const entry = unboundEntries[idx];

          setRows((prev) =>
            prev.map((r, i) => (i === idx ? { ...r, status: "searching" } : r))
          );

          try {
            const cands = await api.searchSourcesForEntry(entry.id, null);
            if (cancelRef.current) break;
            const top = cands.slice(0, 6);
            const hasStrong = top.length > 0 && top[0].similarityScore >= 0.65;
            setRows((prev) =>
              prev.map((r, i) =>
                i === idx
                  ? {
                      ...r,
                      status: top.length > 0 ? "matched" : "none",
                      candidates: top,
                      selectedIdx: 0,
                      checked: hasStrong,
                    }
                  : r
              )
            );
          } catch (err) {
            if (cancelRef.current) break;
            setRows((prev) =>
              prev.map((r, i) =>
                i === idx
                  ? { ...r, status: "error", error: String(err) }
                  : r
              )
            );
          } finally {
            setDoneCount((c) => c + 1);
          }
        }
      };

      await Promise.all(
        Array.from({ length: Math.min(concurrency, unboundEntries.length) }, () =>
          worker()
        )
      );
      if (!cancelRef.current) {
        setRunning(false);
      }
    };

    runBatch();

    return () => {
      cancelRef.current = true;
    };
  }, [open, unboundEntries]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const selectedRows = rows.filter(
    (r) => r.checked && r.candidates[r.selectedIdx]
  );

  const handleBindSelected = async () => {
    if (selectedRows.length === 0) return;
    setBinding(true);
    try {
      for (const row of selectedRows) {
        const cand = row.candidates[row.selectedIdx];
        if (!cand) continue;
        await api.bindMangaSource(row.entry.id, {
          providerType: cand.providerType,
          sourceId: cand.sourceId,
          sourceName: cand.sourceName,
          mangaId: cand.mangaId,
          mangaUrl: cand.mangaUrl,
          mangaTitle: cand.mangaTitle,
          boundAt: new Date().toISOString(),
        });
      }
      await onCompleted();
      onClose();
    } finally {
      setBinding(false);
    }
  };

  const progressPct =
    rows.length > 0 ? Math.round((doneCount / rows.length) * 100) : 0;

  return (
    <div
      onClick={onClose}
      className="animate-modal-backdrop fixed inset-0 z-50 bg-black/70 backdrop-blur-xs flex items-center justify-center p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="animate-modal-surface w-full max-w-3xl max-h-[86vh] rounded-2xl border border-border bg-window text-fg shadow-2xl flex flex-col overflow-hidden"
      >
        {/* Header */}
        <div className="px-5 py-4 border-b border-border/80 bg-header flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-2.5">
            <Sparkles className="h-4 w-4 text-accent" />
            <h2 className="text-base font-bold tracking-tight">
              Auto-Match Unbound ({doneCount} / {rows.length})
            </h2>
          </div>
          <button
            onClick={onClose}
            className="btn-surface p-2 rounded-full bg-window/70 text-muted hover:text-fg cursor-pointer"
            title="Close (Esc)"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Live Scan Progress Bar */}
        {running && (
          <div className="h-1 w-full bg-surface overflow-hidden shrink-0">
            <div
              className="h-full bg-accent transition-all duration-300"
              style={{ width: `${Math.max(6, progressPct)}%` }}
            />
          </div>
        )}

        {/* Match List */}
        <div className="flex-1 overflow-y-auto p-4 space-y-2.5">
          {rows.map((row, idx) => {
            const title = pickEntryTitle(row.entry, titleLanguage);
            const activeCand = row.candidates[row.selectedIdx];
            return (
              <div
                key={row.entry.id}
                className="surface-card rounded-xl p-3 flex flex-wrap sm:flex-nowrap items-center gap-3"
              >
                <button
                  disabled={!activeCand}
                  onClick={() =>
                    setRows((prev) =>
                      prev.map((r, i) =>
                        i === idx ? { ...r, checked: !r.checked } : r
                      )
                    )
                  }
                  className="p-1 text-accent cursor-pointer disabled:opacity-30 shrink-0"
                  title={row.checked && activeCand ? "Deselect" : "Select to bind"}
                >
                  {row.checked && activeCand ? (
                    <CheckSquare className="h-4 w-4" />
                  ) : (
                    <Square className="h-4 w-4 text-muted" />
                  )}
                </button>

                <div className="h-14 w-10 rounded-lg overflow-hidden shrink-0">
                  <CoverImage
                    src={row.entry.coverUrl}
                    alt={title}
                    className="h-full w-full"
                  />
                </div>

                <div className="min-w-0 flex-1 space-y-1">
                  <div className="text-xs font-semibold truncate">{title}</div>
                  {row.status === "pending" && (
                    <div className="text-[11px] text-muted">Queued…</div>
                  )}
                  {row.status === "searching" && (
                    <div className="text-[11px] text-accent inline-flex items-center gap-1.5">
                      <Loader2 className="h-3 w-3 animate-spin" />
                      Searching installed extensions…
                    </div>
                  )}
                  {row.status === "none" && (
                    <div className="text-[11px] text-muted">
                      No matching source found
                    </div>
                  )}
                  {row.status === "error" && (
                    <div className="text-[11px] text-danger inline-flex items-center gap-1">
                      <AlertCircle className="h-3 w-3" /> {row.error}
                    </div>
                  )}
                  {row.status === "matched" && activeCand && (
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-muted">
                      <span className="text-fg font-medium">
                        {activeCand.sourceName}
                      </span>
                      <span>·</span>
                      <span className="truncate max-w-[200px]">
                        {activeCand.mangaTitle}
                      </span>
                      <span>·</span>
                      <span className="tabular-nums text-accent font-medium">
                        {Math.round(activeCand.similarityScore * 100)}%
                      </span>
                      {activeCand.latestChapter !== null && (
                        <span>· Ch. {activeCand.latestChapter}</span>
                      )}
                    </div>
                  )}
                </div>

                {row.status === "matched" && row.candidates.length > 1 && (
                  <ThemedSelect
                    size="sm"
                    align="right"
                    className="w-44 shrink-0"
                    buttonClassName="!bg-window"
                    value={String(row.selectedIdx)}
                    onChange={(v) =>
                      setRows((prev) =>
                        prev.map((r, i) =>
                          i === idx
                            ? { ...r, selectedIdx: Number(v), checked: true }
                            : r
                        )
                      )
                    }
                    options={row.candidates.map((c, ci) => ({
                      value: String(ci),
                      label: `${c.sourceName} (${
                        c.latestChapter !== null ? `Ch. ${c.latestChapter}` : "?"
                      })`,
                    }))}
                  />
                )}
              </div>
            );
          })}
        </div>

        {/* Footer */}
        <div className="px-5 py-3.5 border-t border-border/80 bg-header/60 flex flex-wrap items-center justify-between gap-3 shrink-0">
          <div className="text-xs text-muted">
            {running ? (
              <span className="inline-flex items-center gap-1.5">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
                Scanning unbound titles…
              </span>
            ) : (
              <span className="inline-flex items-center gap-1.5">
                <CheckCircle2 className="h-3.5 w-3.5 text-success" />
                Ready · {selectedRows.length} selected to bind
              </span>
            )}
          </div>

          <div className="pill-group">
            <button
              onClick={onClose}
              className="pill-btn px-4 py-2 bg-surface text-xs font-medium cursor-pointer"
            >
              Cancel
            </button>
            <button
              onClick={handleBindSelected}
              disabled={binding || selectedRows.length === 0}
              className="pill-btn inline-flex items-center gap-1.5 px-4 py-2 bg-accent text-accent-fg !border-accent text-xs font-semibold cursor-pointer disabled:opacity-45"
            >
              {binding ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Link2 className="h-3.5 w-3.5" />
              )}
              Bind Selected ({selectedRows.length})
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
