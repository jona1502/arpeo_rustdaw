//! Die Parameter der Plugins für die Automation Zeilen, ohne gpui (ADR 0040, Nachtrag Plugins).
//!
//! Das Projekt kennt von einem Plugin nur die Instanz. Namen und Bereiche der Parameter meldet
//! erst der Host Prozess, wenn das Plugin läuft. Die Shell sammelt sie hier, die Zeitleiste und
//! die Spurliste schlagen darin nach. Lanes auf ein Plugin, das (noch) nicht läuft, bleiben und
//! gelten als "Ziel fehlt", bis es bereit ist.

use std::collections::HashMap;
use std::sync::Arc;

use rustdaw_model::{Project, Slot};

use crate::plugin_instances::{PluginHealth, PluginInstances, PluginParam};

/// Ein Parameter, den eine Lane führen kann.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneParam {
    /// Kennung im Plugin, die [`rustdaw_model::ParamId`] der Lane.
    pub id: u32,
    /// Name.
    pub name: String,
    /// Bereich, Stufen.
    pub range: ParamRange,
    /// Standardwert, normalisiert.
    pub default: f32,
}

/// Bereich eines Parameters: die Lane speichert 0 bis 1 darüber.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamRange {
    /// Kleinster Wert.
    pub min: f64,
    /// Größter Wert.
    pub max: f64,
    /// Nur ganze Werte.
    pub stepped: bool,
}

impl ParamRange {
    /// Der Bereich des Parameters.
    pub fn of(param: &PluginParam) -> Self {
        Self {
            min: param.min,
            max: param.max,
            stepped: param.stepped,
        }
    }

    /// Der normalisierte Wert von `value`, 0 ohne Bereich.
    pub fn frac(self, value: f64) -> f32 {
        let part = (value - self.min) / (self.max - self.min);
        if part.is_finite() {
            part.clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }

    /// Der Wert zum Anteil, die Umkehrung von [`Self::frac`], gestuft auf ganze Werte.
    pub fn value_at(self, frac: f32) -> f64 {
        let value = self.min + f64::from(frac.clamp(0.0, 1.0)) * (self.max - self.min);
        if self.stepped { value.round() } else { value }
    }

    /// Der Wert als Text. Die Einheit kennt nur das Plugin, ein Bereich von 0 bis 1 steht in
    /// Prozent.
    pub fn text(self, frac: f32) -> String {
        if !self.stepped && self.min == 0.0 && self.max == 1.0 {
            return format!("{} %", (frac * 100.0).round() as u32);
        }
        let value = self.min + f64::from(frac) * (self.max - self.min);
        if self.stepped {
            format!("{}", value.round())
        } else {
            format!("{value:.2}")
        }
    }

    /// Anzahl der Stufen, `None` ohne Stufen oder bei so vielen, dass sie niemand sieht.
    pub fn steps(self) -> Option<usize> {
        let count = (self.max - self.min).round() + 1.0;
        (self.stepped && (2.0..=1024.0).contains(&count)).then_some(count as usize)
    }
}

/// Die automatisierbaren Parameter je Instanz.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginParams(HashMap<u64, Arc<[LaneParam]>>);

impl PluginParams {
    /// Sammelt die Parameter aller Plugins des Projekts, die bereit sind. Was `old` von einem
    /// Plugin weiß, das gerade nicht läuft (eingefroren, startet neu), gilt weiter.
    pub fn collect(project: &Project, instances: &dyn PluginInstances, old: &Self) -> Self {
        let plugins = project
            .tracks
            .iter()
            .flat_map(|t| &t.inserts)
            .chain(&project.master_inserts)
            .filter_map(Slot::external);
        let mut out = HashMap::new();
        for plugin in plugins {
            let running = instances
                .view(plugin.instance)
                .filter(|v| v.health == PluginHealth::Ready);
            let params = match running {
                Some(view) => view
                    .params
                    .iter()
                    .filter(|p| p.automatable)
                    .map(|p| LaneParam {
                        id: p.id,
                        name: p.name.clone(),
                        range: ParamRange::of(p),
                        default: ParamRange::of(p).frac(p.default),
                    })
                    .collect(),
                None => match old.0.get(&plugin.instance) {
                    Some(known) => known.clone(),
                    None => continue,
                },
            };
            out.insert(plugin.instance, params);
        }
        Self(out)
    }

    /// Die Parameter der Instanz, leer solange sie niemand kennt.
    pub fn of(&self, instance: u64) -> &[LaneParam] {
        self.0.get(&instance).map_or(&[], |p| p)
    }

    /// Der Parameter `id` der Instanz.
    pub fn get(&self, instance: u64, id: u32) -> Option<&LaneParam> {
        self.of(instance).iter().find(|p| p.id == id)
    }

    /// Mit genau diesen Parametern einer Instanz, für Tests.
    #[cfg(test)]
    pub(crate) fn with(instance: u64, params: Vec<LaneParam>) -> Self {
        Self(HashMap::from([(instance, params.into())]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(min: f64, max: f64, stepped: bool) -> ParamRange {
        ParamRange { min, max, stepped }
    }

    #[test]
    fn values_show_in_the_range_of_the_plugin() {
        assert_eq!(range(0.0, 1.0, false).text(0.255), "26 %");
        assert_eq!(range(-12.0, 12.0, false).text(0.25), "-6.00");
        assert_eq!(range(0.0, 4.0, true).text(0.7), "3");
        assert_eq!(range(-12.0, 12.0, false).frac(6.0), 0.75);
        assert_eq!(range(3.0, 3.0, false).frac(3.0), 0.0);
        assert_eq!(range(0.0, 1.0, false).frac(9.0), 1.0);
    }

    #[test]
    fn only_stepped_parameters_have_steps() {
        assert_eq!(range(0.0, 4.0, true).steps(), Some(5));
        assert_eq!(range(0.0, 4.0, false).steps(), None);
        assert_eq!(range(0.0, 1e9, true).steps(), None);
        assert_eq!(range(2.0, 2.0, true).steps(), None);
    }
}
