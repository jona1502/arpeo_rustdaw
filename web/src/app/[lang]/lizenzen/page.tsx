import { readFileSync } from "node:fs";
import path from "node:path";
import type { Metadata } from "next";
import { PageShell } from "@/components/site/page-shell";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]/lizenzen">): Promise<Metadata> {
  const locale = await resolveLocale(params);
  return pageMetadata(locale, "/lizenzen", getDictionary(locale).licenses.title);
}

const components = [
  {
    name: "Space Grotesk",
    license: "SIL Open Font License 1.1",
    copyright:
      "Copyright 2020 The Space Grotesk Project Authors (https://github.com/floriankarsten/space-grotesk)",
    file: "OFL-1.1.txt",
  },
  {
    name: "Inter",
    license: "SIL Open Font License 1.1",
    copyright:
      "Copyright (c) 2016 The Inter Project Authors (https://github.com/rsms/inter)",
    file: "OFL-1.1.txt",
  },
  {
    name: "Lucide",
    license: "ISC, MIT (Feather)",
    copyright:
      "Copyright (c) 2026 Lucide Icons and Contributors; Copyright (c) 2013-present Cole Bemis",
    file: "lucide-ISC-MIT.txt",
  },
  {
    name: "sharp-libvips (@img/sharp-libvips-*)",
    license: "LGPL-3.0-or-later",
    copyright:
      "Copyright Lovell Fuller and contributors. Dynamisch gelinkt, nur im Server-Image der Website (Bildoptimierung von next/image), nicht in der DAW.",
    href: "https://www.gnu.org/licenses/lgpl-3.0.txt",
  },
] as const;

function readLicense(file: string) {
  return readFileSync(
    /*turbopackIgnore: true*/ path.join(process.cwd(), "public", "licenses", file),
    "utf8",
  );
}

export default async function Page({
  params,
}: PageProps<"/[lang]/lizenzen">) {
  const locale = await resolveLocale(params);
  const t = getDictionary(locale).licenses;
  const ofl = readLicense("OFL-1.1.txt");
  const lucide = readLicense("lucide-ISC-MIT.txt");
  const texts = [
    { title: t.oflTitle, file: "OFL-1.1.txt", text: ofl },
    { title: t.lucideTitle, file: "lucide-ISC-MIT.txt", text: lucide },
  ];
  return (
    <PageShell narrow className="space-y-10">
      <div className="space-y-4">
        <h1 className="text-display-md md:text-display-xl">{t.title}</h1>
        <p className="text-body-md text-body">{t.lead}</p>
      </div>
      <ul className="space-y-4">
        {components.map((c) => (
          <li
            key={c.name}
            className="rounded-xl border border-hairline bg-surface-card p-6"
          >
            <h2 className="text-display-sm">{c.name}</h2>
            <p className="mt-2 text-body-sm text-body-strong">{c.license}</p>
            <p className="mt-1 text-body-sm text-body">{c.copyright}</p>
            <p className="mt-3 text-body-sm">
              <a
                href={"file" in c ? `/licenses/${c.file}` : c.href}
                className="rounded-sm text-ink underline underline-offset-4"
              >
                {t.fullText}
              </a>
            </p>
          </li>
        ))}
      </ul>
      {texts.map((x) => (
        <section key={x.file} className="space-y-3">
          <h2 className="text-display-sm">{x.title}</h2>
          <pre
            tabIndex={0}
            className="max-h-96 overflow-auto rounded-lg border border-hairline bg-surface-card p-4 text-caption whitespace-pre-wrap text-body"
          >
            {x.text}
          </pre>
        </section>
      ))}
    </PageShell>
  );
}
