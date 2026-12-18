# Website und Accounts

Analyse und Plan für die Website von rustdaw. Stand Dezember 2026. Die Technik ist entschieden: Next.js, TypeScript, Tailwind, React. Alles andere ist ein Vorschlag. Offene Punkte stehen am Ende und brauchen die Zustimmung beider Personen.

Aufwand wird wie in der [ROADMAP.md](ROADMAP.md) in S, M und L angegeben. S ist ein Abend bis ein Wochenende, M ist ein bis zwei Wochen, L ist mehrere Wochen.

Hinweis zu Zahlen: Versionen, Preise und Lizenzen der genannten Werkzeuge stammen aus allgemeinem Wissen und wurden nicht geprüft. Vor jeder Entscheidung muss man sie aktuell nachsehen. Annahmen sind als Annahme markiert.

## Ausgangslage

* rustdaw ist eine DAW für Linux (Arch, CachyOS), in Rust, gebaut von zwei Personen. Stand: Pre Alpha, M1 bis M7 laufen noch
* Lizenz von rustdaw ist offen. Keine GPL Abhängigkeiten, solange das so bleibt
* Produktname: Arpeo (Arbeitsname, entschieden am 18.12.2026). Code, Crates und Repository heißen weiter rustdaw
* Leitbild: lokal, ohne Anmeldung, ohne Cloud Zwang. BESTOF.md lehnt Anmeldung bei jedem Start und Abo Zwang ausdrücklich ab
* Ziel von M7: ein Dritter installiert rustdaw per AUR. Ein PKGBUILD und ein Release Prozess sind dort geplant
* "Danach" in der ROADMAP nennt eine optionale Cloud Sicherung, selbst gehostet oder mit eigenem Speicher
* Es gibt noch keine Website, keine Domain und kein Hosting (Annahme, nichts davon steht in den Dokumenten)

## Grundsatz

**Die DAW braucht nie einen Account.** Installieren, starten, Projekte bauen, speichern und exportieren gehen offline und ohne Anmeldung. Ein Account schaltet nur Zusätze frei, nie Grundfunktionen. Das ist eine Entscheidung für beide Personen (siehe Offene Entscheidungen) und gilt für alles Folgende.

## 1. Ziele und Zielgruppen

### Zielgruppen
* Musikerinnen und Produzenten unter Linux, die eine DAW suchen
* Linux Nutzer, die nur wissen wollen, ob es läuft und wie man es installiert
* Entwickler und Beitragende, die den Quellcode, die Roadmap und die Entscheidungen lesen wollen
* Paketbetreuer (AUR, später andere), die saubere Releases und Checksummen brauchen
* Später: Käufer, Beta Tester und Nutzer von Zusatzinhalten

### Ziele der Website
* Erklären, was rustdaw ist und was es bewusst anders macht
* Zum Download und zur Installation führen
* Dokumentation und Handbuch bereitstellen
* Fortschritt zeigen (Roadmap, Changelog, News), damit Interessierte dranbleiben
* Feedback und Fehlermeldungen einsammeln
* Später: Accounts, Lizenzen und Inhalte verwalten

### Was die Seite in welchem Stand leisten muss

| Stand | Muss | Muss nicht |
| --- | --- | --- |
| Jetzt, Pre Alpha | Was ist das, Stand, Roadmap, Link zum Quellcode, Kontakt, Impressum, Datenschutz | Download, Login, Handbuch |
| Beta (ab M7) | Download und Installation (AUR), Checksummen, Changelog, Erste Schritte, Doku, Fehler melden | Login, Bezahlung |
| Release | Alles oben, Handbuch, Support, Community, Lizenz und Kauf falls kommerziell | |
| Später | Account Bereich, App Login, Inhalte, Cloud Sicherung | |

## 2. Seitenstruktur

Sitemap, in Klammern die Phase aus Abschnitt 7.

