import type { Metadata } from "next";
import { PageShell } from "@/components/site/page-shell";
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
    <PageShell narrow className="space-y-4">
      <h1 className="text-display-md md:text-display-xl">{t.title}</h1>
      <p className="text-body-md text-body">{t.text}</p>
    </PageShell>
  );
}
