//! Kanalwahl des Eingangs (ADR 0027, Nachtrag): welche Kanäle des Eingabegeräts eine Spur
//! aufnimmt. Die globale Wahl steht in `audio.conf`, `Track::input` geht ihr vor.

use serde::{Deserialize, Serialize};

/// Welche Kanäle des Geräts gelten. Die Zahl ist der erste Kanal, null basiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputChannels {
    /// Ein Kanal, einkanalige Aufnahme (wird mittig gespielt).
    Mono(u16),
    /// Zwei benachbarte Kanäle, zweikanalige Aufnahme.
    Stereo(u16),
}

impl InputChannels {
    /// Voreinstellung: Mono 1 bei genau einem Kanal, sonst Stereo 1+2.
    #[must_use]
    pub fn default_for(device_channels: u16) -> Self {
        if device_channels == 1 {
            Self::Mono(0)
        } else {
            Self::Stereo(0)
        }
    }

    /// Alle Möglichkeiten eines Geräts: Mono je Kanal, dann Stereo Paare (1+2, 3+4, …).
    #[must_use]
    pub fn options(device_channels: u16) -> Vec<Self> {
        let monos = (0..device_channels).map(Self::Mono);
        let pairs = (0..device_channels / 2).map(|p| Self::Stereo(2 * p));
        monos.chain(pairs).collect()
    }

    /// Schlüssel in `audio.conf`: `mono1`, `mono2`, `stereo1`, `stereo3` (eins basiert).
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Mono(c) => format!("mono{}", u32::from(*c) + 1),
            Self::Stereo(c) => format!("stereo{}", u32::from(*c) + 1),
        }
    }

    /// Gegenstück zu [`Self::key`], `None` bei Unbrauchbarem.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        let (make, number): (fn(u16) -> Self, &str) = if let Some(n) = key.strip_prefix("mono") {
            (Self::Mono, n)
        } else {
            (Self::Stereo, key.strip_prefix("stereo")?)
        };
        // Nur Ziffern: kein Vorzeichen, kein Leerraum.
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u16 = number.parse().ok().filter(|&n| n > 0)?;
        Some(make(n - 1))
    }

    /// Text für das Auswahlfeld, etwa "Mono Eingang 2" oder "Stereo 1+2".
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Mono(c) => format!("Mono Eingang {}", u32::from(*c) + 1),
            Self::Stereo(c) => format!("Stereo {}+{}", u32::from(*c) + 1, u32::from(*c) + 2),
        }
    }

    /// Kanäle der Aufnahme und des Monitorings (1 oder 2).
    #[must_use]
    pub fn out_channels(&self) -> u16 {
        match self {
            Self::Mono(_) => 1,
            Self::Stereo(_) => 2,
        }
    }

    /// Wie viele Gerätekanäle mindestens nötig sind.
    #[must_use]
    pub fn needed(&self) -> u16 {
        match self {
            Self::Mono(c) => c.saturating_add(1),
            Self::Stereo(c) => c.saturating_add(2),
        }
    }

    /// Die gewählte Möglichkeit, wenn das Gerät sie hat, sonst die Voreinstellung.
    #[must_use]
    pub fn resolve(wanted: Option<Self>, device_channels: u16) -> Self {
        wanted
            .filter(|w| w.needed() <= device_channels)
            .unwrap_or_else(|| Self::default_for(device_channels))
    }
}
