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

/** Lightweight cover image with zero-flicker decoded cache and optional fade/shimmer animations. */
export const CoverImage = memo(function CoverImage({
  src,
  alt,
  fallbackText,
  className = "h-full w-full",
  imgClassName = "",
  eager = false,
  animated = true,
}: CoverImageProps) {
  const imgRef = useRef<HTMLImageElement | null>(null);
  const alreadyDecoded = Boolean(src && DECODED_COVERS.has(src));
  const [loaded, setLoaded] = useState(alreadyDecoded);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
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

  if (!src || failed) {
    return (
      <div
        className={`${className} bg-surface flex items-center justify-center p-2.5 text-center text-xs text-muted select-none`}
      >
        <span className="line-clamp-3">{fallbackText || alt}</span>
      </div>
    );
  }

  return (
    <div className={`${className} relative overflow-hidden bg-window`}>
      {!loaded && (
        <div
          className={`${
            animated ? "skeleton-shimmer" : "bg-surface/70"
          } absolute inset-0 pointer-events-none`}
        />
      )}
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
        className={`h-full w-full object-cover ${
          animated && !alreadyDecoded ? "cover-fade" : ""
        } ${loaded || !animated ? "opacity-100" : "opacity-0"} ${imgClassName}`}
      />
    </div>
  );
});
