import assert from "node:assert/strict";
import test, { after } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

const vite = await createServer({
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
});
after(() => vite.close());
const {
  canIncrement, continueShelf, hasReadChapter, nextUnreadIndex, progressPercent,
} = await vite.ssrLoadModule("/src/features/library/progress.ts");

const chapter = (number, options = {}) => ({
  id: String(number), chapterNumber: number, alternatives: [], ...options,
});

test("manual +1 disappears at the last available chapter, including unknown totals", () => {
  const entry = { progress: 10, totalChapters: 10 };
  assert.equal(canIncrement(entry), false);
  assert.equal(canIncrement({ ...entry, totalChapters: null, unreadCount: 0 }), false);
  assert.equal(canIncrement({ ...entry, totalChapters: 20, latestAvailable: 10 }), false);
  assert.equal(canIncrement({ ...entry, latestAvailable: 10.5, unreadCount: 1 }), false);
  assert.equal(canIncrement({ ...entry, latestAvailable: 11, unreadCount: 1 }), true);
});

test("a rounded percentage never implies completion", () => {
  assert.equal(progressPercent(300, 301), 99);
  assert.equal(progressPercent(300, 300.5), 99);
  assert.equal(progressPercent(300, 300), 100);
  assert.equal(progressPercent(300, -1), 0);
});

test("next unread skips outliers and read editions and never reopens a finished chapter", () => {
  const chapters = [
    chapter(2026, { isOutlier: true }), chapter(12), chapter(11.5),
    chapter(11, { alternatives: [{ id: "alt" }] }),
    chapter(10.5, { isRead: true }), chapter(10),
  ];
  const history = { alt: { completed: true } };
  assert.equal(nextUnreadIndex(chapters, 10, history), 2);
  assert.equal(nextUnreadIndex(chapters, 12, history), -1);
  assert.ok(hasReadChapter(chapter(11, { alternatives: [{ isRead: true }] }), 0, {}));
  assert.equal(nextUnreadIndex([chapter(null)], 0, {}), 0);
});

test("caught-up titles do not displace older resumable titles from the shelf", () => {
  const entries = Array.from({ length: 10 }, (_, i) => ({
    resume: i < 7 ? { entryId: i, readAt: `2026-01-0${i + 1}T00:00:00Z` } : null,
  }));
  assert.deepEqual(continueShelf(entries).map(i => i.entryId), [6, 5, 4, 3, 2, 1]);
});

const layouts = ["list", "poster", "detailed", "comfortable", "large", "compact"];

test("badge preferences are independent and preserve unread filtering in every layout", async () => {
  const { LibraryView } = await vite.ssrLoadModule("/src/features/library/LibraryView.tsx");
  const entry = {
    id: 1, titleRomaji: "Fixture", customLists: [], synonyms: [], status: "CURRENT",
    binding: { providerType: "local", sourceName: "Folder" },
    isAdult: true, countryOfOrigin: "JP", progress: 10, latestAvailable: 12, unreadCount: 2,
  };
  for (const libraryLayout of layouts) {
    const render = overrides => renderToStaticMarkup(createElement(LibraryView, {
      entries: [entry], continueItems: [], updatesByEntry: {},
      settings: { libraryLayout, ...overrides },
    }));
    const defaults = render({});
    // The toolbar's 18+ filter stays available when the label on a card is hidden.
    const card = html => {
      const start = html.indexOf('data-flip-id="1"');
      assert.notEqual(start, -1);
      return html.slice(start);
    };
    assert.match(defaults, /Filter library.*aria-label="Cover badges"/);
    assert.match(card(defaults), /\+2 UNREAD/);
    assert.doesNotMatch(card(defaults), /Mark next chapter read/);
    if (libraryLayout !== "list") assert.match(card(defaults), />18\+</);

    const custom = render({
      showIncrementButton: true, showUnreadBadges: false,
      showAdultBadges: false, showCountryBadges: false,
    });
    assert.match(card(custom), /Mark next chapter read/);
    assert.doesNotMatch(card(custom), /\+2 UNREAD|>18\+<|JP/);
    assert.match(custom, />18\+</);
    assert.match(custom, /Show titles with unread chapters[^>]*>.*New \(1\)/);
    assert.match(render({ showAdultBadges: false }), /\+2 UNREAD/);
  }
});

