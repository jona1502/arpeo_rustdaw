# Website und Accounts

Analyse und Plan für die Website von rustdaw. Stand Dezember 2026. Das ist ein Vorschlag, keine Entscheidung. Offene Punkte stehen am Ende und brauchen die Zustimmung beider Personen.

Aufwand wird wie in der [ROADMAP.md](ROADMAP.md) in S, M und L angegeben. S ist ein Abend bis ein Wochenende, M ist ein bis zwei Wochen, L ist mehrere Wochen.

Hinweis zu Zahlen: Versionen, Preise und Lizenzen der genannten Werkzeuge stammen aus allgemeinem Wissen und wurden nicht geprüft. Vor jeder Entscheidung muss man sie aktuell nachsehen. Annahmen sind als Annahme markiert.

## Ausgangslage

* rustdaw ist eine DAW für Linux (Arch, CachyOS), in Rust, gebaut von zwei Personen. Stand: Pre Alpha, M1 bis M7 laufen noch
* Lizenz von rustdaw ist offen. Keine GPL Abhängigkeiten, solange das so bleibt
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
* Account Bereich (2): Login, Registrierung, Profil, Downloads, Geräte, Daten, Löschen

## 3. Accounts

### Wofür man einen Account bräuchte
Nur Zusätze, nie Pflicht (Annahmen, je nach Geschäftsmodell):

* Lizenz und Kauf, falls rustdaw oder Teile kommerziell werden. Hängt an der offenen Lizenzfrage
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
* Ablauf: OAuth 2.0 Device Authorization Grant (RFC 8628) oder Authorization Code mit PKCE (RFC 7636) über einen Loopback Redirect auf `127.0.0.1`. Die App öffnet den Browser, Passwort und Passkey bleiben im Browser, die App sieht sie nie
* Device Flow ist robuster ohne Browser auf demselben Rechner, PKCE Loopback ist bequemer. Empfehlung: PKCE Loopback zuerst, Device Flow als Rückfall
* Token Speicher: Secret Service (libsecret, GNOME Keyring oder KWallet) über eine Rust Crate wie `keyring`. Lizenz und Pflege vor Aufnahme nach TECHSTACK.md prüfen. Kein Klartext in Konfig Dateien
* Kurzlebige Access Tokens, Refresh Token widerrufbar im Account Bereich
* Netzwerk nie im Audio Thread, nie im UI Thread blockierend. Anmeldung und Abgleich laufen in einem eigenen Thread, Ergebnis kommt als Ereignis
* Ist der Server nicht erreichbar, läuft die DAW ohne Meldungsflut weiter. Lizenzprüfung, falls es sie gibt, hat eine großzügige Offline Frist
* Berührt `protocol` und `model` nur, wenn Account Zustand ins Projekt soll. Das vermeiden. Account Zustand gehört in `app`, nicht in das Projekt. Falls doch nötig: Zustimmung beider

## 4. Technikoptionen

### Öffentliche Seiten

Empfehlung: statischer Generator **Zola** (Rust, MIT). Gründe:
* Passt zur Sprache des Projekts, ein Binary, schnell, kein Node
* Statische Dateien sind billig, sicher und überall hostbar
* Markdown Inhalt, Handbuch und Changelog liegen im Repository und gehen durch Pull Requests wie Code
* Roadmap, Entscheidungen und Status lassen sich aus `docs` übernehmen

Alternativen: mdBook (MIT oder Apache 2.0) nur für das Handbuch, gut als Teil der Zola Seite verlinkt. Astro oder Hugo sind möglich, bringen aber Node oder eine zweite Toolchain.

### Accounts

| Option | Aufwand Betrieb | Kosten | Datenschutz, EU | Lock in | Lizenz (zu prüfen) |
| --- | --- | --- | --- | --- | --- |
| A Eigenes Backend in Rust (Axum, SQLx, PostgreSQL) | hoch beim Bauen und Pflegen, volle Kontrolle | nur Server | voll in EU, eigene Daten | keins | Crates meist MIT oder Apache 2.0 |
| B Ory Kratos selbst gehostet | mittel, Go Dienst plus PostgreSQL, eigene Oberfläche nötig | nur Server | voll in EU | gering | Apache 2.0 |
| C Keycloak selbst gehostet | mittel bis hoch, Java, schwergewichtig | nur Server | voll in EU | gering | Apache 2.0 |
| D Zitadel oder Authentik selbst gehostet | mittel, fertige Oberfläche und OIDC | nur Server | voll in EU | gering | Zitadel AGPL 3.0 in neueren Versionen, Authentik MIT mit Enterprise Teilen (prüfen) |
| E Verwaltet (Supabase, Clerk, Auth0) | niedrig | pro aktivem Nutzer, steigt mit Erfolg | meist US Anbieter, AV Vertrag und Drittland Übermittlung prüfen, EU Regionen teils möglich | hoch bei Nutzerdaten und Passwort Hashes | proprietär oder Dienst |

