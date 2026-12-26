//! Prüft, dass die Schrift Inter jedes Zeichen hat, das im Quelltext der Oberfläche in einem Text
//! steht. Ein fehlendes zeigt gpui je nach System aus einer fremden Schrift oder als Kästchen.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const FONTS: [&str; 4] = ["Regular", "Medium", "SemiBold", "Bold"];

fn number(data: &[u8], at: usize, len: usize) -> usize {
    data[at..at + len]
        .iter()
        .fold(0, |sum, byte| sum << 8 | usize::from(*byte))
}

/// Alle Zeichen der Schrift aus ihren Tabellen `cmap` im Format 4 und 12.
fn glyphs(font: &[u8]) -> BTreeSet<char> {
    let tables = (0..number(font, 4, 2)).map(|i| 12 + 16 * i);
    let cmap = tables
        .into_iter()
        .find(|at| &font[*at..at + 4] == b"cmap")
        .map(|at| &font[number(font, at + 8, 4)..])
        .expect("cmap");
    let mut out = BTreeSet::new();
    let mut add = |range: std::ops::RangeInclusive<usize>| {
        out.extend(range.filter_map(|c| char::from_u32(c as u32)));
    };
    for i in 0..number(cmap, 2, 2) {
        let table = &cmap[number(cmap, 8 + 8 * i, 4)..];
        match number(table, 0, 2) {
            4 => {
                let len = number(table, 6, 2);
                for at in (0..len).step_by(2) {
                    let end = number(table, 14 + at, 2);
                    let start = number(table, 16 + len + at, 2);
                    // Der letzte Abschnitt ist nur eine Endmarke.
                    if start != 0xffff {
                        add(start..=end);
                    }
                }
            }
            12 => {
                for group in 0..number(table, 12, 4) {
                    let at = 16 + 12 * group;
                    add(number(table, at, 4)..=number(table, at + 4, 4));
                }
            }
            _ => {}
        }
    }
    out
}

/// Die Texte `"…"` im Quelltext bis zu den Tests, ohne Kommentare.
fn texts(source: &str) -> Vec<String> {
    let source = source.split("#[cfg(test)]\nmod tests").next().unwrap_or("");
    let mut out = Vec::new();
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                chars.by_ref().find(|c| *c == '\n');
            }
            // Ein Zeichen wie '"' oder '\'', eine Lebensdauer hat kein Ende.
            '\'' => {
                let mut ahead = chars.clone();
                let escaped = ahead.next() == Some('\\');
                if escaped {
                    ahead.next();
                    ahead.find(|c| *c == '\'');
                    chars = ahead;
                } else if ahead.next() == Some('\'') {
                    chars = ahead;
                }
            }
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next().filter(|c| *c != '"') {
                    match (c, chars.peek()) {
                        ('\\', Some('u')) => {
                            let code: String =
                                chars.by_ref().skip(2).take_while(|c| *c != '}').collect();
                            let code = u32::from_str_radix(&code, 16).ok();
                            text.extend(code.and_then(char::from_u32));
                        }
                        ('\\', _) => {
                            chars.next();
                        }
                        _ => text.push(c),
                    }
                }
                out.push(text);
            }
            _ => {}
        }
    }
    out
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            sources(&path, out);
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_character_of_the_interface_is_in_the_font() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    let mut used = BTreeSet::new();
    for path in files {
        let source = std::fs::read_to_string(&path).unwrap();
        let name = path.strip_prefix(root).unwrap().display().to_string();
        for text in texts(&source) {
            // Steuerzeichen und Umbrüche zeichnet niemand.
            let seen = text.chars().filter(|c| !c.is_ascii() && !c.is_control());
            used.extend(seen.map(|c| (c, name.clone())));
        }
    }
    assert!(used.iter().any(|(c, _)| *c == 'ü'), "Texte gefunden");
    for font in FONTS {
        let data = std::fs::read(root.join(format!("assets/fonts/Inter-{font}.ttf"))).unwrap();
        let known = glyphs(&data);
        assert!(known.contains(&'ü') && !known.contains(&'\u{10fffd}'));
        let missing: Vec<_> = used.iter().filter(|(c, _)| !known.contains(c)).collect();
        assert!(missing.is_empty(), "Inter {font} fehlt: {missing:?}");
    }
}

#[test]
fn texts_are_read_without_comments_and_with_escapes() {
    let source = "a(\"ö\"); // \"nein\"\nb('\"', '\\'', \"\\u{258F}x\\\"y\"); f::<'a>(\"z\")\n";
    assert_eq!(texts(source), ["ö", "\u{258f}xy", "z"]);
}
