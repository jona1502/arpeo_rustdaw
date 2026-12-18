import type { Metadata } from "next";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";
import DocsDe from "@/content/docs/de.mdx";
import DocsEn from "@/content/docs/en.mdx";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]/docs">): Promise<Metadata> {
  const locale = await resolveLocale(params);
  return pageMetadata(locale, "/docs", getDictionary(locale).docs.title);
}

export default async function DocsPage({ params }: PageProps<"/[lang]/docs">) {
  const locale = await resolveLocale(params);
  return locale === "de" ? <DocsDe /> : <DocsEn />;
}
