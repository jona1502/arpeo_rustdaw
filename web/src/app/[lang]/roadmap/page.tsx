import type { Metadata } from "next";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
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
    <article className="prose prose-invert max-w-none prose-headings:tracking-tight prose-a:text-primary">
      <h1>{title}</h1>
      {sourceNote ? (
        <p
          role="note"
          lang="en"
          className="rounded-lg border border-primary/50 bg-primary/10 px-4 py-3 text-sm font-medium not-prose"
        >
          {sourceNote}
        </p>
      ) : null}
      <div lang="de">
        <Markdown remarkPlugins={[remarkGfm]}>{body}</Markdown>
      </div>
    </article>
  );
}
