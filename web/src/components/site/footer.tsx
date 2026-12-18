import Link from "next/link";
import { LanguageSwitcher } from "@/components/site/language-switcher";
import { getFooterNav, getMainNav } from "@/content/nav";
import { localePath, type Locale } from "@/i18n/config";
import type { Dictionary } from "@/i18n/types";

const linkClass = "rounded-sm text-body-sm text-body hover:text-ink";

export function Footer({ locale, dict }: { locale: Locale; dict: Dictionary }) {
  const main = getMainNav(dict.nav);
  const byHref = (hrefs: string[]) =>
    main.filter((l) => hrefs.includes(l.href));
  const columns = [
    {
      title: dict.footer.columns.product,
      links: byHref(["/#funktionen", "/preise", "/download"]),
    },
    {
      title: dict.footer.columns.resources,
      links: byHref(["/docs", "/roadmap"]),
    },
    { title: dict.footer.columns.legal, links: getFooterNav(dict.nav) },
  ];
  return (
    <footer className="mt-auto border-t border-hairline bg-canvas">
      <div className="container-page py-16">
        <div className="grid gap-10 md:grid-cols-2 lg:grid-cols-5">
          <div>
            <p className="font-display text-[28px] leading-none text-ink">
              Arpeo
            </p>
            <p className="mt-4 max-w-sm text-body-sm text-body">
              {dict.footer.note}
            </p>
          </div>
          <nav
            aria-label={dict.nav.footer}
            className="grid gap-10 sm:grid-cols-3 md:col-span-2 lg:col-span-3"
          >
            {columns.map((c) => (
              <div key={c.title}>
                <h2 className="font-sans! text-caption-up font-semibold tracking-[0.96px] text-body uppercase">
                  {c.title}
                </h2>
                <ul className="mt-4 space-y-3">
                  {c.links.map((l) => (
                    <li key={l.href}>
                      <Link
                        href={localePath(locale, l.href)}
                        className={linkClass}
                      >
                        {l.label}
                      </Link>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </nav>
          <div>
            <h2 className="font-sans! text-caption-up font-semibold tracking-[0.96px] text-body uppercase">
              {dict.footer.columns.language}
            </h2>
            <div className="mt-4">
              <LanguageSwitcher locale={locale} labels={dict.switcher} />
            </div>
          </div>
        </div>
      </div>
    </footer>
  );
}
