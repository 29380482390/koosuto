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

test("local removal excludes hidden, remote, tracked and empty selections", async () => {
  const { removableSelection } = await vite.ssrLoadModule("/src/features/library/LibraryView.tsx");
  const local = { id: 1, localOnly: true, anilistId: null };
  const bound = { ...local, id: 2, binding: { providerType: "suwayomi" } };
  const visible = [local, bound];
  assert.deepEqual(removableSelection(visible, new Set([2])), [bound]);
  assert.deepEqual(removableSelection(visible, new Set([1, 2])), visible);
  assert.deepEqual(removableSelection(visible, new Set([1, 3])), []);
  assert.deepEqual(removableSelection(visible, new Set()), []);
  for (const props of [{localOnly: false}, {anilistId: 42}, {suwayomi: {categoryIds: []}}]) {
    assert.deepEqual(removableSelection([local, { ...bound, ...props }], new Set([1, 2])), []);
  }
});