* Start (0): ein Satz Produktversprechen, Screenshot, Stand, Download oder Roadmap Link
* Features (0): Auswahl aus BESTOF.md, ehrlich markiert, was schon läuft und was geplant ist
* Download (0 als Hinweis, ab Beta echt)
  * Arch und CachyOS über das AUR (`yay` oder `paru`), das ist das Ziel von M7
  * Quellcode bauen als Anleitung
  * AppImage oder Flatpak: Annahme, erst nach dem AUR zu prüfen. Echtzeit Audio, PipeWire, JACK und Plugin Prozesse machen Sandboxen schwierig, deshalb kein Versprechen
  * Releases mit Versionsnummer, Datum und Änderungen
  * SHA256 Checksummen und Signatur (zum Beispiel minisign oder GPG, noch offen)
* Dokumentation und Handbuch (1): Erste Schritte, Handbuch pro Seite der DAW, Tastenkürzel, Fehlerbehebung für Audio unter PipeWire und JACK
* Changelog (0)
* Roadmap (0): aus `docs/project/ROADMAP.md` erzeugt, nicht doppelt gepflegt
* Blog und News (0): Entwicklungsberichte, die `docs/status` liefern Rohstoff
* Community und Support (0): Issues auf GitHub, später Forum oder Chat (Matrix oder Discord, noch offen)
* Entwickler (0): Link zum Repository, Entscheidungen (ADRs), Beitragen
* Rechtliches (0): Impressum, Datenschutzerklärung, Lizenz und Drittlizenzen
* Shop (2): Produkte, Preise, Kauf über Merchant of Record, nur falls es ein Geschäftsmodell gibt
* Account Bereich (2): Login, Registrierung, Profil, Lizenzen, Rechnungen, Downloads, Geräte, Daten, Löschen

## 3. Accounts

### Wofür man einen Account bräuchte
Nur Zusätze, nie Pflicht (Annahmen, je nach Geschäftsmodell):

* Lizenz und Kauf im Shop, falls rustdaw oder Teile kommerziell werden. Hängt an der offenen Lizenzfrage
* Download Verlauf und Rechnungen
* Beta Zugang, falls die Beta nicht öffentlich ist
* Cloud Presets und Projekt Backups, siehe "Danach" in der ROADMAP. Selbst gehostet oder eigener Speicher bleibt Vorrang
* Plugin, Sound und Preset Inhalte (mitgelieferte Inhalte sind eigen oder frei lizenziert, siehe BESTOF.md)
* Forum und Feedback mit Namen, Abstimmen über Funktionen
* Newsletter

### Funktionen der Kontoverwaltung

Minimal (Phase 1):
* Registrierung mit E-Mail und Passwort
* E-Mail Bestätigung (Double Opt In)
* Login und Logout
* Passwort zurücksetzen per E-Mail Link, einmalig, kurz gültig
* Profil: Anzeigename
* E-Mail ändern, mit Bestätigung an alte und neue Adresse
* Passwort ändern
* Account löschen (DSGVO Art. 17), mit Bestätigung und klarer Frist
* Daten exportieren (DSGVO Art. 20), als JSON

Erweitert (Phase 1 bis 2):
* Passkeys (WebAuthn) als Login und als zweiter Faktor. Empfohlen als bevorzugter Weg
* 2FA per TOTP und Wiederherstellungscodes
* OAuth Login mit GitHub, optional Google. Optional, nie der einzige Weg. Google bringt Datenschutz Aufwand, GitHub passt zur Zielgruppe
* Sitzungen verwalten: Liste, einzeln abmelden, überall abmelden
* Geräte und Aktivierungen verwalten, nur falls es Lizenzen gibt
* Newsletter Einwilligung getrennt von der Registrierung, jederzeit widerrufbar
* Sicherheitsmeldung per E-Mail bei neuem Gerät oder Passwortänderung

### Anmeldung in der DAW (später, Phase 2)

