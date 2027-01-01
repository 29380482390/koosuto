import { useEffect, useId, useRef, useState } from "react";
import { ChevronDown, Tags } from "lucide-react";
import type { AppSettings } from "@/api/commands";

const choices = [
  ["showUnreadBadges", "Unread count"],
  ["showIncrementButton", "+1 · Mark next chapter read"],
  ["showAdultBadges", "18+ label"],
  ["showCountryBadges", "Country of origin"],
  ["animateLibraryThumbnails", "Animated thumbnails"],
] as const;

interface Props {
  settings: AppSettings | null;
  onChange: (patch: Partial<AppSettings>) => Promise<void>;
}

export function BadgePicker({ settings, onChange }: Props) {
  const [open, setOpen] = useState(false);
  const [above, setAbove] = useState(false);
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    const dismiss = (event: PointerEvent | FocusEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setOpen(false);
        trigger.current?.focus();
      }
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);

  return (
    <div ref={root} className="relative shrink-0">
      <button
        ref={trigger}
        type="button"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-label="Cover badges"
        title="Cover badges"
        onClick={event => {
          const rect = event.currentTarget.getBoundingClientRect();
          const below = window.innerHeight - rect.bottom;
          setAbove(below < 210 && rect.top > below);
          setOpen(!open);
        }}
        className={`btn-surface inline-flex items-center gap-1.5 h-9 px-3 rounded-full text-xs font-medium cursor-pointer ${
          open ? "border-accent text-accent bg-accent/10" : "bg-surface text-muted hover:text-fg"
        }`}
      >
        <Tags className="h-4 w-4" />
        <span className="hidden sm:inline">Badges</span>
        <ChevronDown className={`h-3.5 w-3.5 transition-transform ${open ? "rotate-180" : ""}`} />
      </button>
      {open && (
        <fieldset
          id={id}
          className={`absolute right-0 z-40 w-64 max-w-[85vw] min-w-0 p-1.5 rounded-2xl border border-border bg-surface shadow-xl text-xs ${
            above ? "bottom-full mb-1.5" : "top-full mt-1.5"
          }`}
        >
          <legend className="sr-only">Cover badges</legend>
          {choices.map(([key, label]) => (
            <label key={key} className="flex items-center justify-between gap-3 px-3 py-2.5 rounded-xl hover:bg-window focus-within:ring-1 focus-within:ring-accent cursor-pointer">
              {label}
              <input
                type="checkbox"
                checked={settings?.[key] ?? (key !== "showIncrementButton")}
                onChange={event => onChange({ [key]: event.target.checked })}
              />
            </label>
          ))}
        </fieldset>
      )}
    </div>
  );
}
