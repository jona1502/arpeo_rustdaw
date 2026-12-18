import type { Metadata } from "next";
import Image from "next/image";
import Link from "next/link";
import { FeatureBlock } from "@/components/site/feature-section";
import { Button } from "@/components/ui/button";
import { getFeatureSections } from "@/content/features";
import { localePath } from "@/i18n/config";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]">): Promise<Metadata> {
  return pageMetadata(await resolveLocale(params), "/");
}

export default async function Home({ params }: PageProps<"/[lang]">) {
  const locale = await resolveLocale(params);
  const dict = getDictionary(locale);
  const t = dict.home;
  return (
    <div className="space-y-20">
      <section aria-labelledby="hero-titel" className="space-y-8 pt-4">
        <div className="space-y-5">
          <p className="text-sm font-medium text-primary">{t.stage}</p>
          <h1
            id="hero-titel"
            className="max-w-3xl text-4xl font-semibold tracking-tight sm:text-5xl"
          >
            {t.title}
          </h1>
          <p className="max-w-2xl text-lg text-muted-foreground">{t.lead}</p>
          <div className="flex flex-wrap gap-3">
            <Button
              render={<Link href={localePath(locale, "/download")} />}
              nativeButton={false}
            >
              {t.ctaDownload}
            </Button>
            <Button
              variant="outline"
              render={<Link href={localePath(locale, "/preise")} />}
              nativeButton={false}
            >
              {t.ctaPricing}
            </Button>
          </div>
        </div>
        <figure>
          <Image
            src="/design/entwurf-song.png"
            alt={t.heroAlt}
            width={1672}
            height={941}
            priority
            sizes="(min-width: 1152px) 1104px, 100vw"
            className="rounded-xl border border-border shadow-2xl shadow-primary/10"
          />
          <figcaption className="mt-2 text-xs text-muted-foreground">
            {t.heroCaption}
          </figcaption>
        </figure>
      </section>

      <section id="funktionen" aria-labelledby="funktionen-titel" className="scroll-mt-8 space-y-14">
        <div className="space-y-2">
          <h2
            id="funktionen-titel"
            className="text-3xl font-semibold tracking-tight"
          >
            {t.featuresTitle}
          </h2>
          <p className="max-w-2xl text-muted-foreground">{t.featuresLead}</p>
        </div>
        {getFeatureSections(dict).map((s, i) => (
          <FeatureBlock
            key={s.id}
            section={s}
            flip={i % 2 === 1}
            labels={dict.features}
          />
        ))}
      </section>

      <section
        aria-labelledby="cta-titel"
        className="rounded-xl border border-border bg-card p-8 text-center"
      >
        <h2 id="cta-titel" className="text-2xl font-semibold tracking-tight">
          {t.tryTitle}
        </h2>
        <p className="mx-auto mt-2 max-w-xl text-muted-foreground">{t.tryLead}</p>
        <div className="mt-5 flex flex-wrap justify-center gap-3">
          <Button
            render={<Link href={localePath(locale, "/download")} />}
            nativeButton={false}
          >
            {t.ctaDownload}
          </Button>
          <Button
            variant="outline"
            render={<Link href={localePath(locale, "/preise")} />}
            nativeButton={false}
          >
            {t.tryPricing}
          </Button>
        </div>
      </section>
    </div>
  );
}
