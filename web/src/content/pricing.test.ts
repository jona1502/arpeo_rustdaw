import { describe, expect, it } from "vitest";
import {
  formatPrice,
  getFaq,
  getTiers,
  pricingIsDraft,
} from "@/content/pricing";
import { locales } from "@/i18n/config";
import { getDictionary } from "@/i18n/dictionaries";

describe("pricing", () => {
  it("markiert die Preise als Entwurf", () => {
    expect(pricingIsDraft).toBe(true);
  });

  it("hat in allen Sprachen dieselben Preise und Stufen", () => {
    const [first, ...rest] = locales.map((l) => getTiers(getDictionary(l)));
    for (const other of rest) {
      expect(other.map((t) => [t.id, t.price, t.highlighted, t.cta.href, t.cta.disabled])).toEqual(
        first.map((t) => [t.id, t.price, t.highlighted, t.cta.href, t.cta.disabled]),
      );
      expect(other.map((t) => t.features.length)).toEqual(
        first.map((t) => t.features.length),
      );
    }
    expect(first.find((t) => t.id === "pro")?.price).toEqual({ kind: "once", amountEur: 49 });
  });

  for (const locale of locales) {
    const dict = getDictionary(locale);
    const tiers = getTiers(dict);

    it(`hat mindestens eine kostenlose Stufe (${locale})`, () => {
      expect(tiers.some((t) => t.price.amountEur === 0)).toBe(true);
    });

    it(`hat eindeutige IDs, Namen und Funktionen (${locale})`, () => {
      const ids = tiers.map((t) => t.id);
      expect(new Set(ids).size).toBe(ids.length);
      for (const t of tiers) {
        expect(t.features.length).toBeGreaterThan(0);
        expect(t.name).not.toBe("");
        expect(t.cta.label).not.toBe("");
      }
    });

    it(`kennt kein Abo (${locale})`, () => {
      for (const t of tiers) expect(["once", "free"]).toContain(t.price.kind);
    });

    it(`hat eine aktive Schaltfläche oder Sperre pro Stufe (${locale})`, () => {
      for (const t of tiers) {
        expect(t.cta.href !== null || t.cta.disabled).toBe(true);
      }
    });
  }

  it("hat FAQ Einträge zu Abo und Login", () => {
    const de = getFaq(getDictionary("de")).map((f) => f.question.toLowerCase());
    expect(de.some((q) => q.includes("abo"))).toBe(true);
    expect(de.some((q) => q.includes("login"))).toBe(true);
    const en = getFaq(getDictionary("en")).map((f) => f.question.toLowerCase());
    expect(en.some((q) => q.includes("subscription"))).toBe(true);
    expect(en.some((q) => q.includes("login"))).toBe(true);
  });

  it("hat gleich viele FAQ Einträge je Sprache", () => {
    expect(getFaq(getDictionary("en")).length).toBe(getFaq(getDictionary("de")).length);
  });
});

describe("formatPrice", () => {
  it("zeigt das Wort für kostenlos bei 0", () => {
    expect(formatPrice({ kind: "free", amountEur: 0 }, "de", "Kostenlos")).toBe("Kostenlos");
    expect(formatPrice({ kind: "free", amountEur: 0 }, "en", "Free")).toBe("Free");
  });

  it("formatiert Euro auf Deutsch", () => {
    expect(formatPrice({ kind: "once", amountEur: 49 }, "de", "")).toBe("49 €");
    expect(formatPrice({ kind: "once", amountEur: 49.5 }, "de", "")).toBe("49,50 €");
  });

  it("formatiert Euro auf Englisch mit gleichem Betrag", () => {
    expect(formatPrice({ kind: "once", amountEur: 49 }, "en", "")).toBe("€49");
    expect(formatPrice({ kind: "once", amountEur: 49.5 }, "en", "")).toBe("€49.50");
  });
});