* Nur optional. Ohne Login läuft alles wie bisher. Offline Betrieb darf nie an einem Token hängen
* Server Seite ist das Next.js Backend (Better Auth mit OAuth Provider Plugin oder eigene Routen, Auswahl in Phase 2). Ablauf: OAuth 2.0 Device Authorization Grant (RFC 8628) oder Authorization Code mit PKCE (RFC 7636) über einen Loopback Redirect auf `127.0.0.1`. Die App öffnet den Browser, Passwort und Passkey bleiben im Browser, die App sieht sie nie
* Device Flow ist robuster ohne Browser auf demselben Rechner, PKCE Loopback ist bequemer. Empfehlung: PKCE Loopback zuerst, Device Flow als Rückfall
* Token Speicher: Secret Service (libsecret, GNOME Keyring oder KWallet) über eine Rust Crate wie `keyring`. Lizenz und Pflege vor Aufnahme nach TECHSTACK.md prüfen. Kein Klartext in Konfig Dateien
* Kurzlebige Access Tokens, Refresh Token widerrufbar im Account Bereich
* Netzwerk nie im Audio Thread, nie im UI Thread blockierend. Anmeldung und Abgleich laufen in einem eigenen Thread, Ergebnis kommt als Ereignis
* Ist der Server nicht erreichbar, läuft die DAW ohne Meldungsflut weiter. Lizenzprüfung, falls es sie gibt, hat eine großzügige Offline Frist
* Berührt `protocol` und `model` nur, wenn Account Zustand ins Projekt soll. Das vermeiden. Account Zustand gehört in `app`, nicht in das Projekt. Falls doch nötig: Zustimmung beider

## 4. Technik

Entschieden: Die Website wird mit Next.js, TypeScript, Tailwind und React gebaut, weil sie neben den öffentlichen Seiten Shop, Login und Kontoverwaltung bekommt. Ein statischer Generator reicht dafür nicht. Alle Versionen, Lizenzen und Preise hier sind vor der Entscheidung zu prüfen.

### Stack

| Bereich | Wahl | Hinweis |
| --- | --- | --- |
| Framework | Next.js, App Router, React Server Components | MIT. Öffentliche Seiten statisch erzeugt, Konto und Shop dynamisch |
| Sprache | TypeScript mit `strict`, ESLint, Prettier | Kein `any` ohne Grund |
| Styling | Tailwind CSS | MIT. Design Tokens aus der DAW (Inter lokal, Lucide, dunkel und hell) |
| UI Bausteine | shadcn/ui auf Radix UI | MIT. Code wird ins Repository kopiert, kein Lock in |
| Inhalte | MDX mit **content-collections** | siehe unten |
| Validierung | Zod | MIT. Formulare, API Eingaben, Webhook Nutzlasten, Umgebungsvariablen |
| Datenbank | PostgreSQL mit **Drizzle ORM** | siehe unten |
| Auth | **Better Auth** | siehe unten |
| E-Mail | EU Transaktionsanbieter, Vorlagen mit React Email | Anbieter offen, siehe Hosting |
| Shop | Merchant of Record (Paddle oder Lemon Squeezy) | siehe Shop |
| Tests | Vitest (Einheit), Playwright (Ende zu Ende) | |

### Sprachen und Routing

* **Entschieden (Dezember 2026): Deutsch und Englisch.** Pfadpräfix `/de/...` und `/en/...` für alle Seiten, umgesetzt mit dem Next.js `[lang]` Segment und `proxy.ts`, ohne zusätzliche Bibliothek
* `/` und Pfade ohne Präfix leiten nach `Accept-Language` um: Deutsch nach `/de`, alles andere nach `/en`
* Die Pfadnamen hinter dem Präfix sind in beiden Sprachen gleich (`/en/preise`). Übersetzte Adressen wurden bewusst nicht gebaut, weil sie Umleitungen und eine Pfadtabelle brauchen
* Texte liegen in typisierten Wörterbüchern (`web/src/i18n/de.ts`, `en.ts`) mit demselben Typ, ein fehlender Schlüssel bricht die Typprüfung. Preise und Währung bleiben in allen Sprachen gleich
* `<html lang>` je Sprache, hreflang Alternativen und kanonische Adresse je Seite, Sprachumschalter im Kopf bleibt auf der aktuellen Seite
* Roadmap bleibt nur auf Deutsch (Quelle `docs/project/ROADMAP.md`), `/en/roadmap` zeigt sie mit Hinweis ohne maschinelle Übersetzung
* Docs (MDX) gibt es je Sprache als eigene Datei unter `web/src/content/docs/`
* Rechtstexte (Impressum, Datenschutz) sind Platzhalter. Die verbindliche Fassung ist deutsch, eine englische ist eine Übersetzung und vor Veröffentlichung rechtlich zu prüfen

