import { useLayoutEffect, useRef } from "react";

/**
 * Lightweight, zero-dependency GPU-composited FLIP layout animator.
 * Smoothly animates `[data-flip-id]` children whenever they reorder (sort/pin/filter),
 * change layout mode (Grid / Cover Wall / Wide / Showcase / Compact / List), or reflow on resize.
 * Only animates elements currently near the viewport so large AniList libraries stay 60fps.
 */
export function useFlipLayout(
  containerRef: React.RefObject<HTMLElement | null>,
  deps: readonly unknown[]
) {
  const prevRectsRef = useRef<Map<string, DOMRect>>(new Map());
  const prevLayoutModeRef = useRef<unknown>(deps[0]);

  useLayoutEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const reducedMotion =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    const nodes = Array.from(
      container.querySelectorAll<HTMLElement>("[data-flip-id]")
    );
    const nextRects = new Map<string, DOMRect>();
    const vh = window.innerHeight || 1000;

    for (const el of nodes) {
      const id = el.dataset.flipId;
      if (!id) continue;
      nextRects.set(id, el.getBoundingClientRect());
    }

    const prevRects = prevRectsRef.current;
    const layoutChanged = prevLayoutModeRef.current !== deps[0];

    if (!reducedMotion && prevRects.size > 0) {
      const toAnimate: HTMLElement[] = [];

      for (const el of nodes) {
        const id = el.dataset.flipId;
        if (!id) continue;
        const next = nextRects.get(id);
        if (!next || next.width === 0 || next.height === 0) continue;

        // Skip off-screen cards to keep large libraries instant
        if (next.bottom < -120 || next.top > vh + 120) continue;

        const prev = prevRects.get(id);
        if (!prev) {
          // Newly revealed item: gentle fade + lift
          el.style.transition = "none";
          el.style.opacity = "0";
          el.style.transform = "translate3d(0, 8px, 0)";
          toAnimate.push(el);
          continue;
        }

        const dx = prev.left - next.left;
        const dy = prev.top - next.top;
        const sx = prev.width / next.width;
        const sy = prev.height / next.height;
        const moved = Math.abs(dx) > 1.5 || Math.abs(dy) > 1.5;
        const resized =
          layoutChanged && (Math.abs(sx - 1) > 0.04 || Math.abs(sy - 1) > 0.04);

        if (!moved && !resized) continue;

        el.style.transition = "none";
        el.style.transformOrigin = "top left";
        if (resized) {
          el.style.transform = `translate3d(${dx}px, ${dy}px, 0) scale(${sx}, ${sy})`;
        } else {
          el.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
        }
        toAnimate.push(el);
      }

      if (toAnimate.length > 0) {
        // Single layout flush for the whole batch
        container.getBoundingClientRect();

        for (const el of toAnimate) {
          el.style.transition =
            "transform 300ms cubic-bezier(0.22, 1, 0.36, 1), opacity 220ms ease-out";
          el.style.transform = "";
          el.style.opacity = "";

          const cleanup = () => {
            el.style.transition = "";
            el.style.transformOrigin = "";
            el.removeEventListener("transitionend", cleanup);
          };
          el.addEventListener("transitionend", cleanup);
        }
      }
    }

    prevRectsRef.current = nextRects;
    prevLayoutModeRef.current = deps[0];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);

  // Also capture fresh rects smoothly during window resize so column reflows animate nicely
  useLayoutEffect(() => {
    const container = containerRef.current;
    if (!container || typeof ResizeObserver === "undefined") return;
    let raf = 0;
    const ro = new ResizeObserver(() => {
      if (raf) cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        const reducedMotion = window.matchMedia(
          "(prefers-reduced-motion: reduce)"
        ).matches;
        const nodes = Array.from(
          container.querySelectorAll<HTMLElement>("[data-flip-id]")
        );
        const nextRects = new Map<string, DOMRect>();
        const vh = window.innerHeight || 1000;
        for (const el of nodes) {
          const id = el.dataset.flipId;
          if (id) nextRects.set(id, el.getBoundingClientRect());
        }

        if (!reducedMotion && prevRectsRef.current.size > 0) {
          const toAnimate: HTMLElement[] = [];
          for (const el of nodes) {
            const id = el.dataset.flipId;
            if (!id) continue;
            const prev = prevRectsRef.current.get(id);
            const next = nextRects.get(id);
            if (!prev || !next || next.bottom < -120 || next.top > vh + 120)
              continue;
            const dx = prev.left - next.left;
            const dy = prev.top - next.top;
            if (Math.abs(dx) < 3 && Math.abs(dy) < 3) continue;
            el.style.transition = "none";
            el.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
            toAnimate.push(el);
          }
          if (toAnimate.length > 0) {
            container.getBoundingClientRect();
            for (const el of toAnimate) {
              el.style.transition =
                "transform 260ms cubic-bezier(0.22, 1, 0.36, 1)";
              el.style.transform = "";
              const cleanup = () => {
                el.style.transition = "";
                el.removeEventListener("transitionend", cleanup);
              };
              el.addEventListener("transitionend", cleanup);
            }
          }
        }
        prevRectsRef.current = nextRects;
      });
    });
    ro.observe(container);
    return () => {
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
    };
  }, [containerRef]);
}
