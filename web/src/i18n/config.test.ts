import { describe, expect, it } from "vitest";
import {
  defaultLocale,
  detectLocale,
  hasLocale,
  localePath,
  swapLocale,
} from "@/i18n/config";

describe("detectLocale", () => {
  it("wählt Deutsch bei de", () => {
    expect(detectLocale("de")).toBe("de");
    expect(detectLocale("de-DE,de;q=0.9,en;q=0.8")).toBe("de");
    expect(detectLocale("DE-at")).toBe("de");
  });

  it("wählt Englisch bei en", () => {
    expect(detectLocale("en-US,en;q=0.9")).toBe("en");
  });

  it("beachtet die Gewichtung", () => {
    expect(detectLocale("en;q=0.5,de;q=0.9")).toBe("de");
    expect(detectLocale("de;q=0.3,en;q=0.8")).toBe("en");
  });

  it("nimmt die erste unterstützte Sprache", () => {
    expect(detectLocale("fr,de;q=0.7,en;q=0.5")).toBe("de");
    expect(detectLocale("fr,en;q=0.7,de;q=0.5")).toBe("en");
  });

  it("fällt auf Englisch zurück", () => {
    expect(defaultLocale).toBe("en");
    expect(detectLocale(null)).toBe("en");
    expect(detectLocale("")).toBe("en");
    expect(detectLocale("fr-FR,fr;q=0.9")).toBe("en");
    expect(detectLocale("*")).toBe("en");
    expect(detectLocale("de;q=0")).toBe("en");
    expect(detectLocale(";;,,q=")).toBe("en");
  });
});

describe("hasLocale", () => {
  it("erkennt nur de und en", () => {
    expect(hasLocale("de")).toBe(true);
    expect(hasLocale("en")).toBe(true);
    expect(hasLocale("fr")).toBe(false);
    expect(hasLocale("")).toBe(false);
  });
});

describe("localePath und swapLocale", () => {
  it("setzt das Präfix", () => {
    expect(localePath("de", "/")).toBe("/de");
    expect(localePath("en", "/preise")).toBe("/en/preise");
    expect(localePath("en", "/#funktionen")).toBe("/en#funktionen");
  });

  it("wechselt die Sprache und behält die Seite", () => {
    expect(swapLocale("/de", "en")).toBe("/en");
    expect(swapLocale("/de/preise", "en")).toBe("/en/preise");
    expect(swapLocale("/en/docs", "de")).toBe("/de/docs");
    expect(swapLocale("/preise", "en")).toBe("/en/preise");
  });
});
