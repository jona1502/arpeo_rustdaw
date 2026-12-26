//! Ordner und Reihenfolge der Effekte und Plugins in jeder Auswahl (ADR 0066), ohne gpui.
//!
//! Menüs, Mixer und Browser zeigen dieselben Zeilen aus [`Folders::rows`]. Der Index in
//! [`crate::song::plugin_choice`] bleibt, wie er ist, hier entsteht nur die Anzeige. Ordner und
//! Inhalt stehen nach dem gezeigten Namen, ohne Groß und Klein, Umlaute wie ihr Grundbuchstabe.

use std::cmp::Ordering;

use crate::song::plugin_choice::{Choice, choice, choices};

/// Ordner eines eingebauten Effekts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    /// Klangregler.
    Eq,
    /// Kompressoren, Gates und was sonst den Pegel führt.
    Dynamics,
    /// Lautheit und Spitzen am Ende der Kette.
    Master,
    /// Sättigung, Obertöne und Geräteklang.
    Distortion,
    /// Hall und Echo.
    Space,
    /// Bewegung durch LFO und verstimmte Kopien.
    Modulation,
    /// Tonhöhe und Stimmeffekte.
    Pitch,
    /// Störgeräusche entfernen.
    Repair,
    /// Breite des Stereobilds.
    Stereo,
    /// Nur anzeigen, nichts verändern.
    Metering,
}

impl Folder {
    /// Alle Ordner, die Anzeige sortiert sie nach Namen und lässt leere weg.
    pub const ALL: [Self; 10] = [
        Self::Eq,
        Self::Dynamics,
        Self::Master,
        Self::Distortion,
        Self::Space,
        Self::Modulation,
        Self::Pitch,
        Self::Repair,
        Self::Stereo,
        Self::Metering,
    ];

    /// Name in der Auswahl.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Eq => "EQ",
            Self::Dynamics => "Dynamik",
            Self::Master => "Master",
            Self::Distortion => "Verzerrung",
            Self::Space => "Hall und Echo",
            Self::Modulation => "Modulation",
            Self::Pitch => "Tonhöhe",
            Self::Repair => "Reparatur",
            Self::Stereo => "Stereo",
            Self::Metering => "Messen",
        }
    }
}

/// Ordner der gefundenen CLAP, LV2 und VST3 Plugins.
pub const OWN_PLUGINS: &str = "Eigene Plugins";
/// Unterordner für Plugins, die keinen Hersteller nennen.
const NO_VENDOR: &str = "Ohne Hersteller";
/// Ab so vielen Plugins bekommt jeder Hersteller einen Unterordner.
const VENDORS_FROM: usize = 13;

/// Ein Ordner, bei Plugins mit dem Hersteller als Unterordner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderKey {
    /// Name des Ordners.
    pub name: &'static str,
    /// Name des Unterordners.
    pub vendor: Option<String>,
}

impl FolderKey {
    /// Ein Ordner der obersten Ebene.
    pub fn top(name: &'static str) -> Self {
        Self { name, vendor: None }
    }
}

/// Was eine Zeile zeigt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Ein Ordner mit der Zahl seiner Einträge.
    Folder {
        /// Wie viele Effekte darin liegen.
        count: usize,
        /// Ob er aufgeklappt ist.
        open: bool,
    },
    /// Ein Effekt oder Plugin.
    Effect(Choice),
}

/// Woran man eine Zeile wiedererkennt, wenn sich die Liste ändert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    /// Ein Ordner.
    Folder(FolderKey),
    /// Ein Eintrag, Index in [`crate::song::plugin_choice`].
    Effect(usize),
}

/// Eine sichtbare Zeile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Was die Zeile ist.
    pub id: RowId,
    /// Gezeigter Name.
    pub label: String,
    /// Einrückung, 0 bei einem Ordner und bei Treffern der Suche.
    pub depth: usize,
    /// Der Rest der Anzeige.
    pub kind: RowKind,
}

/// Der Text zum Sortieren und Suchen: klein, Umlaute und Akzente als Grundbuchstabe.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ù' | 'ú' | 'û' => out.push('u'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            // Ein zerlegter Umlaut: der Akzent fällt weg.
            '\u{0300}'..='\u{036f}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Reihenfolge zweier Namen, bei gleichem Grundtext nach dem genauen.
fn by_name(a: &str, b: &str) -> Ordering {
    fold(a).cmp(&fold(b)).then_with(|| a.cmp(b))
}

