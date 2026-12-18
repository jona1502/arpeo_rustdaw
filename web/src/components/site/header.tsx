import Link from "next/link";
import { LanguageSwitcher } from "@/components/site/language-switcher";
import { getMainNav } from "@/content/nav";
import { localePath, type Locale } from "@/i18n/config";
import type { Dictionary } from "@/i18n/types";

export function Header({ locale, dict }: { locale: Locale; dict: Dictionary }) {
  return (
    <header className="border-b border-border">
      <a
        href="#inhalt"
        className="sr-only focus:not-sr-only focus:absolute focus:left-4 focus:top-4 focus:z-50 focus:rounded-md focus:bg-primary focus:px-3 focus:py-2 focus:text-primary-foreground"
      >
        {dict.nav.skip}
      </a>
      <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-x-6 gap-y-2 px-6 py-4">
        <Link
          href={localePath(locale, "/")}
          className="rounded-sm text-lg font-semibold tracking-tight focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring"
        >
          rust<span className="text-primary">daw</span>
        </Link>
        <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
          <nav aria-label={dict.nav.main}>
            <ul className="flex flex-wrap gap-x-5 gap-y-1 text-sm text-muted-foreground">
              {getMainNav(dict.nav).map((l) => (
                <li key={l.href}>
                  <Link
                    href={localePath(locale, l.href)}
                    className="rounded-sm hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring"
                  >
                    {l.label}
                  </Link>
                </li>
              ))}
            </ul>
          </nav>
          <LanguageSwitcher locale={locale} labels={dict.switcher} />
        </div>
      </div>
    </header>
  );
}
