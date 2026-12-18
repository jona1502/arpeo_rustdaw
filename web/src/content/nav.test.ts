import { describe, expect, it } from "vitest";
import { getFooterNav, getMainNav } from "@/content/nav";
import { locales } from "@/i18n/config";
import { getDictionary } from "@/i18n/dictionaries";

describe("nav", () => {
  for (const locale of locales) {
    const nav = getDictionary(locale).nav;
    const mainNav = getMainNav(nav);
    const footerNav = getFooterNav(nav);

    it(`enthält alle Hauptseiten (${locale})`, () => {
      const hrefs = mainNav.map((l) => l.href);
      for (const h of ["/", "/#funktionen", "/preise", "/download", "/docs", "/roadmap"]) {
        expect(hrefs).toContain(h);
      }
      for (const l of mainNav) expect(l.label).not.toBe("");
    });

    it(`hat keine doppelten Links (${locale})`, () => {
      const all = [...mainNav, ...footerNav].map((l) => l.href);
      expect(new Set(all).size).toBe(all.length);
    });

    it(`verlinkt Impressum, Datenschutz und Lizenzen im Fuß (${locale})`, () => {
      expect(footerNav.map((l) => l.href)).toEqual(["/impressum", "/datenschutz", "/lizenzen"]);
    });
  }
});
