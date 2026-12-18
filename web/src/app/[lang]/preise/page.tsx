import type { Metadata } from "next";
import Link from "next/link";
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
    <div className="space-y-14">
      <header className="space-y-3">
        <h1 className="text-4xl font-semibold tracking-tight">{t.title}</h1>
        <p className="max-w-2xl text-lg text-muted-foreground">{t.lead}</p>
        {pricingIsDraft ? (
          <p
            role="note"
            className="max-w-2xl rounded-lg border border-primary/50 bg-primary/10 px-4 py-3 text-sm font-medium"
          >
            {t.draftNote}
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
                  ? "flex flex-col rounded-xl border-2 border-primary bg-card p-6"
                  : "flex flex-col rounded-xl border border-border bg-card p-6"
              }
            >
              <h3 className="text-xl font-semibold">{tier.name}</h3>
              <p className="mt-1 text-sm text-muted-foreground">{tier.tagline}</p>
              <p className="mt-5 text-4xl font-semibold tracking-tight">
                {formatPrice(tier.price, locale, t.free)}
              </p>
              <p className="text-sm text-muted-foreground">{tier.priceNote}</p>
              <ul className="mt-5 flex-1 space-y-2 text-sm">
                {tier.features.map((f) => (
                  <li key={f} className="flex gap-2">
                    <span aria-hidden="true" className="text-primary">
                      +
                    </span>
                    <span>{f}</span>
                  </li>
                ))}
              </ul>
              <div className="mt-6">
                {tier.cta.href && !tier.cta.disabled ? (
                  <Button
                    size="lg"
                    className="w-full"
                    render={<Link href={localePath(locale, tier.cta.href)} />}
                    nativeButton={false}
                  >
                    {tier.cta.label}
                  </Button>
                ) : (
                  <Button size="lg" className="w-full" variant="outline" disabled>
                    {tier.cta.label}
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      </section>

      <section aria-labelledby="faq-titel" className="space-y-4">
        <h2 id="faq-titel" className="text-2xl font-semibold tracking-tight">
          {t.faqTitle}
        </h2>
        <dl className="divide-y divide-border rounded-xl border border-border">
          {faq.map((f) => (
            <div key={f.question} className="px-5 py-4">
              <dt className="font-medium">{f.question}</dt>
              <dd className="mt-1 text-sm text-muted-foreground">{f.answer}</dd>
            </div>
          ))}
        </dl>
      </section>
    </div>
  );
}
