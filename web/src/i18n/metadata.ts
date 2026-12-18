import type { Metadata } from "next";
import { localePath, locales, type Locale } from "@/i18n/config";

/**
 * Titel, kanonische Adresse und hreflang Alternativen für eine Seite.
 * `path` ist der Pfad ohne Sprachpräfix, zum Beispiel "/preise" oder "/".
 */
export function pageMetadata(locale: Locale, path: string, title?: string): Metadata {
  const languages: Record<string, string> = {};
  for (const l of locales) languages[l] = localePath(l, path);
  languages["x-default"] = localePath("en", path);
  return {
    ...(title ? { title } : {}),
    alternates: { canonical: localePath(locale, path), languages },
  };
}
