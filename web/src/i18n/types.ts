export type FeatureId = "song" | "beat" | "mixer" | "analyse" | "linux";
export type FeatureStatus = "running" | "planned";
export type TierId = "free" | "pro";

export type FeatureTexts = {
  title: string;
  intro: string;
  items: { text: string; status: FeatureStatus }[];
};

export type TierTexts = {
  name: string;
  tagline: string;
  priceNote: string;
  features: string[];
  cta: string;
};

/** Alle Texte der Seite. Deutsch und Englisch müssen diesen Typ erfüllen. */
export type Dictionary = {
  meta: { description: string };
  nav: {
    skip: string;
    main: string;
    footer: string;
    home: string;
    features: string;
    pricing: string;
    download: string;
    docs: string;
    roadmap: string;
    imprint: string;
    privacy: string;
    licenses: string;
    cta: string;
    menu: string;
  };
  switcher: { label: string; de: string; en: string };
  footer: {
    note: string;
    columns: { product: string; resources: string; legal: string; language: string };
  };
  home: {
    stage: string;
    title: string;
    lead: string;
    ctaDownload: string;
    ctaPricing: string;
    heroAlt: string;
    featuresTitle: string;
    featuresLead: string;
    tryTitle: string;
    tryLead: string;
    tryPricing: string;
  };
  features: {
    status: Record<FeatureStatus, string>;
    /** Alt Texte der Bilder, nach Bild. */
    imageAlt: Record<"song" | "beat" | "mixer", string>;
    sections: Record<FeatureId, FeatureTexts>;
  };
  pricing: {
    title: string;
    lead: string;
    draftNote: string;
    draftBadge: string;
    tiersTitle: string;
    faqTitle: string;
    free: string;
    tiers: Record<TierId, TierTexts>;
    faq: { question: string; answer: string }[];
  };
  download: { title: string; text: string };
  docs: { title: string };
  roadmap: {
    title: string;
    /** Hinweis, wenn die Roadmap nicht in dieser Sprache vorliegt. */
    sourceNote: string | null;
  };
  imprint: { title: string; text: string };
  privacy: { title: string; text: string };
  licenses: {
    title: string;
    lead: string;
    fullText: string;
    oflTitle: string;
    lucideTitle: string;
  };
};
