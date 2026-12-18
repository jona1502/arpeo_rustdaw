import Link from "next/link";
import { getFooterNav, getMainNav } from "@/content/nav";
import { localePath, type Locale } from "@/i18n/config";
import type { Dictionary } from "@/i18n/types";

const linkClass =
  "rounded-sm hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring";

export function Footer({ locale, dict }: { locale: Locale; dict: Dictionary }) {
  return (
    <footer className="mt-auto border-t border-border">
      <div className="mx-auto flex max-w-6xl flex-col gap-4 px-6 py-8 text-sm text-muted-foreground">
        <p>{dict.footer.note}</p>
        <nav aria-label={dict.nav.footer}>
          <ul className="flex flex-wrap gap-x-5 gap-y-1">
            {[...getMainNav(dict.nav).slice(2), ...getFooterNav(dict.nav)].map((l) => (
              <li key={l.href}>
                <Link href={localePath(locale, l.href)} className={linkClass}>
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
