import Image from "next/image";
import Link from "next/link";
import { FeatureBlock } from "@/components/site/feature-section";
import { Button } from "@/components/ui/button";
import { featureSections } from "@/content/features";

export default function Home() {
  return (
    <div className="space-y-20">
      <section aria-labelledby="hero-titel" className="space-y-8 pt-4">
        <div className="space-y-5">
          <p className="text-sm font-medium text-primary">Pre Alpha</p>
          <h1
            id="hero-titel"
            className="max-w-3xl text-4xl font-semibold tracking-tight sm:text-5xl"
          >
            rustdaw – die DAW für Linux
          </h1>
          <p className="max-w-2xl text-lg text-muted-foreground">
            Schnell eine Idee festhalten, sauber aufnehmen, fertig mischen.
            Gebaut in Rust, lokal und ohne Konto.
          </p>
          <div className="flex flex-wrap gap-3">
            <Button render={<Link href="/download" />} nativeButton={false}>
              Beta herunterladen
            </Button>
            <Button
              variant="outline"
              render={<Link href="/preise" />}
              nativeButton={false}
            >
              Preise ansehen
            </Button>
          </div>
        </div>
        <figure>
          <Image
            src="/design/entwurf-song.png"
            alt="Design Entwurf der Song Seite von rustdaw: dunkle Oberfläche, acht Spuren mit bunten Wellenformen, Transportleiste oben"
            width={1672}
            height={941}
            priority
            sizes="(min-width: 1152px) 1104px, 100vw"
            className="rounded-xl border border-border shadow-2xl shadow-primary/10"
          />
          <figcaption className="mt-2 text-xs text-muted-foreground">
            Design Entwurf der Song Seite. Kein Screenshot, die fertige
            Oberfläche kann abweichen.
          </figcaption>
        </figure>
      </section>

      <section id="funktionen" aria-labelledby="funktionen-titel" className="scroll-mt-8 space-y-14">
        <div className="space-y-2">
          <h2
            id="funktionen-titel"
            className="text-3xl font-semibold tracking-tight"
          >
            Funktionen
          </h2>
          <p className="max-w-2xl text-muted-foreground">
            „läuft“ heißt: auf dem aktuellen Stand gebaut. „geplant“ heißt: noch
            nicht da.
          </p>
        </div>
        {featureSections.map((s, i) => (
          <FeatureBlock key={s.id} section={s} flip={i % 2 === 1} />
        ))}
      </section>

      <section
        aria-labelledby="cta-titel"
        className="rounded-xl border border-border bg-card p-8 text-center"
      >
        <h2 id="cta-titel" className="text-2xl font-semibold tracking-tight">
          Selbst ausprobieren
        </h2>
        <p className="mx-auto mt-2 max-w-xl text-muted-foreground">
          Die Beta ist kostenlos und hat alle Funktionen. Die Preise für eine
          spätere Pro Version sind noch ein Entwurf.
        </p>
        <div className="mt-5 flex flex-wrap justify-center gap-3">
          <Button render={<Link href="/download" />} nativeButton={false}>
            Beta herunterladen
          </Button>
          <Button
            variant="outline"
            render={<Link href="/preise" />}
            nativeButton={false}
          >
            Preise
          </Button>
        </div>
      </section>
    </div>
  );
}
