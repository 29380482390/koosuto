import { useEffect, useMemo, useState, useCallback } from "react";
import {
  Search,
  Plus,
  Flame,
  Clock,
  ChevronLeft,
  ChevronRight,
  Loader2,
  X,
  CheckCircle2,
  Link2,
  HardDrive,
  ArrowLeft,
  Globe,
  RefreshCw,
} from "lucide-react";
import {
  api,
  type AniListSearchHit,
  type EngineStatus,
  type RemoteManga,
  type SourceInfo,
} from "@/api/commands";
import { ThemedSelect } from "@/components/ThemedSelect";
import { CoverImage } from "@/components/CoverImage";

interface BrowseViewProps {
  engine: EngineStatus | null;
  onLibraryChanged: () => Promise<void>;
}

export function BrowseView({ engine, onLibraryChanged }: BrowseViewProps) {
  const [sources, setSources] = useState<SourceInfo[]>([]);
  const [sourcesLoading, setSourcesLoading] = useState(true);
  const [sourceSearch, setSourceSearch] = useState("");
  const [langFilter, setLangFilter] = useState("all");
  const [selectedSource, setSelectedSource] = useState<SourceInfo | null>(null);

  const [browseMode, setBrowseMode] = useState<"popular" | "latest" | "search">(
    "popular"
  );
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(1);
  const [items, setItems] = useState<RemoteManga[]>([]);
  const [hasNextPage, setHasNextPage] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Add-to-Library + AniList matcher dialog state
  const [addingManga, setAddingManga] = useState<RemoteManga | null>(null);
  const [anilistHits, setAnilistHits] = useState<AniListSearchHit[]>([]);
  const [anilistQuery, setAnilistQuery] = useState("");
  const [anilistSearching, setAnilistSearching] = useState(false);
  const [initialStatus, setInitialStatus] = useState("PLANNING");
  const [toast, setToast] = useState<string | null>(null);

  const loadSources = useCallback(async () => {
    setSourcesLoading(true);
    try {
      const list = await api.listInstalledSources();
      setSources(list);
    } catch (e) {
      setError(String(e));
    } finally {
      setSourcesLoading(false);
    }
  }, []);

  useEffect(() => {
    loadSources();
  }, [engine?.state, loadSources]);

  const languages = useMemo(() => {
    const set = new Set<string>();
    sources.forEach((s) => set.add(s.lang));
    return Array.from(set).sort();
  }, [sources]);

  const filteredSources = useMemo(() => {
    const q = sourceSearch.trim().toLowerCase();
    return sources.filter((s) => {
      if (langFilter !== "all" && s.lang !== langFilter) return false;
      if (q && !s.name.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [sources, sourceSearch, langFilter]);

  const loadBrowsePage = useCallback(
    async (
      source: SourceInfo,
      mode: "popular" | "latest" | "search",
      q: string,
      p: number
    ) => {
      setLoading(true);
      setError(null);
      try {
        const res = await api.browseSourceManga(
          source.id,
          mode,
          mode === "search" ? q : null,
          p
        );
        setItems(res.items);
        setHasNextPage(res.hasNextPage);
      } catch (err) {
        setError(String(err));
      } finally {
        setLoading(false);
      }
    },
    []
  );

  useEffect(() => {
    if (!selectedSource) return;
    if (browseMode === "search" && !query.trim()) return;
    loadBrowsePage(selectedSource, browseMode, query, page);
  }, [selectedSource, browseMode, page, loadBrowsePage]);

  // Close Add dialog on Escape
  useEffect(() => {
    if (!addingManga) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setAddingManga(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [addingManga]);

  const openAddDialog = async (manga: RemoteManga) => {
    setAddingManga(manga);
    setAnilistQuery(manga.title);
    setAnilistHits([]);
    setAnilistSearching(true);
    try {
      const hits = await api.searchAnilistManga(manga.title);
      setAnilistHits(hits);
    } catch {
      // ignore — user can still refine query or save local
    } finally {
      setAnilistSearching(false);
    }
  };

  const handleConfirmAdd = async (anilistHit: AniListSearchHit | null) => {
    if (!addingManga || !selectedSource) return;
    try {
      await api.addRemoteMangaToLibrary(
        addingManga,
        selectedSource.name,
        anilistHit,
        initialStatus
      );
      await onLibraryChanged();
      setToast(
        anilistHit
          ? `Added "${anilistHit.titleEnglish || anilistHit.titleRomaji}" to Library + AniList (${selectedSource.name}).`
          : `Added "${addingManga.title}" as Local / Untracked.`
      );
      setAddingManga(null);
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <div className="space-y-4">
      {toast && (
        <div className="flex items-center justify-between gap-2 rounded-md border border-success/40 bg-success/10 px-3 py-2 text-xs">
          <span className="flex items-center gap-1.5">
            <CheckCircle2 className="h-3.5 w-3.5 text-success" />
            {toast}
          </span>
          <button
            onClick={() => setToast(null)}
            className="text-muted hover:text-fg cursor-pointer"
            title="Dismiss"
          >
            ×
          </button>
        </div>
      )}

      {error && (
        <div className="rounded-md border border-danger/40 bg-danger/10 p-2.5 text-xs text-danger">
          {error}
        </div>
      )}

      {!selectedSource ? (
        /* Level 1: Visual Grid of Available Sources */
        <div className="space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-4">
            <h1
              className="text-2xl font-bold tracking-tight"
              title="Pick an installed source to browse Popular, Latest, or Search and add to AniList or Local Library"
            >
              Browse Sources
            </h1>
            <div className="flex flex-wrap items-center gap-2.5">
              <div className="relative">
                <Search className="h-4 w-4 text-muted absolute left-3.5 top-1/2 -translate-y-1/2 pointer-events-none" />
                <input
                  type="text"
                  value={sourceSearch}
                  onChange={(e) => setSourceSearch(e.target.value)}
                  placeholder="Filter sources..."
                  className="h-9 w-52 rounded-full border border-border/80 bg-surface pl-9.5 pr-8 text-[13px] text-fg focus:outline-none focus:border-accent/70 transition-colors"
                />
                {sourceSearch && (
                  <button
                    type="button"
                    onClick={() => setSourceSearch("")}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 p-0.5 rounded-full text-muted hover:text-fg cursor-pointer"
                    title="Clear filter"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
              {languages.length > 1 && (
                <ThemedSelect
                  value={langFilter}
                  onChange={setLangFilter}
                  align="right"
                  options={[
                    { value: "all", label: `All (${sources.length})` },
                    ...languages.map((lang) => ({
                      value: lang,
                      label: lang.toUpperCase(),
                    })),
                  ]}
                />
              )}
              <button
                onClick={loadSources}
                className="btn-surface h-9 w-9 inline-flex items-center justify-center rounded-full bg-surface text-muted hover:text-fg cursor-pointer"
                title="Refresh sources"
              >
                <RefreshCw
                  className={`h-4 w-4 ${sourcesLoading ? "animate-spin" : ""}`}
                />
              </button>
            </div>
          </div>

          {sourcesLoading && sources.length === 0 ? (
            <div className="py-16 flex items-center justify-center gap-2 text-xs text-muted">
              <Loader2 className="h-4 w-4 animate-spin text-accent" />
              Loading sources...
            </div>
          ) : filteredSources.length === 0 ? (
            <div className="rounded-xl border border-border bg-surface p-10 text-center space-y-2 text-xs text-muted">
              <div className="text-sm font-semibold text-fg">
                No sources installed yet
              </div>
              <p>
                Open the <strong>Extensions</strong> tab and click{" "}
                <strong>1-Click Setup &amp; Load Extensions</strong> to install
                sources, or drop local <code>.cbz</code> files into{" "}
                <code>./data/local/</code>.
              </p>
            </div>
          ) : (
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-3.5">
              {filteredSources.map((src) => {
                const isLocal = src.providerType === "local";
                return (
                  <button
                    key={src.id}
                    onClick={() => {
                      setSelectedSource(src);
                      setBrowseMode("popular");
                      setQuery("");
                      setPage(1);
                    }}
                    className="surface-card card-lift group rounded-xl p-4 text-left flex items-center gap-3.5 cursor-pointer"
                  >
                    {src.iconUrl ? (
                      <img
                        src={src.iconUrl}
                        alt=""
                        className="h-11 w-11 rounded-lg object-cover bg-window border border-border shrink-0"
                      />
                    ) : (
                      <div className="h-11 w-11 rounded-lg bg-accent/15 border border-accent/30 text-accent flex items-center justify-center shrink-0">
                        {isLocal ? (
                          <HardDrive className="h-5 w-5" />
                        ) : (
                          <Globe className="h-5 w-5" />
                        )}
                      </div>
                    )}

                    <div className="min-w-0 flex-1">
                      <div className="text-sm font-semibold truncate group-hover:text-accent transition-colors">
                        {src.name}
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5 mt-1 text-[10px]">
                        <span className="px-1.5 py-0.5 rounded bg-window border border-border uppercase font-medium text-muted">
                          {src.lang}
                        </span>
                        {src.supportsLatest && (
                          <span className="px-1.5 py-0.5 rounded bg-window text-muted">
                            Latest
                          </span>
                        )}
                        {src.isNsfw && (
                          <span className="px-1.5 py-0.5 rounded bg-danger/15 text-danger font-semibold">
                            18+
                          </span>
                        )}
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      ) : (
        /* Level 2: Selected Source Catalog */
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <button
                onClick={() => {
                  setSelectedSource(null);
                  setItems([]);
                }}
                className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-md border border-border bg-surface text-xs font-medium hover:border-accent cursor-pointer"
              >
                <ArrowLeft className="h-3.5 w-3.5" /> All Sources
              </button>
              <div>
                <h1 className="text-lg font-semibold leading-tight">
                  {selectedSource.name}
                </h1>
                <div className="text-[11px] text-muted uppercase">
                  {selectedSource.lang} · {selectedSource.providerType}
                </div>
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              onClick={() => {
                setBrowseMode("popular");
                setPage(1);
              }}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-medium border cursor-pointer ${
                browseMode === "popular"
                  ? "bg-accent text-accent-fg border-accent"
                  : "border-border bg-surface text-muted hover:text-fg"
              }`}
            >
              <Flame className="h-3.5 w-3.5" /> Popular
            </button>

            {selectedSource.supportsLatest && (
              <button
                onClick={() => {
                  setBrowseMode("latest");
                  setPage(1);
                }}
                className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-medium border cursor-pointer ${
                  browseMode === "latest"
                    ? "bg-accent text-accent-fg border-accent"
                    : "border-border bg-surface text-muted hover:text-fg"
                }`}
              >
                <Clock className="h-3.5 w-3.5" /> Latest
              </button>
            )}

            <form
              onSubmit={(e) => {
                e.preventDefault();
                if (!query.trim()) return;
                setBrowseMode("search");
                setPage(1);
                loadBrowsePage(selectedSource, "search", query, 1);
              }}
              className="flex-1 min-w-[200px] flex gap-2"
            >
              <div className="relative flex-1">
                <Search className="h-3.5 w-3.5 text-muted absolute left-2.5 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={`Search ${selectedSource.name}...`}
                  className="w-full rounded-md border border-border bg-surface pl-8 pr-3 py-1.5 text-xs text-fg focus:outline-none focus:border-accent"
                />
              </div>
              <button
                type="submit"
                className="px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium cursor-pointer"
              >
                Search
              </button>
            </form>
          </div>

          {loading ? (
            <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-5 min-[1960px]:grid-cols-6 gap-4.5">
              {Array.from({ length: 10 }).map((_, i) => (
                <div
                  key={i}
                  className="rounded-xl border border-border/60 bg-surface overflow-hidden"
                >
                  <div className="skeleton-shimmer aspect-[2/3] w-full" />
                  <div className="p-3 space-y-2">
                    <div className="skeleton-shimmer h-3.5 w-4/5 rounded" />
                    <div className="skeleton-shimmer h-8 w-full rounded-lg" />
                  </div>
                </div>
              ))}
            </div>
          ) : items.length === 0 ? (
            <div className="rounded-xl border border-border/80 bg-surface p-10 text-center space-y-1.5 text-xs text-muted">
              <div className="text-sm font-semibold text-fg">
                No titles found
              </div>
              <p>
                {browseMode === "search"
                  ? `No results on ${selectedSource.name} for "${query.trim()}". Try a shorter or alternate title.`
                  : `${selectedSource.name} returned no manga on this page.`}
              </p>
            </div>
          ) : (
            <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-5 min-[1960px]:grid-cols-6 gap-4.5">
              {items.map((manga) => (
                <div
                  key={manga.id}
                  className="surface-card card-lift rounded-xl overflow-hidden flex flex-col"
                >
                  <div className="relative aspect-[2/3] bg-window overflow-hidden">
                    <CoverImage
                      src={manga.thumbnailUrl}
                      alt={manga.title}
                      className="h-full w-full"
                    />
                  </div>
                  <div className="p-3 flex-1 flex flex-col justify-between gap-2.5">
                    <div className="text-[13px] font-semibold line-clamp-2 leading-snug">
                      {manga.title}
                    </div>
                    <button
                      onClick={() => openAddDialog(manga)}
                      className="w-full inline-flex items-center justify-center gap-1.5 px-2.5 py-2 rounded-lg bg-accent text-accent-fg text-xs font-semibold cursor-pointer hover:opacity-92 transition-opacity"
                    >
                      <Plus className="h-3.5 w-3.5" /> Add to Library
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {items.length > 0 && (
            <div className="flex items-center justify-center gap-3 pt-2">
              <button
                onClick={() => setPage((p) => Math.max(1, p - 1))}
                disabled={page <= 1 || loading}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md border border-border bg-surface text-xs cursor-pointer disabled:opacity-45"
              >
                <ChevronLeft className="h-3.5 w-3.5" /> Prev
              </button>
              <span className="text-xs text-muted">Page {page}</span>
              <button
                onClick={() => setPage((p) => p + 1)}
                disabled={!hasNextPage || loading}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md border border-border bg-surface text-xs cursor-pointer disabled:opacity-45"
              >
                Next <ChevronRight className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </div>
      )}

      {/* Add to Library + AniList Auto-Match Modal (Click outside closes!) */}
      {addingManga && (
        <div
          onClick={() => setAddingManga(null)}
          className="animate-modal-backdrop fixed inset-0 z-50 bg-black/65 backdrop-blur-xs flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="animate-modal-surface w-full max-w-2xl max-h-[85vh] rounded-xl border border-border bg-window text-fg shadow-2xl flex flex-col overflow-hidden"
          >
            <div className="flex items-center justify-between px-4 py-3 border-b border-border bg-header">
              <div className="min-w-0">
                <div className="text-sm font-semibold truncate">
                  Add &ldquo;{addingManga.title}&rdquo;
                </div>
                <div className="text-xs text-muted">
                  Link with AniList to track progress, or save as Local /
                  Untracked.
                </div>
              </div>
              <button
                onClick={() => setAddingManga(null)}
                className="p-1.5 rounded-full text-muted hover:text-fg hover:bg-surface cursor-pointer"
                title="Close (Esc)"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="p-4 space-y-3 overflow-y-auto flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <form
                  onSubmit={async (e) => {
                    e.preventDefault();
                    setAnilistSearching(true);
                    try {
                      setAnilistHits(
                        await api.searchAnilistManga(anilistQuery)
                      );
                    } finally {
                      setAnilistSearching(false);
                    }
                  }}
                  className="flex-1 flex gap-2"
                >
                  <input
                    type="text"
                    value={anilistQuery}
                    onChange={(e) => setAnilistQuery(e.target.value)}
                    className="flex-1 rounded-md border border-border bg-surface px-3 py-1.5 text-xs text-fg"
                  />
                  <button
                    type="submit"
                    className="px-3 py-1.5 rounded-md border border-border bg-surface text-xs font-medium cursor-pointer"
                  >
                    Search AniList
                  </button>
                </form>

                <ThemedSelect
                  size="sm"
                  align="right"
                  value={initialStatus}
                  onChange={setInitialStatus}
                  title="Initial library status"
                  options={[
                    { value: "CURRENT", label: "Reading" },
                    { value: "PLANNING", label: "Planning" },
                    { value: "PAUSED", label: "Paused" },
                    { value: "COMPLETED", label: "Completed" },
                  ]}
                />
              </div>

              <button
                onClick={() => handleConfirmAdd(null)}
                className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-md border border-border bg-surface hover:border-accent text-xs font-medium cursor-pointer"
              >
                <HardDrive className="h-3.5 w-3.5 text-muted" />
                Save as Local-Only / Untracked (Never sync to AniList)
              </button>

              {anilistSearching ? (
                <div className="py-8 flex items-center justify-center gap-2 text-xs text-muted">
                  <Loader2 className="h-4 w-4 animate-spin text-accent" />
                  Searching AniList...
                </div>
              ) : (
                <div className="divide-y divide-border rounded-lg border border-border bg-surface">
                  {anilistHits.map((hit) => (
                    <div
                      key={hit.anilistId}
                      className="p-2.5 flex items-center justify-between gap-3"
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        {hit.coverUrl && (
                          <img
                            src={hit.coverUrl}
                            alt=""
                            className="h-14 w-10 rounded object-cover shrink-0"
                          />
                        )}
                        <div className="min-w-0">
                          <div className="text-xs font-semibold truncate">
                            {hit.titleEnglish || hit.titleRomaji}
                          </div>
                          <div className="text-[11px] text-muted truncate">
                            {hit.titleRomaji}
                            {hit.chapters ? ` · ${hit.chapters} ch` : ""}
                            {hit.countryOfOrigin
                              ? ` · ${hit.countryOfOrigin}`
                              : ""}
                            {hit.isAdult ? " · 18+" : ""}
                          </div>
                        </div>
                      </div>
                      <button
                        onClick={() => handleConfirmAdd(hit)}
                        className="inline-flex items-center gap-1 px-3 py-1.5 rounded-md bg-accent text-accent-fg text-xs font-medium shrink-0 cursor-pointer"
                      >
                        <Link2 className="h-3.5 w-3.5" /> Bind &amp; Add
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
