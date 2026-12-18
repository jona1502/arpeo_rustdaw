# Design System

Ruhiger, redaktioneller Stil: heller Grund, Serifen Display, wenig Farbe. Alle Tokens stehen an einer Stelle, im `@theme` Block in `src/app/globals.css`. Die Seite übernimmt nur die visuelle Sprache, keine Marken, Texte oder Bilder Dritter.

## Farben

| Token (Tailwind) | Wert | Einsatz |
| --- | --- | --- |
| `primary` | #292524 | Füllung der CTA Pille |
| `primary-active` | #0c0a09 | Hover und Active der CTA |
| `ink` | #0c0a09 | Überschriften, Haupttext |
| `body` | #4e4e4e | Fließtext, Sekundärtext auf Canvas |
| `body-strong` | #292524 | betonter Text |
| `ink-muted` | #777169 | nur Sekundärtext ab 14px auf Weiß (Bildunterschriften in Karten), auf Canvas knapp unter AA, dort `body` nehmen |
| `ink-faint` | #a8a29e | nur Dekoration |
| `hairline`, `-soft`, `-strong` | #e7e5e4, #f0efed, #d6d3d1 | Linien, Outline Button |
| `canvas`, `-soft`, `-deep` | #f5f5f5, #fafafa, #0c0a09 | Seitengrund, Orb Karte |
| `surface-card`, `-strong` | #ffffff, #f0efed | Karten, Badges |
| `surface-dark`, `-dark-elevated` | #0c0a09, #1c1917 | dunkle Karte (Arpeo Pro) |
| `on-dark`, `on-dark-soft` | #ffffff, #a8a29e | Text auf Dunkel |
| `orb-mint/peach/lavender/sky/rose` | #a7e5d3, #f4c5a8, #c8b8e0, #a8c8e8, #e8b8c4 | nur verwischte Orbs hinter Text (`Orb`) |

Keine gesättigte Markenfarbe. Die dunkle Pille ist der CTA.

## Typografie

* Display: EB Garamond über `next/font/google`, Ersatz für eine lizenzierte helle Serife. Google liefert EB Garamond erst ab Gewicht 400, deshalb 400 statt 300, nie fett. Gilt für `h1` bis `h4` (Basisregel)
* Text, Navigation, Labels: Inter

| Utility | Größe / Zeilenhöhe / Laufweite |
| --- | --- |
| `text-display-mega` | 64px / 1.05 / -1.92px |
| `text-display-xl` | 48px / 1.08 / -0.96px |
| `text-display-lg` | 36px / 1.17 / -0.36px |
| `text-display-md` | 32px / 1.13 / -0.32px |
| `text-display-sm` | 24px / 1.2 / 0 |
| `text-title-md` | 20px / 1.35 (Inter 500) |
| `text-title-sm` | 18px / 1.44 / +0.18px |
| `text-body-md` | 16px / 1.5 / +0.16px |
| `text-body-sm` | 15px / 1.47 / +0.15px |
| `text-caption` | 14px / 1.5 |
| `text-caption-up` | 12px / 1.4 / +0.96px, 600, uppercase |

Hero `h1`: 32px, ab 768px 48px, ab 1024px 64px.

## Raster, Radien, Tiefe

* Basis 4px, Abschnitte 96px (`py-section`), Container 1200px (`container-page`), Feature Raster 3/2/1 Spalten, Footer 5 Spalten
* Radien: Eingaben 8 (`rounded-md`), kompakte Karten 12 (`rounded-lg`), Feature und Preiskarten 16 (`rounded-xl`), Orb Karten 24 (`rounded-2xl`), CTAs und Badges Pille
* Tiefe: 1px Haarlinie, Hover `shadow-hover` (0 4px 16px rgba(0,0,0,0.04)), sonst nur Orbs

## Komponenten

* `ui/button.tsx`: `default` (Tinte, 40px, Pille), `outline`, `outline-dark`, `light` (auf Dunkel), `ghost`, `link`
* `ui/badge.tsx`: Status Pille, `surface-strong`
* `ui/card.tsx`: weiße Karte, 16px, 24px Innenabstand
* `site/orb.tsx`, `site/figure-card.tsx` (Entwurf in Karte mit 14px Bildunterschrift), `site/waveform-card.tsx` (nur Dekoration, `aria-hidden`, kein Player)
* `site/header.tsx` (64px, Hamburger unter 768px über `nav-disclosure.tsx`), `site/footer.tsx`

## Barrierefreiheit

* Fokus: 2px Tinte, Abstand 2px (global `:focus-visible`), auf Dunkel weiß
* Text auf Canvas mindestens AA (`body` 7:1, `ink-muted` nur auf Weiß)
* `prefers-reduced-motion` setzt Übergänge und sanftes Scrollen zurück
