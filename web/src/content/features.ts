import type { Dictionary, FeatureId, FeatureStatus } from "@/i18n/types";

export type { FeatureStatus };

/** Aufbau der Funktionsabschnitte. Die Texte stehen in den Wörterbüchern (src/i18n). */
export const featureStructure: {
  id: FeatureId;
  image?: { src: string; key: "song" | "beat" | "mixer" };
}[] = [
  { id: "song", image: { src: "/design/entwurf-song.webp", key: "song" } },
  { id: "beat", image: { src: "/design/entwurf-beat.webp", key: "beat" } },
  { id: "mixer", image: { src: "/design/entwurf-mixer.webp", key: "mixer" } },
  { id: "analyse" },
  { id: "linux" },
];

export type FeatureSection = {
  id: FeatureId;
  title: string;
  intro: string;
  items: { text: string; status: FeatureStatus }[];
  image?: { src: string; alt: string };
};

/** Fügt Aufbau und Texte einer Sprache zusammen. */
export function getFeatureSections(dict: Dictionary): FeatureSection[] {
  return featureStructure.map(({ id, image }) => {
    const t = dict.features.sections[id];
    return {
      id,
      title: t.title,
      intro: t.intro,
      items: t.items,
      image: image
        ? { src: image.src, alt: dict.features.imageAlt[image.key] }
        : undefined,
    };
  });
}
