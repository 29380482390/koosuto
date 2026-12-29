import { useMemo, useState } from "react";
import {
  ArrowLeftRight,
  CheckCircle2,
  Loader2,
  Sparkles,
  AlertTriangle,
} from "lucide-react";
import {
  api,
  type ExtensionHealthItem,
  type LibraryEntry,
  type SourceMatchCandidate,
} from "@/api/commands";
import { pickEntryTitle } from "@/presets";
import { ThemedSelect } from "@/components/ThemedSelect";

interface BulkMigrateCardProps {
  library: LibraryEntry[];
  extHealth: ExtensionHealthItem[];
  titleLanguage?: string;
  onLibraryChanged: () => Promise<void>;
}

interface MigrationProposal {
  entry: LibraryEntry;
  candidates: SourceMatchCandidate[];
  selectedIdx: number;
  checked: boolean;
}

export function BulkMigrateCard({
  library,
  extHealth,
  titleLanguage = "english",
  onLibraryChanged,
}: BulkMigrateCardProps) {
  const [sourceId, setSourceId] = useState<string>("");
  const [scanning, setScanning] = useState(false);
  const [migrating, setMigrating] = useState(false);
  const [progressMsg, setProgressMsg] = useState<string | null>(null);
  const [proposals, setProposals] = useState<MigrationProposal[]>([]);
  const [resultMsg, setResultMsg] = useState<string | null>(null);

  const boundSources = useMemo(() => {
    const map = new Map<
      string,
      { id: string; name: string; count: number; errors: number }
    >();
    const errMap = new Map(extHealth.map((h) => [h.sourceId, h.errorCount]));
    for (const e of library) {
      if (!e.binding || e.binding.providerType === "local") continue;
      const cur = map.get(e.binding.sourceId) ?? {
        id: e.binding.sourceId,
        name: e.binding.sourceName,
        count: 0,
        errors: errMap.get(e.binding.sourceId) ?? 0,
      };
      cur.count += 1;
      map.set(e.binding.sourceId, cur);
    }
    return Array.from(map.values()).sort(
      (a, b) => b.errors - a.errors || b.count - a.count
    );
  }, [library, extHealth]);

  const activeSourceId = sourceId || boundSources[0]?.id || "";
  const activeSource = boundSources.find((s) => s.id === activeSourceId);
  const affectedEntries = useMemo(
    () =>
      library.filter(
        (e) =>
          e.binding &&
          e.binding.providerType !== "local" &&
          e.binding.sourceId === activeSourceId
      ),
    [library, activeSourceId]
  );

  const handleScan = async () => {
    if (!activeSourceId || affectedEntries.length === 0) return;
    setScanning(true);
    setResultMsg(null);
    setProposals([]);
    const out: MigrationProposal[] = [];

    try {
      for (let i = 0; i < affectedEntries.length; i++) {
        const entry = affectedEntries[i];
        setProgressMsg(
          `Scanning ${i + 1}/${affectedEntries.length}: ${pickEntryTitle(entry, titleLanguage)}…`
        );
        try {
          const allCands = await api.searchSourcesForEntry(entry.id, null);
          // Exclude the broken/old source we are migrating away from
          const healthyCands = allCands.filter(
            (c) => c.sourceId !== activeSourceId
          );
          out.push({
            entry,
            candidates: healthyCands.slice(0, 6),
            selectedIdx: 0,
            checked: healthyCands.length > 0,
          });
        } catch {
          out.push({
            entry,
            candidates: [],
            selectedIdx: 0,
            checked: false,
          });
        }
      }
      setProposals(out);
      setProgressMsg(null);
    } finally {
      setScanning(false);
    }
  };

  const handleApplyMigration = async () => {
    const selected = proposals.filter(
      (p) => p.checked && p.candidates[p.selectedIdx]
    );
    if (selected.length === 0) return;
    setMigrating(true);
    let ok = 0;
    try {
      for (const p of selected) {
        const cand = p.candidates[p.selectedIdx];
        await api.bindMangaSource(p.entry.id, {
          providerType: cand.providerType,
          sourceId: cand.sourceId,
          sourceName: cand.sourceName,
          mangaId: cand.mangaId,
          mangaUrl: cand.mangaUrl,
          mangaTitle: cand.mangaTitle,
          boundAt: new Date().toISOString(),
        });
        ok += 1;
      }
      await onLibraryChanged();
      setProposals([]);
      setResultMsg(
        `Migrated ${ok} manga away from ${activeSource?.name ?? "source"} without losing progress or history.`
      );
    } finally {
      setMigrating(false);
    }
  };

  return (
    <section className="rounded-xl border border-border bg-surface p-4 space-y-3 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <ArrowLeftRight className="h-4 w-4 text-accent" />
          <div>
            <h2 className="text-sm font-semibold">
              Bulk Source Migration Wizard
            </h2>
            <p className="text-xs text-muted">
              If an extension shuts down or breaks, migrate all manga bound to
              it in one batch while preserving AniList progress &amp; history.
            </p>
          </div>
        </div>
      </div>

      {boundSources.length === 0 ? (
        <div className="text-xs text-muted">
          No manga are currently bound to online extensions.
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <ThemedSelect
            size="sm"
            className="min-w-[240px]"
            value={activeSourceId}
            onChange={(val) => {
              setSourceId(val);
              setProposals([]);
              setResultMsg(null);
            }}
            options={boundSources.map((s) => ({
              value: s.id,
              label: `${s.name} (${s.count} title${s.count === 1 ? "" : "s"})${s.errors > 0 ? ` · ${s.errors} err` : ""}`,
            }))}
          />
          <button
            disabled={scanning || migrating || affectedEntries.length === 0}
            onClick={handleScan}
            className="btn-surface inline-flex items-center gap-1.5 h-8 px-3 rounded-full bg-accent text-accent-fg !border-accent font-semibold cursor-pointer disabled:opacity-50"
          >
            {scanning ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Sparkles className="h-3.5 w-3.5" />
            )}
            Scan Replacements ({affectedEntries.length})
          </button>
        </div>
      )}

      {progressMsg && (
        <div className="text-xs text-muted flex items-center gap-2">
          <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
          {progressMsg}
        </div>
      )}

      {resultMsg && (
        <div className="rounded-lg border border-success/40 bg-success/10 px-3 py-2 text-xs text-success flex items-center gap-2">
          <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
          {resultMsg}
        </div>
      )}

      {proposals.length > 0 && (
        <div className="space-y-2.5">
          <div className="rounded-lg border border-border bg-window divide-y divide-border max-h-72 overflow-y-auto">
            {proposals.map((p, idx) => {
              const title = pickEntryTitle(p.entry, titleLanguage);
              const best = p.candidates[p.selectedIdx];
              return (
                <div
                  key={p.entry.id}
                  className="px-3 py-2.5 flex flex-wrap items-center justify-between gap-2"
                >
                  <label className="flex items-center gap-2 min-w-0 flex-1 cursor-pointer">
                    <input
                      type="checkbox"
                      disabled={p.candidates.length === 0}
                      checked={p.checked}
                      onChange={(e) =>
                        setProposals((prev) =>
                          prev.map((item, i) =>
                            i === idx
                              ? { ...item, checked: e.target.checked }
                              : item
                          )
                        )
                      }
                    />
                    <div className="min-w-0">
                      <div className="font-medium truncate">{title}</div>
                      <div className="text-[11px] text-muted">
                        Progress: Ch. {p.entry.progress}
                        {best?.latestChapter
                          ? ` · New latest: Ch. ${best.latestChapter}`
                          : ""}
                      </div>
                    </div>
                  </label>

                  {p.candidates.length === 0 ? (
                    <span className="inline-flex items-center gap-1 text-[11px] text-warning">
                      <AlertTriangle className="h-3 w-3" /> No replacement found
                    </span>
                  ) : (
                    <ThemedSelect
                      size="sm"
                      align="right"
                      value={String(p.selectedIdx)}
                      onChange={(val) =>
                        setProposals((prev) =>
                          prev.map((item, i) =>
                            i === idx
                              ? { ...item, selectedIdx: Number(val) }
                              : item
                          )
                        )
                      }
                      options={p.candidates.map((c, ci) => ({
                        value: String(ci),
                        label: `${c.sourceName}${c.latestChapter ? ` · Ch. ${c.latestChapter}` : ""}${c.hasNextUnread ? " ✓" : ""}`,
                      }))}
                    />
                  )}
                </div>
              );
            })}
          </div>

          <div className="flex items-center justify-between gap-2">
            <span className="text-[11px] text-muted">
              {proposals.filter((p) => p.checked).length} of {proposals.length}{" "}
              ready to migrate
            </span>
            <button
              disabled={
                migrating || proposals.filter((p) => p.checked).length === 0
              }
              onClick={handleApplyMigration}
              className="px-4 py-1.5 rounded-full bg-accent text-accent-fg font-semibold cursor-pointer disabled:opacity-45"
            >
              {migrating
                ? "Migrating…"
                : `Migrate ${proposals.filter((p) => p.checked).length} Selected`}
            </button>
          </div>
        </div>
      )}
    </section>
  );
}
