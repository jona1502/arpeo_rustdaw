export type FeatureStatus = "läuft" | "geplant";

export type FeatureSection = {
  id: string;
  title: string;
  intro: string;
  items: { text: string; status: FeatureStatus }[];
  image?: { src: string; alt: string };
};

export const featureSections: FeatureSection[] = [
  {
    id: "song",
    title: "Song Seite",
    intro: "Zeitleiste mit Spuren, Clips und Abschnitten. Hier entsteht der Song.",
    items: [
      { text: "Zeitleiste mit Wellenform, Spurköpfen und Master Spur", status: "läuft" },
      { text: "Aufnahme mit Mithören: Knopf I auf jeder Spur", status: "läuft" },
      { text: "Der Aufnahme Clip wächst live in der Zeitleiste", status: "läuft" },
      { text: "Takes und Comping", status: "geplant" },
    ],
    image: {
      src: "/design/entwurf-song.png",
      alt: "Design Entwurf der Song Seite: Spuren mit bunten Wellenformen, Inserts und Sends",
    },
  },
  {
    id: "beat",
    title: "Beat Maker",
    intro: "Schnell einen Beat bauen, mit Patterns und Piano Roll.",
    items: [
      { text: "Piano Roll mit Radierer und Akkord Spur als Ansicht", status: "läuft" },
      { text: "Sampler mit Tonhöhe, Hüllkurve, One Shot und Loop", status: "läuft" },
      { text: "Patterns und Swing", status: "geplant" },
    ],
    image: {
      src: "/design/entwurf-beat.png",
      alt: "Design Entwurf des Beat Makers: Pattern Pool, Pattern Zeilen und Piano Roll",
    },
  },
  {
    id: "mixer",
    title: "Mixer mit Inserts und Sends",
    intro: "Jede Spur hat Fader, Pan, Meter, Inserts und Sends.",
    items: [
      { text: "Insert Ketten pro Spur, zum Beispiel EQ, Kompressor, Rauschunterdrückung", status: "läuft" },
      { text: "Sends auf Aux Spuren", status: "läuft" },
      { text: "Send Pan", status: "geplant" },
    ],
    image: {
      src: "/design/entwurf-mixer.png",
      alt: "Design Entwurf des Mixers: Kanalzüge mit Insert Stack, Sends, Fader und Pegelanzeige",
    },
  },
  {
    id: "analyse",
    title: "Analyse",
    intro: "rustdaw hört mit und hilft beim Einrichten.",
    items: [
      { text: "Tempo Erkennung für geladene Dateien", status: "läuft" },
      { text: "Akkord Erkennung aus Audio und Tonart Schätzung", status: "läuft" },
      { text: "Loops passen sich dem Projekttempo an (Zeitdehnung)", status: "läuft" },
      { text: "EQ mit Live Spektrum vor und nach dem EQ", status: "läuft" },
    ],
  },
  {
    id: "linux",
    title: "Linux nativ",
    intro: "Gebaut für Linux, nicht portiert.",
    items: [
      { text: "PipeWire, kleine Puffer mit 16, 32 oder 64 Frames", status: "läuft" },
      { text: "Geschrieben in Rust", status: "läuft" },
      { text: "Kein Abo Zwang, kein Login nötig", status: "läuft" },
      { text: "AUR Paket für Arch und CachyOS", status: "geplant" },
    ],
  },
];
