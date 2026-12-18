import * as React from "react"
import { cn } from "@/lib/utils"

/** Weiße Karte: 16px Radius, Haarlinie, 24px Innenabstand. */
function Card({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="card"
      className={cn(
        "rounded-xl border border-hairline bg-surface-card p-6 text-card-foreground transition-shadow hover:shadow-hover",
        className
      )}
      {...props}
    />
  )
}

export { Card }
