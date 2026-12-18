import type { Dictionary } from "@/i18n/types";

export type NavLink = { href: string; label: string };

/** Pfade ohne Sprachpräfix. Das Präfix kommt aus `localePath`. */
export const mainNavHrefs = [
  { href: "/", key: "home" },
  { href: "/#funktionen", key: "features" },
  { href: "/preise", key: "pricing" },
  { href: "/download", key: "download" },
  { href: "/docs", key: "docs" },
  { href: "/roadmap", key: "roadmap" },
] as const satisfies readonly { href: string; key: keyof Dictionary["nav"] }[];

export const footerNavHrefs = [
  { href: "/impressum", key: "imprint" },
  { href: "/datenschutz", key: "privacy" },
  { href: "/lizenzen", key: "licenses" },
] as const satisfies readonly { href: string; key: keyof Dictionary["nav"] }[];

export function getMainNav(nav: Dictionary["nav"]): NavLink[] {
  return mainNavHrefs.map((l) => ({ href: l.href, label: nav[l.key] }));
}

export function getFooterNav(nav: Dictionary["nav"]): NavLink[] {
  return footerNavHrefs.map((l) => ({ href: l.href, label: nav[l.key] }));
}