### Inhalte: MDX

* Docs, News und Changelog liegen als MDX Dateien im Repository und gehen durch Pull Requests wie Code
* Empfehlung: **content-collections**. Gründe: Zod Schemas für Frontmatter, typsichere Abfragen, leicht, kein Eingriff in den Next.js Build, wird gepflegt. Contentlayer gilt als verwaist und fällt aus
* Alternative: `next-mdx-remote` oder `@next/mdx`. Weniger Schema Prüfung, dafür weniger Bausteine. Reicht, wenn die Inhaltsmenge klein bleibt
* Roadmap, Entscheidungen und Status werden aus `docs` in Markdown übernommen, nicht doppelt gepflegt (siehe Repository)

### Datenbank: Drizzle oder Prisma

* Empfehlung: **Drizzle ORM** (Apache 2.0). Gründe: SQL nah und typsicher, kein Binary und keine Rust Engine, schnelle Kaltstarts, Migrationen als lesbares SQL, passt gut zu Better Auth (Adapter vorhanden)
* Prisma (Apache 2.0): ausgereiftes Werkzeug, gute Studio Oberfläche, größerer Schema Komfort. Nachteil: eigene Schema Sprache und mehr Laufzeit Gewicht. Auch gut, wenn das Team es schon kennt
* Beide gehen mit Self Hosting. Entscheidung offen, Vorschlag Drizzle

### Auth: Better Auth oder Auth.js

* Empfehlung: **Better Auth** (MIT). Bringt aus einer Hand: E-Mail und Passwort, E-Mail Bestätigung, Passwort Reset, Passkeys (WebAuthn), TOTP 2FA mit Wiederherstellungscodes, Sitzungsverwaltung (Liste, einzeln beenden), OAuth (GitHub, optional Google), Plugins für Rate Limiting und OAuth Provider. Sitzungen liegen in der eigenen Datenbank, Daten bleiben in der EU
* Auth.js (früher NextAuth, ISC bzw. MIT): weit verbreitet, aber auf OAuth und Sitzungen ausgerichtet. Passkeys sind experimentell, 2FA und Passwort Konten muss man selbst bauen. Das Projekt hängt inzwischen organisatorisch am Better Auth Team (Stand zu prüfen). Für neue Projekte nicht erste Wahl
* Eigenbau der Authentifizierung ist nicht vorgesehen. Der Sicherheitsaufwand lohnt nicht
* Verwaltete Dienste (Clerk, Auth0, Supabase Auth) nur als Notlösung: Lock in, Kosten pro aktivem Nutzer, meist US Anbieter und Drittland Übermittlung

### Shop

* Merchant of Record: Paddle oder Lemon Squeezy. Der Anbieter verkauft im eigenen Namen und führt Umsatzsteuer in der EU und weltweit ab, stellt Rechnungen aus und kann Lizenzschlüssel ausgeben. Weniger Steueraufwand für zwei Privatpersonen, dafür höhere Gebühr
* Vergleich vor der Entscheidung: Gebühren, Auszahlung, Lizenzschlüssel, Kundenportal, Zugang für Privatpersonen oder Kleingewerbe, Sitz und Datenschutz des Anbieters. Paddle ist auf Software ausgerichtet, Lemon Squeezy hat einen einfachen Einstieg und gehört inzwischen zu Stripe (Stand zu prüfen). Stripe selbst bedeutet Umsatzsteuer und Rechnungen in eigener Hand und ist nur mit eigener Buchhaltung sinnvoll
* Ablauf: Checkout liegt beim Anbieter (gehosteter Checkout oder Overlay). Die Seite zeigt Produkte und Preise, verkauft aber nicht selbst
* Webhooks des Anbieters (Zahlung, Erstattung, Abo Änderung) landen in einer Route Handler Funktion. Signatur prüfen, Nutzlast mit Zod validieren, idempotent verarbeiten, Ereignis speichern
* Daraus entsteht die Tabelle `entitlements` (Konto, Produkt, Status, Gültigkeit, Anbieter ID, optional Lizenzschlüssel). Die Seite fragt nur diese Tabelle, nie den Anbieter bei jedem Aufruf
* Kundenportal: Rechnungen, Zahlungsart und Kündigung beim Anbieter, verlinkt aus dem Account Bereich
* Download Bereich: freie Downloads bleiben öffentlich und ohne Login. Nur bezahlte Inhalte liegen hinter einer Prüfung der `entitlements` und werden über kurzlebige, signierte Links ausgeliefert
* Die DAW selbst bleibt ohne Account nutzbar. Ob und was ein Kauf freischaltet, hängt an Lizenz und Geschäftsmodell (offen)

