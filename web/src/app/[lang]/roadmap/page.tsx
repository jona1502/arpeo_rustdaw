import type { Metadata } from "next";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { loadRoadmap } from "@/lib/roadmap";

export const metadata: Metadata = { title: "Roadmap" };

export default function RoadmapPage() {
  const { title, body } = loadRoadmap();
  return (
    <article className="prose prose-invert max-w-none prose-headings:tracking-tight prose-a:text-primary">
      <h1>{title}</h1>
      <Markdown remarkPlugins={[remarkGfm]}>{body}</Markdown>
    </article>
  );
}
