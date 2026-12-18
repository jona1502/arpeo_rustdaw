import { existsSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { featureSections } from "@/content/features";

describe("featureSections", () => {
  it("hat eindeutige IDs und Einträge", () => {
    const ids = featureSections.map((s) => s.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const s of featureSections) expect(s.items.length).toBeGreaterThan(0);
  });

  it("verweist nur auf vorhandene Bilder mit Alt Text", () => {
    for (const s of featureSections) {
      if (!s.image) continue;
      expect(s.image.alt).not.toBe("");
      expect(existsSync(path.join(process.cwd(), "public", s.image.src))).toBe(true);
    }
  });
});
