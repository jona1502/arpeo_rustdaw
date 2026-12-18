import type { Metadata } from "next";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { PageShell } from "@/components/site/page-shell";
import { loadRoadmap } from "@/lib/roadmap";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]/roadmap">): Promise<Metadata> {
  const locale = await resolveLocale(params);
  return pageMetadata(locale, "/roadmap", getDictionary(locale).roadmap.title);
}

export default async function RoadmapPage({
  params,
}: PageProps<"/[lang]/roadmap">) {
  const locale = await resolveLocale(params);
  const { sourceNote } = getDictionary(locale).roadmap;
  // Die Quelle ist nur auf Deutsch vorhanden, keine maschinelle Übersetzung.
  const { title, body } = loadRoadmap();
  return (
    <PageShell>
    <article className="prose prose-stone max-w-none prose-headings:font-light prose-headings:text-ink prose-p:text-body prose-li:text-body prose-strong:text-body-strong prose-a:text-ink prose-a:underline-offset-4 prose-code:text-body-strong prose-hr:border-hairline prose-th:text-ink prose-td:text-body prose-table:text-body-sm">
      <h1>{title}</h1>
      {sourceNote ? (
        <p
          role="note"
          lang="en"
          className="not-prose rounded-xl border border-hairline bg-surface-card px-4 py-3 text-body-sm font-medium text-body-strong"
        >
          {sourceNote}
        </p>
      ) : null}
      <div lang="de">
        <Markdown remarkPlugins={[remarkGfm]}>{body}</Markdown>
      </div>
    </article>
    </PageShell>
  );
}
