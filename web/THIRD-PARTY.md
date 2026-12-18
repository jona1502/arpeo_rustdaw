# Drittlizenzen der Website

Die Website (`web/`) nutzt die folgenden Komponenten Dritter. Die Seite `/de/lizenzen` bzw. `/en/lizenzen` zeigt dieselben Hinweise. Die Lizenztexte liegen unter `public/licenses/`.

| Komponente | Verwendung | Lizenz | Copyright |
| --- | --- | --- | --- |
| Space Grotesk | Display Schrift, über `next/font/google` beim Build geladen und selbst ausgeliefert | SIL OFL 1.1 | Copyright 2020 The Space Grotesk Project Authors (https://github.com/floriankarsten/space-grotesk) |
| Inter | Text Schrift, über `next/font/google` beim Build geladen und selbst ausgeliefert | SIL OFL 1.1 | Copyright (c) 2016 The Inter Project Authors (https://github.com/rsms/inter) |
| Lucide (`lucide-react`) | Icons | ISC, für einzelne von Feather abgeleitete Icons MIT | Copyright (c) 2026 Lucide Icons and Contributors; Copyright (c) 2013-present Cole Bemis (Feather) |
| sharp-libvips (`@img/sharp-libvips-*`) | Bildbibliothek hinter `next/image`, kommt über `sharp` von Next.js, nur im Server-Image der Website | LGPL-3.0-or-later (teils `Apache-2.0 AND LGPL-3.0-or-later`) | Copyright Lovell Fuller and contributors |
| caniuse-lite | Browser Daten für den Build, nur zur Build-Zeit, nicht im Image | CC-BY-4.0 | caniuse.com Mitwirkende und Autoren von caniuse-lite (Namensnennung nach CC-BY-4.0) |

## Bewusste Ausnahme: LGPL-3.0 (sharp-libvips)

Die Regel "keine GPL Abhängigkeiten" aus `CLAUDE.md` gilt für den Rust Code der DAW. Für die Website gilt sie nicht, wir halten hier aber bewusst fest, dass `@img/sharp-libvips-*` (LGPL-3.0-or-later, 10 Pakete im Lockfile, 4 davon `Apache-2.0 AND LGPL-3.0-or-later`) im Image bleibt:

* Next.js nutzt die Bibliothek für die Bildoptimierung von `next/image` (WebP, AVIF).
* Sie wird dynamisch gelinkt (Shared Library als eigene npm Pakete), nicht in unseren Code einkompiliert und unverändert verwendet. Das erlaubt Austausch der Bibliothek, wie die LGPL es verlangt.
* Sie steckt nur im Server-Image der Website, nicht in der DAW und nicht in deren Release.
* Der Lizenztext steht auf der Seite `/lizenzen` verlinkt, der Quellcode ist bei libvips (https://github.com/libvips/libvips) und sharp-libvips (https://github.com/lovell/sharp-libvips) öffentlich.

Verworfen: `next/image` mit `unoptimized` ohne sharp. Das würde nur Bandbreite kosten, um eine unkritische Ausnahme zu vermeiden.

## Lizenztexte

* SIL Open Font License 1.1 (gilt für Space Grotesk und Inter): [public/licenses/OFL-1.1.txt](public/licenses/OFL-1.1.txt)
* Lucide (ISC) mit Feather (MIT): [public/licenses/lucide-ISC-MIT.txt](public/licenses/lucide-ISC-MIT.txt)

Die Bilder unter `public/design/` sind Eigenentwürfe (WebP, verkleinert aus den PNG Quellen). Die Schriften werden unverändert verwendet. Für die Desktop Anwendung liegen die Hinweise zu Inter und Lucide zusätzlich in `crates/ui/assets/fonts/OFL.txt` und `crates/ui/assets/icons/LICENSE`.
