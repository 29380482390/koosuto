import type { ReaderKeybinds } from "@/api/commands";

export const DEFAULT_READER_KEYBINDS: ReaderKeybinds = {
  nextPage: "ArrowRight",
  prevPage: "ArrowLeft",
  nextChapter: "n",
  prevChapter: "p",
  toggleHud: "m",
  toggleFullscreen: "f",
  toggleAutoScroll: "g",
  autoScrollFaster: "]",
  autoScrollSlower: "[",
  bookmarkPage: "b",
  toggleCoverOffset: "c",
};

export const KEYBIND_LABELS: Array<{
  field: keyof ReaderKeybinds;
  label: string;
  description: string;
}> = [
  {
    field: "nextPage",
    label: "Next Page / Scroll Down",
    description: "Advance page (or step forward in scroll mode)",
  },
  {
    field: "prevPage",
    label: "Previous Page / Scroll Up",
    description: "Go back one page (or step backward in scroll mode)",
  },
  {
    field: "nextChapter",
    label: "Next Chapter",
    description: "Jump straight to the next chapter",
  },
  {
    field: "prevChapter",
    label: "Previous Chapter",
    description: "Jump back to the previous chapter",
  },
  {
    field: "toggleHud",
    label: "Toggle Reader HUD",
    description: "Pin or hide top & bottom reader bars",
  },
  {
    field: "toggleFullscreen",
    label: "Toggle Fullscreen",
    description: "Enter or exit borderless fullscreen",
  },
  {
    field: "toggleAutoScroll",
    label: "Toggle Auto-Scroll",
    description: "Hands-free smooth vertical scroll in Long-Strip mode",
  },
  {
    field: "autoScrollFaster",
    label: "Auto-Scroll Faster",
    description: "Increase smooth auto-scroll speed",
  },
  {
    field: "autoScrollSlower",
    label: "Auto-Scroll Slower",
    description: "Decrease smooth auto-scroll speed",
  },
  {
    field: "bookmarkPage",
    label: "Bookmark Page",
    description: "Save or edit a bookmark on the current page",
  },
  {
    field: "toggleCoverOffset",
    label: "Toggle Cover Offset",
    description: "Render page 1 solo in Double-Page Spread mode",
  },
];

export function resolveKeybinds(
  custom?: Partial<ReaderKeybinds> | null
): ReaderKeybinds {
  return {
    ...DEFAULT_READER_KEYBINDS,
    ...(custom ?? {}),
  };
}

export function keyMatches(eventKey: string, boundKey: string): boolean {
  if (!boundKey) return false;
  if (boundKey.length === 1) {
    return eventKey.toLowerCase() === boundKey.toLowerCase();
  }
  return eventKey === boundKey;
}

export function formatKeyLabel(key: string): string {
  switch (key) {
    case "ArrowRight":
      return "→";
    case "ArrowLeft":
      return "←";
    case "ArrowUp":
      return "↑";
    case "ArrowDown":
      return "↓";
    case " ":
      return "Space";
    case "Escape":
      return "Esc";
    case "Tab":
      return "Tab";
    default:
      return key.length === 1 ? key.toUpperCase() : key;
  }
}
