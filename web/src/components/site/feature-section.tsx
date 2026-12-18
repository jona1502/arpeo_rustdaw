import { FigureCard } from "@/components/site/figure-card";
import { Badge } from "@/components/ui/badge";
import type { FeatureSection } from "@/content/features";
import type { Dictionary } from "@/i18n/types";

export function FeatureBlock({
  section,
  labels,
  className,
}: {
  section: FeatureSection;
  className?: string;
  labels: Dictionary["features"];
}) {
  const { image } = section;
  return (
    <section
      id={section.id}
      aria-labelledby={`${section.id}-titel`}
      className={`flex scroll-mt-8 flex-col gap-6 ${image ? "" : "rounded-2xl border border-hairline bg-surface-card p-6 md:p-8"} ${className ?? ""}`}
    >
      <div className={image ? "text-center" : undefined}>
        <h3
          id={`${section.id}-titel`}
          className="text-display-sm md:text-display-md"
        >
          {section.title}
        </h3>
        <p className="mt-3 text-body-md text-body">{section.intro}</p>
        <ul
          className={`mt-6 space-y-3 text-body-sm ${image ? "mx-auto w-fit text-left" : ""}`}
        >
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
          sizes="(min-width: 768px) 50vw, 100vw"
          className="mt-auto"
          plain
        />
      ) : null}
    </section>
  );
}
