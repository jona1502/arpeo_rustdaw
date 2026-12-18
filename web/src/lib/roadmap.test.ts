import { describe, expect, it } from "vitest";
import { loadRoadmap, parseRoadmap } from "./roadmap";

describe("parseRoadmap", () => {
  it("trennt Titel und Rumpf", () => {
    const r = parseRoadmap("# Titel\n\nText\n\n## M1\n");
    expect(r.title).toBe("Titel");
    expect(r.body).toBe("Text\n\n## M1");
  });

  it("fällt ohne Überschrift auf einen Standardtitel zurück", () => {
    expect(parseRoadmap("nur Text").title).toBe("Roadmap");
  });
});

describe("loadRoadmap", () => {
  it("liest die echte ROADMAP.md aus dem Repository", () => {
    const r = loadRoadmap();
    expect(r.title).toContain("Roadmap");
    expect(r.body.length).toBeGreaterThan(100);
  });
});
