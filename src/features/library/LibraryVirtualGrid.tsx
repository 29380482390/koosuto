import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  AlertTriangle,
  BookOpen,
  CheckSquare,
  Globe,
  Link2,
  Lock,
  Pin,
  Play,
  Sparkles,
  Square,
  Star,
} from "lucide-react";
import type {
  AppSettings,
  ExtensionHealthItem,
  LibraryEntry,
  UpdateFeedItem,
} from "@/api/commands";
import { pickEntryTitle } from "@/presets";
import { CoverImage } from "@/components/CoverImage";
import { useFlipLayout } from "@/hooks/useFlipLayout";
import { canIncrement, progressPercent } from "./progress";
import {
  estimateLibraryRowStride,
  getLibraryCoverUrl,
  getLibraryGridColumns,
  getLibraryGridGapPx,
  type LibraryLayoutMode,
} from "./virtualWindow";

export interface LibraryGridActions {
  onEntryClick: (
    ev: React.MouseEvent<HTMLElement>,
    entry: LibraryEntry,
    idx: number
  ) => void;
  onContextMenu: (ev: React.MouseEvent, entry: LibraryEntry) => void;
  onOpenUnread: (entry: LibraryEntry) => void;
  onIncrementProgress: (entry: LibraryEntry) => void;
  onSelectMatcher: (entry: LibraryEntry) => void;
  onSearchExtensions?: (query: string) => void;
}

interface LibraryVirtualGridProps {
  filtered: LibraryEntry[];
  layout: LibraryLayoutMode;
  suspended: boolean;
  settings: AppSettings | null;
  titleLang: AppSettings["titleLanguage"];
  showUnread: boolean;
  showAdult: boolean;
  showIncrement: boolean;
  animateThumbnails: boolean;
  batchMode: boolean;
  selectedIds: Set<number>;
  updatesByEntry: Record<number, UpdateFeedItem>;
  brokenSourceIds: Map<string, ExtensionHealthItem>;
  syncingServer: boolean;
  entriesLength: number;
  search: string;
  continueCount: number;
  viewportRef: RefObject<HTMLDivElement | null>;
  railRef: RefObject<HTMLDivElement | null>;
  railPhantomRef: RefObject<HTMLDivElement | null>;
  topChromeRef: RefObject<HTMLDivElement | null>;
  actionsRef: RefObject<LibraryGridActions>;
}

interface LibraryChunkRowProps {
  chunkIdx: number;
  totalChunks: number;
  startItemIdx: number;
  chunkEntries: LibraryEntry[];
  layout: LibraryLayoutMode;
  cols: number;
  gapPx: number;
  isBrowserViewport: boolean;
  titleLang: AppSettings["titleLanguage"];
  showUnread: boolean;
  showAdult: boolean;
  showIncrement: boolean;
  showCountryBadges: boolean;
  showProgressBars: boolean;
  deadSourceAutoHealer: boolean;
  animateThumbnails: boolean;
  deferLoad: boolean;
  batchMode: boolean;
  selectedMask: string;
  updatesByEntry: Record<number, UpdateFeedItem>;
  brokenSourceIds: Map<string, ExtensionHealthItem>;
  actionsRef: RefObject<LibraryGridActions>;
  onRegisterNode: (chunkIdx: number, el: HTMLDivElement | null) => void;
}

/**
 * Memoized single-row (or 6-row list chunk) layer.
 * Keeps `contain: layout style paint` with a 4px bleed so card hover transforms/rings never clip
 * while existing visible rows NEVER re-layout or repaint when other rows enter/exit during scroll.
 */
