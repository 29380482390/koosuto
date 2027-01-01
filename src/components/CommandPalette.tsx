import { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  BookOpen,
  Compass,
  Puzzle,
  Download,
  Settings,
  BarChart3,
  EyeOff,
  Sparkles,
  LayoutGrid,
  RefreshCw,
  ArrowRight,
  Pin,
  Loader2,
  Plus,
  Globe,
  CheckCircle2,
} from "lucide-react";
import {
  api,
  type AppSettings,
  type GlobalSearchHit,
  type LibraryEntry,
} from "@/api/commands";
import { pickEntryTitle } from "@/presets";

interface CommandItem {
  id: string;
  group: "Library" | "Actions" | "Layouts" | "Navigate";
  title: string;
  subtitle?: string;
  coverUrl?: string | null;
  pinned?: boolean;
  icon?: typeof Search;
  keywords: string;
  run: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  initialQuery?: string;
  autoSearchExtensions?: boolean;
  entries: LibraryEntry[];
  settings: AppSettings | null;
  onClose: () => void;
  onSelectEntry: (entry: LibraryEntry) => void;
  onLibraryChanged: () => Promise<void>;
  onNavigate: (
    tab: "library" | "browse" | "extensions" | "downloads" | "settings"
  ) => void;
  onOpenStats: () => void;
  onCheckUpdates: () => void;
  onSyncAnilist: () => void;
  onToggleIncognito: () => void;
  onChangeLayout: (layout: AppSettings["libraryLayout"]) => void;
}

