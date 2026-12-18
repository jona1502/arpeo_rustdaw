import Image from "next/image";

/** Bild in weißer Karte, Bildunterschrift optional. `plain` lässt die Karte weg. */
export function FigureCard({
  src,
  alt,
  caption,
  priority,
  sizes,
  className,
  plain,
}: {
  src: string;
  alt: string;
  caption?: string;
  priority?: boolean;
  sizes: string;
  className?: string;
  plain?: boolean;
}) {
  return (
    <figure
      className={`${plain ? "" : "rounded-xl border border-hairline bg-surface-card p-3"} ${className ?? ""}`}
    >
      <Image
        src={src}
        alt={alt}
        width={1672}
        height={941}
        priority={priority}
        sizes={sizes}
        className="rounded-lg"
      />
      {caption ? (
        <figcaption className="px-1 pt-3 pb-1 text-caption text-ink-muted">
          {caption}
        </figcaption>
      ) : null}
    </figure>
  );
}
