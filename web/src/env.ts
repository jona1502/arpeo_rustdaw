import { z } from "zod";

const schema = z.object({
  NEXT_PUBLIC_SITE_URL: z.url().optional(),
});

export type Env = z.infer<typeof schema>;

/** Prüft die Umgebungsvariablen und wirft bei ungültigen Werten. */
export function parseEnv(source: Record<string, string | undefined>): Env {
  const raw = { NEXT_PUBLIC_SITE_URL: source.NEXT_PUBLIC_SITE_URL || undefined };
  return schema.parse(raw);
}

export const env = parseEnv({
  NEXT_PUBLIC_SITE_URL: process.env.NEXT_PUBLIC_SITE_URL,
});
