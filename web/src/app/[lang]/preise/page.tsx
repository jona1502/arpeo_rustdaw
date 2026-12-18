import type { Metadata } from "next";
import Link from "next/link";
import { Orb } from "@/components/site/orb";
import { PageShell } from "@/components/site/page-shell";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatPrice, getFaq, getTiers, pricingIsDraft } from "@/content/pricing";
import { localePath } from "@/i18n/config";
import { getDictionary } from "@/i18n/dictionaries";
import { pageMetadata } from "@/i18n/metadata";
import { resolveLocale } from "@/i18n/params";

export async function generateMetadata({
  params,
}: PageProps<"/[lang]/preise">): Promise<Metadata> {
  const locale = await resolveLocale(params);
  return pageMetadata(locale, "/preise", getDictionary(locale).pricing.title);
}

export default async function PreisePage({ params }: PageProps<"/[lang]/preise">) {
  const locale = await resolveLocale(params);
  const dict = getDictionary(locale);
  const t = dict.pricing;
  const tiers = getTiers(dict);
  const faq = getFaq(dict);
  return (
    <PageShell className="space-y-16">
      <header className="relative isolate space-y-4">
        <Orb color="peach" className="-top-10 right-0 h-64 w-64" />
        <h1 className="text-display-md md:text-display-xl">{t.title}</h1>
        <p className="max-w-2xl text-title-sm text-body-strong">{t.lead}</p>
        {pricingIsDraft ? (
          <p role="note" className="flex max-w-2xl items-start gap-3 text-body-sm text-body-strong">
            <Badge className="shrink-0">{t.draftBadge}</Badge>
            <span className="pt-0.5">{t.draftNote}</span>
          </p>
        ) : null}
      </header>

      <section aria-labelledby="stufen-titel">
        <h2 id="stufen-titel" className="sr-only">
          {t.tiersTitle}
        </h2>
        <ul className="grid gap-6 md:grid-cols-2">
          {tiers.map((tier) => (
            <li
              key={tier.id}
              className={
                tier.highlighted
                  ? "flex flex-col rounded-xl border border-surface-dark bg-surface-dark p-8 text-on-dark"
                  : "flex flex-col rounded-xl border border-hairline bg-surface-card p-8"
              }
            >
              <h3
                className={
                  tier.highlighted
                    ? "text-display-sm text-on-dark!"
                    : "text-display-sm"
                }
              >
                {tier.name}
              </h3>
              <p
                className={
                  tier.highlighted
                    ? "mt-1 text-body-sm text-on-dark-soft"
                    : "mt-1 text-body-sm text-body"
                }
              >
                {tier.tagline}
              </p>
              <p
                className={
                  tier.highlighted
                    ? "mt-6 font-display text-display-xl text-on-dark"
                    : "mt-6 font-display text-display-xl text-ink"
                }
              >
                {formatPrice(tier.price, locale, t.free)}
              </p>
              <p
                className={
                  tier.highlighted
                    ? "text-caption text-on-dark-soft"
                    : "text-caption text-ink-muted"
                }
              >
                {tier.priceNote}
              </p>
              <ul className="mt-6 flex-1 space-y-3 text-body-sm">
                {tier.features.map((f) => (
                  <li key={f} className="flex gap-3">
                    <span aria-hidden="true">+</span>
                    <span>{f}</span>
                  </li>
                ))}
              </ul>
              <div className="mt-8">
                {tier.cta.href && !tier.cta.disabled ? (
                  <Button
                    size="lg"
                    className="w-full"
                    variant={tier.highlighted ? "light" : "default"}
                    render={<Link href={localePath(locale, tier.cta.href)} />}
                    nativeButton={false}
                  >
                    {tier.cta.label}
                  </Button>
                ) : (
                  <Button
                    size="lg"
                    className="w-full"
                    variant={tier.highlighted ? "outline-dark" : "outline"}
                    disabled
                  >
                    {tier.cta.label}
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      </section>

      <section aria-labelledby="faq-titel" className="space-y-6">
        <h2 id="faq-titel" className="text-display-md">
          {t.faqTitle}
        </h2>
        <dl className="divide-y divide-hairline rounded-xl border border-hairline bg-surface-card">
          {faq.map((f) => (
            <div key={f.question} className="px-6 py-5">
              <dt className="text-title-sm font-medium text-ink">{f.question}</dt>
              <dd className="mt-2 text-body-md text-body">{f.answer}</dd>
            </div>
          ))}
        </dl>
      </section>
    </PageShell>
  );
}
