import { useLayoutEffect, useRef } from "react";

interface RelRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

const flipCleanupMap = new WeakMap<HTMLElement, () => void>();

function clearFlipInline(el: HTMLElement) {
  const prevCleanup = flipCleanupMap.get(el);
  if (prevCleanup) {
    prevCleanup();
  }
}

function attachFlipCleanup(el: HTMLElement, durationMs: number) {
  clearFlipInline(el);
  let done = false;
  const finish = () => {
    if (done) return;
    done = true;
    window.clearTimeout(timer);
    el.removeEventListener("transitionend", onEnd);
    el.style.transition = "";
    el.style.transformOrigin = "";
    el.style.transform = "";
    el.style.opacity = "";
    if (flipCleanupMap.get(el) === finish) {
      flipCleanupMap.delete(el);
    }
  };
  const onEnd = (e: TransitionEvent) => {
    if (e.target !== el || e.propertyName !== "transform") return;
    finish();
  };
  const timer = window.setTimeout(finish, durationMs + 90);
  el.addEventListener("transitionend", onEnd);
  flipCleanupMap.set(el, finish);
}

function measureRelativeRects(container: HTMLElement, nodes: HTMLElement[]) {
  // Clear any in-flight FLIP transforms so destinations are always measured cleanly
  for (const el of nodes) {
    clearFlipInline(el);
  }
  const containerRect = container.getBoundingClientRect();
  const rects = new Map<string, RelRect>();
  for (const el of nodes) {
    const id = el.dataset.flipId;
    if (!id) continue;
    const r = el.getBoundingClientRect();
    rects.set(id, {
      left: r.left - containerRect.left,
      top: r.top - containerRect.top,
      width: r.width,
      height: r.height,
    });
  }
  return { containerRect, rects };
}

/**
 * Lightweight, zero-dependency GPU-composited FLIP layout animator.
 * Smoothly animates `[data-flip-id]` children whenever they reorder (sort/pin/filter),
 * change layout mode (Grid / Cover Wall / Wide / Showcase / Compact / List), or reflow on width resize.
 * Measures positions relative to `container` so scrolling never creates phantom vertical deltas.
 */
export function useFlipLayout(
  containerRef: React.RefObject<HTMLElement | null>,
  deps: readonly unknown[],
  enabled = true
) {
  const prevRectsRef = useRef<Map<string, RelRect>>(new Map());
  const prevLayoutModeRef = useRef<unknown>(deps[0]);
  const prevWidthRef = useRef<number>(0);

  useLayoutEffect(() => {
    if (!enabled) {
      prevRectsRef.current = new Map();
      return;
    }
    const container = containerRef.current;
    if (!container) return;

    const reducedMotion =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    const nodes = Array.from(
      container.querySelectorAll<HTMLElement>("[data-flip-id]")
    );
    const { containerRect, rects: nextRects } = measureRelativeRects(
      container,
      nodes
    );
    const vh = window.innerHeight || 1000;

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
        const viewportTop = containerRect.top + next.top;
        const viewportBottom = viewportTop + next.height;
        if (viewportBottom < -120 || viewportTop > vh + 120) continue;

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
          attachFlipCleanup(el, 300);
        }
      }
    }

    prevRectsRef.current = nextRects;
    prevLayoutModeRef.current = deps[0];
    prevWidthRef.current = container.clientWidth;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, enabled]);

  // Only animate column reflows when container WIDTH actually changes (never on height/scroll updates)
  useLayoutEffect(() => {
    if (!enabled) return;
    const container = containerRef.current;
    if (!container || typeof ResizeObserver === "undefined") return;
    prevWidthRef.current = container.clientWidth;
    let raf = 0;
    const ro = new ResizeObserver(() => {
      if (raf) cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        const nextWidth = container.clientWidth;
        const widthChanged =
          prevWidthRef.current > 0 && Math.abs(nextWidth - prevWidthRef.current) > 2;
        prevWidthRef.current = nextWidth;

        // Skip layout reads completely when only container height changed (e.g. scrolling/image loads)
        if (!widthChanged) {
          return;
        }

        const nodes = Array.from(
          container.querySelectorAll<HTMLElement>("[data-flip-id]")
        );
        const { containerRect, rects: nextRects } = measureRelativeRects(
          container,
          nodes
        );

        const reducedMotion = window.matchMedia(
          "(prefers-reduced-motion: reduce)"
        ).matches;
        const vh = window.innerHeight || 1000;

        if (!reducedMotion && prevRectsRef.current.size > 0) {
          const toAnimate: HTMLElement[] = [];
          for (const el of nodes) {
            const id = el.dataset.flipId;
            if (!id) continue;
            const prev = prevRectsRef.current.get(id);
            const next = nextRects.get(id);
            if (!prev || !next) continue;
            const viewportTop = containerRect.top + next.top;
            const viewportBottom = viewportTop + next.height;
            if (viewportBottom < -120 || viewportTop > vh + 120) continue;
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
              attachFlipCleanup(el, 260);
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
  }, [containerRef, enabled]);
}