### Sicherheit

* Better Auth übernimmt CSRF Schutz, sichere Cookies (`Secure`, `HttpOnly`, `SameSite`) und das Passwort Hashing mit scrypt (Standard) oder argon2 (konfigurierbar, Parameter nach OWASP prüfen)
* Rate Limiting für Login, Registrierung, Recovery und Webhooks. Ohne Dienst Dritter: Zähler in PostgreSQL oder Redis (selbst gehostet), die Better Auth Funktion nutzt dieselbe Datenbank
* Strenge Content Security Policy mit Nonces über die Next.js Middleware, dazu HSTS, `X-Content-Type-Options`, `Referrer-Policy`, `Permissions-Policy`
* Einmal Tokens für Mail Links, nur gehasht gespeichert, kurze Frist. Keine Auskunft, ob eine E-Mail existiert
* Prüfung gegen geleakte Passwörter (Have I Been Pwned, k Anonymität)
* Eingaben immer mit Zod prüfen, auch in Server Actions und Route Handlern. Autorisierung serverseitig bei jeder Aktion, nicht nur in der Oberfläche
* Geheimnisse nur in Umgebungsvariablen oder Secret Store, nie im Repository. Umgebungsvariablen beim Start mit Zod prüfen. Kein Geheimnis in `NEXT_PUBLIC_` Variablen
* Abhängigkeiten: Renovate oder Dependabot, `npm audit` oder `pnpm audit` in der CI, Lockfile einchecken, Pakete fest auf Versionen
* Protokolle ohne Passwörter und Tokens, kurze Aufbewahrung
* Sicherheitsreview vor dem Start von Phase 1, insbesondere für Auth Einstellungen und Webhooks

### Lizenzen

* Next.js, React, Tailwind CSS, shadcn/ui, Radix, Zod, Better Auth: MIT. Drizzle: Apache 2.0. Alles vor der Aufnahme prüfen
* Die Website wird nicht ausgeliefert, sondern betrieben. Die GPL Regel aus CLAUDE.md gilt für den DAW Code. Trotzdem nur permissive Lizenzen (MIT, Apache 2.0, BSD, ISC) wählen. Ein `license-checker` Lauf in der CI hält das fest
* Bekannte Ausnahme: `@img/sharp-libvips-*` (LGPL-3.0-or-later, dynamisch gelinkt, nur im Server-Image, Bildoptimierung von `next/image`). Begründung in `web/THIRD-PARTY.md`
* TECHSTACK.md regelt nur Rust. Der Web Stack braucht einen eigenen Abschnitt dort (oder eine eigene Datei), vorher von beiden Personen bestätigt. Bis dahin ist dieses Dokument nur ein Vorschlag

### Repository: `web/` im Monorepo

