export const locales = ["de", "en"] as const;
export type Locale = (typeof locales)[number];

/** Rückfall, wenn Accept-Language keine unterstützte Sprache nennt. */
export const defaultLocale: Locale = "en";

export function hasLocale(value: string): value is Locale {
  return (locales as readonly string[]).includes(value);
}

/**
 * Wählt die Sprache aus einem Accept-Language Header.
 * Die unterstützte Sprache mit dem höchsten Gewicht gewinnt, bei Gleichstand
 * die zuerst genannte. Sonst gilt `defaultLocale`.
 */
export function detectLocale(acceptLanguage: string | null | undefined): Locale {
  if (!acceptLanguage) return defaultLocale;
  let best: { locale: Locale; q: number } | null = null;
  for (const part of acceptLanguage.split(",")) {
    const [tag, ...params] = part.trim().split(";");
    const primary = tag.trim().toLowerCase().split("-")[0];
    if (!hasLocale(primary)) continue;
    let q = 1;
    for (const p of params) {
      const m = /^\s*q\s*=\s*([\d.]+)\s*$/i.exec(p);
      if (m) q = Number.parseFloat(m[1]);
    }
    if (!Number.isFinite(q) || q <= 0) continue;
    if (!best || q > best.q) best = { locale: primary, q };
  }
  return best?.locale ?? defaultLocale;
}

/** Hängt das Sprachpräfix an einen Pfad ohne Präfix: "/preise" wird "/en/preise". */
export function localePath(locale: Locale, path: string): string {
  if (path === "/") return `/${locale}`;
  if (path.startsWith("/#")) return `/${locale}${path.slice(1)}`;
  return `/${locale}${path}`;
}

/** Ersetzt (oder ergänzt) das Sprachpräfix eines Pfades und behält den Rest. */
export function swapLocale(pathname: string, locale: Locale): string {
  const segments = pathname.split("/").filter(Boolean);
  if (segments.length > 0 && hasLocale(segments[0])) segments.shift();
  return `/${[locale, ...segments].join("/")}`;
}
