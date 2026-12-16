//! Ereigniswarteschlange fester Groesse mit Sample Versatz, ohne Allokation.
//!
//! Gemeinsame Basis fuer Instrumente: Ereignisse tragen einen Versatz ab dem
//! Anfang des naechsten Blocks und werden in Eingangsreihenfolge ausgefuehrt.

/// Warteschlange mit Platz fuer `CAP` Ereignisse.
#[derive(Clone, Debug)]
pub struct EventQueue<T: Copy, const CAP: usize> {
    slots: [Option<(usize, T)>; CAP],
    count: usize,
}

impl<T: Copy, const CAP: usize> Default for EventQueue<T, CAP> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy, const CAP: usize> EventQueue<T, CAP> {
    /// Leere Warteschlange.
    pub fn new() -> Self {
        Self {
            slots: [None; CAP],
            count: 0,
        }
    }

    /// Haengt ein Ereignis an, `false` wenn die Warteschlange voll ist.
    pub fn push(&mut self, offset: usize, event: T) -> bool {
        match self.slots.get_mut(self.count) {
            Some(slot) => {
                *slot = Some((offset, event));
                self.count += 1;
                true
            }
            None => false,
        }
    }

    /// Verwirft alle wartenden Ereignisse.
    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Entnimmt das fruehste in Eingangsreihenfolge, das bis `pos` faellig ist.
    pub fn pop_due(&mut self, pos: usize) -> Option<T> {
        let live = self.slots.get(..self.count)?;
        let idx = live
            .iter()
            .position(|s| matches!(s, Some((offset, _)) if *offset <= pos))?;
        let (_, event) = self.slots.get(idx).copied().flatten()?;
        // Reihenfolge der uebrigen Ereignisse bleibt erhalten.
        self.slots.copy_within(idx + 1..self.count, idx);
        self.count -= 1;
        Some(event)
    }

    /// Kleinster Versatz aller wartenden Ereignisse.
    pub fn next_offset(&self) -> Option<usize> {
        self.slots
            .iter()
            .take(self.count)
            .filter_map(|s| s.map(|(offset, _)| offset))
            .min()
    }

    /// Rueckt alle wartenden Ereignisse um einen Block von `len` Samples vor.
    pub fn advance(&mut self, len: usize) {
        for (offset, _) in self.slots.iter_mut().take(self.count).flatten() {
            *offset = offset.saturating_sub(len);
        }
    }

    /// Anzahl wartender Ereignisse.
    pub fn len(&self) -> usize {
        self.count
    }

    /// `true`, wenn nichts wartet.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pops_due_events_in_input_order() {
        let mut q = EventQueue::<u8, 8>::new();
        q.push(10, 1);
        q.push(0, 2);
        q.push(5, 3);
        q.push(0, 4);
        assert_eq!(q.pop_due(5), Some(2));
        assert_eq!(q.pop_due(5), Some(3));
        assert_eq!(q.pop_due(5), Some(4));
        assert_eq!(q.pop_due(5), None);
        assert_eq!(q.len(), 1);
        assert_eq!(q.pop_due(10), Some(1));
        assert!(q.is_empty());
    }

    #[test]
    fn full_queue_rejects_and_clear_empties() {
        let mut q = EventQueue::<u8, 2>::new();
        assert!(q.push(0, 1));
        assert!(q.push(0, 2));
        assert!(!q.push(0, 3));
        q.clear();
        assert!(q.is_empty());
        assert!(q.push(0, 4));
    }

    #[test]
    fn next_offset_and_advance() {
        let mut q = EventQueue::<u8, 4>::new();
        assert_eq!(q.next_offset(), None);
        q.push(300, 1);
        q.push(100, 2);
        assert_eq!(q.next_offset(), Some(100));
        q.advance(128);
        assert_eq!(q.next_offset(), Some(0));
        assert_eq!(q.pop_due(0), Some(2));
        assert_eq!(q.next_offset(), Some(172));
    }
}
