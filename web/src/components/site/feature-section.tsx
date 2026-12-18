import Image from "next/image";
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
      className="grid scroll-mt-8 items-center gap-8 lg:grid-cols-2"
    >
      <div className={flip && image ? "lg:order-2" : undefined}>
        <h3
          id={`${section.id}-titel`}
          className="text-2xl font-semibold tracking-tight"
        >
          {section.title}
        </h3>
        <p className="mt-2 text-muted-foreground">{section.intro}</p>
        <ul className="mt-4 space-y-2 text-sm">
          {section.items.map((item) => (
            <li key={item.text} className="flex items-start gap-2">
              <span
                className={
                  item.status === "running"
                    ? "mt-0.5 shrink-0 rounded-full bg-primary/15 px-2 py-0.5 text-xs font-medium text-primary"
                    : "mt-0.5 shrink-0 rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground"
                }
              >
                {labels.status[item.status]}
              </span>
              <span>{item.text}</span>
            </li>
          ))}
        </ul>
      </div>
      {image ? (
        <figure className={flip ? "lg:order-1" : undefined}>
          <Image
            src={image.src}
            alt={image.alt}
            width={1672}
            height={941}
            sizes="(min-width: 1024px) 560px, 100vw"
            className="rounded-xl border border-border"
          />
          <figcaption className="mt-2 text-xs text-muted-foreground">
            {labels.imageCaption}
          </figcaption>
        </figure>
      ) : null}
    </section>
  );
}
