//! Wertfeld: Textanzeige von Pegel und Panorama.

/// Pegel als Text mit einer Nachkommastelle: "-12.0 dB", "+3.0 dB", "0.0 dB", "-inf dB".
///
/// Minus unendlich, Werte unter dem Regelbereich und nicht endliche Werte erscheinen als
/// "-inf dB". Ein Wert, der auf 0,0 rundet, hat kein Vorzeichen.
pub fn format_db(db: f32) -> String {
    let _ = db;
    String::new()
}

/// Panorama von -1 bis 1 als Text: "C" in der Mitte, sonst "L 20" bzw. "R 35" in Prozent.
/// Werte außerhalb werden geklemmt, nicht endliche Werte gelten als Mitte.
pub fn format_pan(pan: f32) -> String {
    let _ = pan;
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn db_text() {
        assert_eq!(format_db(-12.0), "-12.0 dB");
        assert_eq!(format_db(3.0), "+3.0 dB");
        assert_eq!(format_db(0.0), "0.0 dB");
        assert_eq!(format_db(-0.04), "0.0 dB");
        assert_eq!(format_db(6.0), "+6.0 dB");
        assert_eq!(format_db(-71.9), "-71.9 dB");
        assert_eq!(format_db(-12.25), "-12.3 dB");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn db_minus_infinity() {
        assert_eq!(format_db(f32::NEG_INFINITY), "-inf dB");
        assert_eq!(format_db(-72.0), "-inf dB");
        assert_eq!(format_db(-100.0), "-inf dB");
        assert_eq!(format_db(f32::NAN), "-inf dB");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn pan_text() {
        assert_eq!(format_pan(0.0), "C");
        assert_eq!(format_pan(-0.2), "L 20");
        assert_eq!(format_pan(0.35), "R 35");
        assert_eq!(format_pan(-1.0), "L 100");
        assert_eq!(format_pan(1.0), "R 100");
        assert_eq!(format_pan(0.5), "R 50");
        assert_eq!(format_pan(-0.5), "L 50");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn pan_edge_cases() {
        assert_eq!(format_pan(0.004), "C");
        assert_eq!(format_pan(-0.004), "C");
        assert_eq!(format_pan(0.006), "R 1");
        assert_eq!(format_pan(5.0), "R 100");
        assert_eq!(format_pan(-5.0), "L 100");
        assert_eq!(format_pan(f32::NAN), "C");
    }
}
