import Link from "next/link";

const links = [
  { href: "/download", label: "Download" },
  { href: "/docs", label: "Doku" },
  { href: "/roadmap", label: "Roadmap" },
];

export function Header() {
  return (
    <header className="border-b border-border">
      <div className="mx-auto flex max-w-5xl items-center justify-between px-6 py-4">
        <Link href="/" className="text-lg font-semibold tracking-tight">
          rust<span className="text-primary">daw</span>
        </Link>
        <nav className="flex gap-6 text-sm text-muted-foreground">
          {links.map((l) => (
            <Link key={l.href} href={l.href} className="hover:text-foreground">
              {l.label}
            </Link>
          ))}
        </nav>
      </div>
    </header>
  );
}
