import Link from "next/link";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";

const features = [
  {
    title: "Beats in Minuten",
    text: "Step Sequencer und Piano Roll, angelehnt an den schnellen Einstieg in FL Studio.",
  },
  {
    title: "Aufnehmen und schneiden",
    text: "Sauberes Recording, Comping und Latenzausgleich, wie man es von Pro Tools kennt.",
  },
  {
    title: "Live spielen",
    text: "Clips, Warping und Racks zum Ausprobieren, inspiriert von Ableton Live.",
  },
  {
    title: "Ein Fenster für alles",
    text: "Arrangement, Mixer und Editor an einem Ort, mit Drag and Drop.",
  },
  {
    title: "Linux zuerst",
    text: "PipeWire und JACK, offene Formate wie CLAP und DAWproject.",
  },
  {
    title: "Lokal",
    text: "Keine Anmeldung, kein Cloud Zwang. Deine Projekte bleiben bei dir.",
  },
];

export default function Home() {
  return (
    <div className="space-y-16">
      <section className="space-y-6 py-8">
        <p className="text-sm font-medium text-primary">Pre Alpha</p>
        <h1 className="text-4xl font-semibold tracking-tight sm:text-5xl">
          rustdaw – DAW für Linux
        </h1>
        <p className="max-w-2xl text-lg text-muted-foreground">
          Eine Digital Audio Workstation in Rust. Sie soll schnell Ideen
          festhalten, sauber aufnehmen und schneiden, live spielbar sein und
          am Ende fertige Musik ausgeben.
        </p>
        <div className="flex gap-3">
          <Button render={<Link href="/roadmap" />} nativeButton={false}>
            Roadmap ansehen
          </Button>
          <Button
            variant="outline"
            render={<Link href="/download" />}
            nativeButton={false}
          >
            Download
          </Button>
        </div>
      </section>

      <section className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        {features.map((f) => (
          <Card key={f.title}>
            <CardHeader>
              <CardTitle>{f.title}</CardTitle>
              <CardDescription>{f.text}</CardDescription>
            </CardHeader>
          </Card>
        ))}
      </section>
    </div>
  );
}
