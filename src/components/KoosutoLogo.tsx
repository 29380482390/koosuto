export function KoosutoLogo({ className = "h-8 w-8" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      className={className}
      shapeRendering="geometricPrecision"
      aria-hidden="true"
    >
      <rect
        x="1.5"
        y="1.5"
        width="29"
        height="29"
        rx="7.5"
        fill="var(--os-surface-bg, #181715)"
        stroke="var(--os-border, #322f2b)"
        strokeWidth="1"
      />
      {/* Left vertical spine pillar */}
      <rect
        x="8.2"
        y="7.2"
        width="4.1"
        height="17.6"
        rx="1.3"
        fill="var(--os-window-fg, #f3efe9)"
      />
      {/* Upper-right angled accent panel */}
      <path
        d="M 14.3 14.3 L 20.1 7.6 C 20.6 7.1 21.3 7.0 21.9 7.2 L 24.1 7.8 C 24.7 8.0 24.9 8.7 24.5 9.2 L 18.2 16.3 C 17.8 16.7 17.2 16.8 16.7 16.6 L 14.6 15.6 C 14.1 15.3 13.9 14.7 14.3 14.3 Z"
        fill="var(--os-accent-bg, #d4845a)"
      />
      {/* Lower-right diagonal leg */}
      <path
        d="M 17.6 18.0 L 19.3 16.1 C 19.7 15.7 20.3 15.8 20.6 16.2 L 24.6 23.1 C 25.0 23.8 24.6 24.6 23.8 24.7 L 20.9 24.8 C 20.3 24.8 19.8 24.5 19.5 24.0 L 17.3 19.5 C 17.1 19.0 17.2 18.4 17.6 18.0 Z"
        fill="var(--os-window-fg, #f3efe9)"
        opacity="0.92"
      />
    </svg>
  );
}
