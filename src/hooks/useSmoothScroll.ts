import { useEffect } from "react";

interface ScrollState {
  target: number;
  current: number;
  lastApplied: number;
  maxScroll: number;
  raf: number;
  lastTs: number;
}

const SCROLL_KEYS = new Set([
  "ArrowUp",
  "ArrowDown",
  "PageUp",
  "PageDown",
  "Home",
  "End",
  " ",
]);

/**
 * Lightweight frame-rate independent (60Hz..180Hz) inertia wheel smooth-scrolling
 * for discrete mouse wheels across vertically scrollable app views.
 *
 * Strictly defers to native OS scrolling for touchscreens, trackpads/touchpads,
 * pinch-zoom, horizontal scroll, scrollbar drags, keyboard scroll, reduced-motion,
 * and `[data-native-scroll]` containers.
 */
export function useSmoothScroll(enabled: boolean) {
  useEffect(() => {
    const reducedMotion = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    const smoothActive = enabled && !reducedMotion;

    const states = new Map<HTMLElement, ScrollState>();
    let isTouching = false;
    let lastTouchTs = -Infinity;
    let lastTrackpadTs = -Infinity;
    let lastWheelTs = -Infinity;
    let lastAbsDeltaY = 0;

    const stopElement = (el: HTMLElement) => {
      const st = states.get(el);
      if (st) {
        if (st.raf) cancelAnimationFrame(st.raf);
        states.delete(el);
      }
    };

    const stopAll = () => {
      for (const st of states.values()) {
        if (st.raf) cancelAnimationFrame(st.raf);
      }
      states.clear();
    };

    const findScrollable = (
      start: EventTarget | null
    ): { el: HTMLElement; isProxy: boolean } | null => {
      let node = start instanceof HTMLElement ? start : null;
      while (node && node !== document.documentElement) {
        if (node.hasAttribute("data-native-scroll")) return null;
        const style = window.getComputedStyle(node);
        const oy = style.overflowY;
        if (
          (oy === "auto" || oy === "scroll") &&
          node.scrollHeight > node.clientHeight + 2
        ) {
          return { el: node, isProxy: false };
        }
        if (node.hasAttribute("data-scroll-proxy")) {
          const rail = node.querySelector<HTMLElement>("[data-scroll-rail]");
          if (rail && rail.scrollHeight > rail.clientHeight + 2) {
            return { el: rail, isProxy: true };
          }
        }
        node = node.parentElement;
      }
      return null;
    };

    const onTouchStart = () => {
      isTouching = true;
      lastTouchTs = performance.now();
      stopAll();
    };

    const onTouchMove = () => {
      isTouching = true;
      lastTouchTs = performance.now();
      stopAll();
    };

    const onTouchEnd = () => {
      isTouching = false;
      lastTouchTs = performance.now();
    };

    const onPointerDown = (e: PointerEvent) => {
      if (e.pointerType === "touch" || e.pointerType === "pen") {
        isTouching = true;
        lastTouchTs = performance.now();
      }
      // Cancels in-flight wheel animation if the user grabs a scrollbar or taps mid-scroll
      stopAll();
    };

    const onPointerUp = (e: PointerEvent) => {
      if (e.pointerType === "touch" || e.pointerType === "pen") {
        isTouching = false;
        lastTouchTs = performance.now();
      }
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (SCROLL_KEYS.has(e.key)) {
        stopAll();
      }
    };

    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey || e.shiftKey) {
        return;
      }

      const now = performance.now();

      // Never intercept wheel/scroll events synthesized during or shortly after a touch gesture
      if (isTouching || now - lastTouchTs < 1500) {
        stopAll();
        return;
      }

      const absY = Math.abs(e.deltaY);
      const absX = Math.abs(e.deltaX);
      if (absY < 0.5) return;

      // Distinguish discrete mouse wheels from touchpads / precision scroll devices:
      // Touchpads emit DOM_DELTA_PIXEL (0) events with small deltas, non-zero deltaX,
      // or rapid continuous bursts whose velocity changes frame-to-frame.
      let isTrackpad = false;
      if (e.deltaMode === 0) {
        const dtWheel = now - lastWheelTs;
        const varyingRapidBurst =
          dtWheel < 32 && lastAbsDeltaY > 0 && Math.abs(absY - lastAbsDeltaY) > 1.5;
        const looksLikeTrackpad =
          absX > 0 || absY < 45 || varyingRapidBurst;

        lastWheelTs = now;
        lastAbsDeltaY = absY;

        if (looksLikeTrackpad || now - lastTrackpadTs < 700) {
          lastTrackpadTs = now;
          isTrackpad = true;
          stopAll();
        }
      } else {
        lastWheelTs = now;
        lastAbsDeltaY = absY;
      }

      const found = findScrollable(e.target);
      if (!found) return;
      const { el, isProxy } = found;

      // For normal native overflow containers, let OS handle scrolling whenever
      // smooth scrolling is disabled or a trackpad/touchpad gesture is detected.
      if (!isProxy && (!smoothActive || isTrackpad)) {
        return;
      }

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
      if (atTop || atBottom) {
        stopElement(el);
        return;
      }

      e.preventDefault();

      // Viewport-capped proxy rail with smooth scroll OFF or trackpad: forward wheel directly
      if (isProxy && (!smoothActive || isTrackpad)) {
        el.scrollTop = Math.max(0, Math.min(maxScroll, el.scrollTop + deltaPx));
        el.dispatchEvent(new Event("koosuto-scroll"));
        return;
      }

      let st = states.get(el);
      if (!st || !st.raf || Math.abs(el.scrollTop - st.lastApplied) > 2) {
        if (st?.raf) cancelAnimationFrame(st.raf);
        st = {
          target: el.scrollTop,
          current: el.scrollTop,
          lastApplied: Math.round(el.scrollTop),
          maxScroll,
          raf: 0,
          lastTs: now,
        };
        states.set(el, st);
      } else {
        st.maxScroll = maxScroll;
      }

      st.target = Math.max(0, Math.min(maxScroll, st.target + deltaPx));

      if (!st.raf) {
        st.lastTs = now;
        const step = (ts: number) => {
          const cur = states.get(el);
          if (!cur) return;

          // Yield immediately if native scrolling (touch, trackpad, scrollbar, script) moved scrollTop
          if (Math.abs(el.scrollTop - cur.lastApplied) > 2) {
            cur.raf = 0;
            states.delete(el);
            return;
          }

          const dt = Math.min(0.05, Math.max(0.001, (ts - cur.lastTs) / 1000));
          cur.lastTs = ts;

          cur.target = Math.max(0, Math.min(cur.maxScroll, cur.target));

          // Exponential smoothing: identical feel across 60Hz, 120Hz, 144Hz, and 180Hz
          const alpha = 1 - Math.exp(-15 * dt);
          cur.current += (cur.target - cur.current) * alpha;

          // Snap to integer pixels so the GPU compositor doesn't re-rasterize subpixel text/tiles every frame
          const nextTop = Math.round(cur.current);
          if (nextTop !== cur.lastApplied) {
            el.scrollTop = nextTop;
            cur.lastApplied = nextTop;
            if (isProxy) el.dispatchEvent(new Event("koosuto-scroll"));
          }

          if (Math.abs(cur.target - cur.current) < 1.0) {
            const finalTop = Math.round(cur.target);
            if (finalTop !== cur.lastApplied) {
              el.scrollTop = finalTop;
              cur.lastApplied = finalTop;
              if (isProxy) el.dispatchEvent(new Event("koosuto-scroll"));
            }
            cur.current = finalTop;
            cur.raf = 0;
            states.delete(el);
            return;
          }
          cur.raf = requestAnimationFrame(step);
        };
        st.raf = requestAnimationFrame(step);
      }
    };

    window.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("touchstart", onTouchStart, { passive: true });
    window.addEventListener("touchmove", onTouchMove, { passive: true });
    window.addEventListener("touchend", onTouchEnd, { passive: true });
    window.addEventListener("touchcancel", onTouchEnd, { passive: true });
    window.addEventListener("pointerdown", onPointerDown, { passive: true });
    window.addEventListener("pointerup", onPointerUp, { passive: true });
    window.addEventListener("pointercancel", onPointerUp, { passive: true });
    window.addEventListener("keydown", onKeyDown, { passive: true });
    return () => {
      stopAll();
      window.removeEventListener("wheel", onWheel);
      window.removeEventListener("touchstart", onTouchStart);
      window.removeEventListener("touchmove", onTouchMove);
      window.removeEventListener("touchend", onTouchEnd);
      window.removeEventListener("touchcancel", onTouchEnd);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [enabled]);
}
