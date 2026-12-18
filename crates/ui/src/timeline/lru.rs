//! Zwischenspeicher mit Byte Budget und LRU Verdrängung, für Spitzenwerte und Wellenform Pfade.
//!
//! Jeder Eintrag meldet beim Einfügen, wie viele Bytes er etwa belegt. Übersteigt die Summe das
//! Budget, fliegen die am längsten nicht benutzten Einträge raus, einer nach dem anderen. Ein
//! Treffer macht den Eintrag zum jüngsten. Der Eintrag, der gerade eingefügt wurde, bleibt
//! immer, auch wenn er allein über dem Budget liegt, damit der Aufrufer ihn lesen kann.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

struct Slot<V> {
    value: V,
    bytes: usize,
    /// Zeitstempel der letzten Benutzung, Schlüssel in `ByteLru::order`.
    stamp: u64,
}

/// Cache mit Byte Budget, älteste Benutzung zuerst verdrängt.
pub struct ByteLru<K, V> {
    map: HashMap<K, Slot<V>>,
    /// Benutzungsreihenfolge: kleinster Zeitstempel ist der älteste Eintrag.
    order: BTreeMap<u64, K>,
    clock: u64,
    bytes: usize,
    budget: usize,
}

impl<K: Hash + Eq + Clone, V> ByteLru<K, V> {
    /// Leerer Cache, der höchstens `budget` Bytes hält (außer dem jüngsten Eintrag).
    pub fn new(budget: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: BTreeMap::new(),
            clock: 0,
            bytes: 0,
            budget,
        }
    }

    /// Macht den Eintrag zum jüngsten. `false`, wenn es ihn nicht gibt.
    pub fn touch(&mut self, key: &K) -> bool {
        let Some(slot) = self.map.get_mut(key) else {
            return false;
        };
        self.order.remove(&slot.stamp);
        self.clock += 1;
        slot.stamp = self.clock;
        self.order.insert(self.clock, key.clone());
        true
    }

    /// Liest einen Eintrag, ohne die Reihenfolge zu ändern.
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|slot| &slot.value)
    }

    /// Liest einen Eintrag und macht ihn zum jüngsten.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        if self.touch(key) {
            self.peek(key)
        } else {
            None
        }
    }

    /// Fügt einen Eintrag als jüngsten ein, ersetzt einen gleichen Schlüssel und verdrängt
    /// danach die ältesten Einträge, bis das Budget passt oder nur noch dieser übrig ist.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        self.remove(&key);
        self.clock += 1;
        self.order.insert(self.clock, key.clone());
        self.bytes = self.bytes.saturating_add(bytes);
        self.map.insert(
            key,
            Slot {
                value,
                bytes,
                stamp: self.clock,
            },
        );
        while self.bytes > self.budget && self.map.len() > 1 {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some(slot) = self.map.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(slot.bytes);
            }
        }
    }

    fn remove(&mut self, key: &K) {
        if let Some(slot) = self.map.remove(key) {
            self.order.remove(&slot.stamp);
            self.bytes = self.bytes.saturating_sub(slot.bytes);
        }
    }

    /// Wirft Einträge weg, deren Schlüssel `keep` ablehnt.
    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        let dropped: Vec<K> = self.map.keys().filter(|k| !keep(k)).cloned().collect();
        for key in dropped {
            self.remove(&key);
        }
    }

    /// Zahl der Einträge.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Ob der Cache leer ist.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Summe der gemeldeten Bytes aller Einträge.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Das Byte Budget.
    pub fn budget(&self) -> usize {
        self.budget
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(budget: usize) -> ByteLru<u32, &'static str> {
        ByteLru::new(budget)
    }

    #[test]
    fn hit_returns_the_value_and_miss_returns_none() {
        let mut c = cache(100);
        c.insert(1, "a", 10);
        assert_eq!(c.get(&1), Some(&"a"));
        assert_eq!(c.get(&2), None);
        assert_eq!((c.len(), c.bytes()), (1, 10));
    }

    #[test]
    fn stays_within_the_byte_budget_by_dropping_the_oldest() {
        let mut c = cache(30);
        for k in 1..=4 {
            c.insert(k, "x", 10);
        }
        assert_eq!((c.len(), c.bytes()), (3, 30));
        assert!(c.peek(&1).is_none());
        assert!(c.peek(&2).is_some() && c.peek(&3).is_some() && c.peek(&4).is_some());
    }

    #[test]
    fn a_hit_protects_an_entry_from_eviction() {
        let mut c = cache(30);
        c.insert(1, "a", 10);
        c.insert(2, "b", 10);
        c.insert(3, "c", 10);
        assert!(c.get(&1).is_some());
        c.insert(4, "d", 10);
        assert!(c.peek(&1).is_some(), "benutzter Eintrag bleibt");
        assert!(c.peek(&2).is_none(), "ältester unbenutzter geht");
    }

    #[test]
    fn peek_does_not_change_the_order() {
        let mut c = cache(20);
        c.insert(1, "a", 10);
        c.insert(2, "b", 10);
        assert!(c.peek(&1).is_some());
        c.insert(3, "c", 10);
        assert!(c.peek(&1).is_none());
    }

    #[test]
    fn a_big_entry_evicts_several_small_ones() {
        let mut c = cache(40);
        for k in 1..=4 {
            c.insert(k, "s", 10);
        }
        c.insert(9, "big", 25);
        assert_eq!(c.bytes(), 35);
        assert!(c.peek(&9).is_some() && c.peek(&4).is_some());
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn the_newest_entry_stays_even_above_the_budget() {
        let mut c = cache(10);
        c.insert(1, "a", 5);
        c.insert(2, "huge", 50);
        assert_eq!(c.len(), 1);
        assert!(c.peek(&2).is_some());
        assert_eq!(c.bytes(), 50);
        c.insert(3, "b", 5);
        assert!(c.peek(&2).is_none(), "der Riese geht beim nächsten Eintrag");
        assert_eq!(c.bytes(), 5);
    }

    #[test]
    fn inserting_an_existing_key_replaces_it_and_fixes_the_sum() {
        let mut c = cache(100);
        c.insert(1, "a", 10);
        c.insert(1, "b", 30);
        assert_eq!((c.len(), c.bytes()), (1, 30));
        assert_eq!(c.peek(&1), Some(&"b"));
    }

    #[test]
    fn retain_drops_rejected_keys_and_their_bytes() {
        let mut c = cache(100);
        for k in 1..=4 {
            c.insert(k, "x", 10);
        }
        c.retain(|k| k % 2 == 0);
        assert_eq!((c.len(), c.bytes()), (2, 20));
        assert!(c.peek(&1).is_none() && c.peek(&2).is_some());
        // Die Reihenfolge ist weiter in Ordnung: der ältere der beiden geht zuerst.
        let mut c = cache(20);
        c.insert(2, "a", 10);
        c.insert(4, "b", 10);
        c.retain(|_| true);
        c.insert(6, "c", 10);
        assert!(c.peek(&2).is_none() && c.peek(&4).is_some());
    }

    #[test]
    fn empty_cache_reports_empty() {
        let c = cache(5);
        assert!(c.is_empty());
        assert_eq!((c.len(), c.bytes(), c.budget()), (0, 0, 5));
    }
}
