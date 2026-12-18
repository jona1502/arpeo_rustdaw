import type { Metadata } from "next";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]/datenschutz">): Promise<Metadata> {
  const locale = await resolveLocale(params);
  return pageMetadata(locale, "/datenschutz", getDictionary(locale).privacy.title);
}

export default async function Page({ params }: PageProps<"/[lang]/datenschutz">) {
  const locale = await resolveLocale(params);
  const t = getDictionary(locale).privacy;
  return (
    <div className="space-y-4">
      <h1 className="text-3xl font-semibold tracking-tight">{t.title}</h1>
      <p className="text-muted-foreground">{t.text}</p>
    </div>
  );
}
