const bars = [
  18, 32, 24, 44, 30, 52, 38, 26, 48, 34, 56, 40, 22, 46, 30, 54, 36, 20, 42,
  28, 50, 34, 24, 40,
];

/** Dekoratives Motiv, kein Player. */
export function WaveformCard() {
  return (
    <div
      aria-hidden="true"
      className="mx-auto flex w-full max-w-md items-center gap-4 rounded-xl border border-hairline bg-surface-card p-4"
    >
      <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-primary">
        <svg viewBox="0 0 24 24" className="ml-0.5 size-4 fill-on-dark">
          <path d="M7 4.5v15l13-7.5z" />
        </svg>
      </span>
      <svg viewBox="0 0 240 64" className="h-12 w-full" preserveAspectRatio="none">
        {bars.map((h, i) => (
          <rect
            key={i}
            x={i * 10 + 2}
            y={32 - h / 2}
            width="4"
            height={h}
            rx="2"
            className={i < 9 ? "fill-ink" : "fill-hairline-strong"}
          />
        ))}
      </svg>
    </div>
  );
}
