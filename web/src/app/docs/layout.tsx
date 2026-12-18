export default function DocsLayout({ children }: { children: React.ReactNode }) {
  return (
    <article className="prose prose-invert max-w-none prose-headings:tracking-tight prose-a:text-primary">
      {children}
    </article>
  );
}
