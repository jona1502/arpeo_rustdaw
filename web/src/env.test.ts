import { describe, expect, it } from "vitest";
import { parseEnv } from "./env";

describe("parseEnv", () => {
  it("akzeptiert leere Umgebung", () => {
    expect(parseEnv({}).NEXT_PUBLIC_SITE_URL).toBeUndefined();
  });

  it("lehnt ungültige URL ab", () => {
    expect(() => parseEnv({ NEXT_PUBLIC_SITE_URL: "kein url" })).toThrow();
  });
});
