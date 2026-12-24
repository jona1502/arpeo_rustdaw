//! Tonarten, Tonleitern und Akkorde heißen in der Oberfläche englisch: Major und Minor.

use std::path::Path;

/// Deutsche Wörter, die kein sichtbarer Text mehr enthält.
const OLD: [&str; 12] = [
    "dur",
    "moll",
    "pentatonik",
    "pentatonisch",
    "harmonisch",
    "dorisch",
    "phrygisch",
    "lydisch",
    "mixolydisch",
    "lokrisch",
    "chromatisch",
    "vermindert",
];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Die Texte in Anführungszeichen einer Zeile, ohne Kommentar.
fn texts(line: &str) -> impl Iterator<Item = &str> {
    let code = !line.trim_start().starts_with("//");
    line.split('"').skip(1).step_by(2).filter(move |_| code)
}

fn is_old(text: &str) -> bool {
    let words = text.split(|c: char| !c.is_alphabetic());
    words.map(str::to_lowercase).any(|w| OLD.contains(&&*w))
}

#[test]
fn no_visible_text_says_dur_or_moll() {
    assert!(is_old("C Dur") && is_old("Moll7") && !is_old("Dauer") && !is_old("Modus"));
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["analysis", "app", "dsp", "engine", "model", "ui"] {
        sources(&crates.join(name).join("src"), &mut files);
    }
    assert!(files.len() > 100);
    let mut found = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        for (n, line) in source.lines().enumerate() {
            for text in texts(line).filter(|t| is_old(t)) {
                found.push(format!("{}:{}: {text}", file.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