Zur GPL Familie (AGPL, GPL): Die Lizenz greift bei Weitergabe oder, bei der AGPL, bei Bereitstellung eines **geänderten** Dienstes über das Netz. Wer einen unveränderten Dienst wie Zitadel nur betreibt und nicht ändert, muss nichts offenlegen. Die Regel "keine GPL Abhängigkeit" aus CLAUDE.md gilt für den Code der DAW, der ausgeliefert wird. Für einen getrennt laufenden Dienst ist sie nicht automatisch betroffen, sollte aber trotzdem bewusst entschieden werden. Im Zweifel Ory Kratos (Apache 2.0) vorziehen.

### Empfehlung

* Phase 0: Zola, kein Backend, kein Login
* Phase 1 und 2: **Option A, kleines Rust Backend** (Axum, SQLx, PostgreSQL), solange der Umfang klein bleibt (Registrierung, Login, Passkeys, Sitzungen, Löschen, Export). Gründe: ein Sprachstack, volle Datenhoheit in der EU, keine laufenden Kosten pro Nutzer, kein Lock in, wenige Abhängigkeiten
* Gegenvorschlag, falls niemand Sicherheitsaufwand tragen will: **Option B, Ory Kratos selbst gehostet**. Bringt Registrierung, Recovery, Passkeys, 2FA und Sitzungen fertig mit, Apache 2.0, EU Hosting. Eigene Oberfläche bleibt nötig
* Eigene Authentifizierung ist der riskanteste Teil. Wenn Option A, dann nur mit gut geprüften Bausteinen und einem Sicherheitsreview vor dem Start. Entscheidung offen
* Verwaltete Dienste (E) nur, wenn Zeit knapper ist als Datenschutz und Budget. Nicht empfohlen wegen Lock in und Drittland Übermittlung

### Sicherheit (gilt für jede Option)
* Passwörter mit argon2id, mit Parametern nach aktueller OWASP Empfehlung
* Rate Limiting und Sperre pro Konto und pro IP bei Login, Recovery und Registrierung
* CSRF Schutz für alle zustandsändernden Formulare
* Cookies: `Secure`, `HttpOnly`, `SameSite=Lax` oder `Strict`, kurze Lebensdauer, serverseitige Sitzungen
* Einmal Tokens für Mail Links, nur als Hash gespeichert, kurze Frist
* Keine Auskunft, ob eine E-Mail existiert (gleiche Antwort bei Recovery)
* Prüfung gegen bekannte geleakte Passwörter, zum Beispiel Have I Been Pwned mit k Anonymität
* TLS überall, HSTS, strenge Content Security Policy
* Protokollierung ohne Passwörter und Tokens, kurze Aufbewahrung
* Geheimnisse nie im Repository
* Abhängigkeiten in der CI prüfen (`cargo deny`, `cargo audit`), wie es TECHSTACK.md schon für die DAW vorsieht

### Bezahlung (Ausblick)
Nur relevant, wenn rustdaw kommerziell wird. Hängt vollständig an der Lizenz und am Geschäftsmodell.
* Merchant of Record (Paddle, Lemon Squeezy): der Anbieter verkauft im eigenen Namen und führt Umsatzsteuer in der EU und weltweit ab. Weniger Steueraufwand für zwei Privatpersonen, höhere Gebühr
* Stripe: günstiger je Zahlung, aber Umsatzsteuer, Rechnungen und Meldepflichten (OSS) liegen bei uns
* Empfehlung für den Ausblick: Merchant of Record, solange keine eigene Buchhaltung besteht. Anbieter, Gebühren und Lage vorher prüfen
* Gewerbe, Steuer und Kleinunternehmerregel sind eine Frage für Steuerberatung, nicht für dieses Dokument

## 5. Hosting und Betrieb

Kosten sind Größenordnungen aus allgemeinem Wissen und vor der Entscheidung zu prüfen.

* Statische Seite (Phase 0): GitHub Pages oder ein kleiner EU Webspace. Kosten fast null, Domain etwa 10 bis 20 Euro im Jahr. Bei GitHub Pages sieht GitHub IP Adressen der Besucher, das kommt in die Datenschutzerklärung
* Ab Phase 1: ein VPS in der EU (Hetzner oder ähnlich, Standort Deutschland), etwa 5 bis 15 Euro im Monat. Docker Compose oder Systemd, PostgreSQL auf demselben Server oder verwaltet
* Domain und DNS: eigene Domain (Name offen), DNSSEC wenn der Registrar es kann
* TLS: Let's Encrypt über Caddy oder Traefik, automatische Erneuerung
* Backups: tägliche verschlüsselte Datenbank Sicherung auf einen anderen Anbieter oder Standort in der EU (Restic, Borg). Wiederherstellung einmal testen, nicht nur sichern
* Monitoring: Erreichbarkeitsprüfung von außen (Uptime Kuma selbst gehostet), Logs mit kurzer Aufbewahrung, Warnung bei Zertifikatsablauf
* E-Mail Versand: Transaktionsanbieter mit EU Rechenzentrum (zum Beispiel Brevo, Mailjet, Postmark oder ein deutscher Anbieter, Auswahl offen). SPF, DKIM und DMARC einrichten. Etwa 0 bis 20 Euro im Monat bei kleinem Volumen. Eigener Mailserver ist kein Ziel
* CI/CD: GitHub Actions. Zola Build bei jedem Pull Request als Prüfung, Deploy bei Merge auf `main`. Backend: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `cargo deny`, danach Container bauen und per SSH oder Registry ausrollen. Gleiche Qualitätstore wie in CLAUDE.md
* Release Dateien: GitHub Releases mit Checksummen, Website verlinkt darauf
* Gesamtschätzung: Phase 0 unter 30 Euro im Jahr, Phase 1 bis 2 etwa 10 bis 40 Euro im Monat plus Domain. Zahlungsgebühren kommen dazu, falls es Verkauf gibt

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

