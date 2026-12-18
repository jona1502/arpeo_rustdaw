"use client";

import { useId, useState, type ReactNode } from "react";

/** Hamburger Menü unter 768px: Schaltfläche mit aria-expanded, kein Dialog. */
export function NavDisclosure({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="md:hidden">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen((o) => !o)}
        className="flex h-10 items-center gap-2 rounded-full border border-hairline-strong px-4 text-[15px] font-medium text-ink"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true" className="size-4 fill-none stroke-current stroke-2">
          {open ? <path d="M6 6l12 12M18 6L6 18" /> : <path d="M4 7h16M4 12h16M4 17h16" />}
        </svg>
        {label}
      </button>
      <div
        id={id}
        hidden={!open}
        className="absolute inset-x-0 top-16 z-40 border-b border-hairline bg-canvas px-6 pb-6"
        onClick={(e) => {
          if ((e.target as HTMLElement).closest("a")) setOpen(false);
        }}
      >
        {children}
      </div>
    </div>
  );
}
