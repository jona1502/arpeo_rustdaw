//! Malreihenfolge der aufgeschobenen Ebenen (`deferred(..).with_priority(..)`).
//!
//! gpui sortiert alle aufgeschobenen Elemente eines Bildes gemeinsam nach ihrer Priorität, auch
//! solche, die in einem anderen aufgeschobenen Element stecken. Eine Liste in einem Fenster muss
//! deshalb selbst eine Priorität haben, die mindestens der des Fensters entspricht, sonst malt sie
//! darunter. Bei gleicher Priorität liegt die verschachtelte oben, denn gpui reiht sie später ein
//! und sortiert stabil.

/// Unten im Hauptfenster, nicht aufgeschoben.
pub const ROOT: usize = 0;
/// Schwebende Effektfenster.
pub const EFFECT_WINDOW: usize = 1;
/// Kleine Popups wie Transport, Browser, Send und Werkzeuglisten.
pub const POPUP: usize = 2;
/// Unsichtbare Fläche, solange ein Effektfenster gezogen wird.
pub const EFFECT_DRAG: usize = 3;
/// Menüs und aufklappende Listen.
pub const MENU: usize = 4;
/// Modale Fenster wie Palette, Einstellungen und Audio Einstellungen.
pub const MODAL: usize = 5;

/// Priorität einer aufklappenden Liste, deren Feld auf der Ebene `host` liegt.
pub fn dropdown_layer(_host: usize) -> usize {
    EFFECT_WINDOW
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn dropdown_paints_above_effect_windows() {
        for host in [ROOT, EFFECT_WINDOW, POPUP] {
            assert!(dropdown_layer(host) > EFFECT_WINDOW, "{host}");
            assert!(dropdown_layer(host) > EFFECT_DRAG, "{host}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dropdown_paints_at_least_on_its_host() {
        for host in [ROOT, EFFECT_WINDOW, POPUP, MENU, MODAL] {
            assert!(dropdown_layer(host) >= host, "{host}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dropdown_outside_a_modal_stays_below_modals() {
        for host in [ROOT, EFFECT_WINDOW, POPUP, MENU] {
            assert!(dropdown_layer(host) < MODAL, "{host}");
        }
    }

    #[test]
    fn layers_keep_their_order() {
        const {
            assert!(ROOT < EFFECT_WINDOW);
            assert!(EFFECT_WINDOW < POPUP);
            assert!(POPUP < EFFECT_DRAG);
            assert!(EFFECT_DRAG < MENU);
            assert!(MENU < MODAL);
        };
    }
}
