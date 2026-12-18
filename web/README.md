# Arpeo Website

Website von Arpeo (Arbeitsname, der Code heißt weiter rustdaw). Next.js (App Router), TypeScript, Tailwind, shadcn/ui, MDX. Plan und Hintergründe: [docs/project/WEBSITE.md](../docs/project/WEBSITE.md).

Stand: Gerüst und Showcase. Kein Login, keine Datenbank, kein Shop.

Sprachen: Deutsch (`/de`) und Englisch (`/en`).

## Starten

```
cd web
npm install
npm run dev
```

Node 24 oder neuer (siehe `.nvmrc`), npm als Paketmanager.

## Skripte

* `npm run dev` Entwicklungsserver
* `npm run build` Produktionsbuild
* `npm run lint` ESLint
* `npm run typecheck` TypeScript ohne Ausgabe
* `npm test` Vitest

## Aufbau

* `src/app/[lang]/` Seiten unter dem Sprachpräfix: Start (Showcase), `preise`, `download`, `docs`, `roadmap`, `impressum`, `datenschutz`. Der Ordnername `[lang]` ist der Sprachparameter, das Root Layout liegt dort und setzt `<html lang>`
* `src/proxy.ts` leitet Pfade ohne Sprachpräfix nach Accept-Language um (`de` nach `/de`, sonst `/en`), auch alte Adressen wie `/preise`
* `src/i18n/` `config.ts` (Sprachen, Erkennung, Pfade), `types.ts` (Typ `Dictionary`), `de.ts` und `en.ts` (alle Texte, beide mit dem Typ `Dictionary`, ein fehlender Schlüssel scheitert an `npm run typecheck`), `metadata.ts` (hreflang und kanonische Adresse)
* `src/content/` Aufbau der Seiten ohne Text: `pricing.ts` (Preise, Entwurf; Beträge und Währung gelten für alle Sprachen), `features.ts`, `nav.ts`. Die Texte stehen in `src/i18n/`
* `src/content/docs/` Doku als MDX, eine Datei je Sprache (`de.mdx`, `en.mdx`)
* `public/design/` Design Entwürfe aus `docs/design`, keine Screenshots
* `src/components/ui/` shadcn/ui Bausteine
* `src/components/site/` Kopf, Fuß, Sprachumschalter, Orbs, Karten. Designsystem: [DESIGN.md](DESIGN.md)
* `src/lib/roadmap.ts` liest `docs/project/ROADMAP.md` zur Build-Zeit, die Datei wird nicht kopiert
* `src/env.ts` prüft Umgebungsvariablen mit Zod, Vorlage in `.env.example`

## Sprachen

* Pfadpräfix je Sprache: `/de/...` und `/en/...`. Die Pfadnamen hinter dem Präfix sind in beiden Sprachen gleich (`/en/preise`), keine übersetzten Adressen
* Neue Seite: Ordner unter `src/app/[lang]/`, Texte in `src/i18n/types.ts`, `de.ts` und `en.ts` ergänzen, `generateMetadata` mit `pageMetadata` für hreflang
* Neue Sprache: in `src/i18n/config.ts` eintragen, Wörterbuch anlegen, MDX Dateien ergänzen
* Roadmap: Quelle ist `docs/project/ROADMAP.md` und nur Deutsch. Unter `/en/roadmap` steht ein Hinweis, keine Übersetzung
* Standard für `/` ohne Sprachpräfix: Englisch, sofern Accept-Language nicht Deutsch bevorzugt

## Regeln

* Keine Geheimnisse im Repository, kein Geheimnis in `NEXT_PUBLIC_` Variablen
* CI läuft nur bei Änderungen unter `web/` (`.github/workflows/web.yml`), die Rust CI ignoriert `web/`
