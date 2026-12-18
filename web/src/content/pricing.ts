/**
 * Preise der Preis Seite. Aufbau und Beträge stehen hier, die Texte je Sprache
 * in den Wörterbüchern (src/i18n). Preis und Währung sind für alle Sprachen gleich.
 * Das Geschäftsmodell ist nicht entschieden (siehe docs/project/WEBSITE.md).
 * Alle Werte hier sind ein Entwurf und leicht zu ändern.
 */
import type { Locale } from "@/i18n/config";
import type { Dictionary, TierId } from "@/i18n/types";

/** Solange true, zeigt die Seite den Hinweis "Preise sind ein Entwurf". */
export const pricingIsDraft = true;

export type Price =
  | { kind: "free"; amountEur: 0 }
  | { kind: "once"; amountEur: number };

export type Tier = {
  id: TierId;
  name: string;
  tagline: string;
  price: Price;
  priceNote: string;
  features: string[];
  highlighted: boolean;
  cta: { label: string; href: string | null; disabled: boolean };
};

export type FaqItem = { question: string; answer: string };

const tierStructure: {
  id: TierId;
  price: Price;
  highlighted: boolean;
  cta: { href: string | null; disabled: boolean };
}[] = [
  {
    id: "free",
    price: { kind: "free", amountEur: 0 },
    highlighted: false,
    cta: { href: "/download", disabled: false },
  },
  {
    id: "pro",
    // Platzhalter, nicht festgelegt.
    price: { kind: "once", amountEur: 49 },
    highlighted: true,
    cta: { href: null, disabled: true },
  },
];

/** Stufen mit den Texten einer Sprache. Link ohne Sprachpräfix. */
export function getTiers(dict: Dictionary): Tier[] {
  return tierStructure.map((s) => {
    const t = dict.pricing.tiers[s.id];
    return {
      id: s.id,
      name: t.name,
      tagline: t.tagline,
      price: s.price,
      priceNote: t.priceNote,
      features: t.features,
      highlighted: s.highlighted,
      cta: { label: t.cta, ...s.cta },
    };
  });
}

export function getFaq(dict: Dictionary): FaqItem[] {
  return dict.pricing.faq;
}

/**
 * Formatiert einen Preis: Deutsch "49 €" und "Kostenlos", Englisch "€49" und "Free".
 * Der Betrag ist in beiden Sprachen derselbe.
 */
export function formatPrice(price: Price, locale: Locale, freeLabel: string): string {
  if (price.amountEur === 0) return freeLabel;
  const hasCents = !Number.isInteger(price.amountEur);
  const options = {
    minimumFractionDigits: hasCents ? 2 : 0,
    maximumFractionDigits: 2,
  };
  if (locale === "de") {
    return `${price.amountEur.toLocaleString("de-DE", options)} €`;
  }
  return `€${price.amountEur.toLocaleString("en-US", options)}`;
}
