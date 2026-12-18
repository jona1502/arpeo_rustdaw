"use client";

import { usePathname } from "next/navigation";
import { locales, swapLocale, type Locale } from "@/i18n/config";
import type { Dictionary } from "@/i18n/types";

/** Wechselt die Sprache und bleibt auf derselben Seite. */
export function LanguageSwitcher({
  locale,
  labels,
}: {
  locale: Locale;
  labels: Dictionary["switcher"];
}) {
  const pathname = usePathname();
  return (
    <nav aria-label={labels.label}>
      <ul className="flex gap-2 text-sm">
        {locales.map((l) => (
          <li key={l}>
            <a
              href={swapLocale(pathname, l)}
              hrefLang={l}
              lang={l}
              aria-current={l === locale ? "true" : undefined}
              className={
                l === locale
                  ? "rounded-sm font-medium text-foreground"
                  : "rounded-sm text-muted-foreground hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring"
              }
            >
              {labels[l]}
            </a>
          </li>
        ))}
      </ul>
    </nav>
  );
}