test("all library layouts discard stale +1 badges and show a real next chapter", async () => {
  const { LibraryView } = await vite.ssrLoadModule("/src/features/library/LibraryView.tsx");
  const entry = {
    id: 1, titleRomaji: "Fixture", customLists: [], synonyms: [], status: "CURRENT",
    binding: { providerType: "suwayomi", sourceId: "7", mangaId: "2", sourceName: "Mock" },
    progress: 10, totalChapters: null, latestAvailable: 10, unreadCount: 0, resume: null,
    suwayomi: { categoryIds: [], unread: 1 },
  };
  for (const libraryLayout of layouts) {
    const render = row => renderToStaticMarkup(createElement(LibraryView, {
      entries: [row], continueItems: continueShelf([row]), settings: { libraryLayout, showIncrementButton: true },
      updatesByEntry: { 1: { unreadCount: 1, latestValidatedChapter: 11 } },
    }));
    const finished = render(entry);
    assert.match(finished, /Fixture/);
    assert.doesNotMatch(finished, /\+1|Continue Reading|Mark next chapter read/);
    const next = render({
      ...entry, latestAvailable: 11, unreadCount: 1,
      resume: { entryId: 1, titleRomaji: "Fixture", chapterNumber: 11, nextUp: true, totalPages: 0 },
    });
    assert.match(next, /Ch\. 11 · Next up/);
    assert.match(next, /\+1 UNREAD/);
    assert.doesNotMatch(next, /Finished|100%/);
    const partial = render({
      ...entry, latestAvailable: 11, unreadCount: 1,
      resume: {
        entryId: 1, titleRomaji: "Fixture", chapterNumber: 11, nextUp: false,
        pageIndex: 4, totalPages: 20,
      },
    });
    assert.match(partial, /Ch\. 11 · Page 5 \/ 20/);
    assert.match(partial, /25%/);
  }
});

test("suspended library unmounts cover grids while fullscreen reader is active", async () => {
  const { LibraryView } = await vite.ssrLoadModule("/src/features/library/LibraryView.tsx");
  const entry = {
    id: 1, titleRomaji: "Fixture", customLists: [], synonyms: [], status: "CURRENT",
    coverUrl: "https://example.com/cover.jpg",
    binding: { providerType: "local", sourceName: "Folder" },
    progress: 10, latestAvailable: 12, unreadCount: 2,
    resume: { entryId: 1, titleRomaji: "Fixture", chapterNumber: 11, nextUp: true, totalPages: 0 },
  };
  const activeHtml = renderToStaticMarkup(createElement(LibraryView, {
    entries: [entry], continueItems: continueShelf([entry]), updatesByEntry: {},
    settings: { libraryLayout: "comfortable" }, suspended: false,
  }));
  const suspendedHtml = renderToStaticMarkup(createElement(LibraryView, {
    entries: [entry], continueItems: continueShelf([entry]), updatesByEntry: {},
    settings: { libraryLayout: "comfortable" }, suspended: true,
  }));
  assert.match(activeHtml, /data-flip-id="1"/);
  assert.match(activeHtml, /<img /);
  assert.doesNotMatch(suspendedHtml, /data-flip-id="1"/);
  assert.doesNotMatch(suspendedHtml, /<img /);
});

test("long-strip window keeps normal manga smooth and bounds tall webtoon RGBA memory", async () => {
  const { computeLongStripWindow } = await vite.ssrLoadModule("/src/features/reader/MangaReaderView.tsx");
  // Standard 1000x1500 manga pages (1.5 MP each) -> mounts [-2..+3] (6 pages)
  const mangaMetrics = Object.fromEntries(
    Array.from({ length: 20 }, (_, i) => [i, { width: 1000, height: 1500, pixels: 1_500_000 }])
  );
  assert.deepEqual(computeLongStripWindow(20, 5, mangaMetrics), { start: 3, end: 8 });

  // Massive 940x16375 webtoon strips (~15.4 MP / ~61.6 MB RGBA each) -> caps to [-1..+1] (3 pages)
  const webtoonMetrics = Object.fromEntries(
    Array.from({ length: 20 }, (_, i) => [i, { width: 940, height: 16375, pixels: 15_392_500 }])
  );
  assert.deepEqual(computeLongStripWindow(20, 5, webtoonMetrics), { start: 4, end: 6 });
  assert.deepEqual(computeLongStripWindow(20, 0, webtoonMetrics), { start: 0, end: 1 });
  assert.deepEqual(computeLongStripWindow(20, 19, webtoonMetrics), { start: 18, end: 19 });
});

