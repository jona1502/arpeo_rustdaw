//! Ein kleiner JSON Leser nur mit `std`, für die Ausgabe von `pw-dump`.
//!
//! Er liest RFC 8259 vollständig (Objekte, Listen, Texte mit allen Escapes, Zahlen, `true`,
//! `false`, `null`) in einen Baum aus [`Json`]. Schreiben kann er nicht, das braucht die app
//! nicht. Läuft nie im Audio Thread.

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

/// Liest einen JSON Text. Leerraum davor und danach ist erlaubt, alles andere danach nicht.
pub fn parse(_text: &str) -> Result<Json, String> {
    Err("noch nicht umgesetzt".to_owned())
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn deep_nesting_is_refused_instead_of_overflowing_the_stack() {
        let deep = "[".repeat(10_000) + &"]".repeat(10_000);
        assert!(parse(&deep).is_err());
        let fine = "[".repeat(50) + &"]".repeat(50);
        assert!(parse(&fine).is_ok());
    }
}
