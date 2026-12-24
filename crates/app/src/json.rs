//! Ein kleiner JSON Leser nur mit `std`, für die Ausgabe von `pw-dump` und die Effekt Presets.
//!
//! Er liest RFC 8259 vollständig (Objekte, Listen, Texte mit allen Escapes, Zahlen, `true`,
//! `false`, `null`) in einen Baum aus [`Json`]. Schreiben müssen die Aufrufer selbst, nur Texte
//! maskiert [`quote`]. Läuft nie im Audio Thread.

/// Ein JSON Wert.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` oder `false`.
    Bool(bool),
    /// Eine Zahl.
    Number(f64),
    /// Ein Text.
    String(String),
    /// Eine Liste.
    Array(Vec<Json>),
    /// Ein Objekt, die Schlüssel in der Reihenfolge der Quelle.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Der Wert zu `key`, wenn das ein Objekt ist. Bei doppelten Schlüsseln gilt der letzte.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Der Text, wenn das ein Text ist.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    /// Die Einträge, wenn das eine Liste ist.
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// `text` als JSON Text samt Anführungszeichen.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Tiefste erlaubte Verschachtelung. Der Leser ruft sich je Ebene selbst auf, die Grenze hält
/// den Stack klein, `pw-dump` braucht weniger als 10 Ebenen.
const MAX_DEPTH: usize = 128;

/// Liest einen JSON Text. Leerraum davor und danach ist erlaubt, alles andere danach nicht.
pub fn parse(text: &str) -> Result<Json, String> {
    let mut reader = Reader {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = reader.value(0)?;
    reader.skip_space();
    if reader.at != reader.bytes.len() {
        return Err(reader.error("Zeichen nach dem Ende"));
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn error(&self, what: &str) -> String {
        format!("JSON: {what} an Stelle {}", self.at)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(&format!("'{}' erwartet", char::from(byte))))
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("unbekanntes Wort"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err(self.error("zu tief verschachtelt"));
        }
        self.skip_space();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Json::String),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'n') => self.word("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("unerwartetes Zeichen")),
            None => Err(self.error("Ende statt Wert")),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut fields = Vec::new();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_space();
            let key = self.string()?;
            self.skip_space();
            self.expect(b':')?;
            let value = self.value(depth + 1)?;
            fields.push((key, value));
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(self.error("',' oder '}' erwartet")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.error("',' oder ']' erwartet")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .and_then(|d| std::str::from_utf8(d).ok())
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| self.error("vier Hex Ziffern erwartet"))?;
        let value = u32::from_str_radix(digits, 16).map_err(|_| self.error("Hex Ziffern"))?;
        self.at += 4;
        Ok(value)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            // Bis zum nächsten Anführungszeichen oder Escape am Stück übernehmen.
            let start = self.at;
            while let Some(b) = self.peek() {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.at += 1;
            }
            // Die Quelle ist ein &str und die Grenzen liegen auf ASCII Zeichen, das ist gültiges UTF-8.
            out.push_str(
                std::str::from_utf8(&self.bytes[start..self.at])
                    .map_err(|_| self.error("kein UTF-8"))?,
            );
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let escape = self.peek().ok_or_else(|| self.error("Ende im Escape"))?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape()?),
                        _ => return Err(self.error("unbekanntes Escape")),
                    }
                }
                Some(_) => return Err(self.error("Steuerzeichen im Text")),
                None => return Err(self.error("Text ohne Ende")),
            }
        }
    }

    /// Ein `\uXXXX` Escape nach dem `u`, auch als Paar aus hohem und tiefem Surrogat.
    fn unicode_escape(&mut self) -> Result<char, String> {
        let first = self.hex4()?;
        let code = match first {
            0xD800..=0xDBFF => {
                if !self.bytes[self.at..].starts_with(b"\\u") {
                    return Err(self.error("hohes Surrogat ohne tiefes"));
                }
                self.at += 2;
                let low = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return Err(self.error("tiefes Surrogat erwartet"));
                }
                0x10000 + ((first - 0xD800) << 10) + (low - 0xDC00)
            }
            0xDC00..=0xDFFF => return Err(self.error("tiefes Surrogat allein")),
            other => other,
        };
        char::from_u32(code).ok_or_else(|| self.error("kein Unicode Zeichen"))
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.error("Ziffer erwartet")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("Ziffer nach dem Punkt erwartet"));
            }
            self.digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("Ziffer im Exponenten erwartet"));
            }
            self.digits();
        }
        // Nur ASCII Ziffern und Zeichen, also gültiges UTF-8.
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .map(Json::Number)
            .ok_or_else(|| self.error("keine Zahl"))
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(fields: &[(&str, Json)]) -> Json {
        Json::Object(
            fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    #[test]
    fn literals_numbers_and_nesting() {
        let got =
            parse(r#" { "a": [1, -2.5e2, 0.25, true, false, null], "b": {} , "c": [] } "#).unwrap();
        assert_eq!(
            got,
            obj(&[
                (
                    "a",
                    Json::Array(vec![
                        Json::Number(1.0),
                        Json::Number(-250.0),
                        Json::Number(0.25),
                        Json::Bool(true),
                        Json::Bool(false),
                        Json::Null,
                    ])
                ),
                ("b", Json::Object(Vec::new())),
                ("c", Json::Array(Vec::new())),
            ])
        );
    }

    #[test]
    fn strings_with_escapes_umlauts_and_surrogate_pairs() {
        let got = parse(
            r#"["a\"b\\c\/d\n\t", "Analoges Stereo – Äußerst", "\u00c4\u00df \ud83c\udfb5"]"#,
        )
        .unwrap();
        assert_eq!(
            got,
            Json::Array(vec![
                Json::String("a\"b\\c/d\n\t".into()),
                Json::String("Analoges Stereo – Äußerst".into()),
                Json::String("Äß 🎵".into()),
            ])
        );
    }

    #[test]
    fn a_quoted_text_reads_back_as_itself() {
        for text in ["", "Größe \"5\" \\ 🎵", "a\n\t\u{1}b/c"] {
            assert_eq!(
                parse(&quote(text)),
                Ok(Json::String(text.into())),
                "{text:?}"
            );
        }
    }

    #[test]
    fn accessors_find_the_last_key_and_typed_values() {
        let v = parse(r#"{"k": "x", "k": "y", "n": [1]}"#).unwrap();
        assert_eq!(v.get("k").and_then(Json::as_str), Some("y"));
        assert_eq!(
            v.get("n").and_then(Json::as_array).map(<[Json]>::len),
            Some(1)
        );
        assert_eq!(v.get("fehlt"), None);
        assert_eq!(Json::Null.get("k"), None);
    }

    #[test]
    fn broken_input_is_an_error_not_a_panic() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\" 1}",
            "\"offen",
            "tru",
            "01",
            "1 2",
            "\"\\x\"",
            "\"\\ud800\"",
            "[\"\u{1}\"]",
            "-",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn deep_nesting_is_refused_instead_of_overflowing_the_stack() {
        let deep = "[".repeat(10_000) + &"]".repeat(10_000);
        assert!(parse(&deep).is_err());
        let fine = "[".repeat(50) + &"]".repeat(50);
        assert!(parse(&fine).is_ok());
    }
}
