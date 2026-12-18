import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** Innenseiten: Container, 96px Abstand oben und unten. */
export function PageShell({
  children,
  narrow,
  className,
}: {
  children: ReactNode;
  narrow?: boolean;
  className?: string;
}) {
  return (
    <div className="container-page py-16 md:py-section">
      <div className={cn(narrow && "max-w-3xl", className)}>{children}</div>
    </div>
  );
}
