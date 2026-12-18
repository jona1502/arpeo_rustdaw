import { readFileSync } from "node:fs";
import path from "node:path";

/** Pfad zur ROADMAP.md im Repository, relativ zum Ordner web/. */
export const ROADMAP_PATH = path.resolve(
  process.cwd(),
  "..",
  "docs",
  "project",
  "ROADMAP.md",
);

export type Roadmap = {
  title: string;
  body: string;
};

/** Trennt die erste Überschrift (Titel) vom restlichen Markdown. */
export function parseRoadmap(markdown: string): Roadmap {
  const match = /^#\s+(.+?)\s*$/m.exec(markdown);
  if (!match) {
    return { title: "Roadmap", body: markdown };
  }
  const body = (
    markdown.slice(0, match.index) + markdown.slice(match.index + match[0].length)
  ).trim();
  return { title: match[1], body };
}

/** Liest die Roadmap zur Build-Zeit aus dem Repository. */
export function loadRoadmap(file: string = ROADMAP_PATH): Roadmap {
  return parseRoadmap(readFileSync(/*turbopackIgnore: true*/ file, "utf8"));
}