test("long-strip page lookup keeps ownership on a tall first strip until the next strip is reached", async () => {
  const { findLongStripPageAtY } = await vite.ssrLoadModule("/src/features/reader/MangaReaderView.tsx");
  // Tall 16,000px first webtoon strip followed by an unloaded 1,400px placeholder and another 16,000px strip
  const slots = [
    { top: 0, bottom: 16000 },
    { top: 16000, bottom: 17400 },
    { top: 17400, bottom: 33400 },
  ];
  assert.equal(findLongStripPageAtY(slots, 0), 0);
  assert.equal(findLongStripPageAtY(slots, 12500), 0);
  assert.equal(findLongStripPageAtY(slots, 15999), 0);
  assert.equal(findLongStripPageAtY(slots, 16001), 1);
  assert.equal(findLongStripPageAtY(slots, 25000), 2);
});

test("library row virtualization bounds mounted cards and aligns to row boundaries", async () => {
  const { computeLibraryRowWindow, getLibraryGridColumns } = await vite.ssrLoadModule(
    "/src/features/library/virtualWindow.ts"
  );
  assert.equal(getLibraryGridColumns("comfortable", 1440), 5);
  assert.equal(getLibraryGridColumns("poster", 1440), 5);
  assert.equal(getLibraryGridColumns("list", 1440), 1);

  // 153 items in 5 columns = 31 rows; at top of page (800px tall, 320px stride, 3 overscan) -> rows 0..5 (30 cards)
  const topWin = computeLibraryRowWindow(153, 5, 320, 0, 200, 800, 3);
  assert.equal(topWin.startRow, 0);
  assert.equal(topWin.endRow, 4);
  assert.equal(topWin.startIdx, 0);
  assert.equal(topWin.endIdx, 25);
  assert.equal(topWin.topSpacerPx, 0);
  assert.ok(topWin.bottomSpacerPx > 0);

  // Scrolled halfway down (scrollTop = 4200px): mounts only a bounded middle slice aligned to col 0
  const midWin = computeLibraryRowWindow(153, 5, 320, 4200, 200, 800, 3);
  assert.equal(midWin.startIdx % 5, 0);
  assert.ok(midWin.endIdx - midWin.startIdx <= 50);
  assert.ok(midWin.topSpacerPx > 0 && midWin.bottomSpacerPx > 0);

  // SSR (viewportHeight = 0) renders all items with zero spacers
  const ssrWin = computeLibraryRowWindow(153, 5, 320, 0, 0, 0, 3);
  assert.equal(ssrWin.startIdx, 0);
  assert.equal(ssrWin.endIdx, 153);
  assert.equal(ssrWin.topSpacerPx, 0);
  assert.equal(ssrWin.bottomSpacerPx, 0);
});

test("animateLibraryThumbnails toggle disables thumbnail card-lift and shimmer animations", async () => {
  const { LibraryView } = await vite.ssrLoadModule("/src/features/library/LibraryView.tsx");
  const entry = {
    id: 1, titleRomaji: "Fixture", customLists: [], synonyms: [], status: "CURRENT",
    coverUrl: "https://example.com/cover.jpg",
    binding: { providerType: "local", sourceName: "Folder" },
    progress: 2, latestAvailable: 10, unreadCount: 1,
  };
  const animatedHtml = renderToStaticMarkup(createElement(LibraryView, {
    entries: [entry], continueItems: [], updatesByEntry: {},
    settings: { libraryLayout: "comfortable", animateLibraryThumbnails: true },
  }));
  const staticHtml = renderToStaticMarkup(createElement(LibraryView, {
    entries: [entry], continueItems: [], updatesByEntry: {},
    settings: { libraryLayout: "comfortable", animateLibraryThumbnails: false },
  }));
  assert.match(animatedHtml, /card-lift/);
  assert.match(animatedHtml, /skeleton-shimmer/);
  assert.doesNotMatch(staticHtml, /card-lift/);
  assert.doesNotMatch(staticHtml, /skeleton-shimmer/);
});

