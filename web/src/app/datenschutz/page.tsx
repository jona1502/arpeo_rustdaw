import type { Metadata } from "next";

export const metadata: Metadata = { title: "Datenschutz" };

export default function Page() {
  return (
    <div className="space-y-4">
      <h1 className="text-3xl font-semibold tracking-tight">Datenschutz</h1>
      <p className="text-muted-foreground">
        Folgt. Dieser Text wird ergänzt, bevor die Seite öffentlich geht.
      </p>
    </div>
  );
}
