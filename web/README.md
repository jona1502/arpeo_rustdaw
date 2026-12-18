# rustdaw Website

Website von rustdaw. Next.js (App Router), TypeScript, Tailwind, shadcn/ui, MDX. Plan und Hintergründe: [docs/project/WEBSITE.md](../docs/project/WEBSITE.md).

Stand: nur das Gerüst. Kein Login, keine Datenbank, kein Shop.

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

* `src/app/` Seiten: Start, `download`, `docs` (MDX), `roadmap`
* `src/components/ui/` shadcn/ui Bausteine
* `src/components/site/` Kopf und Fuß der Seite
* `src/lib/roadmap.ts` liest `docs/project/ROADMAP.md` zur Build-Zeit, die Datei wird nicht kopiert
* `src/env.ts` prüft Umgebungsvariablen mit Zod, Vorlage in `.env.example`

## Regeln

* Keine Geheimnisse im Repository, kein Geheimnis in `NEXT_PUBLIC_` Variablen
* CI läuft nur bei Änderungen unter `web/` (`.github/workflows/web.yml`), die Rust CI ignoriert `web/`
