import type { ChapterHistoryState, LibraryEntry, NormalizedChapter } from "@/api/commands";

export function continueShelf(entries: LibraryEntry[]) {
  return entries.flatMap(e => e.resume ? [e.resume] : [])
    .sort((a, b) => Date.parse(b.readAt) - Date.parse(a.readAt))
    .slice(0, 6);
}

export function canIncrement(entry: LibraryEntry) {
  const cap = entry.latestAvailable ?? entry.totalChapters;
  return entry.unreadCount !== 0 &&
    (cap == null ? entry.status !== "COMPLETED" : entry.progress + 1 <= cap);
}

export function progressPercent(progress: number, total: number | null) {
  if (!total || total <= 0) return 0;
  return progress >= total ? 100 : Math.min(99, Math.round(progress / total * 100));
}

export function hasReadChapter(
  ch: NormalizedChapter, progress: number, history: Record<string, ChapterHistoryState>
) {
  return (ch.chapterNumber !== null && ch.chapterNumber <= progress) ||
    [ch, ...ch.alternatives].some(c => c.isRead || history[c.id]?.completed);
}

export function nextUnreadIndex(
  chapters: NormalizedChapter[], progress: number, history: Record<string, ChapterHistoryState>
) {
  let next = -1;
  for (const [i, ch] of chapters.entries()) {
    if (ch.isOutlier || hasReadChapter(ch, progress, history)) continue;
    if (next < 0 || (ch.chapterNumber ?? Infinity) < (chapters[next].chapterNumber ?? Infinity)) next = i;
  }
  return next;
}