* **Entschieden (18.12.2026, Entscheidung des Nutzers): `web/` Ordner in diesem Repository.** Das Gerüst liegt in `web/`, die Web CI in `.github/workflows/web.yml`, die Rust CI ignoriert `web/**`
* Die folgende Abwägung bleibt als Hintergrund stehen.
* Alternative war ein eigenes Repository (zum Beispiel `rustdaw-web`)
* Folgen eigenes Repo: Node Toolchain, Abhängigkeits Updates und Deploy Geheimnisse bleiben vom Rust Workspace getrennt. Eigene CI und eigener Release Takt. Bei einem privaten Shop Teil lässt sich der Zugriff getrennt regeln. Nachteil: Roadmap, ADRs und Status aus `docs` müssen beim Build geholt werden (Git Submodul oder Abruf der Dateien aus dem Hauptrepository), und Änderungen über beide Repositories brauchen zwei Pull Requests
* Folgen `web/` Ordner im Monorepo: Docs und Seite liegen zusammen, ein Pull Request kann beides ändern, kein Abruf nötig. Rust CI bleibt unberührt, wenn sie nur auf Rust Pfade und die Web CI nur auf `web/**` läuft (Pfadfilter in GitHub Actions). Nachteil: Node Update Lärm im Hauptrepository, Deploy Geheimnisse und Bezahl Code im selben Repository, `cargo` und `npm` Befehle im selben Baum
* CLAUDE.md und ORCHESTRA.md (ein Branch pro Aufgabe, Pull Requests, Conventional Commits) gelten in beiden Fällen sinngemäß

## 5. Hosting und Betrieb

Kosten sind Größenordnungen aus allgemeinem Wissen und vor der Entscheidung zu prüfen.

