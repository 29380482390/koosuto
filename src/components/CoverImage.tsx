import { useEffect, useRef, useState } from "react";

interface CoverImageProps {
  src: string | null | undefined;
  alt: string;
  fallbackText?: string;
  className?: string;
  imgClassName?: string;
  eager?: boolean;
}

/** Smooth fade-in cover image with subtle themed shimmer placeholder until decoded. */
export function CoverImage({
  src,
  alt,
  fallbackText,
  className = "h-full w-full",
  imgClassName = "",
  eager = false,
}: CoverImageProps) {
  const imgRef = useRef<HTMLImageElement | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
    if (!src) {
      setLoaded(false);
      return;
    }
    if (imgRef.current && imgRef.current.complete && imgRef.current.naturalWidth > 0) {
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
        <div className="skeleton-shimmer absolute inset-0 pointer-events-none" />
      )}
      <img
        ref={imgRef}
        src={src}
        alt={alt}
        loading={eager ? "eager" : "lazy"}
        decoding="async"
        draggable={false}
        onLoad={() => setLoaded(true)}
        onError={() => setFailed(true)}
        className={`cover-fade h-full w-full object-cover ${
          loaded ? "opacity-100" : "opacity-0"
        } ${imgClassName}`}
      />
    </div>
  );
}
