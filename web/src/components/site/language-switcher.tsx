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
      <ul className="flex gap-3 text-[15px]">
        {locales.map((l) => (
          <li key={l}>
            <a
              href={swapLocale(pathname, l)}
              hrefLang={l}
              lang={l}
              aria-current={l === locale ? "true" : undefined}
              className={
                l === locale
                  ? "rounded-sm font-medium text-ink"
                  : "rounded-sm text-body hover:text-ink"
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
