import type { AppSettings } from "@/api/commands";

interface LayoutPreviewThumbProps {
  layout: AppSettings["libraryLayout"];
}

/** Lightweight miniature wireframe preview of each Library layout using live theme tokens. */
export function LayoutPreviewThumb({ layout }: LayoutPreviewThumbProps) {
  if (layout === "list") {
    return (
      <div className="h-16 w-full rounded-md border border-border bg-surface/80 p-1.5 flex flex-col justify-between gap-1 overflow-hidden">
        {[0, 1, 2].map((i) => (
          <div key={i} className="flex items-center gap-1.5">
            <div className="h-3.5 w-2.5 rounded-xs bg-border/80 shrink-0" />
            <div className="flex-1 space-y-0.5">
              <div
                className="h-1.5 rounded-xs bg-fg/45"
                style={{ width: `${72 - i * 14}%` }}
              />
              <div className="h-1 w-10 rounded-xs bg-muted/40" />
            </div>
            <div className="h-2.5 w-6 rounded-xs bg-accent/70 shrink-0" />
          </div>
        ))}
      </div>
    );
  }

  if (layout === "detailed") {
    return (
      <div className="h-16 w-full rounded-md border border-border bg-surface/80 p-1.5 overflow-hidden">
        <div className="grid grid-cols-2 gap-1.5 h-full">
          {[0, 1].map((i) => (
            <div
              key={i}
              className="rounded-sm border border-border/80 bg-window p-1 flex items-center gap-1.5 overflow-hidden"
            >
              <div className="h-full w-6 rounded-xs bg-border/60 shrink-0 relative">
                {i === 0 && (
                  <span className="absolute top-0.5 left-0.5 h-1.5 w-3 rounded-xs bg-accent" />
                )}
              </div>
              <div className="flex-1 min-w-0 flex flex-col justify-between h-full py-0.5">
                <div className="space-y-1">
                  <div className="h-1.5 w-4/5 rounded-xs bg-fg/50" />
                  <div className="h-1 w-3/5 rounded-xs bg-muted/40" />
                </div>
                <div className="space-y-1">
                  <div className="h-1 w-full rounded-full bg-surface overflow-hidden">
                    <div className="h-full w-2/3 bg-accent/80" />
                  </div>
                  <div className="flex justify-between items-center">
                    <div className="h-1 w-6 rounded-xs bg-muted/40" />
                    <div className="h-2 w-4 rounded-xs bg-accent/75" />
                  </div>
                </div>
              </div>
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (layout === "poster") {
    return (
      <div className="h-16 w-full rounded-md border border-border bg-surface/80 p-1.5 overflow-hidden">
        <div className="grid grid-cols-5 gap-1.5 h-full">
          {[0, 1, 2, 3, 4].map((i) => (
            <div
              key={i}
              className="rounded-sm bg-border/55 relative overflow-hidden flex flex-col justify-end"
            >
              {i === 0 && (
                <span className="absolute top-0.5 left-0.5 h-1.5 w-3 rounded-xs bg-accent" />
              )}
              <div className="bg-gradient-to-t from-black/80 via-black/40 to-transparent p-1 space-y-0.5">
                <div className="h-1 w-4/5 rounded-xs bg-white/75" />
                <div className="h-0.5 w-full rounded-full bg-white/25 overflow-hidden">
                  <div className="h-full w-1/2 bg-accent" />
                </div>
              </div>
            </div>
          ))}
        </div>
      </div>
    );
  }

  const cols =
    layout === "compact"
      ? "grid-cols-6 gap-1"
      : layout === "large"
        ? "grid-cols-3 gap-1.5"
        : "grid-cols-4 gap-1.5";
  const count = layout === "compact" ? 6 : layout === "large" ? 3 : 4;

  return (
    <div className="h-16 w-full rounded-md border border-border bg-surface/80 p-1.5 overflow-hidden">
      <div className={`grid ${cols} h-full`}>
        {Array.from({ length: count }).map((_, i) => (
          <div
            key={i}
            className="rounded-sm border border-border/80 bg-window flex flex-col overflow-hidden"
          >
            <div className="flex-1 bg-border/45 relative">
              {i === 0 && (
                <span className="absolute top-0.5 left-0.5 h-1.5 w-3 rounded-xs bg-accent" />
              )}
            </div>
            <div className="h-0.5 bg-accent/75 w-2/3" />
            {layout !== "compact" && (
              <div className="p-0.5">
                <div className="h-1 w-4/5 rounded-xs bg-fg/35" />
              </div>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