const LibraryChunkRow = memo(function LibraryChunkRow({
  chunkIdx,
  totalChunks,
  startItemIdx,
  chunkEntries,
  layout,
  cols,
  gapPx,
  isBrowserViewport,
  titleLang,
  showUnread,
  showAdult,
  showIncrement,
  showCountryBadges,
  showProgressBars,
  deadSourceAutoHealer,
  animateThumbnails,
  deferLoad,
  batchMode,
  selectedMask,
  updatesByEntry,
  brokenSourceIds,
  actionsRef,
  onRegisterNode,
}: LibraryChunkRowProps) {
  const refCb = useCallback(
    (el: HTMLDivElement | null) => onRegisterNode(chunkIdx, el),
    [onRegisterNode, chunkIdx]
  );

  const selectedSet = useMemo(() => {
    if (!selectedMask) return null;
    const set = new Set<number>();
    for (const part of selectedMask.split(",")) {
      if (part) set.add(Number(part));
    }
    return set;
  }, [selectedMask]);

  const wrapperStyle: React.CSSProperties = isBrowserViewport
    ? {
        position: "absolute",
        top: 0,
        left: 0,
        right: 0,
        padding: "4px",
        margin: "-4px",
        contain: "layout style paint",
        willChange: "transform",
      }
    : {
        position: "relative",
        marginBottom:
          layout === "list" || chunkIdx === totalChunks - 1 ? 0 : `${gapPx}px`,
      };

  const gridStyle: React.CSSProperties = {
    gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
    gap: `${gapPx}px`,
  };

  return (
    <div ref={refCb} style={wrapperStyle}>
      {layout === "list" ? (
        <div
          className={`border-x border-border bg-surface divide-y divide-border overflow-hidden ${
            chunkIdx === 0 ? "border-t rounded-t-xl" : "border-t"
          } ${chunkIdx === totalChunks - 1 ? "border-b rounded-b-xl" : ""}`}
        >
          {chunkEntries.map((entry, localIdx) => {
            const idx = startItemIdx + localIdx;
            const displayTitle = pickEntryTitle(entry, titleLang);
            const hasNew = showUnread && (entry.unreadCount ?? 0) > 0;
            const totalCap = entry.latestAvailable ?? entry.totalChapters;
            const isSelected = Boolean(selectedSet?.has(entry.id));
            const isBroken =
              deadSourceAutoHealer &&
              Boolean(
                entry.binding && brokenSourceIds.has(entry.binding.sourceId)
              );
            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={(ev) => actionsRef.current.onEntryClick(ev, entry, idx)}
                onContextMenu={(ev) =>
                  actionsRef.current.onContextMenu(ev, entry)
                }
                className={`px-3 py-2 flex items-center justify-between gap-3 hover:bg-window/60 cursor-pointer transition-colors ${
                  isSelected
                    ? "bg-accent/14 border-l-2 border-l-accent"
                    : hasNew
                      ? "border-l-2 border-l-accent bg-accent/5"
                      : ""
                }`}
              >
                <div className="flex items-center gap-3 min-w-0 flex-1">
                  {(batchMode || isSelected) && (
                    <span className="text-accent shrink-0">
                      {isSelected ? (
                        <CheckSquare className="h-4 w-4" />
                      ) : (
                        <Square className="h-4 w-4 text-muted" />
                      )}
                    </span>
                  )}
                  {entry.coverUrl ? (
                    <img
                      src={
                        getLibraryCoverUrl(entry.coverUrl, "list") ??
                        entry.coverUrl
                      }
                      alt=""
                      loading="eager"
                      decoding="async"
                      data-morph-cover
                      className="h-11 w-8 rounded object-cover border border-border shrink-0"
                    />
                  ) : (
                    <div className="h-11 w-8 rounded bg-window border border-border shrink-0" />
                  )}
                  <div className="min-w-0">
                    <div className="text-xs font-semibold truncate flex items-center gap-1.5">
                      <span className="truncate">{displayTitle}</span>
                      {isBroken && (
                        <button
                          onClick={(ev) => {
                            ev.stopPropagation();
                            actionsRef.current.onSelectMatcher(entry);
                          }}
                          className="inline-flex items-center gap-0.5 px-1.5 py-0.5 leading-none rounded bg-warning/20 text-warning text-[10px] font-semibold shrink-0 cursor-pointer"
                          title="Bound source has failed multiple times — click to find replacement"
                        >
                          <AlertTriangle className="h-2.5 w-2.5" /> Source down
                        </button>
                      )}
                      {hasNew && (
                        <button
                          onClick={(ev) => {
                            ev.stopPropagation();
                            actionsRef.current.onOpenUnread(entry);
                          }}
                          className="px-1.5 py-0.5 leading-none rounded bg-accent text-accent-fg text-[10px] font-bold shrink-0 cursor-pointer"
                        >
                          +{entry.unreadCount} UNREAD
                        </button>
                      )}
                    </div>
                    <div className="text-[11px] text-muted truncate">
                      {entry.binding
                        ? entry.binding.sourceName
                        : "Unbound — click to match"}
                      {entry.countryOfOrigin && showCountryBadges
                        ? ` · ${entry.countryOfOrigin}`
                        : ""}
                      {entry.privateMode ? " · Private" : ""}
                    </div>
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0 text-xs">
                  <span className="tabular-nums font-medium">
                    Ch. {entry.progress}
                    {totalCap ? ` / ${totalCap}` : ""}
                  </span>
                  {showIncrement && canIncrement(entry) && (
                    <button
                      title="Mark next chapter read"
                      onClick={(ev) => {
                        ev.stopPropagation();
                        actionsRef.current.onIncrementProgress(entry);
                      }}
                      className="px-2 py-1 rounded bg-accent text-accent-fg text-[10px] font-semibold cursor-pointer"
                    >
                      +1
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      ) : layout === "poster" ? (
        <div className="grid" style={gridStyle}>
          {chunkEntries.map((entry, localIdx) => {
            const idx = startItemIdx + localIdx;
            const displayTitle = pickEntryTitle(entry, titleLang);
            const hasNew = showUnread && (entry.unreadCount ?? 0) > 0;
            const isSelected = Boolean(selectedSet?.has(entry.id));
            const totalCap = entry.latestAvailable ?? entry.totalChapters;
            const progressPct = progressPercent(entry.progress, totalCap);

            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={(ev) => actionsRef.current.onEntryClick(ev, entry, idx)}
                onContextMenu={(ev) =>
                  actionsRef.current.onContextMenu(ev, entry)
                }
                className={`library-card-perf ${
                  animateThumbnails ? "card-lift" : ""
                } group relative aspect-[2/3] rounded-xl overflow-hidden cursor-pointer ${
                  isSelected
                    ? "ring-2 ring-accent surface-card-new"
                    : hasNew
                      ? "surface-card-new"
                      : "surface-card"
                }`}
              >
                {(batchMode || isSelected) && (
                  <span className="absolute top-2 right-2 z-20 p-1 rounded-md bg-black/75 text-accent">
                    {isSelected ? (
                      <CheckSquare className="h-4 w-4" />
                    ) : (
                      <Square className="h-4 w-4 text-white/75" />
                    )}
                  </span>
                )}
                <CoverImage
                  src={getLibraryCoverUrl(entry.coverUrl, layout)}
                  alt={displayTitle}
                  eager
                  animated={animateThumbnails}
                  deferLoad={deferLoad}
                  className="h-full w-full"
                />

                {/* Top Left Badges */}
                <div className="absolute top-2 left-2 flex flex-wrap items-center gap-1.5 max-w-[85%]">
                  {entry.pinned && (
                    <span
                      className="inline-flex items-center p-1 rounded-md bg-black/75 text-accent"
                      title="Pinned favorite"
                    >
                      <Pin className="h-3 w-3 fill-current" />
                    </span>
                  )}
                  {hasNew && (
                    <button
                      onClick={(ev) => {
                        ev.stopPropagation();
                        actionsRef.current.onOpenUnread(entry);
                      }}
                      title={`Read next chapter (${entry.unreadCount} unread)`}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-bold cursor-pointer hover:opacity-90"
                    >
                      <BookOpen className="h-3 w-3" />+{entry.unreadCount}{" "}
                      UNREAD
                    </button>
                  )}
                  {showCountryBadges && entry.countryOfOrigin && (
                    <span className="px-1.5 py-0.5 rounded bg-black/75 text-white text-[10px] font-semibold">
                      {entry.countryOfOrigin}
                    </span>
                  )}
                  {showAdult && entry.isAdult && (
                    <span className="px-1.5 py-0.5 rounded bg-danger/90 text-white text-[10px] font-semibold">
                      18+
                    </span>
                  )}
                </div>

                {/* Hover +1 Quick Action */}
                {showIncrement &&
                  !batchMode &&
                  !isSelected &&
                  canIncrement(entry) && (
                    <button
                      onClick={(ev) => {
                        ev.stopPropagation();
                        actionsRef.current.onIncrementProgress(entry);
                      }}
                      className="absolute top-2 right-2 px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-bold opacity-0 group-hover:opacity-100 transition-opacity cursor-pointer"
                      title="Mark next chapter read"
                    >
                      +1
                    </button>
                  )}

                {/* Seamless Bottom Vignette with Title, Source & Progress */}
                <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/92 via-black/65 to-transparent px-3 pt-12 pb-3 text-white space-y-1.5">
                  <div
                    className="text-[13px] font-semibold leading-snug line-clamp-2"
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
                  {showProgressBars && totalCap && (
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
        <div className="grid" style={gridStyle}>
          {chunkEntries.map((entry, localIdx) => {
            const idx = startItemIdx + localIdx;
            const displayTitle = pickEntryTitle(entry, titleLang);
            const subtitle =
              entry.titleRomaji !== displayTitle
                ? entry.titleRomaji
                : entry.titleNative;
            const upd = updatesByEntry[entry.id];
            const hasNew = showUnread && (entry.unreadCount ?? 0) > 0;
            const isSelected = Boolean(selectedSet?.has(entry.id));
            const isBroken =
              deadSourceAutoHealer &&
              Boolean(
                entry.binding && brokenSourceIds.has(entry.binding.sourceId)
              );
            const totalCap = entry.latestAvailable ?? entry.totalChapters;
            const progressPct = progressPercent(entry.progress, totalCap);

            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={(ev) => actionsRef.current.onEntryClick(ev, entry, idx)}
                onContextMenu={(ev) =>
                  actionsRef.current.onContextMenu(ev, entry)
                }
                className={`library-card-perf ${
                  animateThumbnails ? "card-lift" : ""
                } group relative h-[174px] rounded-xl p-3.5 flex gap-4 cursor-pointer ${
                  isSelected
                    ? "ring-2 ring-accent surface-card-new"
                    : hasNew
                      ? "surface-card-new"
                      : "surface-card"
                }`}
              >
                {(batchMode || isSelected) && (
                  <span className="absolute top-2.5 right-2.5 z-20 p-1 rounded-md bg-window/90 text-accent border border-border/80">
                    {isSelected ? (
                      <CheckSquare className="h-4 w-4" />
                    ) : (
                      <Square className="h-4 w-4 text-muted" />
                    )}
                  </span>
                )}
                {/* Left Poster Thumbnail */}
                <div
                  data-morph-cover
                  className="relative h-36 w-24 rounded-lg overflow-hidden bg-window shrink-0"
                >
                  <CoverImage
                    src={getLibraryCoverUrl(entry.coverUrl, layout)}
                    alt={displayTitle}
                    eager
                    animated={animateThumbnails}
                    deferLoad={deferLoad}
                    className="h-full w-full"
                  />
                  {entry.pinned && (
                    <span className="absolute bottom-1.5 right-1.5 p-1 rounded bg-black/75 text-accent">
                      <Pin className="h-2.5 w-2.5 fill-current" />
                    </span>
                  )}
                  {hasNew && (
                    <button
                      onClick={(ev) => {
                        ev.stopPropagation();
                        actionsRef.current.onOpenUnread(entry);
                      }}
                      className="absolute top-1.5 left-1.5 px-1.5 py-0.5 rounded bg-accent text-accent-fg text-[10px] font-bold cursor-pointer"
                    >
                      +{entry.unreadCount} UNREAD
                    </button>
                  )}
                </div>

                {/* Right Rich Metadata & Actions */}
                <div className="min-w-0 flex-1 flex flex-col justify-between gap-2">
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
                          entry.binding
                            ? "text-fg/80 font-medium"
                            : "text-muted/70"
                        }`}
                      >
                        {entry.binding ? (
                          <span className="h-1.5 w-1.5 rounded-full bg-accent shrink-0" />
                        ) : (
                          <Link2 className="h-3 w-3 shrink-0 opacity-70" />
                        )}
                        <span className="truncate">
                          {entry.binding ? entry.binding.sourceName : "Unbound"}
                        </span>
                      </span>
                      {showCountryBadges && entry.countryOfOrigin && (
                        <span className="px-1.5 py-0.5 leading-none rounded bg-window text-muted font-medium">
                          {entry.countryOfOrigin}
                        </span>
                      )}
                      {entry.privateMode && (
                        <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 leading-none rounded bg-danger/15 text-danger font-medium">
                          <Lock className="h-2.5 w-2.5" /> Private
                        </span>
                      )}
                      {isBroken && (
                        <button
                          onClick={(ev) => {
                            ev.stopPropagation();
                            actionsRef.current.onSelectMatcher(entry);
                          }}
                          className="inline-flex items-center gap-0.5 px-1.5 py-0.5 leading-none rounded bg-warning/20 text-warning font-semibold cursor-pointer"
                          title="Bound source has failed multiple times — find healthy replacement"
                        >
                          <AlertTriangle className="h-2.5 w-2.5" /> Source down
                        </button>
                      )}
                      {showAdult && entry.isAdult && (
                        <span className="px-1.5 py-0.5 leading-none rounded bg-danger/20 text-danger font-semibold">
                          18+
                        </span>
                      )}
                    </div>
                  </div>

                  {/* Bottom Progress Bar + Quick Controls */}
                  <div className="space-y-1.5">
                    <div className="space-y-1">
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
                      {showProgressBars && (totalCap || entry.progress > 0) && (
                        <div className="h-1.5 w-full rounded-full bg-window overflow-hidden">
                          <div
                            className="h-full bg-accent rounded-full"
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
                        {showIncrement && canIncrement(entry) && (
                          <button
                            onClick={(ev) => {
                              ev.stopPropagation();
                              actionsRef.current.onIncrementProgress(entry);
                            }}
                            className="pill-btn px-2.5 py-1 bg-window text-xs font-semibold cursor-pointer"
                            title="Mark next chapter read"
                          >
                            +1
                          </button>
                        )}
                        {(entry.unreadCount ?? 0) > 0 && (
                          <button
                            onClick={(ev) => {
                              ev.stopPropagation();
                              actionsRef.current.onOpenUnread(entry);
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
        <div className="grid" style={gridStyle}>
          {chunkEntries.map((entry, localIdx) => {
            const idx = startItemIdx + localIdx;
            const displayTitle = pickEntryTitle(entry, titleLang);
            const upd = updatesByEntry[entry.id];
            const hasNew = showUnread && (entry.unreadCount ?? 0) > 0;
            const isSelected = Boolean(selectedSet?.has(entry.id));
            const isBroken =
              deadSourceAutoHealer &&
              Boolean(
                entry.binding && brokenSourceIds.has(entry.binding.sourceId)
              );
            const totalCap = entry.latestAvailable ?? entry.totalChapters;
            const progressPct = progressPercent(entry.progress, totalCap);

            return (
              <div
                key={entry.id}
                data-flip-id={entry.id}
                onClick={(ev) => actionsRef.current.onEntryClick(ev, entry, idx)}
                onContextMenu={(ev) =>
                  actionsRef.current.onContextMenu(ev, entry)
                }
                className={`library-card-perf ${
                  animateThumbnails ? "card-lift" : ""
                } group rounded-xl overflow-hidden flex flex-col cursor-pointer ${
                  isSelected
                    ? "ring-2 ring-accent surface-card-new"
                    : hasNew
                      ? "surface-card-new"
                      : "surface-card"
                }`}
              >
                <div
                  data-morph-cover
                  className="relative aspect-[2/3] bg-window overflow-hidden"
                >
                  {(batchMode || isSelected) && (
                    <span className="absolute top-2 right-2 z-20 p-1 rounded-md bg-black/75 text-accent">
                      {isSelected ? (
                        <CheckSquare className="h-4 w-4" />
                      ) : (
                        <Square className="h-4 w-4 text-white/75" />
                      )}
                    </span>
                  )}
                  <CoverImage
                    src={getLibraryCoverUrl(entry.coverUrl, layout)}
                    alt={displayTitle}
                    eager
                    animated={animateThumbnails}
                    deferLoad={deferLoad}
                    className="h-full w-full"
                  />

                  {/* Top Left Badges */}
                  <div className="absolute top-2 left-2 flex flex-wrap items-center gap-1.5 max-w-[85%]">
                    {entry.pinned && (
                      <span
                        className="inline-flex items-center p-1 rounded-md bg-black/75 text-accent"
                        title="Pinned favorite"
                      >
                        <Pin className="h-3 w-3 fill-current" />
                      </span>
                    )}
                    {hasNew && (
                      <button
                        onClick={(ev) => {
                          ev.stopPropagation();
                          actionsRef.current.onOpenUnread(entry);
                        }}
                        title={`Read next chapter (${entry.unreadCount} unread)`}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-bold cursor-pointer hover:opacity-90"
                      >
                        <BookOpen className="h-3 w-3" />+{entry.unreadCount}{" "}
                        UNREAD
                      </button>
                    )}
                    {showCountryBadges && entry.countryOfOrigin && (
                      <span className="px-1.5 py-0.5 rounded bg-black/75 text-white text-[10px] font-semibold">
                        {entry.countryOfOrigin}
                      </span>
                    )}
                    {isBroken && (
                      <button
                        onClick={(ev) => {
                          ev.stopPropagation();
                          actionsRef.current.onSelectMatcher(entry);
                        }}
                        className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-warning/90 text-black text-[10px] font-bold cursor-pointer"
                        title="Bound source has failed multiple times — click to find replacement"
                      >
                        <AlertTriangle className="h-3 w-3" /> Down
                      </button>
                    )}
                    {showAdult && entry.isAdult && (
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
                    {showIncrement && canIncrement(entry) && (
                      <button
                        onClick={(ev) => {
                          ev.stopPropagation();
                          actionsRef.current.onIncrementProgress(entry);
                        }}
                        className="px-2 py-0.5 rounded-md bg-accent text-accent-fg text-[11px] font-semibold cursor-pointer hover:opacity-90"
                        title="Mark next chapter read"
                      >
                        +1
                      </button>
                    )}
                  </div>
                </div>

                {/* Optional Slim Progress Bar */}
                {showProgressBars && totalCap && (
                  <div className="h-1 w-full bg-window">
                    <div
                      className="h-full bg-accent"
                      style={{ width: `${progressPct}%` }}
                    />
                  </div>
                )}

                <div
                  className={`flex-1 flex flex-col justify-between ${
                    layout === "large" ? "p-4 gap-2" : "p-3 gap-1.5"
                  }`}
                >
                  <div className="space-y-1">
                    <div className="flex items-start justify-between gap-2">
                      <div
                        className={`font-semibold line-clamp-2 leading-snug min-h-[2.75em] ${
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
                    {layout === "large" && (
                      <div className="text-xs text-muted truncate min-h-[1rem]">
                        {entry.titleRomaji !== displayTitle
                          ? entry.titleRomaji
                          : (entry.titleNative ?? "")}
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
  );
});

const LIST_ROWS_PER_CHUNK = 6;
const BOTTOM_PAD_PX = 28;
const EMPTY_BOX_HEIGHT_PX = 220;

/**
 * Isolated virtualized library viewport & per-row layer manager.
 * Holding scroll/bucket state strictly inside this component guarantees that scrolling across
 * rows NEVER re-renders LibraryView's header, Continue Reading shelf, tabs, or modals, AND
 * already-visible row layers NEVER re-layout or repaint when neighboring rows mount/unmount.
 */
export const LibraryVirtualGrid = memo(function LibraryVirtualGrid({
  filtered,
  layout,
  suspended,
  settings,
  titleLang,
  showUnread,
  showAdult,
  showIncrement,
  animateThumbnails,
  batchMode,
  selectedIds,
  updatesByEntry,
  brokenSourceIds,
  syncingServer,
  entriesLength,
  search,
  continueCount,
  viewportRef,
  railRef,
  railPhantomRef,
  topChromeRef,
  actionsRef,
}: LibraryVirtualGridProps) {
  const libraryGridRef = useRef<HTMLDivElement | null>(null);
  const emptyBoxRef = useRef<HTMLDivElement | null>(null);
  const rowNodesRef = useRef<Map<number, HTMLDivElement>>(new Map());
  const suspendedDocHeightRef = useRef<number>(0);

  const [virtMetrics, setVirtMetrics] = useState(() => ({
    chunkBucket: 0,
    topChromeHeight: 0,
    viewportHeight: typeof window !== "undefined" ? window.innerHeight : 0,
    viewportWidth: typeof window !== "undefined" ? window.innerWidth : 1280,
    containerWidth: typeof window !== "undefined" ? window.innerWidth : 1280,
  }));
  const [fastFlinging, setFastFlinging] = useState(false);
  const [measuredStrideByLayout, setMeasuredStrideByLayout] = useState<
    Partial<Record<string, number>>
  >({});

  const cols = getLibraryGridColumns(layout, virtMetrics.viewportWidth);
  const gapPx = getLibraryGridGapPx(layout);
  const rowsPerChunk = layout === "list" ? LIST_ROWS_PER_CHUNK : 1;
  const itemsPerChunk = cols * rowsPerChunk;

  const strideKey = `${layout}:${cols}:${Math.round(virtMetrics.containerWidth / 24)}`;
  const rowStride =
    measuredStrideByLayout[strideKey] ??
    estimateLibraryRowStride(layout, virtMetrics.containerWidth, cols);
  const chunkStride = rowStride * rowsPerChunk;

  // Stable chunk slices so already-mounted rows preserve exact array references across scroll ticks
  const chunkSlices = useMemo(() => {
    const out: LibraryEntry[][] = [];
    for (let i = 0; i < filtered.length; i += itemsPerChunk) {
      out.push(filtered.slice(i, i + itemsPerChunk));
    }
    return out;
  }, [filtered, itemsPerChunk]);

  const totalChunks = chunkSlices.length;
  const totalRows = Math.ceil(filtered.length / Math.max(1, cols));
  const isBrowserViewport = virtMetrics.viewportHeight > 0;

  const { startChunk, endChunk } = useMemo(() => {
    if (totalChunks === 0) return { startChunk: 0, endChunk: -1 };
    if (!isBrowserViewport || chunkStride <= 0) {
      return { startChunk: 0, endChunk: totalChunks - 1 };
    }
    const firstVisibleChunk = Math.max(
      0,
      Math.min(totalChunks - 1, virtMetrics.chunkBucket)
    );
    const visibleSpanChunks = Math.ceil(
      virtMetrics.viewportHeight / Math.max(1, chunkStride)
    );
    const s = Math.max(0, firstVisibleChunk - 1);
    const e = Math.min(totalChunks - 1, firstVisibleChunk + visibleSpanChunks + 1);
    return { startChunk: s, endChunk: e };
  }, [
    totalChunks,
    isBrowserViewport,
    chunkStride,
    virtMetrics.chunkBucket,
    virtMetrics.viewportHeight,
  ]);

  const totalGridHeight =
    filtered.length === 0
      ? EMPTY_BOX_HEIGHT_PX
      : Math.max(0, Math.round(totalRows * rowStride - gapPx));
  const activeDocHeight = Math.max(
    virtMetrics.viewportHeight,
    Math.round(virtMetrics.topChromeHeight + totalGridHeight + BOTTOM_PAD_PX)
  );
  if (!suspended && activeDocHeight > 0) {
    suspendedDocHeightRef.current = activeDocHeight;
  }
  const totalDocHeight = suspended
    ? Math.max(1, suspendedDocHeightRef.current || activeDocHeight)
    : Math.max(1, activeDocHeight);

  const transformStateRef = useRef({
    topChromeHeight: 0,
    chunkStride: 320,
    isBrowserViewport: false,
  });
  transformStateRef.current = {
    topChromeHeight: virtMetrics.topChromeHeight,
    chunkStride,
    isBrowserViewport,
  };

  const applyScrollTransforms = useCallback(
    (scrollTop: number) => {
      const {
        topChromeHeight,
        chunkStride: stride,
        isBrowserViewport: active,
      } = transformStateRef.current;
      if (!active) return;
      const s = Math.max(0, Math.round(scrollTop));

      const chromeEl = topChromeRef.current;
      if (chromeEl) {
        if (s === 0) {
          chromeEl.style.transform = "";
          chromeEl.style.visibility = "";
          chromeEl.style.pointerEvents = "";
          chromeEl.style.position = "";
          chromeEl.style.zIndex = "";
        } else if (s <= topChromeHeight + 64) {
          chromeEl.style.transform = `translate3d(0, ${-s}px, 0)`;
          chromeEl.style.visibility = "";
          chromeEl.style.pointerEvents = "";
          chromeEl.style.position = "relative";
          chromeEl.style.zIndex = "20";
        } else {
          chromeEl.style.transform = `translate3d(0, ${-(topChromeHeight + 64)}px, 0)`;
          chromeEl.style.visibility = "hidden";
          chromeEl.style.pointerEvents = "none";
          chromeEl.style.position = "";
          chromeEl.style.zIndex = "";
        }
      }

      if (emptyBoxRef.current) {
        emptyBoxRef.current.style.transform =
          s === 0 ? "" : `translate3d(0, ${-s}px, 0)`;
      }

      for (const [chunkIdx, rowEl] of rowNodesRef.current) {
        const rowY = Math.round(chunkIdx * stride - s);
        rowEl.style.transform =
          rowY === 0 ? "" : `translate3d(0, ${rowY}px, 0)`;
      }
    },
    [topChromeRef]
  );

  // Immediately position newly mounted rows at exact scroll Y before first paint
  const registerRowNode = useCallback(
    (chunkIdx: number, el: HTMLDivElement | null) => {
      if (el) {
        rowNodesRef.current.set(chunkIdx, el);
        const { chunkStride: stride, isBrowserViewport: active } =
          transformStateRef.current;
        if (active) {
          const s = Math.max(0, Math.round(railRef.current?.scrollTop ?? 0));
          const rowY = Math.round(chunkIdx * stride - s);
          el.style.transform =
            rowY === 0 ? "" : `translate3d(0, ${rowY}px, 0)`;
        }
      } else {
        rowNodesRef.current.delete(chunkIdx);
      }
    },
    [railRef]
  );

  // Sync phantom height & clamp scrollTop without re-rendering LibraryView
  useLayoutEffect(() => {
    if (typeof window === "undefined") return;
    if (railPhantomRef.current) {
      railPhantomRef.current.style.height = `${totalDocHeight}px`;
    }
    if (suspended) return;
    const railEl = railRef.current;
    if (!railEl) return;
    const maxScroll = Math.max(0, totalDocHeight - virtMetrics.viewportHeight);
    if (railEl.scrollTop > maxScroll) {
      railEl.scrollTop = maxScroll;
    }
    applyScrollTransforms(railEl.scrollTop);
  }, [
    suspended,
    totalDocHeight,
    chunkStride,
    virtMetrics.topChromeHeight,
    virtMetrics.viewportHeight,
    applyScrollTransforms,
    railPhantomRef,
    railRef,
    filtered.length,
    layout,
  ]);

  // Measure actual rendered row stride ONCE per (layout, cols, containerWidth) — zero layout reads during scroll!
  useLayoutEffect(() => {
    if (
      suspended ||
      !isBrowserViewport ||
      filtered.length === 0 ||
      measuredStrideByLayout[strideKey] !== undefined
    ) {
      return;
    }
    let maxRowH = 0;
    for (const [chunkIdx, rowEl] of rowNodesRef.current) {
      const inner = rowEl.firstElementChild as HTMLElement | null;
      if (!inner) continue;
      const h = inner.offsetHeight;
      if (h < 36) continue;
      if (layout === "list") {
        const count = chunkSlices[chunkIdx]?.length ?? 1;
        maxRowH = Math.max(maxRowH, Math.round(h / Math.max(1, count)));
      } else {
        maxRowH = Math.max(maxRowH, Math.round(h + gapPx));
      }
    }
    if (maxRowH < 36) return;
    setMeasuredStrideByLayout((prev) => {
      const existing = prev[strideKey];
      if (existing !== undefined && Math.abs(existing - maxRowH) <= 2) {
        return prev;
      }
      return { ...prev, [strideKey]: maxRowH };
    });
  }, [
    suspended,
    isBrowserViewport,
    filtered.length,
    measuredStrideByLayout,
    strideKey,
    layout,
    gapPx,
    chunkSlices,
    startChunk,
    endChunk,
  ]);

  useEffect(() => {
    if (suspended || typeof window === "undefined") return;
    const viewportEl = viewportRef.current;
    const railEl = railRef.current;
    const chromeEl = topChromeRef.current;
    if (!viewportEl || !railEl) return;

    const box = {
      topChromeHeight: chromeEl ? Math.round(chromeEl.offsetHeight) : 0,
      viewportHeight: viewportEl.clientHeight || window.innerHeight,
      viewportWidth: window.innerWidth,
      containerWidth:
        chromeEl?.clientWidth || viewportEl.clientWidth || window.innerWidth,
    };

    let hoverTimer: number | null = null;
    let flingTimer: number | null = null;
    let lastScrollTop = railEl.scrollTop;
    let lastAppliedTop = -1;
    let lastScrollTs = performance.now();

    const syncScrollState = (forceMeasure = false) => {
      const scrollTop = railEl.scrollTop;
      const roundedTop = Math.round(scrollTop);
      if (!forceMeasure && roundedTop === lastAppliedTop) {
        return;
      }
      lastAppliedTop = roundedTop;

      // Move visible row layers synchronously in the exact same frame (zero 1-frame lag!)
      applyScrollTransforms(scrollTop);

      const now = performance.now();
      const dt = Math.max(8, now - lastScrollTs);
      const velocityPxPerSec =
        (Math.abs(scrollTop - lastScrollTop) / dt) * 1000;
      lastScrollTop = scrollTop;
      lastScrollTs = now;

      // Suppress hover layer promotions purely via DOM classList (zero React re-renders!)
      if (velocityPxPerSec > 900) {
        libraryGridRef.current?.classList.add("is-scrolling");
        if (hoverTimer !== null) window.clearTimeout(hoverTimer);
        hoverTimer = window.setTimeout(() => {
          hoverTimer = null;
          libraryGridRef.current?.classList.remove("is-scrolling");
        }, 120);
      }

      // Only gate undecoded cover fetches during extreme scrollbar/wheel flings (>2800 px/s)
      if (velocityPxPerSec > 2800) {
        setFastFlinging((prev) => (prev ? prev : true));
        if (flingTimer !== null) window.clearTimeout(flingTimer);
        flingTimer = window.setTimeout(() => {
          flingTimer = null;
          setFastFlinging(false);
        }, 120);
      }

      const stride = Math.max(1, transformStateRef.current.chunkStride);
      const chunkBucket = Math.floor(
        Math.max(0, scrollTop - box.topChromeHeight) / stride
      );

      setVirtMetrics((prev) => {
        if (
          prev.chunkBucket === chunkBucket &&
          prev.topChromeHeight === box.topChromeHeight &&
          prev.viewportHeight === box.viewportHeight &&
          prev.viewportWidth === box.viewportWidth &&
          prev.containerWidth === box.containerWidth
        ) {
          return prev;
        }
        return {
          chunkBucket,
          topChromeHeight: box.topChromeHeight,
          viewportHeight: box.viewportHeight,
          viewportWidth: box.viewportWidth,
          containerWidth: box.containerWidth,
        };
      });
    };

    const measureLayoutBox = () => {
      const vp = viewportRef.current;
      const ch = topChromeRef.current;
      if (!vp) return;
      box.topChromeHeight = ch ? Math.round(ch.offsetHeight) : 0;
      box.viewportHeight = vp.clientHeight || window.innerHeight;
      box.viewportWidth = window.innerWidth;
      box.containerWidth =
        ch?.clientWidth || vp.clientWidth || box.viewportWidth;
      transformStateRef.current.topChromeHeight = box.topChromeHeight;
      transformStateRef.current.isBrowserViewport = box.viewportHeight > 0;
      syncScrollState(true);
    };

    const onRailScroll = () => syncScrollState(false);

    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      const maxScroll = Math.max(0, railEl.scrollHeight - railEl.clientHeight);
      if (maxScroll <= 0) return;
      const pageStep = Math.max(200, Math.round(box.viewportHeight * 0.85));
      let next: number | null = null;
      if (e.key === "ArrowDown") next = railEl.scrollTop + 84;
      else if (e.key === "ArrowUp") next = railEl.scrollTop - 84;
      else if (
        e.key === "PageDown" ||
        (e.key === " " && !e.shiftKey && target?.tagName !== "BUTTON")
      )
        next = railEl.scrollTop + pageStep;
      else if (
        e.key === "PageUp" ||
        (e.key === " " && e.shiftKey && target?.tagName !== "BUTTON")
      )
        next = railEl.scrollTop - pageStep;
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = maxScroll;
      if (next !== null) {
        e.preventDefault();
        railEl.scrollTop = Math.max(0, Math.min(maxScroll, next));
        syncScrollState(false);
      }
    };

    let touchY: number | null = null;
    const onTouchStart = (e: TouchEvent) => {
      if (e.touches.length === 1) touchY = e.touches[0].clientY;
    };
    const onTouchMove = (e: TouchEvent) => {
      if (touchY === null || e.touches.length !== 1) return;
      const y = e.touches[0].clientY;
      const dy = touchY - y;
      touchY = y;
      if (Math.abs(dy) < 0.5) return;
      const maxScroll = Math.max(0, railEl.scrollHeight - railEl.clientHeight);
      if (maxScroll <= 0) return;
      railEl.scrollTop = Math.max(
        0,
        Math.min(maxScroll, railEl.scrollTop + dy)
      );
      syncScrollState(false);
    };
    const onTouchEnd = () => {
      touchY = null;
    };

    measureLayoutBox();
    railEl.addEventListener("scroll", onRailScroll, { passive: true });
    railEl.addEventListener("koosuto-scroll", onRailScroll);
    window.addEventListener("resize", measureLayoutBox, { passive: true });
    window.addEventListener("keydown", onKeyDown);
    viewportEl.addEventListener("touchstart", onTouchStart, { passive: true });
    viewportEl.addEventListener("touchmove", onTouchMove, { passive: true });
    viewportEl.addEventListener("touchend", onTouchEnd, { passive: true });
    viewportEl.addEventListener("touchcancel", onTouchEnd, { passive: true });

    const ro =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(measureLayoutBox)
        : null;
    ro?.observe(viewportEl);
    if (chromeEl) ro?.observe(chromeEl);

    return () => {
      if (hoverTimer !== null) window.clearTimeout(hoverTimer);
      if (flingTimer !== null) window.clearTimeout(flingTimer);
      libraryGridRef.current?.classList.remove("is-scrolling");
      setFastFlinging(false);
      railEl.removeEventListener("scroll", onRailScroll);
      railEl.removeEventListener("koosuto-scroll", onRailScroll);
      window.removeEventListener("resize", measureLayoutBox);
      window.removeEventListener("keydown", onKeyDown);
      viewportEl.removeEventListener("touchstart", onTouchStart);
      viewportEl.removeEventListener("touchmove", onTouchMove);
      viewportEl.removeEventListener("touchend", onTouchEnd);
      viewportEl.removeEventListener("touchcancel", onTouchEnd);
      ro?.disconnect();
    };
  }, [
    suspended,
    layout,
    filtered.length,
    continueCount,
    applyScrollTransforms,
    viewportRef,
    railRef,
    topChromeRef,
  ]);

  const flipOrderKey = useMemo(
    () => filtered.map((e) => e.id).join(","),
    [filtered]
  );

  // Smooth FLIP transitions when cards reorder (sort/pin/filter), switch layout, or reflow on resize
  useFlipLayout(libraryGridRef, [layout, flipOrderKey], animateThumbnails);

  const showCountryBadges = settings?.showCountryBadges ?? true;
  const showProgressBars = settings?.showProgressBars ?? true;
  const deadSourceAutoHealer = Boolean(settings?.deadSourceAutoHealer);

  const visibleChunkIndices: number[] = [];
  if (!suspended && totalChunks > 0 && endChunk >= startChunk) {
    for (let c = startChunk; c <= endChunk; c++) {
      visibleChunkIndices.push(c);
    }
  }

  return (
    <div ref={libraryGridRef} className="relative">
      {suspended ? null : filtered.length === 0 ? (
        <div
          ref={emptyBoxRef}
          className="rounded-xl border border-border/80 bg-surface p-10 text-center space-y-3"
        >
          <div className="text-sm font-medium">
            {syncingServer && !entriesLength
              ? "Loading your Suwayomi library…"
              : search.trim()
                ? `No titles matching "${search.trim()}" in this tab`
                : "Nothing here yet"}
          </div>
          {search.trim().length >= 2 &&
          actionsRef.current.onSearchExtensions ? (
            <button
              onClick={() =>
                actionsRef.current.onSearchExtensions?.(search.trim())
              }
              className="inline-flex items-center gap-2 px-4 py-2 rounded-full bg-accent text-accent-fg text-xs font-semibold cursor-pointer"
            >
              <Globe className="h-3.5 w-3.5" />
              Search Extensions for &ldquo;{search.trim()}&rdquo;
            </button>
          ) : null}
        </div>
      ) : (
        visibleChunkIndices.map((chunkIdx) => {
          const chunkEntries = chunkSlices[chunkIdx];
          if (!chunkEntries || chunkEntries.length === 0) return null;
          let selectedMask = "";
          if (selectedIds.size > 0) {
            const matched: number[] = [];
            for (const entry of chunkEntries) {
              if (selectedIds.has(entry.id)) matched.push(entry.id);
            }
            if (matched.length > 0) selectedMask = matched.join(",");
          }
          return (
            <LibraryChunkRow
              key={`${layout}:${cols}:${chunkIdx}`}
              chunkIdx={chunkIdx}
              totalChunks={totalChunks}
              startItemIdx={chunkIdx * itemsPerChunk}
              chunkEntries={chunkEntries}
              layout={layout}
              cols={cols}
              gapPx={gapPx}
              isBrowserViewport={isBrowserViewport}
              titleLang={titleLang}
              showUnread={showUnread}
              showAdult={showAdult}
              showIncrement={showIncrement}
              showCountryBadges={showCountryBadges}
              showProgressBars={showProgressBars}
              deadSourceAutoHealer={deadSourceAutoHealer}
              animateThumbnails={animateThumbnails}
              deferLoad={fastFlinging}
              batchMode={batchMode}
              selectedMask={selectedMask}
              updatesByEntry={updatesByEntry}
              brokenSourceIds={brokenSourceIds}
              actionsRef={actionsRef}
              onRegisterNode={registerRowNode}
            />
          );
        })
      )}
    </div>
  );
});
