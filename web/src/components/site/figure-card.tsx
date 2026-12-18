import Image from "next/image";

/** Design Entwurf in weißer Karte mit Bildunterschrift. */
export function FigureCard({
  src,
  alt,
  caption,
  priority,
  sizes,
  className,
}: {
  src: string;
  alt: string;
  caption: string;
  priority?: boolean;
  sizes: string;
  className?: string;
}) {
  return (
    <figure
      className={`rounded-xl border border-hairline bg-surface-card p-3 ${className ?? ""}`}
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
      <figcaption className="px-1 pt-3 pb-1 text-caption text-ink-muted">
        {caption}
      </figcaption>
    </figure>
  );
}
