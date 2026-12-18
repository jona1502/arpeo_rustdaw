import { type NextRequest, NextResponse } from "next/server";
import { detectLocale, hasLocale } from "@/i18n/config";

/**
 * Leitet Pfade ohne Sprachpräfix auf /de oder /en um, nach Accept-Language.
 * Das gilt auch für alte Adressen wie /preise.
 */
export function proxy(request: NextRequest) {
  const { pathname } = request.nextUrl;
  const first = pathname.split("/")[1] ?? "";
  if (hasLocale(first)) return NextResponse.next();

  const locale = detectLocale(request.headers.get("accept-language"));
  const url = request.nextUrl.clone();
  url.pathname = pathname === "/" ? `/${locale}` : `/${locale}${pathname}`;
  const response = NextResponse.redirect(url);
  response.headers.set("Vary", "Accept-Language");
  return response;
}

export const config = {
  // Nicht für interne Pfade (_next), API und Dateien mit Endung (Bilder, favicon).
  matcher: ["/((?!_next|api|.*\\..*).*)"],
};
