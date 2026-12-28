import { useEffect } from "react";

/**
 * Lightweight frame-rate independent (60Hz..180Hz) inertia wheel smooth-scrolling
 * across all vertically scrollable app views. Automatically skips pinch-zoom, horizontal scroll,
 * trackpad fine-grain gestures, reduced-motion, and `[data-native-scroll]` containers.
 */
export function useSmoothScroll(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

    const states = new WeakMap<
      HTMLElement,
      { target: number; current: number; raf: number; lastTs: number }
    >();

    const findScrollable = (start: EventTarget | null): HTMLElement | null => {
      let node = start instanceof HTMLElement ? start : null;
      while (node && node !== document.documentElement) {
        if (node.hasAttribute("data-native-scroll")) return null;
        const style = window.getComputedStyle(node);
        const oy = style.overflowY;
        if (
          (oy === "auto" || oy === "scroll") &&
          node.scrollHeight > node.clientHeight + 2
        ) {
          return node;
        }
        node = node.parentElement;
      }
      return null;
    };

    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey || e.shiftKey || Math.abs(e.deltaY) < 0.5) {
        return;
      }
      // Trackpads emit many tiny pixel deltas (< 28px); let OS kinetic trackpad scrolling handle those natively!
      if (e.deltaMode === 0 && Math.abs(e.deltaY) < 24) {
        return;
      }

      const el = findScrollable(e.target);
      if (!el) return;

      const deltaPx =
        e.deltaMode === 1
          ? e.deltaY * 36
          : e.deltaMode === 2
            ? e.deltaY * el.clientHeight * 0.85
            : e.deltaY;

      const maxScroll = el.scrollHeight - el.clientHeight;
      if (maxScroll <= 0) return;

      // Allow boundary handoff if already at top/bottom edge
      const atTop = el.scrollTop <= 0 && deltaPx < 0;
      const atBottom = el.scrollTop >= maxScroll - 1 && deltaPx > 0;
      if (atTop || atBottom) return;

      e.preventDefault();

      let st = states.get(el);
      if (!st) {
        st = {
          target: el.scrollTop,
          current: el.scrollTop,
          raf: 0,
          lastTs: performance.now(),
        };
        states.set(el, st);
      }

      // If user dragged scrollbar externally, re-sync current & target
      if (Math.abs(el.scrollTop - st.current) > 40) {
        st.current = el.scrollTop;
        st.target = el.scrollTop;
      }

      st.target = Math.max(0, Math.min(maxScroll, st.target + deltaPx));

      if (!st.raf) {
        st.lastTs = performance.now();
        const step = (now: number) => {
          const cur = states.get(el);
          if (!cur) return;
          const dt = Math.min(0.05, Math.max(0.001, (now - cur.lastTs) / 1000));
          cur.lastTs = now;

          // Exponential smoothing: buttery on 60Hz, 120Hz, 144Hz, and 180Hz identically
          const alpha = 1 - Math.exp(-15 * dt);
          cur.current += (cur.target - cur.current) * alpha;
          el.scrollTop = cur.current;

          if (Math.abs(cur.target - cur.current) < 0.6) {
            el.scrollTop = cur.target;
            cur.current = cur.target;
            cur.raf = 0;
            return;
          }
          cur.raf = requestAnimationFrame(step);
        };
        st.raf = requestAnimationFrame(step);
      }
    };

    window.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      window.removeEventListener("wheel", onWheel);
    };
  }, [enabled]);
}