/// Ein Eintrag der Auswahl mit seinem Ordner.
struct Entry {
    index: usize,
    choice: Choice,
    label: String,
    folder: &'static str,
}

/// Alle Einträge nach Namen.
fn entries(instruments: bool) -> Vec<Entry> {
    let mut all: Vec<Entry> = choices(instruments)
        .into_iter()
        .filter_map(|index| {
            let choice = choice(index)?;
            Some(Entry {
                index,
                label: choice.short(),
                folder: choice.folder().map_or(OWN_PLUGINS, Folder::label),
                choice,
            })
        })
        .collect();
    all.sort_by(|a, b| by_name(&a.label, &b.label).then(a.index.cmp(&b.index)));
    all
}

/// Wie gut der Eintrag zu den gesuchten Worten passt, kleiner ist besser, `None` gar nicht: der
/// genaue Name, sein Anfang, der Anfang von Worten in Name oder Beschreibung, irgendwo darin, nur
/// mit dem Ordner.
fn rank(entry: &Entry, words: &[&str]) -> Option<u8> {
    let name = fold(&entry.label);
    let query = words.join(" ");
    if name == query {
        return Some(0);
    }
    if name.starts_with(&query) {
        return Some(1);
    }
    let text = format!("{name} {}", fold(&entry.choice.detail()));
    let parts = || text.split(|c: char| !c.is_alphanumeric());
    if words.iter().all(|word| parts().any(|part| part == *word)) {
        return Some(2);
    }
    let starts = |word: &str| parts().any(|part| part.starts_with(word));
    if words.iter().all(|word| starts(word)) {
        return Some(3);
    }
    if words.iter().all(|word| text.contains(word)) {
        return Some(4);
    }
    let text = format!("{text} {}", fold(entry.folder));
    words.iter().all(|word| text.contains(word)).then_some(5)
}

/// Unterordner eines Eintrags.
fn vendor(choice: &Choice) -> &str {
    match choice.vendor().map(str::trim) {
        None | Some("") => NO_VENDOR,
        Some(vendor) => vendor,
    }
}

fn effect_row(entry: &Entry, depth: usize) -> Row {
    Row {
        id: RowId::Effect(entry.index),
        label: entry.label.clone(),
        depth,
        kind: RowKind::Effect(entry.choice.clone()),
    }
}

/// Welcher Ordner offen und welche Zeile markiert ist. Jede Auswahl hat ihren eigenen Stand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    open: Option<FolderKey>,
    /// Die markierte Zeile.
    pub selected: Option<RowId>,
}

impl Folders {
    /// Die sichtbaren Zeilen: ohne `query` die Ordner mit dem Inhalt des offenen, mit `query` alle
    /// Treffer ohne Ordner, die besten zuerst. `instruments` nimmt Plugins dazu, die Noten brauchen.
    pub fn rows(&self, instruments: bool, query: &str) -> Vec<Row> {
        let all = entries(instruments);
        let query = fold(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        if !words.is_empty() {
            let mut hits: Vec<(u8, &Entry)> = all
                .iter()
                .filter_map(|e| Some((rank(e, &words)?, e)))
                .collect();
            // Stabil, in jeder Gruppe bleibt es bei der Reihenfolge der Namen.
            hits.sort_by_key(|(rank, _)| *rank);
            return hits.into_iter().map(|(_, e)| effect_row(e, 0)).collect();
        }
        let mut names: Vec<&'static str> = Folder::ALL.map(Folder::label).to_vec();
        names.push(OWN_PLUGINS);
        names.sort_by(|a, b| by_name(a, b));
        let mut rows = Vec::new();
        for name in names {
            let inside: Vec<&Entry> = all.iter().filter(|e| e.folder == name).collect();
            if inside.is_empty() {
                continue;
            }
            let open = self.open.as_ref().is_some_and(|o| o.name == name);
            rows.push(folder_row(FolderKey::top(name), inside.len(), open));
            if open {
                self.push_inside(name, &inside, &mut rows);
            }
        }
        rows
    }

    /// Der Inhalt des offenen Ordners, bei vielen Plugins nach Hersteller.
    fn push_inside(&self, name: &'static str, inside: &[&Entry], rows: &mut Vec<Row>) {
        // Dieselbe Firma schreibt sich nicht in jedem Plugin gleich groß.
        let same = |a: &str, b: &str| fold(a) == fold(b);
        let mut vendors: Vec<&str> = Vec::new();
        for entry in inside {
            let v = vendor(&entry.choice);
            if !vendors.iter().any(|o| same(o, v)) {
                vendors.push(v);
            }
        }
        if name != OWN_PLUGINS || inside.len() < VENDORS_FROM || vendors.len() < 2 {
            rows.extend(inside.iter().map(|e| effect_row(e, 1)));
            return;
        }
        vendors.sort_by(|a, b| {
            let last = |v: &str| v == NO_VENDOR;
            last(a).cmp(&last(b)).then_with(|| by_name(a, b))
        });
        for v in vendors {
            let key = FolderKey {
                name,
                vendor: Some(v.to_owned()),
            };
            let open = self.open.as_ref() == Some(&key);
            let of_vendor = || inside.iter().filter(|e| same(vendor(&e.choice), v));
            rows.push(folder_row(key, of_vendor().count(), open));
            if open {
                rows.extend(of_vendor().map(|e| effect_row(e, 2)));
            }
        }
    }

    /// Klappt den Ordner auf oder zu. Auf einer Ebene ist höchstens einer offen.
    pub fn toggle(&mut self, key: &FolderKey) {
        let same = self.open.as_ref().is_some_and(|open| match key.vendor {
            Some(_) => open == key,
            None => open.name == key.name,
        });
        self.open = match (same, &key.vendor) {
            (false, _) => Some(key.clone()),
            // Der Unterordner geht zu, seine Geschwister bleiben sichtbar.
            (true, Some(_)) => Some(FolderKey::top(key.name)),
            (true, None) => None,
        };
        self.selected = Some(RowId::Folder(key.clone()));
    }

    /// Stelle der Markierung in `rows`.
    pub fn position(&self, rows: &[Row]) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        rows.iter().position(|row| row.id == *selected)
    }

