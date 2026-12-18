import { PageShell } from "@/components/site/page-shell";

export default function DocsLayout({ children }: { children: React.ReactNode }) {
  return (
    <PageShell narrow>
      <article className="prose prose-stone max-w-none prose-headings:font-light prose-headings:text-ink prose-p:text-body prose-li:text-body prose-strong:text-body-strong prose-a:text-ink prose-a:underline-offset-4 prose-code:text-body-strong prose-hr:border-hairline prose-th:text-ink prose-td:text-body prose-table:text-body-sm">
        {children}
      </article>
    </PageShell>
  );
}