test("getLibraryCoverUrl downsizes AniList and remote Suwayomi covers for low VRAM", async () => {
  const { getLibraryCoverUrl } = await vite.ssrLoadModule(
    "/src/features/library/virtualWindow.ts"
  );
  assert.equal(
    getLibraryCoverUrl(
      "https://s4.anilist.co/file/anilistcdn/media/manga/cover/large/bx123.jpg",
      "comfortable"
    ),
    "https://s4.anilist.co/file/anilistcdn/media/manga/cover/medium/bx123.jpg"
  );
  assert.equal(
    getLibraryCoverUrl(
      "https://s4.anilist.co/file/anilistcdn/media/manga/cover/large/bx123.jpg",
      "large"
    ),
    "https://s4.anilist.co/file/anilistcdn/media/manga/cover/large/bx123.jpg"
  );
  assert.equal(
    getLibraryCoverUrl(
      "koosuto-media://localhost/remote?url=https%3A%2F%2Fserver%2Fapi%2Fv1%2Fmanga%2F1%2Fthumbnail",
      "comfortable"
    ),
    "koosuto-media://localhost/remote?url=https%3A%2F%2Fserver%2Fapi%2Fv1%2Fmanga%2F1%2Fthumbnail&thumb=360"
  );
  assert.equal(
    getLibraryCoverUrl(
      "http://koosuto-media.localhost/remote?url=https%3A%2F%2Fserver%2Fapi%2Fv1%2Fmanga%2F1%2Fthumbnail",
      "compact"
    ),
    "http://koosuto-media.localhost/remote?url=https%3A%2F%2Fserver%2Fapi%2Fv1%2Fmanga%2F1%2Fthumbnail&thumb=240"
  );
});

test("all library layouts use downscaled cover URLs and viewport-capped scroll rail", async () => {
  const { LibraryView } = await vite.ssrLoadModule("/src/features/library/LibraryView.tsx");
  const { computeLibraryRowWindow } = await vite.ssrLoadModule("/src/features/library/virtualWindow.ts");
  const win = computeLibraryRowWindow(153, 5, 320, 0, 200, 800, 2);
  assert.equal(win.totalRows, 31);
  assert.equal(win.totalHeightPx, 31 * 320);

  const entry = {
    id: 42,
    titleRomaji: "Remote Cover Test",
    customLists: [],
    synonyms: [],
    status: "CURRENT",
    coverUrl: "koosuto-media://localhost/remote?url=https%3A%2F%2Fserver%2Fapi%2Fv1%2Fmanga%2F42%2Fthumbnail",
    binding: { providerType: "suwayomi", sourceId: "1", mangaId: "42", sourceName: "Mock" },
    progress: 1,
    latestAvailable: 10,
    unreadCount: 1,
  };

  for (const libraryLayout of layouts) {
    const html = renderToStaticMarkup(createElement(LibraryView, {
      entries: [entry],
      continueItems: [],
      updatesByEntry: {},
      settings: { libraryLayout, animateLibraryThumbnails: true },
    }));
    assert.match(html, /data-scroll-proxy/);
    assert.match(html, /data-scroll-rail/);
    assert.match(html, /thumb=(240|360|480)/, `expected downscaled thumb URL in ${libraryLayout} layout`);
    assert.doesNotMatch(html, /loading="lazy"/, `virtualized ${libraryLayout} layout must not keep lazy offscreen placeholders`);
    if (libraryLayout !== "list") {
      assert.match(html, /grid-template-columns:repeat\(/, `expected explicit JS-synced grid columns in ${libraryLayout}`);
    }
  }
});
