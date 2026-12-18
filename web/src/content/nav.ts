export type NavLink = { href: string; label: string };

export const mainNav: NavLink[] = [
  { href: "/", label: "Start" },
  { href: "/#funktionen", label: "Funktionen" },
  { href: "/preise", label: "Preise" },
  { href: "/download", label: "Download" },
  { href: "/docs", label: "Doku" },
  { href: "/roadmap", label: "Roadmap" },
];

export const footerNav: NavLink[] = [
  { href: "/impressum", label: "Impressum" },
  { href: "/datenschutz", label: "Datenschutz" },
];
