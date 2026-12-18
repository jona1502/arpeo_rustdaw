import type { Dictionary } from "@/i18n/types";

export const de: Dictionary = {
  meta: { description: "Arpeo ist eine DAW für Linux, geschrieben in Rust." },
  nav: {
    skip: "Zum Inhalt springen",
    main: "Hauptnavigation",
    footer: "Fußnavigation",
    home: "Start",
    features: "Funktionen",
    pricing: "Preise",
    download: "Download",
    docs: "Doku",
    roadmap: "Roadmap",
    imprint: "Impressum",
    privacy: "Datenschutz",
    licenses: "Lizenzen",
    cta: "Beta laden",
    menu: "Menü",
  },
  switcher: { label: "Sprache", de: "Deutsch", en: "English" },
  footer: {
    note: "Arpeo ist in Pre Alpha. Lokal, ohne Anmeldung.",
    columns: { product: "Produkt", resources: "Ressourcen", legal: "Rechtliches", language: "Sprache" },
  },
  home: {
    stage: "Pre Alpha",
    title: "Arpeo – die DAW für Linux",
    lead: "Schnell eine Idee festhalten, sauber aufnehmen, fertig mischen. Gebaut in Rust, lokal und ohne Konto.",
    ctaDownload: "Beta herunterladen",
    ctaPricing: "Preise ansehen",
    heroAlt:
      "Song Seite von Arpeo: dunkle Oberfläche, acht Spuren mit bunten Wellenformen, Transportleiste oben",
    featuresTitle: "Funktionen",
    featuresLead:
      "„läuft“ heißt: auf dem aktuellen Stand gebaut. „geplant“ heißt: noch nicht da.",
    tryTitle: "Selbst ausprobieren",
    tryLead:
      "Die Beta ist kostenlos und hat alle Funktionen. Die Preise für eine spätere Pro Version sind noch ein Entwurf.",
    tryPricing: "Preise",
  },
  features: {
    status: { running: "läuft", planned: "geplant" },
    imageAlt: {
      song:
        "Song Seite: Spuren mit bunten Wellenformen, Inserts und Sends",
      beat:
        "Beat Maker: Pattern Pool, Pattern Zeilen und Piano Roll",
      mixer:
        "Mixer: Kanalzüge mit Insert Stack, Sends, Fader und Pegelanzeige",
    },
    sections: {
      song: {
        title: "Song Seite",
        intro: "Zeitleiste mit Spuren, Clips und Abschnitten. Hier entsteht der Song.",
        items: [
          { text: "Zeitleiste mit Wellenform, Spurköpfen und Master Spur", status: "running" },
          { text: "Aufnahme mit Mithören: Knopf I auf jeder Spur", status: "running" },
          { text: "Der Aufnahme Clip wächst live in der Zeitleiste", status: "running" },
          { text: "Takes und Comping", status: "planned" },
        ],
      },
      beat: {
        title: "Beat Maker",
        intro: "Schnell einen Beat bauen, mit Patterns und Piano Roll.",
        items: [
          { text: "Piano Roll mit Radierer und Akkord Spur als Ansicht", status: "running" },
          { text: "Sampler mit Tonhöhe, Hüllkurve, One Shot und Loop", status: "running" },
          { text: "Patterns und Swing", status: "planned" },
        ],
      },
      mixer: {
        title: "Mixer mit Inserts und Sends",
        intro: "Jede Spur hat Fader, Pan, Meter, Inserts und Sends.",
        items: [
          { text: "Insert Ketten pro Spur, zum Beispiel EQ, Kompressor, Rauschunterdrückung", status: "running" },
          { text: "Sends auf Aux Spuren", status: "running" },
          { text: "Send Pan", status: "planned" },
        ],
      },
      analyse: {
        title: "Analyse",
        intro: "Arpeo hört mit und hilft beim Einrichten.",
        items: [
          { text: "Tempo Erkennung für geladene Dateien", status: "running" },
          { text: "Akkord Erkennung aus Audio und Tonart Schätzung", status: "running" },
          { text: "Loops passen sich dem Projekttempo an (Zeitdehnung)", status: "running" },
          { text: "EQ mit Live Spektrum vor und nach dem EQ", status: "running" },
        ],
      },
      linux: {
        title: "Linux nativ",
        intro: "Gebaut für Linux, nicht portiert.",
        items: [
          { text: "PipeWire, kleine Puffer mit 16, 32 oder 64 Frames", status: "running" },
          { text: "Geschrieben in Rust", status: "running" },
          { text: "Kein Abo Zwang, kein Login nötig", status: "running" },
          { text: "AUR Paket für Arch und CachyOS", status: "planned" },
        ],
      },
    },
  },
  pricing: {
    title: "Preise",
    lead: "Kein Abo, kein Login. Wer Arpeo später kaufen will, zahlt einmal.",
    draftNote: "Preise sind ein Entwurf und noch nicht festgelegt.",
    draftBadge: "Entwurf",
    tiersTitle: "Stufen",
    faqTitle: "Häufige Fragen",
    free: "Kostenlos",
    tiers: {
      free: {
        name: "Kostenlos",
        tagline: "Beta mit allen Funktionen, solange die Beta läuft.",
        priceNote: "Solange die Beta läuft",
        features: [
          "Alle Funktionen der Beta",
          "Song Seite, Beat Maker und Mixer",
          "Aufnahme mit Mithören",
          "Kein Konto, kein Login",
          "Projekte bleiben lokal",
        ],
        cta: "Beta herunterladen",
      },
      pro: {
        name: "Arpeo Pro",
        tagline: "Einmal kaufen, dauerhaft nutzen. Kein Abo.",
        priceNote: "Einmalzahlung, Platzhalter",
        features: [
          "Alles aus Kostenlos",
          "Updates für die gekaufte Hauptversion",
          "Unterstützt die Entwicklung",
          "Was genau Pro enthält, ist offen",
        ],
        cta: "Bald verfügbar",
      },
    },
    faq: [
      {
        question: "Gibt es ein Abo?",
        answer: "Nein. Ein Abo Zwang ist ausgeschlossen. Falls es Pro gibt, ist es ein Einmalkauf.",
      },
      {
        question: "Brauche ich einen Login?",
        answer:
          "Nein. Arpeo startet ohne Konto und läuft offline. Ein Konto würde höchstens Zusätze freischalten, nie Grundfunktionen.",
      },
      {
        question: "Wie bekomme ich Updates?",
        answer:
          "Über dein Paket. Das Ziel ist ein AUR Paket für Arch und CachyOS. Ein Update ist dann ein normales Systemupdate.",
      },
      {
        question: "Welche Linux Distributionen werden unterstützt?",
        answer:
          "Zuerst Arch und CachyOS über das AUR. Andere Wege wie AppImage oder Flatpak sind noch nicht entschieden.",
      },
      {
        question: "Gibt es eine Rückerstattung?",
        answer: "Das regeln wir, bevor es etwas zu kaufen gibt. Der Kauf ist noch nicht möglich.",
      },
      {
        question: "Wann stehen die Preise fest?",
        answer:
          "Noch offen. Lizenz und Geschäftsmodell sind nicht entschieden. Die Preise auf dieser Seite sind ein Entwurf.",
      },
    ],
  },
  download: {
    title: "Download",
    text: "Arpeo ist noch nicht veröffentlicht. Das AUR Paket für Arch und CachyOS folgt, sobald die erste Beta steht.",
  },
  docs: { title: "Dokumentation" },
  roadmap: { title: "Roadmap", sourceNote: null },
  imprint: {
    title: "Impressum",
    text: "Folgt. Dieser Text wird ergänzt, bevor die Seite öffentlich geht.",
  },
  privacy: {
    title: "Datenschutz",
    text: "Folgt. Dieser Text wird ergänzt, bevor die Seite öffentlich geht.",
  },
  licenses: {
    title: "Lizenzen",
    lead: "Die Website nutzt Schriften und Icons Dritter. Hier stehen ihre Lizenzen und Urheberhinweise.",
    fullText: "Vollständiger Lizenztext (Textdatei)",
    oflTitle: "SIL Open Font License 1.1 (Space Grotesk, Inter)",
    lucideTitle: "Lucide: ISC Lizenz und Feather (MIT)",
  },
};
