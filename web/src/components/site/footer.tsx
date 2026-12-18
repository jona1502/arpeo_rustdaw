import Link from "next/link";
import { footerNav, mainNav } from "@/content/nav";

const linkClass =
  "rounded-sm hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring";

export function Footer() {
  return (
    <footer className="mt-auto border-t border-border">
      <div className="mx-auto flex max-w-6xl flex-col gap-4 px-6 py-8 text-sm text-muted-foreground">
        <p>
          rustdaw ist in Pre Alpha. Lokal, ohne Anmeldung. Bilder auf dieser
          Seite sind Design Entwürfe oder Illustrationen.
        </p>
        <nav aria-label="Fußnavigation">
          <ul className="flex flex-wrap gap-x-5 gap-y-1">
            {[...mainNav.slice(2), ...footerNav].map((l) => (
              <li key={l.href}>
                <Link href={l.href} className={linkClass}>
                  {l.label}
                </Link>
              </li>
            ))}
          </ul>
        </nav>
      </div>
    </footer>
  );
}
