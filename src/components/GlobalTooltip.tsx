import { useEffect, useLayoutEffect, useRef, useState } from "react";

interface TooltipTarget {
  text: string;
  anchorRect: DOMRect;
}

interface PlacedTooltip {
  text: string;
  left: number;
  top: number;
}

/**
 * Replaces clunky native GTK/Windows OS `title` hover tooltips across the entire app
 * with a crisp, integer-pixel-aligned themed pill tooltip (zero translate(-50%) subpixel blur).
 */
export function GlobalTooltip() {
  const [targetTip, setTargetTip] = useState<TooltipTarget | null>(null);
  const [placed, setPlaced] = useState<PlacedTooltip | null>(null);
  const tipRef = useRef<HTMLDivElement | null>(null);
  const timerRef = useRef<number | null>(null);
  const currentTargetRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const clearTimer = () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };

    const hide = () => {
      clearTimer();
      currentTargetRef.current = null;
      setTargetTip(null);
      setPlaced(null);
    };

    const findTipTarget = (el: EventTarget | null): HTMLElement | null => {
      let node = el instanceof HTMLElement ? el : null;
      while (node) {
        const nativeTitle = node.getAttribute("title");
        if (nativeTitle && nativeTitle.trim().length > 0) {
          node.setAttribute("data-tip", nativeTitle.trim());
          node.removeAttribute("title");
          return node;
        }
        const dataTip = node.getAttribute("data-tip");
        if (dataTip && dataTip.trim().length > 0) {
          return node;
        }
        node = node.parentElement;
      }
      return null;
    };

    const onPointerOver = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const target = findTipTarget(e.target);
      if (!target) {
        if (currentTargetRef.current) hide();
        return;
      }
      if (target === currentTargetRef.current) return;

      clearTimer();
      currentTargetRef.current = target;
      const text = target.getAttribute("data-tip") ?? "";
      if (!text) return;

      timerRef.current = window.setTimeout(() => {
        if (currentTargetRef.current !== target || !target.isConnected) return;
        setTargetTip({
          text,
          anchorRect: target.getBoundingClientRect(),
        });
      }, 340);
    };

    const onPointerOut = (e: PointerEvent) => {
      const target = currentTargetRef.current;
      if (!target) return;
      const related = e.relatedTarget as Node | null;
      if (!related || !target.contains(related)) {
        hide();
      }
    };

    window.addEventListener("pointerover", onPointerOver, true);
    window.addEventListener("pointerout", onPointerOut, true);
    window.addEventListener("pointerdown", hide, true);
    window.addEventListener("scroll", hide, true);
    window.addEventListener("keydown", hide, true);
    window.addEventListener("blur", hide);

    return () => {
      clearTimer();
      window.removeEventListener("pointerover", onPointerOver, true);
      window.removeEventListener("pointerout", onPointerOut, true);
      window.removeEventListener("pointerdown", hide, true);
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("keydown", hide, true);
      window.removeEventListener("blur", hide);
    };
  }, []);

  // Measure actual rendered dimensions and snap to exact integer pixels (eliminates 1x WebKitGTK blur!)
  useLayoutEffect(() => {
    if (!targetTip || !tipRef.current) return;
    const box = tipRef.current.getBoundingClientRect();
    const { anchorRect, text } = targetTip;

    const rawLeft = anchorRect.left + (anchorRect.width - box.width) / 2;
    const clampedLeft = Math.round(
      Math.max(10, Math.min(window.innerWidth - box.width - 10, rawLeft))
    );

    const placeAbove =
      anchorRect.bottom + box.height + 14 > window.innerHeight &&
      anchorRect.top > box.height + 14;
    const clampedTop = Math.round(
      placeAbove ? anchorRect.top - box.height - 8 : anchorRect.bottom + 8
    );

    setPlaced({ text, left: clampedLeft, top: clampedTop });
  }, [targetTip]);

  if (!targetTip) return null;

  return (
    <div
      ref={tipRef}
      style={{
        left: placed ? placed.left : -9999,
        top: placed ? placed.top : -9999,
        opacity: placed ? 1 : 0,
      }}
      className="fixed z-[120] max-w-[300px] px-3 py-1.5 rounded-lg border border-border bg-surface text-fg text-xs font-medium leading-snug shadow-lg pointer-events-none transition-opacity duration-120"
    >
      {targetTip.text}
    </div>
  );
}
