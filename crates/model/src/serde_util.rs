//! Kleine Helfer für die Serialisierung (ADR 0056).

/// Dezibel: `-inf` (stumm) steht als Text `"-inf"` in JSON, das keine unendlichen Zahlen kennt.
pub(crate) mod db {
    use std::fmt;

    use serde::de::{Error, Unexpected, Visitor};
    use serde::{Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(value: &f32, s: S) -> Result<S::Ok, S::Error> {
        if *value == f32::NEG_INFINITY {
            s.serialize_str("-inf")
        } else {
            s.serialize_f32(*value)
        }
    }

    struct Db;

    impl Visitor<'_> for Db {
        type Value = f32;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("eine Zahl oder \"-inf\"")
        }

        fn visit_f64<E: Error>(self, v: f64) -> Result<f32, E> {
            Ok(v as f32)
        }

        fn visit_i64<E: Error>(self, v: i64) -> Result<f32, E> {
            Ok(v as f32)
        }

        fn visit_u64<E: Error>(self, v: u64) -> Result<f32, E> {
            Ok(v as f32)
        }

        fn visit_str<E: Error>(self, v: &str) -> Result<f32, E> {
            if v == "-inf" {
                Ok(f32::NEG_INFINITY)
            } else {
                Err(E::invalid_value(Unexpected::Str(v), &self))
            }
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
        d.deserialize_any(Db)
    }
}

/// Feste Platz Felder: eine kürzere Liste wird mit Standardwerten aufgefüllt, eine längere
/// ist ein Fehler.
pub(crate) mod slots {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer};

    pub(crate) fn deserialize<'de, D, T, const N: usize>(d: D) -> Result<[T; N], D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de> + Default,
    {
        let list = Vec::<T>::deserialize(d)?;
        if list.len() > N {
            return Err(D::Error::invalid_length(list.len(), &"höchstens 10 Plätze"));
        }
        let mut list = list.into_iter();
        Ok(std::array::from_fn(|_| list.next().unwrap_or_default()))
    }

    /// Lauter Standardwerte, für fehlende Felder.
    pub(crate) fn empty<T: Default, const N: usize>() -> [T; N] {
        std::array::from_fn(|_| T::default())
    }
}