* Empfehlung: **Selbst hosten in der EU.** Next.js mit `output: "standalone"` im Docker Container (`next start`), auf einem VPS (Hetzner oder ähnlich, Standort Deutschland), davor Caddy oder Traefik mit automatischem TLS (Let's Encrypt). Etwa 5 bis 15 Euro im Monat
* Gründe: volle Datenhoheit, AV Vertrag nur mit dem Hoster, keine Drittland Übermittlung, planbare Kosten, kein Lock in
* PostgreSQL: auf demselben VPS im Container (billig, mehr Betriebsaufwand) oder verwaltet bei einem EU Anbieter (teurer, weniger Aufwand). Anfang: selbst gehostet mit Backups. Bei Wachstum verwaltet
* Alternative: **Vercel mit EU Region.** Einfacher Einstieg, Vorschauen pro Pull Request. Nachteile: US Unternehmen, Datenübermittlung und AV Vertrag prüfen (Standardvertragsklauseln, Data Privacy Framework), Funktionen und Datenbank müssen ebenfalls in der EU liegen, Kosten steigen mit Last, Lock in bei Plattform Funktionen. Nur, wenn Zeit knapper ist als Datenschutz und Budget. Nicht empfohlen
* Domain und DNS: eigene Domain (Name offen), DNSSEC wenn der Registrar es kann
* Backups: tägliche verschlüsselte Datenbank Sicherung auf einen anderen Anbieter oder Standort in der EU (Restic, Borg, `pg_dump` oder WAL Archivierung). Wiederherstellung einmal testen, nicht nur sichern
* Monitoring: Erreichbarkeitsprüfung von außen (Uptime Kuma selbst gehostet), Logs mit kurzer Aufbewahrung, Warnung bei Zertifikatsablauf, Fehlerberichte ohne personenbezogene Daten
* E-Mail Versand: Transaktionsanbieter mit EU Rechenzentrum (zum Beispiel Brevo, Mailjet, Postmark oder ein deutscher Anbieter, Auswahl offen). SPF, DKIM und DMARC einrichten. Etwa 0 bis 20 Euro im Monat bei kleinem Volumen. Eigener Mailserver ist kein Ziel
* CI/CD mit GitHub Actions: Lint (ESLint), Typprüfung (`tsc --noEmit`), Vitest, Playwright gegen einen Testbuild, `next build`. Bei Merge auf `main` Container bauen, in eine Registry schieben und per SSH oder Watchtower ausrollen. Migrationen als eigener, kontrollierter Schritt vor dem Start
* Statische Phase 0 ist ebenfalls mit Next.js möglich (`output: "export"` oder normaler Server ohne Datenbank). Das erspart einen späteren Wechsel des Werkzeugs
* Release Dateien: GitHub Releases mit Checksummen, Website verlinkt darauf
* Gesamtschätzung: Phase 0 unter 30 Euro im Jahr bei Static Export auf Webspace oder GitHub Pages, sonst etwa 5 bis 15 Euro im Monat. Phase 1 bis 2 etwa 10 bis 40 Euro im Monat plus Domain. Zahlungsgebühren kommen dazu

Wer betreibt: ungeklärt. Ein Server bedeutet Bereitschaft für Ausfälle und Sicherheitsupdates. Eine Person muss das verantworten (siehe Offene Entscheidungen).

## 6. Datenschutz und Recht

Deutsches und EU Recht gelten (Annahme: Betreiber sitzen in Deutschland). Das ist keine Rechtsberatung, vor dem Start Impressum und Datenschutzerklärung prüfen lassen oder einen Generator mit Prüfung nutzen.

* Impressum: Pflicht für geschäftsmäßige Telemedien nach dem Digitale Dienste Gesetz (DDG, löste das TMG ab). Name, Anschrift, E-Mail, erreichbar in zwei Klicks. Private Betreiber müssen ihre Anschrift trotzdem nennen, sobald die Seite über rein Privates hinausgeht. Postfach reicht nicht
* Datenschutzerklärung: DSGVO Art. 13. Welche Daten, Zweck, Rechtsgrundlage, Empfänger, Speicherdauer, Rechte der Betroffenen, Hosting, Mail Anbieter
* Cookie Banner vermeiden: keine Tracker, keine Einbettungen von Drittanbietern (kein Google Fonts, keine YouTube Einbettung, keine CDN Schriften). Nur technisch notwendige Cookies (Sitzung), dafür ist nach TDDDG keine Einwilligung nötig. Schrift Inter lokal ausliefern, wie in TECHSTACK.md schon vorgesehen
* Statistik: bevorzugt keine. Falls nötig, Plausible oder selbst gehostetes Umami, ohne Cookies und ohne personenbezogene Daten. Vor der Wahl die Rechtslage prüfen
* Auftragsverarbeitung (AV Vertrag, Art. 28) mit Hoster, Mail Anbieter, Backup Anbieter und ggf. Zahlungsanbieter. Drittland Übermittlungen vermeiden
* Verzeichnis von Verarbeitungstätigkeiten, klein aber vorhanden, sobald Accounts existieren
* Löschfristen (Vorschlag, mit Recht prüfen): nicht bestätigte Registrierungen nach 7 Tagen, Server Logs nach 7 bis 14 Tagen, Sitzungen nach Ablauf, Account nach Löschwunsch binnen 30 Tagen, Backups rollierend nach spätestens 30 bis 90 Tagen, Rechnungsdaten nach gesetzlicher Frist (steuerrechtlich, Dauer prüfen)
* Datenminimierung: für den Account nur E-Mail und Anzeigename. Keine Klarnamen erzwingen
* Newsletter nur mit getrennter, protokollierter Einwilligung
* Drittlizenzen: Seite mit den Lizenzen der DAW Abhängigkeiten, Quelle ist `cargo deny` bzw. die Lizenzprüfung aus TECHSTACK.md
* Bei Verkauf an Verbraucher zusätzlich: Widerrufsbelehrung, AGB, Preisangaben, Button Lösung. Erst relevant mit Geschäftsmodell

## 7. Phasenplan

### Phase 0, jetzt: öffentliche Seiten ohne Login
Ziel: Auffindbar sein, Stand zeigen, nichts verwalten.
* Next.js Projekt mit TypeScript, Tailwind, shadcn/ui und MDX (`web/` im Monorepo, entschieden). Gerüst für CI, Lint, Typprüfung, Tests
* Theme im Stil der DAW (Inter lokal, Lucide, dunkel und hell)
* Seiten: Start, Features, Roadmap, News, Entwickler, Download Hinweis ("noch nicht verfügbar"), Impressum, Datenschutz
* Roadmap Seite aus `docs/project/ROADMAP.md` erzeugen
* Hosting: erst statisch oder kleiner Container, Domain, TLS
* CI Build und Deploy
* Ohne Cookies, ohne Tracker
* Braucht: Domain, Impressumsdaten, Entscheidung zu Name und Lizenz mindestens als Platzhalter, Zustimmung zum Web Stack
* Aufwand: M

### Phase 1: Beta Seite und minimale Accounts
Ziel: Download und Doku sauber, Accounts nur wenn ein Grund da ist.
* Download Seite mit AUR Anleitung, Releases, Checksummen und Signatur (hängt an M7)
* Changelog aus Releases erzeugen, Handbuch Gerüst und Erste Schritte (hängt an M7 Doku)
* VPS, PostgreSQL, Drizzle Migrationen, Mail Anbieter
* Better Auth: Registrierung, E-Mail Bestätigung, Login, Passwort zurücksetzen, Profil, E-Mail ändern, Sitzungen, Löschen, Export
* Rate Limiting, CSP, Backups, Monitoring, Playwright Tests für die Konto Abläufe
* Datenschutzerklärung erweitern, AV Verträge, Verzeichnis der Verarbeitungen
* Aufwand: L (Seite M, Accounts L), Sicherheitsreview vorher einplanen
* Nur starten, wenn es einen echten Zweck gibt (Beta Zugang, Forum, Newsletter). Sonst Phase 1 auf Download und Doku beschränken

### Phase 2: Shop, App Login und Inhalte
Ziel: Verkauf, falls gewünscht, und optionale Anbindung der DAW.
* Passkeys, TOTP 2FA, OAuth (GitHub), Geräteverwaltung
* Shop: Merchant of Record anbinden, Produkte und Preise, Webhooks, Tabelle `entitlements`, Kundenportal, Lizenzschlüssel, geschützter Download Bereich. Nur falls das Geschäftsmodell es verlangt. Aufwand: L
* Rechtstexte für den Verkauf: AGB, Widerruf, Preisangaben
* OAuth Server Seite für die App: PKCE Loopback und Device Flow gegen das Next.js Backend
* In der App: Anmelden, Abmelden, Token im Secret Service, Statusanzeige im Einstellungsfenster
* Inhalte (Presets, Sounds) oder Cloud Sicherung nur nach eigener Entscheidung und eigenem Entwurf
* Aufwand: L für Web, App Teil zusätzlich M in Spur B (`app`, Einstellungen). Berührt weder `engine` noch `dsp`
* Braucht: Geschäftsmodell, Lizenz, Zustimmung beider zum Offline Grundsatz

## 8. Offene Entscheidungen für beide Personen

1. **Account Pflicht**: nein (Vorschlag, passt zu ROADMAP und BESTOF.md) oder ja für bestimmte Zusätze. Gilt als Grundsatz, wenn beide zustimmen
2. **Lizenz und Geschäftsmodell**: offen, frei, kommerziell oder gemischt. Bestimmt, ob Shop, Lizenzschlüssel und Aktivierungen überhaupt nötig sind
3. **Name und Domain**: Domain registrieren, Projektname final?
4. **Hosting Budget**: Rahmen pro Monat, EU Anbieter, Selbst Hosting auf VPS (Vorschlag) oder Vercel EU
5. **Wer betreibt**: wer trägt Server, Updates, Backups und Datenschutzanfragen, wer ist im Impressum
6. **Paddle oder Lemon Squeezy**: Gebühren, Lizenzschlüssel, Zugang für Privatpersonen, Lage vor der Wahl prüfen
7. **Drizzle oder Prisma**: Vorschlag Drizzle
8. **Eigenes Repo oder `web/` Ordner**: entschieden, `web/` im Monorepo (18.12.2026). Offen bleibt noch der Web Abschnitt in TECHSTACK.md, von beiden bestätigt
9. **Download Wege**: nur AUR oder auch AppImage und Flatpak
10. **Community Kanal**: GitHub Discussions, Forum oder Chat
11. **Statistik**: keine oder Plausible oder Umami
12. **Zeitpunkt für Phase 1**: erst nach M7, oder Doku und Download früher

Entschieden (Dezember 2026): Website Technik ist Next.js, TypeScript, Tailwind und React.

Entscheidungen mit Gewicht werden danach als ADR unter `docs/decisions` festgehalten.
