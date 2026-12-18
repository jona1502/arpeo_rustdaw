import type { Dictionary } from "@/i18n/types";

export const en: Dictionary = {
  meta: { description: "Arpeo is a DAW for Linux, written in Rust." },
  nav: {
    skip: "Skip to content",
    main: "Main navigation",
    footer: "Footer navigation",
    home: "Home",
    features: "Features",
    pricing: "Pricing",
    download: "Download",
    docs: "Docs",
    roadmap: "Roadmap",
    imprint: "Legal notice",
    privacy: "Privacy",
    licenses: "Licenses",
    cta: "Get the beta",
    menu: "Menu",
  },
  switcher: { label: "Language", de: "Deutsch", en: "English" },
  footer: {
    note: "Arpeo is in pre-alpha. Local, no sign-in.",
    columns: { product: "Product", resources: "Resources", legal: "Legal", language: "Language" },
  },
  home: {
    stage: "Pre-alpha",
    title: "Arpeo – the DAW for Linux",
    lead: "Capture an idea fast, record cleanly, finish the mix. Built in Rust, local, no account.",
    ctaDownload: "Download the beta",
    ctaPricing: "See pricing",
    heroAlt:
      "Arpeo song page: dark interface, eight tracks with colored waveforms, transport bar on top",
    featuresTitle: "Features",
    featuresLead:
      "“running” means built and working in the current state. “planned” means not there yet.",
    tryTitle: "Try it yourself",
    tryLead:
      "The beta is free and has every feature. Prices for a later Pro version are still a draft.",
    tryPricing: "Pricing",
  },
  features: {
    status: { running: "running", planned: "planned" },
    imageAlt: {
      song: "Song page: tracks with colored waveforms, inserts and sends",
      beat: "Beat maker: pattern pool, pattern rows and piano roll",
      mixer:
        "Mixer: channel strips with insert stack, sends, fader and level meter",
    },
    sections: {
      song: {
        title: "Song page",
        intro: "A timeline with tracks, clips and sections. This is where the song takes shape.",
        items: [
          { text: "Timeline with waveforms, track headers and a master track", status: "running" },
          { text: "Recording with monitoring: button I on every track", status: "running" },
          { text: "The recording clip grows live on the timeline", status: "running" },
          { text: "Takes and comping", status: "planned" },
        ],
      },
      beat: {
        title: "Beat maker",
        intro: "Build a beat quickly, with patterns and a piano roll.",
        items: [
          { text: "Piano roll with eraser and a chord track as a view", status: "running" },
          { text: "Sampler with pitch, envelope, one-shot and loop", status: "running" },
          { text: "Patterns and swing", status: "planned" },
        ],
      },
      mixer: {
        title: "Mixer with inserts and sends",
        intro: "Every track has a fader, pan, meter, inserts and sends.",
        items: [
          { text: "Insert chains per track, for example EQ, compressor, noise reduction", status: "running" },
          { text: "Sends to aux tracks", status: "running" },
          { text: "Send pan", status: "planned" },
        ],
      },
      analyse: {
        title: "Analysis",
        intro: "Arpeo listens along and helps with setup.",
        items: [
          { text: "Tempo detection for loaded files", status: "running" },
          { text: "Chord detection from audio and key estimation", status: "running" },
          { text: "Loops follow the project tempo (time stretching)", status: "running" },
          { text: "EQ with a live spectrum before and after the EQ", status: "running" },
        ],
      },
      linux: {
        title: "Native Linux",
        intro: "Built for Linux, not ported.",
        items: [
          { text: "PipeWire, small buffers of 16, 32 or 64 frames", status: "running" },
          { text: "Written in Rust", status: "running" },
          { text: "No subscription, no login required", status: "running" },
          { text: "AUR package for Arch and CachyOS", status: "planned" },
        ],
      },
    },
  },
  pricing: {
    title: "Pricing",
    lead: "No subscription, no login. If you want to buy Arpeo later, you pay once.",
    draftNote: "Prices are a draft and not final.",
    draftBadge: "Draft",
    tiersTitle: "Tiers",
    faqTitle: "Frequently asked questions",
    free: "Free",
    tiers: {
      free: {
        name: "Free",
        tagline: "The beta with every feature, for as long as the beta runs.",
        priceNote: "For as long as the beta runs",
        features: [
          "Every feature of the beta",
          "Song page, beat maker and mixer",
          "Recording with monitoring",
          "No account, no login",
          "Projects stay local",
        ],
        cta: "Download the beta",
      },
      pro: {
        name: "Arpeo Pro",
        tagline: "Buy once, use it for good. No subscription.",
        priceNote: "One-time payment, placeholder",
        features: [
          "Everything in Free",
          "Updates for the major version you bought",
          "Supports development",
          "What exactly Pro includes is still open",
        ],
        cta: "Coming soon",
      },
    },
    faq: [
      {
        question: "Is there a subscription?",
        answer: "No. A subscription requirement is ruled out. If Pro exists, it is a one-time purchase.",
      },
      {
        question: "Do I need a login?",
        answer:
          "No. Arpeo starts without an account and runs offline. An account could at most unlock extras, never core features.",
      },
      {
        question: "How do I get updates?",
        answer:
          "Through your package. The goal is an AUR package for Arch and CachyOS. An update is then a normal system update.",
      },
      {
        question: "Which Linux distributions are supported?",
        answer:
          "Arch and CachyOS through the AUR first. Other routes such as AppImage or Flatpak are not decided yet.",
      },
      {
        question: "Is there a refund?",
        answer: "We will settle this before there is anything to buy. Buying is not possible yet.",
      },
      {
        question: "When will prices be final?",
        answer:
          "Still open. The license and business model are not decided. The prices on this page are a draft.",
      },
    ],
  },
  download: {
    title: "Download",
    text: "Arpeo is not released yet. The AUR package for Arch and CachyOS follows once the first beta is ready.",
  },
  docs: { title: "Documentation" },
  roadmap: {
    title: "Roadmap",
    sourceNote: "The roadmap is maintained in German.",
  },
  imprint: {
    title: "Legal notice",
    text: "To follow. This text will be added before the site goes public.",
  },
  privacy: {
    title: "Privacy",
    text: "To follow. This text will be added before the site goes public.",
  },
  licenses: {
    title: "Licenses",
    lead: "This website uses third-party fonts and icons. Their licenses and copyright notices are listed here.",
    fullText: "Full license text (plain text file)",
    oflTitle: "SIL Open Font License 1.1 (Space Grotesk, Inter)",
    lucideTitle: "Lucide: ISC license and Feather (MIT)",
  },
};
