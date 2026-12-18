import { describe, expect, it } from "vitest";
import { getDictionary } from "@/i18n/dictionaries";
import { de } from "@/i18n/de";
import { en } from "@/i18n/en";

/** Alle Blattpfade eines Objekts, Arrays mit Index. */
function paths(value: unknown, prefix = ""): string[] {
  if (Array.isArray(value)) {
    return value.flatMap((v, i) => paths(v, `${prefix}[${i}]`));
  }
  if (value !== null && typeof value === "object") {
    return Object.entries(value).flatMap(([k, v]) =>
      paths(v, prefix ? `${prefix}.${k}` : k),
    );
  }
  return [prefix];
}

function strings(value: unknown): string[] {
  if (typeof value === "string") return [value];
  if (Array.isArray(value)) return value.flatMap(strings);
  if (value !== null && typeof value === "object") {
    return Object.values(value).flatMap(strings);
  }
  return [];
}

describe("Wörterbücher", () => {
  it("haben dieselben Schlüssel", () => {
    expect(paths(en).sort()).toEqual(paths(de).sort());
  });

  it("haben keine leeren Texte", () => {
    for (const d of [de, en]) {
      for (const s of strings(d)) expect(s.trim()).not.toBe("");
    }
  });

  it("haben denselben Status je Funktion", () => {
    for (const id of Object.keys(de.features.sections) as Array<
      keyof typeof de.features.sections
    >) {
      const deStatus = de.features.sections[id].items.map((i) => i.status);
      const enStatus = en.features.sections[id].items.map((i) => i.status);
      expect(enStatus).toEqual(deStatus);
    }
  });

  it("liefert je Sprache das richtige Wörterbuch", async () => {
    expect(await getDictionary("de")).toBe(de);
    expect(await getDictionary("en")).toBe(en);
  });
});