### Phase 0, jetzt: statische Seite ohne Login
Ziel: Auffindbar sein, Stand zeigen, nichts verwalten.
* Zola Projekt im Repository (eigener Ordner oder eigenes Repo, offen), Theme minimal und im Stil der DAW (Inter, Lucide, dunkel und hell)
* Seiten: Start, Features, Roadmap, News, Entwickler, Download Hinweis ("noch nicht verfügbar"), Impressum, Datenschutz
* Roadmap Seite aus `docs/project/ROADMAP.md` erzeugen
* Hosting: GitHub Pages oder Webspace, Domain, TLS
* CI Build und Deploy
* Ohne Cookies, ohne Tracker
* Braucht: Domain, Impressumsdaten, Entscheidung zu Name und Lizenz mindestens als Platzhalter
* Aufwand: M

### Phase 1: Beta Seite und minimale Accounts
Ziel: Download und Doku sauber, Accounts nur wenn ein Grund da ist.
* Download Seite mit AUR Anleitung, Releases, Checksummen und Signatur (hängt an M7)
* Changelog aus Releases erzeugen
* Handbuch Gerüst und Erste Schritte (hängt an M7 Doku)
* Entscheidung zu Auth Option (A oder B), VPS, Mail Anbieter
* Accounts minimal: Registrierung, E-Mail Bestätigung, Login, Passwort zurücksetzen, Profil, E-Mail ändern, Löschen, Export
* Rate Limiting, CSRF, argon2id, Backups, Monitoring
* Datenschutzerklärung erweitern, AV Verträge, Verzeichnis der Verarbeitungen
* Aufwand: L (Seite M, Accounts L), Sicherheitsreview vorher einplanen
* Nur starten, wenn es einen echten Zweck gibt (Beta Zugang, Forum, Newsletter). Sonst Phase 1 auf Download und Doku beschränken

### Phase 2: App Login, Lizenz und Inhalte
Ziel: Optionale Anbindung der DAW.
* Passkeys, 2FA, OAuth (GitHub), Sitzungen und Geräteverwaltung
* OAuth Server Seite für die App: PKCE Loopback und Device Flow
* In der App: Anmelden, Abmelden, Token im Secret Service, Statusanzeige im Einstellungsfenster
* Lizenz und Aktivierungen und Bezahlung nur falls Geschäftsmodell es verlangt (Merchant of Record)
* Inhalte (Presets, Sounds) oder Cloud Sicherung nur nach eigener Entscheidung und eigenem Entwurf
* Aufwand: L, App Teil zusätzlich M in Spur B (`app`, Einstellungen). Berührt weder `engine` noch `dsp`
* Braucht: Geschäftsmodell, Lizenz, Zustimmung beider zum Offline Grundsatz

## 8. Offene Entscheidungen für beide Personen

1. **Account Pflicht**: nein (Vorschlag, passt zu ROADMAP und BESTOF.md) oder ja für bestimmte Zusätze. Gilt als Grundsatz, wenn beide zustimmen
2. **Lizenz und Geschäftsmodell**: offen, frei, kommerziell oder gemischt. Bestimmt, ob Bezahlung, Lizenzschlüssel und Aktivierungen überhaupt nötig sind
3. **Name und Domain**: Domain registrieren, Projektname final?
4. **Hosting Budget**: Rahmen pro Monat, EU Anbieter, GitHub Pages für Phase 0 ok?
5. **Auth Selbstbetrieb oder verwaltet**: Vorschlag Rust Backend oder Ory Kratos selbst gehostet, nicht verwaltet
6. **Wer betreibt**: wer trägt Server, Updates, Backups und Datenschutzanfragen, wer ist im Impressum
7. **Repository**: Website im Hauptrepository oder in einem eigenen
8. **Download Wege**: nur AUR oder auch AppImage und Flatpak
9. **Community Kanal**: GitHub Discussions, Forum oder Chat
10. **Statistik**: keine oder Plausible oder Umami
11. **Zeitpunkt für Phase 1**: erst nach M7, oder Doku und Download früher

Entscheidungen mit Gewicht werden danach als ADR unter `docs/decisions` festgehalten.
