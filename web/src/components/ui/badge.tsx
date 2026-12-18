import * as React from "react"
import { cn } from "@/lib/utils"

/** Pille für Status ("läuft", "geplant", "Entwurf"). */
function Badge({ className, ...props }: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="badge"
      className={cn(
        "inline-flex items-center rounded-full bg-surface-strong px-3 py-1 text-caption-up font-semibold tracking-[0.96px] text-body-strong uppercase",
        className
      )}
      {...props}
    />
  )
}

export { Badge }
