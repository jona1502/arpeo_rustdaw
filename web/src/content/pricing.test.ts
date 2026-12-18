import { describe, expect, it } from "vitest";
import {
  faq,
  formatPrice,
  pricingIsDraft,
  tiers,
} from "@/content/pricing";

describe("pricing", () => {
  it("hat mindestens eine kostenlose Stufe", () => {
    expect(tiers.some((t) => t.price.amountEur === 0)).toBe(true);
  });

  it("hat eindeutige IDs und Funktionen", () => {
    const ids = tiers.map((t) => t.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const t of tiers) {
      expect(t.features.length).toBeGreaterThan(0);
      expect(t.name).not.toBe("");
    }
  });

  it("markiert die Preise als Entwurf", () => {
    expect(pricingIsDraft).toBe(true);
  });

  it("kennt kein Abo", () => {
    for (const t of tiers) {
      expect(["once", "free"]).toContain(t.price.kind);
    }
  });

  it("hat nur eine aktive Schaltfläche pro Stufe mit Link oder Sperre", () => {
    for (const t of tiers) {
      expect(t.cta.href !== null || t.cta.disabled).toBe(true);
    }
  });

  it("hat FAQ Einträge zu Abo und Login", () => {
    const questions = faq.map((f) => f.question.toLowerCase());
    expect(questions.some((q) => q.includes("abo"))).toBe(true);
    expect(questions.some((q) => q.includes("login"))).toBe(true);
  });
});

describe("formatPrice", () => {
  it("zeigt Kostenlos bei 0", () => {
    expect(formatPrice({ kind: "free", amountEur: 0 })).toBe("Kostenlos");
  });

  it("formatiert Euro im deutschen Format", () => {
    expect(formatPrice({ kind: "once", amountEur: 49 })).toBe("49\u00a0€");
    expect(formatPrice({ kind: "once", amountEur: 49.5 })).toBe("49,50\u00a0€");
  });
});
