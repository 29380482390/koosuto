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
  const currentTargetRef = useRef<Element | null>(null);
  const suppressedTitleRef = useRef<{ node: Element; value: string } | null>(
    null
  );

  useEffect(() => {
    const clearTimer = () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };

    const restoreSuppressedTitle = () => {
      const saved = suppressedTitleRef.current;
      suppressedTitleRef.current = null;
      if (saved && saved.node.isConnected && !saved.node.hasAttribute("title")) {
        saved.node.setAttribute("title", saved.value);
      }
    };

    const hide = () => {
      if (
        timerRef.current === null &&
        currentTargetRef.current === null &&
        suppressedTitleRef.current === null
      ) {
        return;
      }
      clearTimer();
      restoreSuppressedTitle();
      currentTargetRef.current = null;
      setTargetTip(null);
      setPlaced(null);
    };

    const findTipTarget = (
      el: EventTarget | null
    ): { node: Element; text: string; fromTitle: boolean } | null => {
      // Traverse Element (not just HTMLElement) so hovering SVG icons inside buttons works!
      let node: Element | null = el instanceof Element ? el : null;
      while (node) {
        if (
          suppressedTitleRef.current &&
          suppressedTitleRef.current.node === node
        ) {
          return {
            node,
            text: suppressedTitleRef.current.value,
            fromTitle: true,
          };
        }
        const nativeTitle = node.getAttribute("title");
        if (nativeTitle && nativeTitle.trim().length > 0) {
          return { node, text: nativeTitle.trim(), fromTitle: true };
        }
        const dataTip = node.getAttribute("data-tip");
        if (dataTip && dataTip.trim().length > 0) {
          return { node, text: dataTip.trim(), fromTitle: false };
        }
        node = node.parentElement;
      }
      return null;
    };

    const onPointerOver = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const found = findTipTarget(e.target);
      if (!found) {
        if (currentTargetRef.current) hide();
        return;
      }
      if (found.node === currentTargetRef.current) return;

      clearTimer();
      restoreSuppressedTitle();
      currentTargetRef.current = found.node;

      if (found.fromTitle) {
        suppressedTitleRef.current = { node: found.node, value: found.text };
        found.node.removeAttribute("title");
      }

      const targetNode = found.node;
      const text = found.text;

      timerRef.current = window.setTimeout(() => {
        if (currentTargetRef.current !== targetNode || !targetNode.isConnected)
          return;
        setTargetTip({
          text,
          anchorRect: targetNode.getBoundingClientRect(),
        });
      }, 320);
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
      restoreSuppressedTitle();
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
    const rawTop = placeAbove
      ? anchorRect.top - box.height - 8
      : anchorRect.bottom + 8;
    const clampedTop = Math.round(
      Math.max(8, Math.min(window.innerHeight - box.height - 8, rawTop))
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
      className="animate-fade-soft fixed z-[120] max-w-[min(300px,calc(100vw-20px))] px-3 py-1.5 rounded-lg border border-border bg-surface text-fg text-xs font-medium leading-snug shadow-lg pointer-events-none"
    >
      {targetTip.text}
    </div>
  );
}
