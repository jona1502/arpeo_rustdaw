import type { Metadata } from "next";
import Link from "next/link";
import { Button } from "@/components/ui/button";
import { faq, formatPrice, pricingIsDraft, tiers } from "@/content/pricing";

export const metadata: Metadata = { title: "Preise" };

export default function PreisePage() {
  return (
    <div className="space-y-14">
      <header className="space-y-3">
        <h1 className="text-4xl font-semibold tracking-tight">Preise</h1>
        <p className="max-w-2xl text-lg text-muted-foreground">
          Kein Abo, kein Login. Wer rustdaw später kaufen will, zahlt einmal.
        </p>
        {pricingIsDraft ? (
          <p
            role="note"
            className="max-w-2xl rounded-lg border border-primary/50 bg-primary/10 px-4 py-3 text-sm font-medium"
          >
            Preise sind ein Entwurf und noch nicht festgelegt.
          </p>
        ) : null}
      </header>

      <section aria-labelledby="stufen-titel">
        <h2 id="stufen-titel" className="sr-only">
          Stufen
        </h2>
        <ul className="grid gap-6 md:grid-cols-2">
          {tiers.map((t) => (
            <li
              key={t.id}
              className={
                t.highlighted
                  ? "flex flex-col rounded-xl border-2 border-primary bg-card p-6"
                  : "flex flex-col rounded-xl border border-border bg-card p-6"
              }
            >
              <h3 className="text-xl font-semibold">{t.name}</h3>
              <p className="mt-1 text-sm text-muted-foreground">{t.tagline}</p>
              <p className="mt-5 text-4xl font-semibold tracking-tight">
                {formatPrice(t.price)}
              </p>
              <p className="text-sm text-muted-foreground">{t.priceNote}</p>
              <ul className="mt-5 flex-1 space-y-2 text-sm">
                {t.features.map((f) => (
                  <li key={f} className="flex gap-2">
                    <span aria-hidden="true" className="text-primary">
                      +
                    </span>
                    <span>{f}</span>
                  </li>
                ))}
              </ul>
              <div className="mt-6">
                {t.cta.href && !t.cta.disabled ? (
                  <Button
                    size="lg"
                    className="w-full"
                    render={<Link href={t.cta.href} />}
                    nativeButton={false}
                  >
                    {t.cta.label}
                  </Button>
                ) : (
                  <Button size="lg" className="w-full" variant="outline" disabled>
                    {t.cta.label}
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      </section>

      <section aria-labelledby="faq-titel" className="space-y-4">
        <h2 id="faq-titel" className="text-2xl font-semibold tracking-tight">
          Häufige Fragen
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