export function CommandPalette({
  open,
  initialQuery = "",
  autoSearchExtensions = false,
  entries,
  settings,
  onClose,
  onSelectEntry,
  onLibraryChanged,
  onNavigate,
  onOpenStats,
  onCheckUpdates,
  onSyncAnilist,
  onToggleIncognito,
  onChangeLayout,
}: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIdx, setActiveIdx] = useState(0);
  const [extSearching, setExtSearching] = useState(false);
  const [extResults, setExtResults] = useState<GlobalSearchHit[]>([]);
  const [extSearchedQuery, setExtSearchedQuery] = useState<string | null>(null);
  const [addingKey, setAddingKey] = useState<string | null>(null);
  const [addedKeys, setAddedKeys] = useState<Set<string>>(() => new Set());
  const [extError, setExtError] = useState<string | null>(null);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const titleLang = settings?.titleLanguage ?? "english";

  const runExtensionSearch = async (q: string) => {
    const clean = q.trim();
    if (clean.length < 2) return;
    setExtSearching(true);
    setExtError(null);
    setExtSearchedQuery(clean);
    try {
      const hits = await api.searchAllExtensions(clean);
      setExtResults(hits);
    } catch (e) {
      setExtError(String(e));
    } finally {
      setExtSearching(false);
    }
  };

  useEffect(() => {
    if (!open) return;
    setQuery(initialQuery);
    setActiveIdx(0);
    setExtResults([]);
    setExtSearchedQuery(null);
    setExtError(null);
    window.setTimeout(() => inputRef.current?.focus(), 20);
    if (autoSearchExtensions && initialQuery.trim().length >= 2) {
      runExtensionSearch(initialQuery);
    }
  }, [open, initialQuery, autoSearchExtensions]);

  const allItems = useMemo<CommandItem[]>(() => {
    const mangaItems: CommandItem[] = entries.map((entry) => {
      const display = pickEntryTitle(entry, titleLang);
      return {
        id: `entry:${entry.id}`,
        group: "Library",
        title: display,
        subtitle: `Ch. ${entry.progress}${
          entry.totalChapters ? ` / ${entry.totalChapters}` : ""
        } · ${entry.binding ? entry.binding.sourceName : "Unbound"}`,
        coverUrl: entry.coverUrl,
        pinned: entry.pinned,
        keywords: [
          display,
          entry.titleRomaji,
          entry.titleEnglish ?? "",
          entry.titleNative ?? "",
          ...entry.synonyms,
          entry.binding?.sourceName ?? "",
        ]
          .join(" ")
          .toLowerCase(),
        run: () => onSelectEntry(entry),
      };
    });

    const actionItems: CommandItem[] = [
      {
        id: "act:stats",
        group: "Actions",
        title: "Stats, History & Bookmarks",
        icon: BarChart3,
        keywords: "stats history bookmarks activity anilist timeline",
        run: onOpenStats,
      },
      {
        id: "act:updates",
        group: "Actions",
        title: "Check New Chapters",
        icon: Sparkles,
        keywords: "check new chapters updates refresh",
        run: onCheckUpdates,
      },
      {
        id: "act:sync",
        group: "Actions",
        title: "Sync library",
        icon: RefreshCw,
        keywords: "sync suwayomi anilist refresh pull flush",
        run: onSyncAnilist,
      },
      {
        id: "act:incognito",
        group: "Actions",
        title: settings?.incognitoMode
          ? "Disable Incognito"
          : "Enable Incognito",
        icon: EyeOff,
        keywords: "incognito private pause sync history",
        run: onToggleIncognito,
      },
    ];

    const layoutDefs: Array<[AppSettings["libraryLayout"], string]> = [
      ["poster", "Layout: Cover Wall"],
      ["detailed", "Layout: Wide Cards"],
      ["comfortable", "Layout: Visual Grid"],
      ["large", "Layout: Large Showcase"],
      ["compact", "Layout: Compact Shelf"],
      ["list", "Layout: List"],
    ];

    const layoutItems: CommandItem[] = layoutDefs.map(([id, label]) => ({
      id: `layout:${id}`,
      group: "Layouts",
      title: label,
      icon: LayoutGrid,
      keywords: `layout view ${label.toLowerCase()}`,
      run: () => {
        onNavigate("library");
        onChangeLayout(id);
      },
    }));

    const navItems: CommandItem[] = [
      {
        id: "nav:library",
        group: "Navigate",
        title: "Library",
        icon: BookOpen,
        keywords: "library home manga",
        run: () => onNavigate("library"),
      },
      {
        id: "nav:browse",
        group: "Navigate",
        title: "Browse Sources",
        icon: Compass,
        keywords: "browse sources search discover",
        run: () => onNavigate("browse"),
      },
      {
        id: "nav:extensions",
        group: "Navigate",
        title: "Extensions",
        icon: Puzzle,
        keywords: "extensions repos keiyoushi plugins install update",
        run: () => onNavigate("extensions"),
      },
      {
        id: "nav:downloads",
        group: "Navigate",
        title: "Downloads & Local",
        icon: Download,
        keywords: "downloads cbz cache local files queue",
        run: () => onNavigate("downloads"),
      },
      {
        id: "nav:settings",
        group: "Navigate",
        title: "Settings",
        icon: Settings,
        keywords: "settings preferences theme keybinds font scale",
        run: () => onNavigate("settings"),
      },
    ];

    return [...mangaItems, ...actionItems, ...layoutItems, ...navItems];
  }, [
    entries,
    titleLang,
    settings?.incognitoMode,
    onSelectEntry,
    onOpenStats,
    onCheckUpdates,
    onSyncAnilist,
    onToggleIncognito,
    onChangeLayout,
    onNavigate,
  ]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) {
      return [
        ...allItems.filter((i) => i.group === "Library").slice(0, 6),
        ...allItems.filter((i) => i.group === "Actions"),
        ...allItems.filter((i) => i.group === "Navigate").slice(0, 4),
      ];
    }
    const terms = q.split(/\s+/).filter(Boolean);
    return allItems
      .filter((item) => terms.every((t) => item.keywords.includes(t)))
      .slice(0, 16);
  }, [allItems, query]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIdx((i) => {
          const next = Math.min(Math.max(0, filtered.length - 1), i + 1);
          listRef.current
            ?.querySelector<HTMLElement>(`[data-cmd-idx="${next}"]`)
            ?.scrollIntoView({ block: "nearest" });
          return next;
        });
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIdx((i) => {
          const next = Math.max(0, i - 1);
          listRef.current
            ?.querySelector<HTMLElement>(`[data-cmd-idx="${next}"]`)
            ?.scrollIntoView({ block: "nearest" });
          return next;
        });
      } else if (e.key === "Enter") {
        e.preventDefault();
        const item = filtered[activeIdx];
        if (item) {
          onClose();
          item.run();
        } else if (query.trim().length >= 2) {
          runExtensionSearch(query);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, filtered, activeIdx, query, onClose]);

  const handleQuickAddHit = async (hit: GlobalSearchHit, matchAnilist: boolean) => {
    const key = `${hit.sourceId}:${hit.manga.id}`;
    setAddingKey(key);
    setExtError(null);
    try {
      let anilistHit = null;
      if (matchAnilist) {
        const alHits = await api
          .searchAnilistManga(hit.manga.title)
          .catch(() => []);
        anilistHit = alHits[0] ?? null;
      }
      await api.addRemoteMangaToLibrary(
        hit.manga,
        hit.sourceName,
        anilistHit,
        "PLANNING"
      );
      await onLibraryChanged();
      setAddedKeys((prev) => new Set(prev).add(key));
    } catch (e) {
      setExtError(String(e));
    } finally {
      setAddingKey(null);
    }
  };

  if (!open) return null;

  const trimmedQ = query.trim();

  return (
    <div
      onClick={onClose}
      className="animate-modal-backdrop fixed inset-0 z-50 bg-black/65 backdrop-blur-xs flex items-start justify-center pt-[10vh] px-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="animate-modal-surface w-full max-w-2xl rounded-2xl border border-border bg-surface text-fg shadow-2xl overflow-hidden flex flex-col"
      >
        <div className="flex items-center gap-3 px-4 py-3.5 border-b border-border/80 bg-header/60">
          <Search className="h-4 w-4 text-accent shrink-0" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search library, extensions, or commands…"
            className="flex-1 bg-transparent text-sm text-fg placeholder:text-muted focus:outline-none"
          />
          {trimmedQ.length >= 2 && (
            <button
              onClick={() => runExtensionSearch(trimmedQ)}
              disabled={extSearching}
              className="inline-flex items-center gap-1.5 px-2.5 sm:px-3 py-1 rounded-full bg-accent text-accent-fg text-xs font-semibold cursor-pointer disabled:opacity-50 shrink-0"
              title="Search all installed extensions for this title"
            >
              {extSearching ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Globe className="h-3.5 w-3.5" />
              )}
              <span className="hidden sm:inline">Search Extensions</span>
            </button>
          )}
          <kbd className="px-1.5 py-0.5 rounded bg-window border border-border/80 text-[10px] font-mono text-muted">
            ESC
          </kbd>
        </div>

        <div ref={listRef} className="max-h-[62vh] overflow-y-auto p-2 space-y-2">
          {/* Library & Command Matches */}
          {filtered.length > 0 && (
            <div className="space-y-0.5">
              {filtered.map((item, idx) => {
                const active = idx === activeIdx;
                const Icon = item.icon;
                return (
                  <button
                    key={item.id}
                    data-cmd-idx={idx}
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={() => {
                      onClose();
                      item.run();
                    }}
                    className={`w-full px-3 py-2 rounded-xl flex items-center gap-3 text-left cursor-pointer transition-colors ${
                      active ? "bg-accent/18 text-fg" : "hover:bg-window/70"
                    }`}
                  >
                    {item.coverUrl ? (
                      <img
                        src={item.coverUrl}
                        alt=""
                        className="h-9 w-6 rounded object-cover shrink-0"
                      />
                    ) : Icon ? (
                      <div
                        className={`h-8 w-8 rounded-lg flex items-center justify-center shrink-0 ${
                          active
                            ? "bg-accent text-accent-fg"
                            : "bg-window text-muted"
                        }`}
                      >
                        <Icon className="h-4 w-4" />
                      </div>
                    ) : (
                      <div className="h-9 w-6 rounded bg-window shrink-0" />
                    )}

                    <div className="min-w-0 flex-1">
                      <div className="text-[13px] font-medium truncate flex items-center gap-1.5">
                        <span className="truncate">{item.title}</span>
                        {item.pinned && (
                          <Pin className="h-3 w-3 text-accent shrink-0" />
                        )}
                      </div>
                      {item.subtitle && (
                        <div className="text-[11px] text-muted truncate">
                          {item.subtitle}
                        </div>
                      )}
                    </div>

                    <span className="text-[10px] uppercase tracking-wider text-muted/80 px-1.5 py-0.5 rounded bg-window shrink-0">
                      {item.group}
                    </span>
                    {active && (
                      <ArrowRight className="h-3.5 w-3.5 text-accent shrink-0" />
                    )}
                  </button>
                );
              })}
            </div>
          )}

          {/* Fallback prompt when nothing in Library matched */}
          {filtered.length === 0 && trimmedQ.length >= 2 && !extSearching && extSearchedQuery !== trimmedQ && (
            <div className="py-6 px-4 text-center space-y-3">
              <div className="text-xs text-muted">
                No matches in your library for &ldquo;{trimmedQ}&rdquo;.
              </div>
              <button
                onClick={() => runExtensionSearch(trimmedQ)}
                className="inline-flex items-center gap-2 px-4 py-2 rounded-full bg-accent text-accent-fg text-xs font-semibold cursor-pointer"
              >
                <Globe className="h-3.5 w-3.5" />
                Search Installed Extensions for &ldquo;{trimmedQ}&rdquo;
              </button>
            </div>
          )}

          {extError && (
            <div className="mx-2 rounded-lg border border-danger/40 bg-danger/10 px-3 py-2 text-xs text-danger">
              {extError}
            </div>
          )}

          {/* Cross-Extension Discovery Results */}
          {extSearching && (
            <div className="py-6 flex items-center justify-center gap-2 text-xs text-muted">
              <Loader2 className="h-4 w-4 animate-spin text-accent" />
              Searching installed extensions…
            </div>
          )}

          {!extSearching && extSearchedQuery && (
            <div className="border-t border-border/70 pt-2.5 px-1 space-y-2">
              <div className="px-2 text-[11px] font-semibold uppercase tracking-wider text-muted flex items-center justify-between">
                <span>
                  Extensions · &ldquo;{extSearchedQuery}&rdquo; ({extResults.length})
                </span>
              </div>
              {extResults.length === 0 ? (
                <div className="px-2 py-4 text-center text-xs text-muted">
                  No manga found across installed extensions.
                </div>
              ) : (
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  {extResults.map((hit) => {
                    const key = `${hit.sourceId}:${hit.manga.id}`;
                    const busy = addingKey === key;
                    const added = addedKeys.has(key);
                    return (
                      <div
                        key={key}
                        className="rounded-xl border border-border/75 bg-window p-2.5 flex items-center gap-2.5"
                      >
                        {hit.manga.thumbnailUrl ? (
                          <img
                            src={hit.manga.thumbnailUrl}
                            alt=""
                            className="h-14 w-10 rounded-md object-cover shrink-0"
                          />
                        ) : (
                          <div className="h-14 w-10 rounded-md bg-surface shrink-0" />
                        )}
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="text-xs font-semibold line-clamp-2 leading-snug">
                            {hit.manga.title}
                          </div>
                          <div className="text-[11px] text-muted truncate">
                            {hit.sourceName} · {hit.sourceLang.toUpperCase()}
                          </div>
                        </div>
                        {added ? (
                          <span className="inline-flex items-center gap-1 px-2 py-1 rounded-full bg-success/15 text-success text-[11px] font-semibold shrink-0">
                            <CheckCircle2 className="h-3 w-3" /> Added
                          </span>
                        ) : (
                          <div className="pill-group shrink-0">
                            <button
                              onClick={() => handleQuickAddHit(hit, true)}
                              disabled={busy}
                              className="pill-btn px-2.5 py-1.5 bg-accent text-accent-fg !border-accent text-[11px] font-semibold inline-flex items-center gap-1 cursor-pointer disabled:opacity-50"
                              title="Add to Library & auto-match AniList"
                            >
                              {busy ? (
                                <Loader2 className="h-3 w-3 animate-spin" />
                              ) : (
                                <Plus className="h-3 w-3" />
                              )}
                              Add
                            </button>
                            <button
                              onClick={() => handleQuickAddHit(hit, false)}
                              disabled={busy}
                              className="pill-btn px-2 py-1.5 bg-surface text-muted hover:text-fg text-[11px] cursor-pointer disabled:opacity-50"
                              title="Add as Local / Untracked only"
                            >
                              Local
                            </button>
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

        <div className="px-4 py-2 border-t border-border/70 bg-window/50 flex items-center justify-between text-[11px] text-muted">
          <span>↑↓ Navigate · Enter Open / Search Extensions</span>
          <span>Ctrl+K</span>
        </div>
      </div>
    </div>
  );
}
