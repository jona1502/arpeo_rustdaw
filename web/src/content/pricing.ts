/**
 * Preise und Fragen der Preis Seite.
 * Das Geschäftsmodell ist nicht entschieden (siehe docs/project/WEBSITE.md).
 * Alle Werte hier sind ein Entwurf und leicht zu ändern.
 */

/** Solange true, zeigt die Seite den Hinweis "Preise sind ein Entwurf". */
export const pricingIsDraft = true;

export type Price =
  | { kind: "free"; amountEur: 0 }
  | { kind: "once"; amountEur: number };

export type Tier = {
  id: "free" | "pro";
  name: string;
  tagline: string;
  price: Price;
  priceNote: string;
  features: string[];
  highlighted: boolean;
  cta: { label: string; href: string | null; disabled: boolean };
};

export type FaqItem = { question: string; answer: string };

export const tiers: Tier[] = [
  {
    id: "free",
    name: "Kostenlos",
    tagline: "Beta mit allen Funktionen, solange die Beta läuft.",
    price: { kind: "free", amountEur: 0 },
    priceNote: "Solange die Beta läuft",
    features: [
      "Alle Funktionen der Beta",
      "Song Seite, Beat Maker und Mixer",
      "Aufnahme mit Mithören",
      "Kein Konto, kein Login",
      "Projekte bleiben lokal",
    ],
    highlighted: false,
    cta: { label: "Beta herunterladen", href: "/download", disabled: false },
  },
  {
    id: "pro",
    name: "rustdaw Pro",
    tagline: "Einmal kaufen, dauerhaft nutzen. Kein Abo.",
    // Platzhalter, nicht festgelegt.
    price: { kind: "once", amountEur: 49 },
    priceNote: "Einmalzahlung, Platzhalter",
    features: [
      "Alles aus Kostenlos",
      "Updates für die gekaufte Hauptversion",
      "Unterstützt die Entwicklung",
      "Was genau Pro enthält, ist offen",
    ],
    highlighted: true,
    cta: { label: "Bald verfügbar", href: null, disabled: true },
  },
];

export const faq: FaqItem[] = [
  {
    question: "Gibt es ein Abo?",
    answer:
      "Nein. Ein Abo Zwang ist ausgeschlossen. Falls es Pro gibt, ist es ein Einmalkauf.",
  },
  {
    question: "Brauche ich einen Login?",
    answer:
      "Nein. rustdaw startet ohne Konto und läuft offline. Ein Konto würde höchstens Zusätze freischalten, nie Grundfunktionen.",
  },
  {
    question: "Wie bekomme ich Updates?",
    answer:
      "Über dein Paket. Das Ziel ist ein AUR Paket für Arch und CachyOS. Ein Update ist dann ein normales Systemupdate.",
  },
  {
    question: "Welche Linux Distributionen werden unterstützt?",
    answer:
      "Zuerst Arch und CachyOS über das AUR. Andere Wege wie AppImage oder Flatpak sind noch nicht entschieden.",
  },
  {
    question: "Gibt es eine Rückerstattung?",
    answer:
      "Das regeln wir, bevor es etwas zu kaufen gibt. Der Kauf ist noch nicht möglich.",
  },
  {
    question: "Wann stehen die Preise fest?",
    answer:
      "Noch offen. Lizenz und Geschäftsmodell sind nicht entschieden. Die Preise auf dieser Seite sind ein Entwurf.",
  },
];

/** Formatiert einen Preis auf Deutsch, zum Beispiel "49 €" oder "Kostenlos". */
export function formatPrice(price: Price): string {
  if (price.amountEur === 0) return "Kostenlos";
  const hasCents = !Number.isInteger(price.amountEur);
  const number = price.amountEur.toLocaleString("de-DE", {
    minimumFractionDigits: hasCents ? 2 : 0,
    maximumFractionDigits: 2,
  });
  return `${number} €`;
}
