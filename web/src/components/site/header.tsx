import Link from "next/link";
import { LanguageSwitcher } from "@/components/site/language-switcher";
import { NavDisclosure } from "@/components/site/nav-disclosure";
import { buttonVariants } from "@/components/ui/button";
import { getMainNav } from "@/content/nav";
import { localePath, type Locale } from "@/i18n/config";
import type { Dictionary } from "@/i18n/types";
import { cn } from "@/lib/utils";

const linkClass =
  "rounded-sm text-[15px] font-medium text-body-strong hover:text-ink";

export function Header({ locale, dict }: { locale: Locale; dict: Dictionary }) {
  const links = getMainNav(dict.nav).filter((l) => l.href !== "/");
  const cta = (
    <Link
      href={localePath(locale, "/download")}
      className={cn(buttonVariants(), "w-fit")}
    >
      {dict.nav.cta}
    </Link>
  );
  return (
    <header className="relative h-16 border-b border-hairline bg-canvas">
      <a
        href="#inhalt"
        className="sr-only focus:not-sr-only focus:absolute focus:left-4 focus:top-4 focus:z-50 focus:rounded-full focus:bg-primary focus:px-4 focus:py-2 focus:text-primary-foreground"
      >
        {dict.nav.skip}
      </a>
      <div className="container-page flex h-full items-center justify-between gap-6">
        <Link
          href={localePath(locale, "/")}
          className="rounded-sm font-display text-[28px] leading-none tracking-tight text-ink"
        >
          Arpeo
        </Link>
        <nav aria-label={dict.nav.main} className="hidden md:block">
          <ul className="flex items-center gap-7">
            {links.map((l) => (
              <li key={l.href}>
                <Link href={localePath(locale, l.href)} className={linkClass}>
                  {l.label}
                </Link>
              </li>
            ))}
          </ul>
        </nav>
        <div className="hidden items-center gap-5 md:flex">
          <LanguageSwitcher locale={locale} labels={dict.switcher} />
          {cta}
        </div>
        <NavDisclosure label={dict.nav.menu}>
          <nav aria-label={dict.nav.main}>
            <ul className="flex flex-col py-2">
              {links.map((l) => (
                <li key={l.href} className="border-b border-hairline-soft">
                  <Link
                    href={localePath(locale, l.href)}
                    className={cn(linkClass, "block py-3")}
                  >
                    {l.label}
                  </Link>
                </li>
              ))}
            </ul>
          </nav>
          <div className="mt-4 flex items-center justify-between gap-4">
            <LanguageSwitcher locale={locale} labels={dict.switcher} />
            {cta}
          </div>
        </NavDisclosure>
      </div>
    </header>
  );
}