    /// Bewegt die Markierung um eine Zeile, ohne Umlauf. `false` am Rand der Liste.
    pub fn step(&mut self, rows: &[Row], down: bool) -> bool {
        let next = match (self.position(rows), down) {
            (None, true) => Some(0),
            (None, false) => rows.len().checked_sub(1),
            (Some(at), true) => Some(at + 1),
            (Some(at), false) => at.checked_sub(1),
        };
        let Some(row) = next.and_then(|at| rows.get(at)) else {
            return false;
        };
        self.selected = Some(row.id.clone());
        true
    }

    /// Pfeil rechts: klappt den markierten Ordner auf, in einem offenen geht es zum ersten Eintrag.
    pub fn enter_folder(&mut self, rows: &[Row]) {
        match self.position(rows).map(|at| &rows[at]) {
            Some(Row {
                id: RowId::Folder(key),
                kind: RowKind::Folder { open: false, .. },
                ..
            }) => self.toggle(key),
            Some(Row {
                kind: RowKind::Folder { .. },
                ..
            }) => {
                self.step(rows, true);
            }
            _ => {}
        }
    }

    /// Pfeil links: klappt den offenen Ordner zu, von einem Eintrag geht es zu seinem Ordner.
    pub fn leave_folder(&mut self, rows: &[Row]) {
        let Some(at) = self.position(rows) else {
            return;
        };
        let row = &rows[at];
        if let (RowId::Folder(key), RowKind::Folder { open: true, .. }) = (&row.id, &row.kind) {
            self.toggle(key);
        } else if let Some(parent) = rows[..at].iter().rev().find(|r| r.depth < row.depth) {
            self.selected = Some(parent.id.clone());
        }
    }

    /// Eingabe auf der markierten Zeile: ein Ordner klappt um, ein Eintrag ist gewählt.
    pub fn activate(&mut self, rows: &[Row]) -> Option<usize> {
        match self.position(rows).map(|at| rows[at].id.clone())? {
            RowId::Folder(key) => {
                self.toggle(&key);
                None
            }
            RowId::Effect(index) => Some(index),
        }
    }
}

