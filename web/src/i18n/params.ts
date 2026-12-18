import { notFound } from "next/navigation";
import { hasLocale, type Locale } from "@/i18n/config";

/** Liest den Sprachparameter einer Route, bei unbekannter Sprache 404. */
export async function resolveLocale(
  params: Promise<{ lang: string }>,
): Promise<Locale> {
  const { lang } = await params;
  if (!hasLocale(lang)) notFound();
  return lang;
}
