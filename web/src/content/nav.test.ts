import { describe, expect, it } from "vitest";
import { footerNav, mainNav } from "@/content/nav";

describe("nav", () => {
  it("enthält alle Hauptseiten", () => {
    const hrefs = mainNav.map((l) => l.href);
    for (const h of ["/", "/#funktionen", "/preise", "/download", "/docs", "/roadmap"]) {
      expect(hrefs).toContain(h);
    }
  });

  it("hat keine doppelten Links", () => {
    const all = [...mainNav, ...footerNav].map((l) => l.href);
    expect(new Set(all).size).toBe(all.length);
  });

  it("verlinkt Impressum und Datenschutz im Fuß", () => {
    expect(footerNav.map((l) => l.href)).toEqual(["/impressum", "/datenschutz"]);
  });
});
