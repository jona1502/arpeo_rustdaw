import type { Metadata } from "next";
import Link from "next/link";
import { FeatureBlock } from "@/components/site/feature-section";
import { FigureCard } from "@/components/site/figure-card";
import { Orb } from "@/components/site/orb";
import { Badge } from "@/components/ui/badge";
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
    <>
      <section
        aria-labelledby="hero-titel"
        className="relative isolate overflow-hidden"
      >
        <Orb color="mint" className="top-0 left-[8%] h-72 w-72 md:h-96 md:w-96" />
        <Orb color="lavender" className="top-10 right-[8%] h-72 w-72 md:h-[26rem] md:w-[26rem]" />
        <Orb color="peach" className="top-52 left-[38%] h-56 w-72" />
        <div className="container-page pt-16 text-center md:pt-section">
          <Badge>{t.stage}</Badge>
          <h1
            id="hero-titel"
            className="mx-auto mt-6 max-w-4xl text-display-md md:text-display-xl lg:text-display-mega"
          >
            {t.title}
          </h1>
          <p className="mx-auto mt-6 max-w-2xl text-title-sm text-body-strong">
            {t.lead}
          </p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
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
          <FigureCard
            src="/design/entwurf-song.webp"
            alt={t.heroAlt}
            priority
            sizes="(min-width: 1200px) 1152px, 100vw"
            className="mx-auto mt-12 max-w-[1152px] text-left"
          />
        </div>
      </section>

      <section
        id="funktionen"
        aria-labelledby="funktionen-titel"
        className="scroll-mt-8 space-y-20 px-4 py-16 md:px-8 md:py-section"
      >
        <div className="mx-auto max-w-2xl text-center">
          <h2 id="funktionen-titel" className="text-display-md md:text-display-xl">
            {t.featuresTitle}
          </h2>
          <p className="mt-4 text-body-md text-body">{t.featuresLead}</p>
        </div>
        <div className="mx-auto grid w-full max-w-[1920px] gap-6 md:grid-cols-2">
          {getFeatureSections(dict).map((s) => (
            <FeatureBlock
              key={s.id}
              section={s}
              labels={dict.features}
              className={
                s.id === "mixer"
                  ? "md:col-span-2 md:mx-auto md:w-[calc(50%-0.75rem)]"
                  : undefined
              }
            />
          ))}
        </div>
      </section>

      <section aria-labelledby="cta-titel" className="container-page pb-16 md:pb-section">
        <div className="relative isolate overflow-hidden rounded-2xl bg-canvas-soft px-8 py-16 text-center">
          <Orb color="sky" className="-top-10 left-[10%] h-64 w-64" />
          <Orb color="rose" className="-bottom-10 right-[10%] h-64 w-64" />
          <h2 id="cta-titel" className="text-display-md md:text-display-lg">
            {t.tryTitle}
          </h2>
          <p className="mx-auto mt-4 max-w-xl text-body-md text-body">{t.tryLead}</p>
          <div className="mt-8 flex flex-wrap justify-center gap-3">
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
        </div>
      </section>
    </>
  );
}
