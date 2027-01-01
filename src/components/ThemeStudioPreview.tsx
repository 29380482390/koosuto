import { BookOpen, Play, Sparkles, Star } from "lucide-react";

interface ThemeStudioPreviewProps {
  themeName: string;
  roundness: string;
  scale: string;
}

/**
 * Live Theme Studio mini-preview rendered inside Settings -> Appearance & Layout.
 * Reflects active theme tokens, accent color wheel, roundness, font, and scale in real time.
 */
export function ThemeStudioPreview({
  themeName,
  roundness,
  scale,
}: ThemeStudioPreviewProps) {
  return (
    <div className="rounded-xl border border-border bg-window/85 p-3.5 space-y-3">
      <div className="flex items-center justify-between gap-2 text-[11px] text-muted">
        <span className="font-semibold text-fg flex items-center gap-1.5">
          <Sparkles className="h-3.5 w-3.5 text-accent" />
          Live Preview
        </span>
        <span className="font-mono truncate">
          {themeName} · {roundness} · {scale === "auto" ? "Auto" : `${scale}%`}
        </span>
      </div>

      {/* Mini Top Pill Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="pill-group pill-compact">
          <span className="pill-btn px-3 bg-accent text-accent-fg !border-accent text-xs font-semibold inline-flex items-center gap-1.5">
            <BookOpen className="h-3.5 w-3.5" /> Reading
          </span>
          <span className="pill-btn px-3 bg-surface text-muted text-xs font-medium inline-flex items-center">
            Planning
          </span>
          <span className="pill-btn px-3 bg-surface text-muted text-xs font-medium inline-flex items-center">
            Completed
          </span>
        </div>

        <span className="px-2.5 py-1 rounded-full bg-accent/15 text-accent border border-accent/35 text-[11px] font-semibold">
          +3 NEW
        </span>
      </div>

      {/* Mini Library Editorial Card */}
      <div className="surface-card rounded-xl p-3 flex items-center gap-3">
        <div
          className="h-20 w-14 rounded-lg shrink-0 border border-border/80 flex flex-col justify-between p-1.5 shadow-sm"
          style={{
            background:
              "linear-gradient(150deg, color-mix(in srgb, var(--color-accent) 42%, var(--color-window)) 0%, var(--color-surface) 100%)",
          }}
        >
          <span className="self-start px-1 py-0.5 leading-none rounded bg-black/55 text-white text-[9px] font-bold">
            JP
          </span>
          <span className="text-[9px] font-bold text-fg/90 leading-tight truncate">
            VOL. 14
          </span>
        </div>

        <div className="min-w-0 flex-1 space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-bold truncate">
              Sample Manga Title
            </span>
            <span className="inline-flex items-center gap-0.5 text-[11px] font-semibold text-warning shrink-0">
              <Star className="h-3 w-3" /> 9.5
            </span>
          </div>
          <div className="text-[11px] text-muted truncate">
            Weeb Central · Ch. 134 / 140
          </div>
          <div className="h-1.5 w-full rounded-full bg-window overflow-hidden">
            <div className="h-full w-4/5 bg-accent rounded-full" />
          </div>
        </div>

        <span className="px-3 py-1.5 rounded-full bg-accent text-accent-fg text-[11px] font-semibold inline-flex items-center gap-1 shrink-0">
          <Play className="h-3 w-3 fill-current" /> Read
        </span>
      </div>
    </div>
  );
}
