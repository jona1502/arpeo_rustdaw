//! Ein eigener Thread für Oberflächen aus GTK.
//!
//! Öffnet eine solche Oberfläche einen Dialog, etwa zum Laden einer Datei, kehrt ihr Aufruf erst
//! mit dessen Ende zurück. Im Haupt Thread bliebe der Host Prozess so lange stumm, und die DAW hielte
//! ihn für abgestürzt. GTK selbst verlangt nur, dass alle Aufrufe aus demselben Thread kommen, der
//! Thread lebt deshalb vom ersten Fenster bis zum Ende des Prozesses.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use clack_extensions::gui::GuiSize;

use crate::host_callbacks::Signals;
use crate::lv2_ui::{Found, Link, Ui};

/// So oft arbeitet eine offene Oberfläche.
const PERIOD: Duration = Duration::from_millis(16);
/// So lange darf eine Oberfläche zum Öffnen brauchen, weniger als die Frist der DAW.
const OPEN: Duration = Duration::from_secs(30);
/// So lange wartet das Schließen, ebenfalls weniger als deren Frist. Danach steht wohl ein Dialog
/// offen, die Oberfläche räumt sich auf, sobald er weg ist.
const CLOSE: Duration = Duration::from_millis(500);

/// Der Griff der Instanz auf dem Weg in den Thread.
struct Instance(*mut c_void);
// SAFETY: LV2 bindet die Instanz an keinen Thread. Der Zeiger wird nur weitergereicht, sie lebt bis
// zum Ende des Prozesses (Vertrag von `GtkThread::open`).
unsafe impl Send for Instance {}

enum Order {
    Open(Box<(Found, Link)>, u32, Instance),
    Resize(GuiSize),
    Close,
}

/// Was der Haupt Thread über eine offene Oberfläche weiß.
#[derive(Clone, Copy)]
pub(crate) struct Opened {
    /// Das Fenster zum Einbetten.
    pub(crate) window: u32,
    pub(crate) resizable: bool,
}

enum Answer {
    Opened(Result<Opened, String>),
    Closed,
}

/// Der Thread aus Sicht des Haupt Threads.
pub(crate) struct GtkThread {
    orders: Sender<Order>,
    answers: Receiver<Answer>,
    /// Aufträge zum Schließen, deren Antwort noch fehlt.
    closing: usize,
}

impl GtkThread {
    pub(crate) fn start(signals: Arc<Signals>) -> Result<Self, String> {
        let (orders, inbox) = channel();
        let (outbox, answers) = channel();
        std::thread::Builder::new()
            .name("plugin-gtk".into())
            .spawn(move || run(&inbox, &outbox, &signals))
            .map_err(|e| format!("GTK Thread nicht startbar: {e}"))?;
        Ok(Self {
            orders,
            answers,
            closing: 0,
        })
    }

    /// Öffnet die Oberfläche im Fenster `parent`. Die vorige muss aufgeräumt sein
    /// ([`GtkThread::closed`]). Nach einem Fehler schließt der Aufrufer mit [`GtkThread::close`].
    ///
    /// # Safety
    ///
    /// Wie [`Ui::open`]. `instance` muss bis zum Ende des Prozesses leben, `parent`, bis alles
    /// Geschlossene aufgeräumt ist.
    pub(crate) unsafe fn open(
        &mut self,
        found: Found,
        link: Link,
        parent: u32,
        instance: *mut c_void,
    ) -> Result<Opened, String> {
        let order = Order::Open(Box::new((found, link)), parent, Instance(instance));
        let gone = "GTK Thread beendet";
        self.orders.send(order).map_err(|_| gone)?;
        match self.answers.recv_timeout(OPEN) {
            Ok(Answer::Opened(opened)) => opened,
            Err(RecvTimeoutError::Timeout) => Err("Oberfläche startet nicht".into()),
            _ => Err(gone.into()),
        }
    }

    pub(crate) fn resize(&self, size: GuiSize) {
        let _ = self.orders.send(Order::Resize(size));
    }

    /// Schließt die Oberfläche und wartet darauf, aber nicht auf einen offenen Dialog.
    pub(crate) fn close(&mut self) {
        if self.orders.send(Order::Close).is_ok() {
            self.closing += 1;
            self.closed();
        }
    }

    /// Ob gerade noch eine Oberfläche aufräumt, ohne zu warten.
    pub(crate) fn is_closing(&self) -> bool {
        self.closing > 0
    }

    /// Ob alles Geschlossene auch aufgeräumt ist, wartet kurz darauf.
    pub(crate) fn closed(&mut self) -> bool {
        while self.closing > 0 {
            match self.answers.recv_timeout(CLOSE) {
                Ok(Answer::Closed) => self.closing -= 1,
                // Die späte Antwort auf ein Öffnen, das schon aufgegeben ist.
                Ok(Answer::Opened(_)) => {}
                Err(_) => return false,
            }
        }
        true
    }
}

fn run(orders: &Receiver<Order>, answers: &Sender<Answer>, signals: &Signals) {
    let mut ui: Option<Ui> = None;
    let mut next_idle = Instant::now();
    loop {
        // Auch zwischen vielen Aufträgen, etwa beim Ziehen am Rand des Fensters.
        if ui.is_some() && Instant::now() >= next_idle {
            next_idle = Instant::now() + PERIOD;
            if ui.as_mut().is_some_and(|ui| !ui.idle()) {
                ui = None;
                signals.raise(&signals.gui_closed);
            }
        }
        let order = if ui.is_some() {
            orders.recv_timeout(next_idle.saturating_duration_since(Instant::now()))
        } else {
            orders.recv().map_err(RecvTimeoutError::from)
        };
        let answer = match order {
            Ok(Order::Open(job, parent, instance)) => {
                let (found, link) = *job;
                // SAFETY: Vertrag von `GtkThread::open`.
                let opened = unsafe { Ui::open(found, link, parent, instance.0) };
                Some(Answer::Opened(opened.map(|new| {
                    let opened = Opened {
                        window: new.embedded().unwrap_or(0),
                        resizable: new.resizable(),
                    };
                    ui = Some(new);
                    opened
                })))
            }
            Ok(Order::Resize(size)) => {
                if let Some(ui) = &mut ui {
                    ui.resized(size);
                }
                None
            }
            Ok(Order::Close) => {
                ui = None;
                Some(Answer::Closed)
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if answer.is_some_and(|a| answers.send(a).is_err()) {
            return;
        }
    }
}
