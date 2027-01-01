import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ChevronDown, Check } from "lucide-react";

export interface ThemedSelectOption {
  value: string;
  label: string;
}

interface ThemedSelectProps {
  value: string;
  options: ThemedSelectOption[];
  onChange: (value: string) => void;
  prefixIcon?: React.ReactNode;
  className?: string;
  buttonClassName?: string;
  align?: "left" | "right";
  title?: string;
  size?: "sm" | "md";
}

/**
 * Portal-rendered, keyboard-accessible custom dropdown that inherits Koosuto's exact
 * GTK/Windows semantic tokens and automatically flips upward when near the bottom of the window.
 */
export function ThemedSelect({
  value,
  options,
  onChange,
  prefixIcon,
  className = "",
  buttonClassName = "",
  align = "left",
  title,
  size = "md",
}: ThemedSelectProps) {
  const [open, setOpen] = useState(false);
  const [highlightIdx, setHighlightIdx] = useState(0);
  const [menuPos, setMenuPos] = useState<{
    left: number;
    top: number;
    minWidth: number;
    maxHeight: number;
  } | null>(null);

  const rootRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const highlightIdxRef = useRef(0);
  highlightIdxRef.current = highlightIdx;

  const selected =
    options.find((o) => o.value === value) ??
    options[0] ?? { value: "", label: "" };

  // Compute viewport-clamped integer-pixel portal coordinates (auto-flips above trigger when near bottom!)
  useLayoutEffect(() => {
    if (!open || !triggerRef.current) {
      setMenuPos(null);
      return;
    }

    const updatePos = () => {
      const btn = triggerRef.current;
      if (!btn) return;
      const rect = btn.getBoundingClientRect();
      const gap = 6;
      const estMenuHeight = Math.min(264, options.length * 32 + 12);
      const spaceBelow = window.innerHeight - rect.bottom - 12;
      const spaceAbove = rect.top - 12;

      const openUp = spaceBelow < estMenuHeight && spaceAbove > spaceBelow;
      const maxHeight = Math.max(
        110,
        Math.min(264, Math.floor(openUp ? spaceAbove - gap : spaceBelow - gap))
      );
      const actualHeight = menuRef.current
        ? Math.min(menuRef.current.scrollHeight + 2, maxHeight)
        : Math.min(estMenuHeight, maxHeight);
      const actualWidth = menuRef.current
        ? Math.max(menuRef.current.offsetWidth, rect.width)
        : Math.max(rect.width, 140);

      const rawLeft =
        align === "right" ? rect.right - actualWidth : rect.left;
      const left = Math.round(
        Math.max(10, Math.min(window.innerWidth - actualWidth - 10, rawLeft))
      );
      const top = Math.round(
        openUp ? rect.top - actualHeight - gap : rect.bottom + gap
      );

      setMenuPos({
        left,
        top: Math.max(10, top),
        minWidth: Math.round(rect.width),
        maxHeight,
      });
    };

    updatePos();
    // Re-measure once mounted so actual width/height are exact
    const raf = requestAnimationFrame(updatePos);
    const onResize = () => updatePos();
    const onScroll = (e: Event) => {
      if (menuRef.current && e.target === menuRef.current) return;
      updatePos();
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("scroll", onScroll, true);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("scroll", onScroll, true);
    };
  }, [open, align, options.length]);

  // Initialize highlight index only when opening (not on every hover/arrow press!)
  useEffect(() => {
    if (!open) return;
    const idx = Math.max(
      0,
      options.findIndex((o) => o.value === value)
    );
    setHighlightIdx(idx);
    highlightIdxRef.current = idx;
  }, [open, value, options]);

  useEffect(() => {
    if (!open) return;

    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (
        rootRef.current?.contains(t) ||
        menuRef.current?.contains(t)
      ) {
        return;
      }
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setHighlightIdx((i) => {
          const next = Math.min(options.length - 1, i + 1);
          highlightIdxRef.current = next;
          menuRef.current
            ?.querySelector<HTMLElement>(`[data-opt-idx="${next}"]`)
            ?.scrollIntoView({ block: "nearest" });
          return next;
        });
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setHighlightIdx((i) => {
          const next = Math.max(0, i - 1);
          highlightIdxRef.current = next;
          menuRef.current
            ?.querySelector<HTMLElement>(`[data-opt-idx="${next}"]`)
            ?.scrollIntoView({ block: "nearest" });
          return next;
        });
      } else if (e.key === "Enter") {
        e.preventDefault();
        const opt = options[highlightIdxRef.current];
        if (opt) {
          onChange(opt.value);
          setOpen(false);
        }
      }
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, options, onChange]);

  const sizePad =
    size === "sm"
      ? "h-8 px-3 text-xs gap-1.5"
      : "h-9 px-3.5 text-[13px] gap-2";

  return (
    <div ref={rootRef} className={`relative inline-block ${className}`}>
      <button
        ref={triggerRef}
        type="button"
        title={title}
        onClick={() => setOpen((v) => !v)}
        className={`btn-surface w-full inline-flex items-center justify-between rounded-full bg-surface text-fg cursor-pointer ${sizePad} ${buttonClassName}`}
      >
        <span className="inline-flex items-center gap-1.5 min-w-0">
          {prefixIcon}
          <span className="truncate font-medium">{selected.label}</span>
        </span>
        <ChevronDown
          className={`h-3.5 w-3.5 text-muted shrink-0 transition-transform duration-150 ${
            open ? "rotate-180" : ""
          }`}
        />
      </button>

      {open &&
        createPortal(
          <div
            ref={menuRef}
            style={{
              left: menuPos ? menuPos.left : -9999,
              top: menuPos ? menuPos.top : -9999,
              minWidth: menuPos ? menuPos.minWidth : 120,
              maxHeight: menuPos ? menuPos.maxHeight : 264,
              opacity: menuPos ? 1 : 0,
            }}
            className="fixed z-[110] w-max max-w-[260px] overflow-y-auto rounded-xl border border-border bg-surface text-fg shadow-2xl p-1 transition-opacity duration-100"
          >
            {options.map((opt, idx) => {
              const isSelected = opt.value === value;
              const isHighlighted = idx === highlightIdx;
              return (
                <button
                  key={opt.value}
                  data-opt-idx={idx}
                  type="button"
                  onMouseEnter={() => setHighlightIdx(idx)}
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                  className={`w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-3 cursor-pointer transition-colors ${
                    isSelected
                      ? "bg-accent/18 text-accent font-semibold"
                      : isHighlighted
                        ? "bg-window text-fg"
                        : "text-fg/90 hover:bg-window"
                  }`}
                >
                  <span className="truncate">{opt.label}</span>
                  {isSelected && <Check className="h-3.5 w-3.5 shrink-0" />}
                </button>
              );
            })}
          </div>,
          document.body
        )}
    </div>
  );
}
