import { FigureCard } from "@/components/site/figure-card";
import { Badge } from "@/components/ui/badge";
import type { FeatureSection } from "@/content/features";
import type { Dictionary } from "@/i18n/types";

export function FeatureBlock({
  section,
  flip,
  labels,
}: {
  section: FeatureSection;
  flip: boolean;
  labels: Dictionary["features"];
}) {
  const { image } = section;
  return (
    <section
      id={section.id}
      aria-labelledby={`${section.id}-titel`}
      className="grid scroll-mt-8 items-center gap-10 lg:grid-cols-2"
    >
      <div className={flip && image ? "lg:order-2" : undefined}>
        <h3
          id={`${section.id}-titel`}
          className="text-display-md md:text-display-lg"
        >
          {section.title}
        </h3>
        <p className="mt-3 text-body-md text-body">{section.intro}</p>
        <ul className="mt-6 space-y-3 text-body-sm">
          {section.items.map((item) => (
            <li key={item.text} className="flex items-start gap-3">
              <Badge
                className={
                  item.status === "running" ? "bg-ink text-on-dark" : undefined
                }
              >
                {labels.status[item.status]}
              </Badge>
              <span className="pt-0.5 text-body-strong">{item.text}</span>
            </li>
          ))}
        </ul>
      </div>
      {image ? (
        <FigureCard
          src={image.src}
          alt={image.alt}
          caption={labels.imageCaption}
          sizes="(min-width: 1200px) 560px, 100vw"
          className={flip ? "lg:order-1" : undefined}
        />
      ) : null}
    </section>
  );
}
