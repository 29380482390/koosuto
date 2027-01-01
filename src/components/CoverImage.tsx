import { memo, useEffect, useRef, useState } from "react";

interface CoverImageProps {
  src: string | null | undefined;
  alt: string;
  fallbackText?: string;
  className?: string;
  imgClassName?: string;
  eager?: boolean;
  /** When false, disables shimmer/fade-in transitions for ultra-lightweight rendering. */
  animated?: boolean;
  /** When true (during rapid fling scrolling), defers loading undecoded covers until scroll slows down. */
  deferLoad?: boolean;
}

/**
 * Bounded LRU set of cover URLs already decoded in this session.
 * When virtualized library rows scroll back into view, previously decoded covers
 * mount at opacity: 1 immediately with zero shimmer or fade-in flicker.
 */
const DECODED_COVERS = new Set<string>();
const MAX_DECODED_COVERS = 600;

function markCoverDecoded(url: string) {
  if (DECODED_COVERS.has(url)) return;
  if (DECODED_COVERS.size >= MAX_DECODED_COVERS) {
    const oldest = DECODED_COVERS.values().next().value;
    if (oldest) DECODED_COVERS.delete(oldest);
  }
  DECODED_COVERS.add(url);
}

/** Lightweight cover image with zero-flicker decoded cache, fast-scroll decode gating, and VRAM cleanup on unmount. */
export const CoverImage = memo(function CoverImage({
  src,
  alt,
  fallbackText,
  className = "h-full w-full",
  imgClassName = "",
  eager = false,
  animated = true,
  deferLoad = false,
}: CoverImageProps) {
  const imgRef = useRef<HTMLImageElement | null>(null);
  const alreadyDecoded = Boolean(src && DECODED_COVERS.has(src));
  const [loaded, setLoaded] = useState(alreadyDecoded);
  const [failed, setFailed] = useState(false);
  const [shimmerTimedOut, setShimmerTimedOut] = useState(false);

  useEffect(() => {
    setFailed(false);
    setShimmerTimedOut(false);
    if (!src) {
      setLoaded(false);
      return;
    }
    if (
      DECODED_COVERS.has(src) ||
      (imgRef.current &&
        imgRef.current.complete &&
        imgRef.current.naturalWidth > 0)
    ) {
      markCoverDecoded(src);
      setLoaded(true);
    } else {
      setLoaded(false);
    }
  }, [src]);

  // Bound skeleton shimmer duration so a slow/stalled remote cover can never keep
  // an infinite CSS animation repainting the WebKitGTK compositor at 144-240Hz while idle.
  useEffect(() => {
    if (loaded || failed || !animated || deferLoad || !src) return;
    const timer = window.setTimeout(() => {
      setShimmerTimedOut(true);
    }, 3500);
    return () => window.clearTimeout(timer);
  }, [loaded, failed, animated, deferLoad, src]);

  // Release element image backing immediately on virtualized unmount
  useEffect(() => {
    return () => {
      const el = imgRef.current;
      if (el) {
        el.removeAttribute("src");
      }
    };
  }, []);

  if (!src || failed) {
    return (
      <div
        className={`${className} bg-surface flex items-center justify-center p-2.5 text-center text-xs text-muted select-none`}
      >
        <span className="line-clamp-3">{fallbackText || alt}</span>
      </div>
    );
  }

  const shouldDefer = deferLoad && !alreadyDecoded && !loaded;

  return (
    <div className={`${className} relative overflow-hidden bg-window`}>
      {!shouldDefer && (
        <img
          ref={imgRef}
          src={src}
          alt={alt}
          loading={eager || alreadyDecoded ? "eager" : "lazy"}
          decoding="async"
          draggable={false}
          onLoad={() => {
            markCoverDecoded(src);
            setLoaded(true);
          }}
          onError={() => setFailed(true)}
          className={`h-full w-full object-cover ${imgClassName}`}
        />
      )}
      {!loaded && (
        <div
          className={`${
            animated && !shouldDefer && !shimmerTimedOut
              ? "skeleton-shimmer"
              : "bg-surface/70"
          } absolute inset-0 z-[1] pointer-events-none`}
        />
      )}
    </div>
  );
});
