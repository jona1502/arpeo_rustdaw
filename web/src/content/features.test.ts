import { existsSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { featureStructure, getFeatureSections } from "@/content/features";
import { locales } from "@/i18n/config";
import { getDictionary } from "@/i18n/dictionaries";

describe("featureSections", () => {
  for (const locale of locales) {
    const sections = getFeatureSections(getDictionary(locale));

    it(`hat eindeutige IDs und Einträge (${locale})`, () => {
      const ids = sections.map((s) => s.id);
      expect(new Set(ids).size).toBe(ids.length);
      expect(ids).toEqual(featureStructure.map((s) => s.id));
      for (const s of sections) expect(s.items.length).toBeGreaterThan(0);
    });

    it(`verweist nur auf vorhandene Bilder mit Alt Text (${locale})`, () => {
      for (const s of sections) {
        if (!s.image) continue;
        expect(s.image.alt).not.toBe("");
        expect(existsSync(path.join(process.cwd(), "public", s.image.src))).toBe(true);
      }
    });
  }
});