fn folder_row(key: FolderKey, count: usize, open: bool) -> Row {
    Row {
        label: key.vendor.clone().unwrap_or_else(|| key.name.to_owned()),
        depth: usize::from(key.vendor.is_some()),
        id: RowId::Folder(key),
        kind: RowKind::Folder { count, open },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_settings::{EntryKind, PluginEntry};
    use crate::song::inserts::EFFECTS;
    use crate::song::plugin_choice::{set_plugins, tests::entry};

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.label.as_str()).collect()
    }

    fn opened(name: &'static str) -> Folders {
        let mut folders = Folders::default();
        folders.toggle(&FolderKey::top(name));
        folders
    }

    fn by(vendor: &str, name: &str) -> PluginEntry {
        PluginEntry {
            vendor: vendor.to_owned(),
            ..entry(name, EntryKind::AudioEffect)
        }
    }

    /// Zwölf Plugins von "Zeta" und je eins von "alpha" und ohne Hersteller.
    fn many() -> Vec<PluginEntry> {
        let mut all: Vec<_> = (0..12).map(|i| by("Zeta", &format!("Z{i:02}"))).collect();
        all.extend([
            by("", "Namenlos"),
            by("alpha", "Gerät"),
            by("Alpha", "aber"),
        ]);
        all
    }

    #[test]
    fn closed_folders_are_sorted_and_empty_ones_missing() {
        let want = [
            "Dynamik",
            "EQ",
            "Hall und Echo",
            "Master",
            "Messen",
            "Modulation",
            "Reparatur",
            "Stereo",
            "Tonhöhe",
            "Verzerrung",
        ];
        assert_eq!(labels(&Folders::default().rows(true, "")), want);
        set_plugins(&[entry("Fremd", EntryKind::AudioEffect)]);
        let rows = Folders::default().rows(true, "");
        assert_eq!(labels(&rows)[1..3], [OWN_PLUGINS, "EQ"]);
    }

    #[test]
    fn every_effect_is_in_exactly_one_folder() {
        let mut seen = vec![0; EFFECTS.len()];
        for folder in Folder::ALL {
            let rows = opened(folder.label()).rows(true, "");
            let inside: Vec<_> = rows.iter().filter(|r| r.depth == 1).collect();
            let names: Vec<&str> = inside.iter().map(|r| r.label.as_str()).collect();
            assert!(names.is_sorted_by(|a, b| fold(a) <= fold(b)), "{names:?}");
            for row in &inside {
                let RowId::Effect(i) = row.id else {
                    panic!("{row:?}")
                };
                seen[i] += 1;
            }
            let count = rows.iter().find_map(|r| match r.kind {
                RowKind::Folder { count, open: true } => Some(count),
                _ => None,
            });
            // Ein leerer Ordner steht gar nicht da.
            assert_eq!(count.unwrap_or(0), inside.len());
            assert_ne!(count, Some(0));
        }
        assert!(seen.iter().all(|n| *n == 1), "{seen:?}");
    }

    #[test]
    fn well_known_effects_are_where_one_looks_for_them() {
        for (short, folder) in [
            ("EQ", "EQ"),
            ("Comp", "Dynamik"),
            ("Reverb", "Hall und Echo"),
            ("Tune", "Tonhöhe"),
            ("Soft Clip", "Master"),
            ("Atem", "Reparatur"),
        ] {
            let effect = EFFECTS.iter().find(|e| e.short == short).unwrap();
            assert_eq!(effect.folder.label(), folder, "{short}");
        }
    }

    #[test]
    fn names_sort_without_case_and_with_umlauts_as_their_letter() {
        let mut names = [
            "Zug", "über", "Öl", "Uhr", "ofen", "Ähre", "apfel", "Straße", "Strasse",
        ];
        names.sort_by(|a, b| by_name(a, b));
        let want = [
            "Ähre", "apfel", "ofen", "Öl", "Strasse", "Straße", "über", "Uhr", "Zug",
        ];
        assert_eq!(names, want);
        assert_eq!(fold("O\u{308}l"), "ol");
    }

    #[test]
    fn only_one_folder_is_open_and_a_second_click_closes_it() {
        let mut folders = opened("EQ");
        let names = [
            "Dynamik",
            "EQ",
            "Dyn EQ",
            "EQ",
            "Lin EQ",
            "P1 EQ",
            "Hall und Echo",
        ];
        assert_eq!(labels(&folders.rows(true, ""))[..7], names);
        folders.toggle(&FolderKey::top("Master"));
        let rows = folders.rows(true, "");
        assert_eq!(rows.iter().filter(|r| r.depth > 0).count(), 3);
        folders.toggle(&FolderKey::top("Master"));
        assert!(folders.rows(true, "").iter().all(|r| r.depth == 0));
    }

    #[test]
    fn a_few_plugins_stay_flat_and_many_are_grouped_by_vendor() {
        set_plugins(&many()[..12]);
        let rows = opened(OWN_PLUGINS).rows(true, "");
        assert_eq!(rows.iter().filter(|r| r.depth == 1).count(), 12);
        set_plugins(&many());
        let mut folders = opened(OWN_PLUGINS);
        let inside = |f: &Folders| -> Vec<String> {
            let rows = f.rows(true, "");
            let inside = rows.iter().filter(|r| r.depth > 0);
            inside.map(|r| r.label.clone()).collect()
        };
        // Geschrieben wie beim ersten seiner Plugins.
        assert_eq!(inside(&folders), ["Alpha", "Zeta", NO_VENDOR]);
        let alpha = FolderKey {
            name: OWN_PLUGINS,
            vendor: Some("Alpha".into()),
        };
        folders.toggle(&alpha);
        assert_eq!(
            inside(&folders),
            ["Alpha", "aber", "Gerät", "Zeta", NO_VENDOR]
        );
        folders.toggle(&alpha);
        assert_eq!(inside(&folders).len(), 3, "die Hersteller bleiben sichtbar");
        folders.toggle(&FolderKey::top(OWN_PLUGINS));
        assert!(inside(&folders).is_empty());
    }

    #[test]
    fn the_search_looks_into_every_folder() {
        set_plugins(&[by("Firma", "Fremd")]);
        let hits = |query| -> Vec<String> {
            let rows = opened("EQ").rows(true, query);
            assert!(rows.iter().all(|r| matches!(r.kind, RowKind::Effect(_))));
            rows.into_iter().map(|r| r.label).collect()
        };
        assert_eq!(hits("HALL pl"), ["Plate"]);
        assert_eq!(hits("sattig"), ["Sat"]);
        assert_eq!(hits("Sättig"), ["Sat"]);
        assert_eq!(hits("firma"), ["Fremd"]);
        assert_eq!(hits("tonhöhe"), ["Pitch", "Tune", "Vocoder"]);
        assert!(hits("gibt es nicht").is_empty());
        assert!(opened("EQ").rows(true, "  ").len() > 9, "nur Leerzeichen");
    }

    #[test]
    fn the_best_hits_come_first() {
        set_plugins(&[by("Firma", "Hallo"), by("Firma", "hall")]);
        let hits = |query| -> Vec<String> {
            let rows = Folders::default().rows(true, query);
            rows.into_iter().map(|r| r.label).collect()
        };
        // Genau so, dann am Anfang des Namens, als ganzes Wort, am Anfang eines Worts, mitten darin,
        // nur im Ordner.
        let want = [
            "hall", "Hallo", "Reverb", "Plate", "Raum", "Bandecho", "Delay",
        ];
        assert_eq!(hits("Hall"), want);
        assert_eq!(hits("eq")[0], "EQ");
        assert_eq!(hits("lin")[0], "Lin EQ");
        assert_eq!(hits("eq  lin"), ["Lin EQ"], "Worte in jeder Reihenfolge");
    }

    #[test]
    fn instruments_show_only_where_notes_are() {
        set_plugins(&[entry("Synth", EntryKind::Instrument)]);
        let has = |instruments| {
            let rows = Folders::default().rows(instruments, "");
            rows.iter().any(|r| r.label == OWN_PLUGINS)
        };
        assert!(has(true) && !has(false));
    }

    #[test]
    fn arrows_and_enter_walk_through_the_folders() {
        let mut f = Folders::default();
        let at = |f: &Folders| {
            let rows = f.rows(true, "");
            f.position(&rows).map(|i| rows[i].label.clone())
        };
        let rows = |f: &Folders| f.rows(true, "");
        assert!(!f.step(&[], true));
        f.step(&rows(&f), true);
        f.step(&rows(&f), true);
        assert_eq!(at(&f).as_deref(), Some("EQ"));
        f.enter_folder(&rows(&f));
        f.enter_folder(&rows(&f));
        assert_eq!(at(&f).as_deref(), Some("Dyn EQ"));
        assert!(f.activate(&rows(&f)).is_some());
        f.leave_folder(&rows(&f));
        assert_eq!(f.selected, Some(RowId::Folder(FolderKey::top("EQ"))));
        f.leave_folder(&rows(&f));
        assert_eq!(rows(&f).len(), 10, "zugeklappt");
        assert_eq!(f.activate(&rows(&f)), None);
        assert_eq!(rows(&f).len(), 14, "Eingabe klappt auf");
        let mut f = Folders::default();
        f.step(&rows(&f), false);
        assert_eq!(at(&f).as_deref(), Some("Verzerrung"));
        assert!(!f.step(&rows(&f), true), "kein Umlauf");
    }
}
