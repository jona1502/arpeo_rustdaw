import type { Metadata } from "next";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]/impressum">): Promise<Metadata> {
  const locale = await resolveLocale(params);
  return pageMetadata(locale, "/impressum", getDictionary(locale).imprint.title);
}

export default async function Page({ params }: PageProps<"/[lang]/impressum">) {
  const locale = await resolveLocale(params);
  const t = getDictionary(locale).imprint;
  return (
    <div className="space-y-4">
      <h1 className="text-3xl font-semibold tracking-tight">{t.title}</h1>
      <p className="text-muted-foreground">{t.text}</p>
    </div>
  );
}
