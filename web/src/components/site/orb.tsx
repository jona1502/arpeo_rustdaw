import { cn } from "@/lib/utils";

const colors = {
  mint: "bg-orb-mint",
  peach: "bg-orb-peach",
  lavender: "bg-orb-lavender",
  sky: "bg-orb-sky",
  rose: "bg-orb-rose",
} as const;

/** Verwischter Pastell Orb, nur Dekoration hinter Text. */
export function Orb({
  color,
  className,
}: {
  color: keyof typeof colors;
  className?: string;
}) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "pointer-events-none absolute -z-10 rounded-full opacity-60 blur-3xl",
        colors[color],
        className,
      )}
    />
  );
}
