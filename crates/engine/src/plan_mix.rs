//! Live Werte der Plan Spuren (ADR 0019, Nachtrag "Live Mixer der Plan Spuren").
//!
//! Pegel, Pan, Mute und Solo einer Plan Spur kommen als Startwerte mit dem Plan. Der Befehl
//! `Command::SetPlanTrack` aendert sie live, ohne neuen Plan, mit den Rampen aus
//! `PARAM_RAMP_MS`.
//!
//! **Regel beim Tausch.** Live Werte schreibt die Engine in die Spuren des aktuellen Plans. Ein
//! neuer Plan bringt seine eigenen Startwerte mit und ersetzt sie, die Fader fahren per Rampe
//! dorthin. Das Modell bleibt so die einzige Wahrheit: die app baut jeden Plan aus dem aktuellen
//! Modell und traegt Live Werte auch in einen Plan ein, der noch auf die Engine wartet.
//!
//! **Mischung.** Jede Plan Spur bis [`PLAN_MIX_TRACKS`] hat einen Bus. Ihre Bereiche (mit Pegel
//! des Bereichs und Ueberblendung) und ihr Instrument mischen dort hinein, der Bus laeuft ueber den
//! Fader der Spur (Pegel, Pan mit gleicher Leistung, Mute, Solo) in die Summe vor dem Master. Nach
//! dem Fader misst das Meter der Spur. Spuren dahinter mischen wie vorher mit den festen Werten
//! ihres Plans direkt in die Summe, ohne Meter.
//!
//! **Inserts.** Es gibt [`PLAN_MIX_TRACKS`] Insert Ketten. Welche eine Spur nimmt, steht in
//! `PlanTrack::inserts`, die Nummer vergibt die app je Spur und nicht je Index: zieht ein neuer
//! Plan eine Spur an einen anderen Index, nimmt sie dieselbe Kette mit, Fahnen und Parameter
//! bleiben. Der Bus laeuft vor dem Fader durch die Kette (Pre Fader, wie beim Testmuster). Eine
//! Kette mit Effekt laeuft auch, wenn der Bus im Stueck kein Signal bekommt (mit Stille), so
//! klingen Hall und Delay nach dem Clip aus. Eine leere oder ganz umgangene Kette laeuft nicht,
//! der Bus bleibt bitgleich. Eine Fahne, die verklungen ist (der Bus ohne Signal und der Ausgang
//! der Kette laenger als ihre Haltezeit unter [`TAIL_FLOOR`], etwa -120 dB), schlaeft: die Kette
//! rechnet nicht mehr, bis ihr Bus wieder Signal bekommt oder ein Befehl sie trifft. So kosten
//! stumme Spuren und der Stop nach dem Ausklingen nichts. Die Haltezeit ist [`TAIL_BASE_MS`] plus
//! die Pausen der arbeitenden Plaetze (`InsertChain::silent_gap_ms`: 2 s je Delay, 200 ms je
//! Hall, 30 ms je Chorus oder Flanger), so geht auch das Echo zweier Delays in Reihe nach einer
//! langen Pause nicht verloren. Berechnet wird sie erst, wenn die Grundzeit um ist. Schlimmster
//! Fall: jede der 64 Ketten mit zehn Delays rechnet nach dem letzten hoerbaren Ausgang noch
//! 20,5 s Stille, mit einem Delay 2,5 s.
//!
//! Beim Einschlafen setzt die Kette ihre Effekte zurueck, sonst laege die Absenkung eines
//! Kompressors noch auf dem naechsten Clip, oder ein Delay mit Mischung 0 braechte beim Aufdrehen
//! seinen alten Puffer zurueck. Huellkurven und Filter sofort (billig), die grossen Puffer von
//! Delay, Hall, Chorus und Flanger spaeter: hoechstens [`BUFFER_RESETS_PER_CHUNK`] Ketten je
//! Stueck, damit 64 gleichzeitig einschlafende Ketten keine Spitze machen, und sofort, falls eine
//! Kette vorher aufwacht. Waehrend eine Fahne ohne Signal im Bus
//! laeuft, zaehlt die Spur als Inhalt, ein Mute in der Fahne faehrt also die Rampe. Instanzen kommen wie bei allen Ketten ueber `InsertTarget::Plan`
//! und den Instanzring.
//!
//! **Ausgang.** Hat eine Spur einen Ausgang (`PlanTrack::output`, ein Bus), geht ihr Signal nach
//! dem Fader nicht in die Summe, sondern in den Bus des Ziels. Die Busse laufen in
//! `Plan::mix_order`, jede Spur vor ihrem Ziel, so summiert ein Bus alle Eingaenge (und seinen
//! eigenen Inhalt), bevor er selbst durch seine Insert Kette und ueber seinen Fader geht, ohne einen Block Verzoegerung. Die
//! Reihenfolge rechnet `Plan::normalize` auf der Sendeseite, [`PlanMixer::begin`] kopiert sie
//! nur in feste Puffer. Solo folgt dem Weg: eine Spur ist auch hoerbar, wenn ein Solo auf einer
//! Spur liegt, die in sie ausgibt (der Bus einer Solo Spur), oder auf einem Bus, in den sie
//! ausgibt (die Quellen eines Solo Busses). Mute eines Busses macht alle seine Eingaenge stumm.

//!
//! **Sends (ADR 0046).** Ein Send mischt einen Abgriff der Spur mit Pegel und Balance in den Bus
//! seines Ziels. Die Balance ist kein Pan mit gleicher Leistung: die Mitte laesst beide Seiten
//! bitgleich, ein Ausschlag daempft nur die Gegenseite. Beide Faktoren laufen als Rampe.
//!
//! **Latenzausgleich (ADR 0055).** Verzoegert eine Insert Kette (Limiter, Rauschunterdrueckung),
//! verzoegert der Mixer die anderen Wege so, dass an jedem Bus, jedem Send Ziel und in der Summe
//! alle Signale gleich alt ankommen, siehe `delay_comp`. Ohne latente Effekte geht alles den Weg
//! oben, bitgleich. Automation wirkt an ihrer Stelle im Weg und wird nicht mit verschoben.
//!
//! **Automation (ADR 0040, Schritte 2 und 3).** Eine Lane im Plan (`Plan::lanes`) ersetzt den
//! festen Wert ihres Ziels, solange sie Punkte hat. [`PlanMixer::begin_at`] wertet sie am Anfang
//! und am Ende des Stuecks aus (Cursor je Lane in einem beim Anlegen reservierten Feld, bei Seek,
//! Schleife und Plan Wechsel Binaersuche):
//!
//! * **Pegel und Pan** der Spur: der Fader laeuft **linear** vom aktuellen Wert zum Endwert ueber
//!   das Stueck (hoechstens `NOTE_BLOCK` Frames, rund 5 ms), statt ueber die feste Rampe
//!   `PARAM_RAMP_MS`. Mute und Solo wirken dann ueber ein eigenes Tor (Rampe ueber
//!   `PARAM_RAMP_MS`), nicht ueber den Verlauf des Stuecks.
//! * **Mute** (Stufen): die Lane ersetzt `PlanTrack::mute`, Solo bleibt. Die Wiedergabe teilt das
//!   Stueck an jedem Punkt ([`PlanMixer::next_step`]), die Stufe beginnt auf ihrem Sample, danach
//!   laeuft die Rampe von `PARAM_RAMP_MS`. Stufen dichter als `LANE_MIN_STEP_FRAMES` fasst die
//!   Wiedergabe zusammen (Issue #304, ADR 0040).
//! * **Sends**: der Pegel (dB am Ende des Stuecks) geht an die Rampe des Send Platzes.
//! * **Insert Parameter** der Plan Spuren (ueber `PlanTrack::inserts`) und des Masters: ein
//!   Zielwert je Stueck an `InsertChain::set_param`, die Effekte glaetten selbst (`rustdaw_dsp`).
//!   Gleiche Werte werden nicht noch einmal gesendet ([`PlanMixer::invalidate_lanes`] leert den
//!   Merker nach jedem Befehl an eine Kette und jedem Planwechsel).
//! * **Master Lautstaerke**: [`PlanMixer::master_gain_end`], die Engine laesst ihre Master Stufe
//!   dorthin laufen.
//!
//! `Hold` Abschnitte teilen das Stueck ebenfalls an der Stufe, der Endwert eines Stuecks vor einer
//! Stufe ist noch der alte Wert (`lane_value_before`).
//!
//! **Override (ADR 0040, Schritt 4).** `Command::SetLaneOverride` schaltet eine Lane (Kennung
//! `PlanLane::id`) auf den Live Wert: solange er an ist, ignoriert [`PlanMixer::begin_at`] die
//! Lane, Pegel, Pan, Mute und Sends der Spur folgen `PlanTrack` (`SetPlanTrack`), Insert
//! Parameter den Befehlen an die Kette, der Master dem Fader der Oberflaeche (`SetMasterLive`). Mit `on: false` gleitet
//! der Wert ueber `OVERRIDE_RELEASE_MS` (50 ms) vom Live Wert zur Kurve zurueck: je Stueck wird
//! zwischen beiden gemischt (Pegel, Send und Master in dB, Pan und Insert Parameter in ihrer
//! Einheit), Mute (Stufen) folgt der Lane sofort. Den Zustand haelt ein beim Anlegen reserviertes
//! Feld, **nach Kennung** und nicht nach Index im Plan: ein Planwechsel (andere Reihenfolge der
//! Lanes) aendert nichts am Override. Der Live Wert eines Insert Parameters ist der letzte
//! `SetInsertParam` seit dem Einschalten (die Ketten haben keinen Lesezugriff), fehlt er, springt
//! der Wert zur Kurve (die Effekte glaetten selbst).

use crate::delay_comp::{Compensation, Feed};
use crate::delay_removed::Exit;
use crate::engine::PARAM_RAMP_MS;
use crate::engine::PLAN_FADE_FRAMES;
use crate::external::ExternalInsert;
use crate::external::{ExternalControl, ExternalNote, ExternalTransport};
use crate::guide::GuideView;
use crate::insert::Cables;
use crate::insert::InsertChain;
use crate::insert::InsertKind;
use crate::lane_eval::{lane_value, lane_value_before, next_step};
use crate::meter::{ChunkStats, MeterWriter};
use crate::monitor::{MonitorMask, mask_clear, mask_has, mask_tracks};
use crate::notes::NOTE_BLOCK;
use crate::plan::{
    LANE_MAX_DB, LANE_SILENT_DB, MAX_SENDS, MAX_TRACK_GAIN, PLAN_MAX_CABLES, PLAN_MAX_LANES, Plan,
    PlanInstrument, PlanKey, PlanTap, PlanTarget, PlanTrack,
};
use crate::playback::pan_gains;
use rustdaw_dsp::smooth::{Ramp, ramp_len};
use std::ops::Range;

/// Grundzeit, die eine Fahne ohne Signal im Bus unter [`TAIL_FLOOR`] bleiben muss, bevor ihre
/// Kette schlaeft. Dazu kommen die Pausen der Plaetze (siehe Moduldoku).
pub const TAIL_BASE_MS: f32 = 500.0;

/// So viele Ketten loeschen je Stueck die Puffer ihrer Delays und Halls nach dem Einschlafen.
pub const BUFFER_RESETS_PER_CHUNK: usize = 2;

/// Ausgang einer Kette, ab dem eine Fahne als verklungen gilt, etwa -120 dBFS.
pub const TAIL_FLOOR: f32 = 1e-6;

/// Plan Spuren mit eigenem Fader und Meter. Spuren ab diesem Index spielen mit den festen
/// Werten ihres Plans, ohne Rampe und ohne Meter.
///
/// 128 seit Issue #298 (ADR 0053, vorher 64), damit "100 Spuren mit je zwei Effekten" aus der
/// ROADMAP moeglich sind. Alle Tabellen haengen an dieser Konstante, keine nimmt eine feste Breite
/// an (die Maske des Monitorings waechst in Woertern mit). Gerechnet werden nur die Spuren des
/// Plans, siehe `PlanMixer::span`.
pub const PLAN_MIX_TRACKS: usize = 128;

/// Dauer des Rueckgleitens vom Live Wert zur Kurve nach dem Ende eines Overrides, in ms.
pub const OVERRIDE_RELEASE_MS: f32 = 50.0;

/// So oft bekommt ein fremdes Plugin den Wert seiner Lane erneut, auch wenn er gleich bleibt, in
/// ms. Regler im Fenster des Plugins gehen an der Engine vorbei, ohne das bliebe eine
/// Handbewegung unter einer ruhenden Lane fuer immer stehen.
const EXTERNAL_RESEND_MS: f32 = 100.0;

/// Zustand des Overrides einer Lane, nach der Kennung `PlanLane::id`.
#[derive(Clone, Copy, Debug)]
struct LaneOverride {
    id: u32,
    /// An: die Lane schweigt. Aus: der Live Wert gleitet zur Kurve (`weight` faellt auf 0).
    on: bool,
    /// Anteil des Live Werts am Ergebnis, 1 bis 0.
    weight: f32,
    /// Letzter Live Wert eines Insert Parameters (Einheit des Effekts), NaN ohne.
    live: f32,
}

const NO_OVERRIDE: LaneOverride = LaneOverride {
    id: 0,
    on: false,
    weight: 0.0,
    live: f32::NAN,
};

/// Ein Live Wert fuer eine Plan Spur, siehe `Command::SetPlanTrack`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanTrackValue {
    /// Pegel linear, begrenzt auf `0..=MAX_TRACK_GAIN`. Nicht endlich wird ignoriert.
    Gain(f32),
    /// Pan von -1.0 links bis 1.0 rechts. Nicht endlich wird ignoriert.
    Pan(f32),
    /// Stumm.
    Mute(bool),
    /// Solo.
    Solo(bool),
    /// Sendepegel linear des Sends auf dem Platz (0 bis 9), begrenzt auf `0..=MAX_TRACK_GAIN`.
    /// Nicht endlich wird ignoriert, ebenso ein freier oder unbekannter Platz.
    SendLevel(usize, f32),
    /// Balance des Sends auf dem Platz (0 bis 9) von -1.0 links bis 1.0 rechts. Nicht endlich
    /// wird ignoriert, ebenso ein freier oder unbekannter Platz.
    SendPan(usize, f32),
    /// Klang des eingebauten Instruments, `None` fuer die Vorgabe. Klingende Noten laufen weiter.
    Instrument(Option<PlanInstrument>),
}

/// Ziel und Abgriff eines belegten Send Platzes im laufenden Stueck: Index des Ziel Busses und ob
/// vor dem Fader abgegriffen wird.
type SendRoute = Option<(usize, bool)>;

/// Bus, Fader und Messwerte je Plan Spur, gehoert der Wiedergabe (Audio Thread).
///
/// Je Stueck (hoechstens `NOTE_BLOCK` Frames) setzt [`PlanMixer::begin`] die Ziele der Fader aus
/// den Spuren des aktuellen Plans, Bereiche und Instrumente mischen in den Bus ihrer Spur
/// ([`PlanMixer::bus`]), und [`PlanMixer::finish`] fuehrt jeden benutzten Bus ueber seinen Fader
/// in die Summe. Alles wird in [`PlanMixer::new`] angelegt, die anderen Methoden allokieren
/// nicht, sperren nicht und geben nichts frei.
pub(crate) struct PlanMixer {
    /// `PLAN_MIX_TRACKS` Busse zu je `NOTE_BLOCK` Frames hintereinander.
    bus_l: Box<[f32]>,
    bus_r: Box<[f32]>,
    /// Ob der Bus im laufenden Stueck Signal bekommen hat (und damit geleert ist).
    used: Box<[bool]>,
    /// Ob die Spur im laufenden Stueck Inhalt hatte, auch wenn er bei stehendem Fader auf 0 nicht
    /// gemischt wurde ([`PlanMixer::mark_content`]).
    content: Box<[bool]>,
    /// Faktor links und rechts je Spur aus Pegel, Pan, Mute und Solo, als Rampe zum Ziel.
    faders: Box<[(Ramp, Ramp)]>,
    /// Werte nach dem Fader fuer die Meter seit dem letzten [`PlanMixer::commit_meters`].
    stats: Box<[ChunkStats]>,
    /// Insert Ketten, Nummer aus `PlanTrack::inserts`.
    chains: Box<[InsertChain]>,
    /// Kette je Spur (Index im Plan) im laufenden Stueck, aus [`PlanMixer::begin`].
    route: Box<[Option<usize>]>,
    /// Frames, die die Fahne jeder Kette schon ohne Signal im Bus unter `TAIL_FLOOR` liegt.
    quiet: Box<[u32]>,
    /// Ob die Fahne der Kette verklungen ist und die Kette nicht rechnet.
    asleep: Box<[bool]>,
    /// Ob die Kette eingeschlafen ist und ihre grossen Puffer noch geloescht werden muessen.
    stale: Box<[bool]>,
    /// Frames je Millisekunde, fuer die Haltezeit.
    frames_per_ms: f32,
    /// Reihenfolge der Busse im laufenden Stueck, aus `Plan::mix_order`, danach die uebrigen
    /// Busse nach Index. Die ersten `span` Eintraege sind immer eine Anordnung von `0..span`,
    /// dahinter steht Altes.
    order: Box<[usize]>,
    /// Wie viele Spuren das laufende Stueck rechnet: die des Plans (hoechstens
    /// `PLAN_MIX_TRACKS`) und die, die im Stueck davor noch liefen und jetzt einmal aufgeraeumt
    /// werden (Fader auf 0, Meter). Alles dahinter ist aufgeraeumt und kostet nichts, ein Projekt
    /// mit 8 Spuren rechnet 8 Busse und nicht `PLAN_MIX_TRACKS`. [`PlanMixer::bus`] hebt den Wert
    /// fuer einen Bus dahinter (Monitoring auf einer Spur, die der Plan nicht kennt).
    span: usize,
    /// Der Wert, den `span` im naechsten Stueck mindestens hat: die Spuren des Plans, dazu
    /// [`PlanMixer::bus`].
    next_span: usize,
    /// Die Spuren davor koennen noch einen Meter mit Nachklang haben (der RMS gleitet). Hinter
    /// dem Wert ist er auf 0.
    meter_span: usize,
    /// Ob eine Kette zum Loeschen ihrer Puffer ansteht (siehe `stale`), spart den Lauf ueber alle
    /// Ketten in jedem Stueck.
    stale_pending: bool,
    /// Ausgang je Spur im laufenden Stueck, `None` in die Summe.
    output: Box<[Option<usize>]>,
    /// Ob die Spur selbst Solo hat oder eine Solo Spur in sie ausgibt (Puffer fuer
    /// [`PlanMixer::begin`]).
    soloed: Box<[bool]>,
    /// Ob die Spur selbst Solo hat oder in einen Solo Bus ausgibt (Puffer fuer
    /// [`PlanMixer::begin`]).
    feeds_solo: Box<[bool]>,
    /// Sends je Spur im laufenden Stueck, `MAX_SENDS` Plaetze hintereinander, aus
    /// [`PlanMixer::begin`].
    send_to: Box<[SendRoute]>,
    /// Faktor links und rechts je Send Platz (Pegel und Balance) als Rampe, auf 0 bei Mute, Solo
    /// anderswo oder freiem Platz.
    send_ramps: Box<[(Ramp, Ramp)]>,
    /// Cursor je Lane des Plans (Index im Feld `Plan::lanes`), siehe `lane_eval`.
    lane_cursor: Box<[usize]>,
    /// Pegel Lane je Spur im laufenden Stueck: dB am Anfang und am Ende des Stuecks.
    lane_gain: Box<[Option<(f32, f32)>]>,
    /// Pan Lane je Spur im laufenden Stueck: Pan am Anfang und am Ende des Stuecks.
    lane_pan: Box<[Option<(f32, f32)>]>,
    /// Fader Verlauf je Spur im laufenden Stueck, wenn eine Lane sie fuehrt: Faktor links und
    /// rechts am Anfang und am Ende (ohne Mute und Solo, das macht `gates`).
    sweep: Box<[Option<Sweep>]>,
    /// Tor je Spur (1 hoerbar, 0 stumm) als Rampe ueber `PARAM_RAMP_MS`: gilt nur, solange eine
    /// Lane die Spur fuehrt (`sweep`), sonst steckt Mute und Solo im Fader und das Tor folgt nur.
    gates: Box<[Ramp]>,
    /// Laenge der Rampen in Frames.
    ramp_len: u32,
    /// Mute Lane je Spur im laufenden Stueck: stumm oder nicht.
    lane_mute: Box<[Option<bool>]>,
    /// Pegel Lane je Send Platz (`MAX_SENDS` je Spur hintereinander) im laufenden Stueck: dB am
    /// Anfang und am Ende des Stuecks.
    lane_send: Box<[Option<(f32, f32)>]>,
    /// Master Lautstaerke Lane im laufenden Stueck: dB am Anfang und am Ende.
    master_gain: Option<(f32, f32)>,
    /// Fader der Oberflaeche fuer den Master (linear, 0 bis 2), Live Wert der Master Lane, siehe
    /// [`PlanMixer::set_master_live`]. Ohne Lane im Plan ohne Wirkung (dann wirkt der Fader in
    /// der Bruecke).
    master_live: f32,
    /// Letzter an einen Effekt gesendeter Wert je Lane (Index im Feld `Plan::lanes`), NaN fuer
    /// "noch keiner". Spart gleiche `set_param` Aufrufe, [`PlanMixer::invalidate_lanes`] leert es.
    lane_last: Box<[f32]>,
    /// Overrides nach Kennung der Lane, die ersten `override_len` Eintraege gelten.
    overrides: Box<[LaneOverride]>,
    override_len: usize,
    /// Laenge des Rueckgleitens in Frames (mindestens 1).
    release_frames: f32,
    /// Abstand, in dem fremde Plugins ihre Werte erneut bekommen, und was davon uebrig ist.
    resend_frames: usize,
    resend_left: usize,
    /// Schluessel und Abgriffe des laufenden Stuecks, aus dem Plan.
    cables: PlanCables,
    /// Verzoegerungen des Latenzausgleichs.
    comp: Compensation,
    /// Stand von `faders`, `send_ramps` und `content` vor dem Umlegen nach einem Planwechsel.
    faders_was: Box<[(Ramp, Ramp)]>,
    send_ramps_was: Box<[(Ramp, Ramp)]>,
    content_was: Box<[bool]>,
    sweep_was: Box<[Option<Sweep>]>,
    gates_was: Box<[Ramp]>,
    /// Ob gerade die Ausblendung eines alten Plans mischt, siehe [`PlanMixer::mix_old_plan`].
    old_plan: bool,
    /// Ob Plan oder Ketten sich geaendert haben und [`PlanMixer::update_latency`] neu rechnen muss.
    latency_dirty: bool,
    /// Ob eine Kette auf das Umschalten einer Latenz warten kann.
    switching: bool,
    /// Spuren, die in diesem Stueck den Eingang mithoeren.
    monitored: MonitorMask,
    /// Davon die, auf denen nur der Eingang klingt und kein Clip.
    sung: MonitorMask,
}

/// Linearer Verlauf der Fader Faktoren ueber ein Stueck.
#[derive(Clone, Copy)]
struct Sweep {
    left: (f32, f32),
    right: (f32, f32),
}

impl PlanMixer {
    /// Legt Busse, Fader und Messwerte an, ausserhalb des Audio Threads.
    pub(crate) fn new(sample_rate: f32) -> Self {
        let ramp = ramp_len(PARAM_RAMP_MS / 1000.0, sample_rate);
        Self {
            bus_l: vec![0.0; PLAN_MIX_TRACKS * NOTE_BLOCK].into_boxed_slice(),
            bus_r: vec![0.0; PLAN_MIX_TRACKS * NOTE_BLOCK].into_boxed_slice(),
            used: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            content: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            faders: vec![(Ramp::new(0.0, ramp), Ramp::new(0.0, ramp)); PLAN_MIX_TRACKS]
                .into_boxed_slice(),
            stats: vec![ChunkStats::default(); PLAN_MIX_TRACKS].into_boxed_slice(),
            chains: (0..PLAN_MIX_TRACKS)
                .map(|_| InsertChain::new(sample_rate))
                .collect(),
            route: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            quiet: vec![0; PLAN_MIX_TRACKS].into_boxed_slice(),
            asleep: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            stale: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            frames_per_ms: ramp_frames_per_ms(sample_rate),
            order: (0..PLAN_MIX_TRACKS).collect(),
            span: 0,
            next_span: 0,
            meter_span: 0,
            stale_pending: false,
            output: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            soloed: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            feeds_solo: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            send_to: vec![None; PLAN_MIX_TRACKS * MAX_SENDS].into_boxed_slice(),
            send_ramps: vec![
                (Ramp::new(0.0, ramp), Ramp::new(0.0, ramp));
                PLAN_MIX_TRACKS * MAX_SENDS
            ]
            .into_boxed_slice(),
            lane_cursor: vec![0; PLAN_MAX_LANES].into_boxed_slice(),
            lane_gain: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            lane_pan: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            sweep: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            gates: vec![Ramp::new(1.0, ramp); PLAN_MIX_TRACKS].into_boxed_slice(),
            ramp_len: ramp,
            lane_mute: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            lane_send: vec![None; PLAN_MIX_TRACKS * MAX_SENDS].into_boxed_slice(),
            master_gain: None,
            master_live: 1.0,
            lane_last: vec![f32::NAN; PLAN_MAX_LANES].into_boxed_slice(),
            overrides: vec![NO_OVERRIDE; PLAN_MAX_LANES].into_boxed_slice(),
            override_len: 0,
            release_frames: (OVERRIDE_RELEASE_MS * ramp_frames_per_ms(sample_rate)).max(1.0),
            resend_frames: (EXTERNAL_RESEND_MS * ramp_frames_per_ms(sample_rate)) as usize,
            resend_left: 0,
            cables: PlanCables::new(),
            comp: Compensation::new(ramp),
            old_plan: false,
            latency_dirty: true,
            switching: false,
            monitored: MonitorMask::default(),
            sung: MonitorMask::default(),
            faders_was: vec![(Ramp::new(0.0, ramp), Ramp::new(0.0, ramp)); PLAN_MIX_TRACKS]
                .into_boxed_slice(),
            send_ramps_was: vec![
                (Ramp::new(0.0, ramp), Ramp::new(0.0, ramp));
                PLAN_MIX_TRACKS * MAX_SENDS
            ]
            .into_boxed_slice(),
            content_was: vec![false; PLAN_MIX_TRACKS].into_boxed_slice(),
            sweep_was: vec![None; PLAN_MIX_TRACKS].into_boxed_slice(),
            gates_was: vec![Ramp::new(1.0, ramp); PLAN_MIX_TRACKS].into_boxed_slice(),
        }
    }

    /// Setzt den Fader der Oberflaeche fuer den Master (linear, begrenzt auf 0 bis 2, nicht
    /// endlich wird ignoriert). Er ist der Live Wert der Master Lane: bei Override gilt er statt
    /// der Lane, beim Rueckgleiten ist er der Ausgangspunkt.
    pub(crate) fn set_master_live(&mut self, gain: f32) {
        if gain.is_finite() {
            self.master_live = gain.clamp(0.0, MASTER_MAX_GAIN);
        }
    }

    /// Schaltet den Override der Lane `id` ein oder aus. Aus gleitet zur Kurve (siehe
    /// Moduldoku), eine Lane ohne Override bleibt unberuehrt. Sind alle `PLAN_MAX_LANES` Plaetze
    /// belegt, bleibt ein neuer Override ohne Wirkung.
    pub(crate) fn set_override(&mut self, id: u32, on: bool) {
        let len = self.override_len;
        let found = self
            .overrides
            .get(..len)
            .and_then(|o| o.iter().position(|e| e.id == id));
        match (found, on) {
            (Some(i), _) => {
                if let Some(e) = self.overrides.get_mut(i) {
                    e.on = on;
                    if on {
                        e.weight = 1.0;
                    }
                }
            }
            (None, true) => {
                if let Some(slot) = self.overrides.get_mut(len) {
                    *slot = LaneOverride {
                        id,
                        on: true,
                        weight: 1.0,
                        live: f32::NAN,
                    };
                    self.override_len = len + 1;
                }
            }
            (None, false) => {}
        }
    }

    /// Merkt den Live Wert eines Insert Parameters fuer alle Lanes mit Override, die genau ihn
    /// fuehren. `chain` ist die Nummer der Plan Kette (`PlanTrack::inserts`), `None` der Master.
    pub(crate) fn note_insert_value(
        &mut self,
        plan: &Plan,
        (chain, slot, param): (Option<usize>, u8, u8),
        value: f32,
    ) {
        if self.override_len == 0 || !value.is_finite() {
            return;
        }
        for lane in plan.lanes.iter().take(PLAN_MAX_LANES) {
            let hit = match lane.target {
                PlanTarget::Insert {
                    track,
                    slot: s,
                    param: p,
                    ..
                } => {
                    s == slot
                        && p == param
                        && chain.is_some()
                        && plan.tracks.get(track).and_then(|t| t.inserts) == chain
                }
                PlanTarget::MasterInsert {
                    slot: s, param: p, ..
                } => s == slot && p == param && chain.is_none(),
                _ => false,
            };
            if hit
                && let Some(e) = self
                    .overrides
                    .get_mut(..self.override_len)
                    .and_then(|o| o.iter_mut().find(|e| e.id == lane.id))
            {
                e.live = value;
            }
        }
    }

    /// Schiebt das Rueckgleiten um `frames` weiter und entfernt fertige Overrides.
    fn advance_overrides(&mut self, frames: usize) {
        let step = frames as f32 / self.release_frames;
        let mut i = 0;
        while i < self.override_len {
            let done = self.overrides.get_mut(i).is_some_and(|e| {
                if !e.on {
                    e.weight -= step;
                }
                !e.on && e.weight <= 0.0
            });
            if done {
                self.override_len -= 1;
                if let Some(last) = self.overrides.get(self.override_len).copied()
                    && let Some(slot) = self.overrides.get_mut(i)
                {
                    *slot = last;
                }
            } else {
                i += 1;
            }
        }
    }

    /// Wertet die Lanes von `plan` fuer das Stueck `[pos, pos + frames)` aus und legt je Ziel
    /// Anfangs und Endwert ab. Ohne Lanes oder bei fremder Rate (`at` ist `None`) bleiben alle
    /// Felder leer und die Spuren gelten mit ihren festen Werten.
    ///
    /// Insert Parameter gehen mit dem Wert am Ende des Stuecks an `set_param` der Kette (die
    /// Effekte glaetten selbst), Plan Spuren ueber ihre Kette (`PlanTrack::inserts`), der Master
    /// ueber `master`. Eine Stufe (`Hold`, Mute) liegt immer an einer Stuecksgrenze, siehe
    /// [`PlanMixer::next_step`], der Endwert eines Stuecks vor einer Stufe ist noch der alte.
    fn eval_lanes(
        &mut self,
        plan: &Plan,
        at: Option<(u64, u64)>,
        chunk: usize,
        mut master: Option<&mut InsertChain>,
    ) {
        let span = self.span;
        clear(&mut self.lane_gain, span);
        clear(&mut self.lane_pan, span);
        clear(&mut self.lane_mute, span);
        clear(&mut self.lane_send, span * MAX_SENDS);
        self.master_gain = None;
        let Some((pos, frames)) = at else {
            self.advance_overrides(chunk);
            self.resend_left = 0;
            return;
        };
        let resend = self.resend_left == 0;
        self.resend_left = if resend {
            self.resend_frames
        } else {
            self.resend_left.saturating_sub(chunk)
        };
        let end = pos.saturating_add(frames);
        // Anteil des Live Werts am Anfang und am Ende dieses Stuecks beim Rueckgleiten.
        let step = chunk as f32 / self.release_frames;
        for ((lane, cursor), last) in plan
            .lanes
            .iter()
            .zip(self.lane_cursor.iter_mut())
            .zip(self.lane_last.iter_mut())
            .take(PLAN_MAX_LANES)
        {
            let external = matches!(
                lane.target,
                PlanTarget::External { .. } | PlanTarget::MasterExternal { .. }
            );
            if resend && external {
                *last = f32::NAN;
            }
            // Override: an heisst die Lane schweigt, der Live Wert gilt. Beim Master ist der Live
            // Wert der Fader der Oberflaeche (`master_live`): die Lane laeuft dann mit Gewicht 1
            // weiter, damit der Fader in der Engine wirkt und die Bruecke auf 1,0 stehen kann.
            let release = match self
                .overrides
                .get(..self.override_len)
                .and_then(|o| o.iter().find(|e| e.id == lane.id))
            {
                Some(e) if e.on && !matches!(lane.target, PlanTarget::MasterVolume) => {
                    if external {
                        *last = f32::NAN;
                    }
                    continue;
                }
                Some(e) if e.on => Some(Release {
                    w: (1.0, 1.0),
                    live: e.live,
                }),
                Some(e) => Some(Release {
                    w: (e.weight.clamp(0.0, 1.0), (e.weight - step).clamp(0.0, 1.0)),
                    live: e.live,
                }),
                None => None,
            };
            let Some(v0) = lane_value(&lane.points, cursor, pos) else {
                continue;
            };
            let v1 = if end == pos {
                v0
            } else {
                lane_value_before(&lane.points, cursor, end).unwrap_or(v0)
            };
            let track_of = |t: usize| plan.tracks.get(t);
            match lane.target {
                PlanTarget::TrackVolume(t) => {
                    let live = track_of(t).map_or(LANE_SILENT_DB, |t| gain_db(t.gain));
                    set_first(
                        self.lane_gain.get_mut(t),
                        release.map_or((v0, v1), |r| r.mix((v0, v1), live)),
                    );
                }
                PlanTarget::TrackPan(t) => {
                    let live = track_of(t).map_or(0.0, |t| t.pan);
                    set_first(
                        self.lane_pan.get_mut(t),
                        release.map_or((v0, v1), |r| r.mix((v0, v1), live)),
                    );
                }
                // Stufen gleiten nicht: nach dem Override gilt die Lane sofort.
                PlanTarget::TrackMute(t) => set_first(self.lane_mute.get_mut(t), v0 >= 0.5),
                PlanTarget::Send { track, slot } => {
                    let index = track
                        .checked_mul(MAX_SENDS)
                        .and_then(|i| i.checked_add(usize::from(slot)));
                    let live = track_of(track)
                        .and_then(|t| t.sends.get(usize::from(slot)).copied().flatten())
                        .map_or(LANE_SILENT_DB, |s| gain_db(s.level));
                    set_first(
                        index.and_then(|i| self.lane_send.get_mut(i)),
                        release.map_or((v0, v1), |r| r.mix((v0, v1), live)),
                    );
                }
                // Der Live Wert des Masters ist der Fader der Oberflaeche (`master_live`, als
                // Faktor gegen die feste Stufe), in dB wie die Lane.
                PlanTarget::MasterVolume => set_first(
                    Some(&mut self.master_gain),
                    release.map_or((v0, v1), |r| r.mix((v0, v1), gain_db(self.master_live))),
                ),
                PlanTarget::Insert {
                    track,
                    slot,
                    param,
                    kind,
                } => {
                    let chain = plan
                        .tracks
                        .get(track)
                        .and_then(|t| t.inserts)
                        .and_then(|c| self.chains.get_mut(c));
                    if let (Some(chain), Some(scale)) = (chain, lane.scale.as_ref()) {
                        let value = release.map_or(scale.value(v1), |r| r.insert(scale.value(v1)));
                        push_param(chain, last, (slot, param, kind), value);
                    }
                }
                PlanTarget::MasterInsert { slot, param, kind } => {
                    if let (Some(chain), Some(scale)) = (master.as_deref_mut(), lane.scale.as_ref())
                    {
                        let value = release.map_or(scale.value(v1), |r| r.insert(scale.value(v1)));
                        push_param(chain, last, (slot, param, kind), value);
                    }
                }
                // Der Live Wert eines Plugins gehoert dem Plugin, die Engine kennt ihn nicht. Nach
                // dem Override gilt deshalb sofort die Lane.
                PlanTarget::External { track, slot, param } => {
                    let chain = plan
                        .tracks
                        .get(track)
                        .and_then(|t| t.inserts)
                        .and_then(|c| self.chains.get_mut(c));
                    if let Some(chain) = chain {
                        push_external(chain, last, (slot, param), v1);
                    }
                }
                PlanTarget::MasterExternal { slot, param } => {
                    if let Some(chain) = master.as_deref_mut() {
                        push_external(chain, last, (slot, param), v1);
                    }
                }
            }
        }
        self.advance_overrides(chunk);
    }

    /// Master Lautstaerke der Lane am Ende des Stuecks, linear (hoechstens 2,0), `None` ohne
    /// Lane. Die Engine laesst ihre Master Stufe dorthin laufen.
    pub(crate) fn master_gain_end(&self) -> Option<f32> {
        self.master_gain
            .map(|(_, end)| db_gain(end, MASTER_MAX_GAIN))
    }

    /// Das naechste Sample im Bereich `(pos, limit)`, an dem eine Lane springt (Ende eines
    /// `Hold` Abschnitts, jeder Punkt einer Mute Lane), `None` ohne Stufe. Die Wiedergabe teilt
    /// das Stueck dort, so beginnt die Stufe genau auf dem Sample.
    pub(crate) fn next_step(&self, plan: &Plan, pos: u64, limit: u64) -> Option<u64> {
        let mut found: Option<u64> = None;
        for lane in plan.lanes.iter().take(PLAN_MAX_LANES) {
            let bound = found.unwrap_or(limit);
            if let Some(s) = next_step(&lane.points, pos, bound, lane.target.is_step()) {
                found = Some(found.map_or(s, |f| f.min(s)));
            }
        }
        found
    }

    /// Vergisst die zuletzt an die Effekte gesendeten Werte: die naechste Auswertung sendet
    /// alle Insert Parameter neu. Noetig nach jedem Befehl an eine Kette (er kann einen Wert
    /// oder eine Instanz ersetzt haben) und nach einem Planwechsel (andere Lanes im Feld). Aus
    /// denselben Gruenden gilt danach auch der Latenzausgleich als veraltet.
    pub(crate) fn invalidate_lanes(&mut self) {
        self.lane_last.fill(f32::NAN);
        self.latency_dirty = true;
        self.switching = true;
    }

    /// Schaltet Latenzen um, deren Platz dafuer bereit ist, siehe `InsertChain::commit_switch`.
    pub(crate) fn commit_switches(&mut self) -> bool {
        if !self.switching {
            return false;
        }
        let (mut done, mut waiting) = (false, false);
        for chain in &mut self.chains {
            done |= chain.commit_switch();
            waiting |= chain.is_switching();
        }
        self.switching = waiting;
        self.latency_dirty |= done;
        done
    }

    /// Laengster Weg durch die Spuren in Frames.
    pub(crate) fn longest(&self) -> usize {
        self.comp.longest()
    }

    /// Rechnet den Latenzausgleich neu, wenn sich Plan oder Ketten geaendert haben. Liefert den
    /// laengsten Weg in die Summe in Frames und ob ein Weg nicht ganz ausgeglichen ist.
    pub(crate) fn update_latency(&mut self, plan: &Plan) -> (usize, bool) {
        if std::mem::replace(&mut self.latency_dirty, false) {
            let mut routed = [false; PLAN_MIX_TRACKS];
            for c in plan.tracks.iter().filter_map(|t| t.inserts) {
                if let Some(r) = routed.get_mut(c) {
                    *r = true;
                }
            }
            for (chain, _) in self.chains.iter_mut().zip(routed).filter(|(_, r)| !r) {
                chain.forget_declick();
            }
            let chains = &self.chains;
            let chain = |i: usize| {
                let track = plan.tracks.get(i);
                track.and_then(|t| t.inserts).and_then(|c| chains.get(c))
            };
            self.comp.recompute(
                plan,
                |i| chain(i).map_or(0, InsertChain::latency),
                |i, slot| chain(i).map_or(0, |c| c.latency_through(slot)),
            );
            let comp = &self.comp;
            comp.follow(&mut self.faders, &mut self.faders_was, 1);
            comp.follow(&mut self.send_ramps, &mut self.send_ramps_was, MAX_SENDS);
            comp.follow(&mut self.content, &mut self.content_was, 1);
            comp.follow(&mut self.sweep, &mut self.sweep_was, 1);
            comp.follow(&mut self.gates, &mut self.gates_was, 1);
        }
        (self.comp.longest(), self.comp.saturated())
    }

    /// Uebernimmt Reihenfolge und Ausgaenge aus `plan` und markiert, welche Spuren ueber ihren
    /// Weg an einem Solo haengen. Ein Plan, dessen `mix_order` nicht zu seinen Spuren passt
    /// (nicht normalisiert), laeuft nach Index und ohne Ausgaenge.
    fn wire(&mut self, plan: &Plan) {
        let span = self.span;
        let mixed = plan.tracks.len().min(PLAN_MIX_TRACKS);
        let valid = plan.mix_order.len() == mixed;
        // Ein Ziel hinter den Spuren des Plans gibt es nicht (`Plan::normalize` verwirft es), und
        // sein Bus liefe nicht im Stueck.
        for (i, out) in self.output.iter_mut().enumerate().take(span) {
            *out = plan
                .tracks
                .get(i)
                .and_then(|t| t.output)
                .filter(|&b| valid && b < mixed);
        }
        let mut n = 0;
        if valid {
            for (slot, &i) in self.order.iter_mut().zip(&plan.mix_order) {
                *slot = i;
                n += 1;
            }
        } else {
            for (slot, i) in self.order.iter_mut().zip(0..mixed) {
                *slot = i;
                n += 1;
            }
        }
        for (slot, i) in self.order.iter_mut().skip(n).zip(mixed..span) {
            *slot = i;
        }
        for (i, routes) in self.send_to.chunks_mut(MAX_SENDS).enumerate().take(span) {
            for (k, route) in routes.iter_mut().enumerate() {
                *route = plan
                    .tracks
                    .get(i)
                    .and_then(|t| t.sends.get(k).copied().flatten())
                    .filter(|s| valid && s.target < mixed)
                    .map(|s| (s.target, s.pre_fader));
            }
        }
        // Solo entlang des Weges. Vorwaerts (jede Spur vor ihrem Ziel): der Bus einer Solo Spur
        // haengt am Solo. Rueckwaerts (jeder Bus vor seinen Quellen): die Quellen eines Solo
        // Busses haengen am Solo. Zwei Puffer, damit ein Bus mit einer Solo Quelle nicht auch
        // seine anderen Quellen hoerbar macht.
        for (i, (up, down)) in self
            .soloed
            .iter_mut()
            .zip(self.feeds_solo.iter_mut())
            .enumerate()
            .take(span)
        {
            let solo = plan.tracks.get(i).is_some_and(|t| t.solo);
            *up = solo;
            *down = solo;
        }
        for k in 0..span {
            let Some(&i) = self.order.get(k) else { break };
            if let (Some(true), Some(Some(b))) =
                (self.soloed.get(i).copied(), self.output.get(i).copied())
                && let Some(up) = self.soloed.get_mut(b)
            {
                *up = true;
            }
            // Ein Send haelt sein Ziel hoerbar, wie ein Ausgang (ADR 0046).
            if self.soloed.get(i).copied() == Some(true) {
                for b in self.sends_of(i).into_iter().flatten().map(|(b, _)| b) {
                    if let Some(up) = self.soloed.get_mut(b) {
                        *up = true;
                    }
                }
                // Ein weiterer Ausgang auch. Rueckwaerts nicht: Solo auf dem Ziel macht den Haupt
                // Ausgang des Plugins nicht hoerbar.
                for tap in plan.taps.iter().filter(|t| valid && t.track == i) {
                    if let Some(up) = self.soloed.get_mut(tap.target) {
                        *up = true;
                    }
                }
            }
        }
        for k in (0..span).rev() {
            let Some(&i) = self.order.get(k) else {
                continue;
            };
            let Some(Some(b)) = self.output.get(i).copied() else {
                // Ohne Ausgang zaehlen noch die Sends.
                if self
                    .sends_of(i)
                    .into_iter()
                    .flatten()
                    .any(|(b, _)| self.feeds_solo.get(b).copied() == Some(true))
                    && let Some(down) = self.feeds_solo.get_mut(i)
                {
                    *down = true;
                }
                continue;
            };
            if (self.feeds_solo.get(b).copied() == Some(true)
                || self
                    .sends_of(i)
                    .into_iter()
                    .flatten()
                    .any(|(b, _)| self.feeds_solo.get(b).copied() == Some(true)))
                && let Some(down) = self.feeds_solo.get_mut(i)
            {
                *down = true;
            }
        }
    }

    /// Die Send Plaetze der Spur im laufenden Stueck, leere als `None`.
    fn sends_of(&self, track: usize) -> [SendRoute; MAX_SENDS] {
        let mut out = [None; MAX_SENDS];
        if let Some(routes) = self.send_to.get(track * MAX_SENDS..(track + 1) * MAX_SENDS) {
            out.copy_from_slice(routes);
        }
        out
    }

    /// Insert Kette mit der Nummer `chain`, `None` ab `PLAN_MIX_TRACKS`.
    pub(crate) fn chain(&self, chain: usize) -> Option<&InsertChain> {
        self.chains.get(chain)
    }

    /// Alle Ketten, ohne sie zu wecken.
    pub(crate) fn chains_mut(&mut self) -> impl Iterator<Item = &mut InsertChain> {
        self.chains.iter_mut()
    }

    /// Wie [`PlanMixer::chain`], veraenderlich. Weckt die Kette: jeder Befehl (Art, Parameter,
    /// Bypass) kann ihren Ausgang aendern.
    pub(crate) fn chain_mut(&mut self, chain: usize) -> Option<&mut InsertChain> {
        self.invalidate_lanes();
        self.wake(chain);
        self.chains.get_mut(chain)
    }

    fn wake(&mut self, chain: usize) {
        if let (Some(ch), Some(asleep), Some(quiet), Some(stale)) = (
            self.chains.get_mut(chain),
            self.asleep.get_mut(chain),
            self.quiet.get_mut(chain),
            self.stale.get_mut(chain),
        ) {
            wake(ch, asleep, quiet, stale);
        }
    }

    /// Ob die Kette rechnet: ein Effekt arbeitet und ihre Fahne schlaeft nicht.
    pub(crate) fn running(&self, chain: usize) -> bool {
        self.chains.get(chain).is_some_and(|c| !c.is_idle())
            && self.asleep.get(chain).is_some_and(|a| !a)
    }

    /// Beginnt ein Stueck: die Fader zielen auf die Werte der Spuren von `plan` (Startwerte des
    /// Plans mit allen Live Werten seither), Spuren, die der Plan nicht kennt, auf 0. Ein Fader,
    /// dessen Spur im letzten Stueck keinen Inhalt hatte, springt auf das Ziel, so beginnt ein
    /// Bereich oder eine Note sofort mit dem vollen Pegel. Lief Inhalt nur ungemischt (Fader auf
    /// 0, etwa stumm), faehrt die Rampe, das Einschalten knackt nicht. Danach gelten alle Busse
    /// als leer.
    #[cfg(test)]
    pub(crate) fn begin(&mut self, plan: &Plan) {
        self.begin_at(plan, None, 0, None);
    }

    /// Wie [`PlanMixer::begin`], dazu die Automation: `at` ist Beginn und Laenge des Stuecks in
    /// Samples des Plans (Laenge 0, wenn die Position steht), `None` ohne Lanes (fremde Rate).
    /// `chunk` ist die Laenge des Stuecks in Frames (auch bei stehender Position, das Rueckgleiten
    /// eines Overrides laeuft in Echtzeit). `master` ist die Insert Kette des Masters fuer dessen
    /// Parameter Lanes.
    pub(crate) fn begin_at(
        &mut self,
        plan: &Plan,
        at: Option<(u64, u64)>,
        chunk: usize,
        master: Option<&mut InsertChain>,
    ) {
        // Die Spuren des Plans, dazu die des Stuecks davor, die nicht mehr im Plan sind: sie
        // werden einmal aufgeraeumt (Fader und Sends auf 0, Meter), danach kosten sie nichts.
        let span = plan.tracks.len().min(PLAN_MIX_TRACKS);
        self.span = span.max(self.next_span);
        self.next_span = span;
        let span = self.span;
        let mut master = master;
        self.eval_lanes(plan, at, chunk, master.as_deref_mut());
        self.set_transport(plan, at, master);
        let solo = plan.tracks.iter().any(|t| t.solo);
        for (i, route) in self.route.iter_mut().enumerate().take(span) {
            *route = plan.tracks.get(i).and_then(|t| t.inserts);
        }
        self.wire(plan);
        self.cables.begin(plan);
        for (i, ((fl, fr), &had_content)) in self
            .faders
            .iter_mut()
            .zip(self.content.iter())
            .enumerate()
            .take(span)
        {
            // Eine geloeschte Spur, die noch ausspielt, behaelt Fader und Sends.
            if self.comp.is_removed(i) {
                continue;
            }
            let on_solo_path = self.soloed.get(i).copied() == Some(true)
                || self.feeds_solo.get(i).copied() == Some(true);
            // Eine Mute Lane ersetzt das feste Mute der Spur, Solo bleibt.
            let lane_mute = self.lane_mute.get(i).copied().flatten();
            let audible = plan
                .tracks
                .get(i)
                .is_some_and(|t| !lane_mute.unwrap_or(t.mute) && (!solo || on_solo_path));
            let lanes = (
                self.lane_gain.get(i).copied().flatten(),
                self.lane_pan.get(i).copied().flatten(),
            );
            let was_sweep = self.sweep.get(i).is_some_and(Option::is_some);
            let mut sweep = None;
            let (gl, gr) = match plan.tracks.get(i) {
                // Eine Lane fuehrt die Spur: der Fader laeuft ueber das Stueck vom Stand zum
                // Endwert der Lane. Mute und Solo wirken ueber das Tor, nicht ueber den Fader,
                // sonst spraenge ein kurzes Stueck (Stufe kurz vor dem Blockende) hart.
                Some(t) if lanes != (None, None) => {
                    let (first, end) = lane_factors(t, lanes.0, lanes.1);
                    // Anfang: wo der Fader steht. Hatte die Spur im letzten Stueck keinen
                    // Inhalt, springt er auf den Wert der Lane (wie bei den festen Werten).
                    let start = if had_content {
                        (fl.get(), fr.get())
                    } else {
                        first
                    };
                    sweep = Some(Sweep {
                        left: (start.0, end.0),
                        right: (start.1, end.1),
                    });
                    end
                }
                Some(t) if audible => pan_gains(t.pan, t.gain),
                _ => (0.0, 0.0),
            };
            if let Some(gate) = self.gates.get_mut(i) {
                if was_sweep && sweep.is_none() {
                    // Die Lane endet: der Fader uebernimmt das Tor, sonst spraenge er von stumm
                    // auf den Wert der Spur.
                    let g = gate.get();
                    *fl = Ramp::new(fl.get() * g, self.ramp_len);
                    *fr = Ramp::new(fr.get() * g, self.ramp_len);
                }
                gate.set_target(if audible { 1.0 } else { 0.0 });
                // Ohne Lane steckt Mute und Solo im Fader, das Tor folgt nur.
                if sweep.is_none() || !had_content {
                    gate.snap();
                }
            }
            if let Some(slot) = self.sweep.get_mut(i) {
                *slot = sweep;
            }
            fl.set_target(gl);
            fr.set_target(gr);
            if !had_content {
                fl.snap();
                fr.snap();
            }
            // Sends folgen Mute und Solo der Spur, auch vor dem Fader (ADR 0046).
            let at = i * MAX_SENDS;
            let (Some(routes), Some(ramps)) = (
                self.send_to.get(at..at + MAX_SENDS),
                self.send_ramps.get_mut(at..at + MAX_SENDS),
            ) else {
                continue;
            };
            for (k, (route, (left, right))) in routes.iter().zip(ramps.iter_mut()).enumerate() {
                // Eine Pegel Lane ersetzt den Pegel des Sends (Ziel am Ende des Stuecks, die
                // Rampe glaettet), ein freier Platz bleibt still.
                let send = plan
                    .tracks
                    .get(i)
                    .and_then(|t| t.sends.get(k).copied().flatten());
                let level = match (self.lane_send.get(at + k).copied().flatten(), send) {
                    (Some((_, end)), Some(_)) => db_gain(end, MAX_TRACK_GAIN),
                    (_, Some(s)) => s.level,
                    (_, None) => 0.0,
                };
                let level = if route.is_some() && audible {
                    level
                } else {
                    0.0
                };
                let (gl, gr) = balance_gains(send.map_or(0.0, |s| s.pan), level);
                left.set_target(gl);
                right.set_target(gr);
                if !had_content {
                    left.snap();
                    right.snap();
                }
            }
        }
        clear(&mut self.used, span);
        clear(&mut self.content, span);
    }

    /// Reicht Position und Tempo an die fremden Instanzen der Ketten (`external`).
    fn set_transport(
        &mut self,
        plan: &Plan,
        at: Option<(u64, u64)>,
        master: Option<&mut InsertChain>,
    ) {
        let transport = || {
            let (pos, frames) = at.unwrap_or_default();
            let (ticks, samples_per_tick) = plan.tempo.at_sample(pos);
            ExternalTransport {
                playing: frames > 0,
                ticks,
                samples_per_tick,
                seconds: pos as f64 / f64::from(plan.sample_rate.max(1)),
            }
        };
        for chain in plan.tracks.iter().filter_map(|t| t.inserts) {
            if let Some(chain) = self.chains.get_mut(chain) {
                chain.set_transport(transport);
            }
        }
        if let Some(master) = master {
            master.set_transport(transport);
        }
    }

    /// Gibt eine Note an das fremde Instrument in der Kette der Spur. `false`, wenn sie keines
    /// hat. Weckt die Kette, sie laeuft danach auch ohne Signal im Bus.
    pub(crate) fn external_note(&mut self, plan: &Plan, track: usize, note: ExternalNote) -> bool {
        let Some(number) = plan.tracks.get(track).and_then(|t| t.inserts) else {
            return false;
        };
        let Some(chain) = self.chains.get(number) else {
            return false;
        };
        if !chain.has_instrument() {
            return false;
        }
        // Erst wecken: das Aufwachen loescht Puffer und haengende Noten.
        self.wake(number);
        self.chains
            .get_mut(number)
            .is_some_and(|c| c.external_note(note))
    }

    /// Gibt einen Regler der Tastatur an das fremde Instrument in der Kette der Spur. Weckt die Kette
    /// wie eine Note, sonst liefe der Ring der Instanz im Schlaf voll.
    pub(crate) fn external_control(&mut self, plan: &Plan, track: usize, control: ExternalControl) {
        let Some(number) = plan.tracks.get(track).and_then(|t| t.inserts) else {
            return;
        };
        if self.chains.get(number).is_some_and(|c| c.has_instrument()) {
            self.wake(number);
            if let Some(chain) = self.chains.get_mut(number) {
                chain.external_control(control);
            }
        }
    }

    /// Laesst die Noten der fremden Instanzen einer Spur los.
    pub(crate) fn external_track_off(&mut self, plan: &Plan, track: usize) {
        let chain = plan.tracks.get(track).and_then(|t| t.inserts);
        if let Some(chain) = chain.and_then(|c| self.chains.get_mut(c)) {
            chain.external_notes_off();
        }
    }

    /// Laesst die Noten aller fremden Instrumente los.
    pub(crate) fn external_notes_off(&mut self) {
        for chain in &mut self.chains {
            chain.external_notes_off();
        }
    }

    /// Solange `on`, meinen [`PlanMixer::bus`], [`PlanMixer::is_silent`] und
    /// [`PlanMixer::mark_content`] die Indizes des Plans davor, siehe `Compensation::moved_to`.
    pub(crate) fn mix_old_plan(&mut self, on: bool) {
        self.old_plan = on;
    }

    fn track_of(&self, track: usize) -> usize {
        if self.old_plan {
            self.comp.moved_to(track)
        } else {
            track
        }
    }

    /// Merkt, dass die Spur im laufenden Stueck Inhalt hat, ohne in ihren Bus zu mischen (der
    /// Fader steht auf 0, siehe [`PlanMixer::is_silent`]).
    pub(crate) fn mark_content(&mut self, track: usize) {
        let track = self.track_of(track);
        if let Some(c) = self.content.get_mut(track) {
            *c = true;
        }
    }

    /// Ob die Spur sicher still ist: ihr Fader steht ohne Rampe auf 0. Dann braucht niemand in
    /// ihren Bus zu mischen.
    ///
    /// Ein Send der Spur, der noch Pegel hat oder ihn gerade abbaut, haelt sie wach: ein Send vor
    /// dem Fader hoert auch bei Fader 0 (ADR 0046).
    pub(crate) fn is_silent(&self, track: usize) -> bool {
        let track = self.track_of(track);
        if self.cables.touch(track) {
            return false;
        }
        let fader_off = self.faders.get(track).is_none_or(|(l, r)| {
            l.is_settled() && r.is_settled() && l.get() == 0.0 && r.get() == 0.0
        });
        fader_off
            && self
                .send_ramps
                .get(track * MAX_SENDS..(track + 1) * MAX_SENDS)
                .is_none_or(|ramps| ramps.iter().all(send_off))
    }

    /// Bus der Spur fuer `n` Frames (hoechstens `NOTE_BLOCK`), beim ersten Zugriff im Stueck
    /// geleert. `None` fuer Spuren ab `PLAN_MIX_TRACKS`.
    pub(crate) fn bus(&mut self, track: usize, n: usize) -> Option<(&mut [f32], &mut [f32])> {
        let track = self.track_of(track);
        let n = n.min(NOTE_BLOCK);
        let at = track.checked_mul(NOTE_BLOCK)?;
        let l = self.bus_l.get_mut(at..at + n)?;
        let r = self.bus_r.get_mut(at..at + n)?;
        if track >= self.span {
            // Ein Bus hinter den Spuren des Stuecks (Monitoring einer Spur, die der Plan nicht
            // kennt): er laeuft mit, die Plaetze dazwischen in Index Reihenfolge, und wird im
            // naechsten Stueck wieder aufgeraeumt.
            for (k, slot) in self
                .order
                .iter_mut()
                .enumerate()
                .take(track + 1)
                .skip(self.span)
            {
                *slot = k;
            }
            self.span = track + 1;
            self.next_span = self.next_span.max(self.span);
        }
        let used = self.used.get_mut(track)?;
        if !*used {
            l.fill(0.0);
            r.fill(0.0);
            *used = true;
        }
        if let Some(c) = self.content.get_mut(track) {
            *c = true;
        }
        Some((l, r))
    }

    /// Mischt den Eingang des Monitorings in den Bus jeder Spur, deren Bit in `mask` steht
    /// (ADR 0027). Der Bus laeuft danach wie jeder andere durch Kette, Fader, Mute und Solo.
    pub(crate) fn add_input(&mut self, mask: MonitorMask, in_l: &[f32], in_r: &[f32]) {
        (self.monitored, self.sung) = (mask, mask);
        let n = in_l.len().min(in_r.len());
        for track in mask_tracks(mask) {
            // Ein Clip liegt schon im Bus: er spielt im Takt des Songs, nicht um `heard` spaeter.
            if self.used.get(track).is_some_and(|used| *used) {
                mask_clear(&mut self.sung, track);
            }
            if let Some((bl, br)) = self.bus(track, n) {
                for (d, s) in bl.iter_mut().zip(in_l) {
                    *d += s;
                }
                for (d, s) in br.iter_mut().zip(in_r) {
                    *d += s;
                }
            }
        }
    }

    /// Fuehrt jeden benutzten Bus durch seine Insert Kette und ueber seinen Fader, in der
    /// Reihenfolge aus [`PlanMixer::begin`], und sammelt die Werte nach dem Fader fuer die Meter.
    /// Ohne Ausgang geht das Signal additiv in `out_l` und `out_r`, sonst in den Bus des Ziels,
    /// der danach an der Reihe ist. Ein Bus ohne Signal laesst seinen Fader auf das Ziel
    /// springen, hoerbar ist das nicht. Hat seine Spur eine arbeitende Kette, laeuft der Bus
    /// trotzdem mit Stille durch, damit Fahnen ausklingen.
    ///
    /// `guides` sind die Leitmelodien des Stuecks. Wer mithoert, singt zu dem, was aus dem
    /// Lautsprecher kommt, also um `heard` Frames spaeter. Das gilt, solange kein Clip auf der
    /// Spur klingt.
    pub(crate) fn finish(
        &mut self,
        out_l: &mut [f32],
        out_r: &mut [f32],
        guides: Option<GuideView>,
        heard: usize,
    ) {
        let n = out_l.len().min(out_r.len()).min(NOTE_BLOCK);
        let Self {
            bus_l,
            bus_r,
            used,
            content,
            faders,
            stats,
            chains,
            route,
            quiet,
            asleep,
            stale,
            frames_per_ms,
            order,
            span,
            next_span: _,
            meter_span: _,
            stale_pending,
            output,
            soloed: _,
            feeds_solo: _,
            send_to,
            send_ramps,
            lane_cursor: _,
            lane_gain: _,
            lane_pan: _,
            sweep,
            gates,
            ramp_len: _,
            lane_mute: _,
            lane_send: _,
            master_gain: _,
            master_live: _,
            lane_last: _,
            overrides: _,
            override_len: _,
            release_frames: _,
            resend_frames: _,
            resend_left: _,
            cables,
            comp,
            latency_dirty: _,
            old_plan: _,
            faders_was: _,
            send_ramps_was: _,
            content_was: _,
            sweep_was: _,
            gates_was: _,
            switching: _,
            monitored,
            sung,
        } = self;
        let monitored = std::mem::take(monitored);
        let sung = std::mem::take(sung);
        let frames_per_ms = *frames_per_ms;
        let base = hold_frames(TAIL_BASE_MS, frames_per_ms);
        // Latenzausgleich: ohne latente Effekte bleibt `delays` falsch und alles wie vorher.
        let pre = |i: usize, k: usize| {
            let route = send_to.get(i * MAX_SENDS + k).copied().flatten();
            route.map(|(_, pre)| pre)
        };
        // Wer sich mit einem umgeschalteten Effekt hoert, wartet nicht auf die anderen Spuren.
        let live = |i: usize| {
            let chain = route.get(i).copied().flatten().and_then(|c| chains.get(c));
            mask_has(&monitored, i) && chain.is_some_and(InsertChain::is_live)
        };
        let delays = comp.begin(*span, n, pre, live);
        if delays {
            if let (Some(l), Some(r)) = (out_l.get_mut(..n), out_r.get_mut(..n)) {
                comp.delay_direct(l, r);
            }
            // Der eigene Inhalt jedes Busses, bevor die Wege hineinsummieren.
            for (i, (used, content)) in used
                .iter_mut()
                .zip(content.iter_mut())
                .enumerate()
                .take(*span)
            {
                let at = i * NOTE_BLOCK;
                if let (Some(l), Some(r)) = (bus_l.get_mut(at..at + n), bus_r.get_mut(at..at + n))
                    && comp.delay_content(i, l, r, *used)
                {
                    *used = true;
                    *content = true;
                }
            }
        }
        // Geloeschte Spuren spielen aus, was in ihren Leitungen steckt, vor ihren Zielen.
        if delays {
            for i in comp.removed_range() {
                if !comp.is_removed(i) {
                    continue;
                }
                let routes = comp.removed_sends(i);
                let ctx = SendCtx {
                    routes: Some(&routes),
                    src: i,
                    n,
                };
                let target = comp.removed_output(i);
                let (Some((fl, fr)), Some(ramps)) = (
                    faders.get_mut(i),
                    send_ramps.get_mut(i * MAX_SENDS..(i + 1) * MAX_SENDS),
                ) else {
                    continue; // kann nicht vorkommen
                };
                // Fuehrte eine Lane die Spur, steckt ihr Mute und Solo nur im Tor.
                let lane = sweep.get(i).is_some_and(Option::is_some);
                drain_removed(
                    comp,
                    &ctx,
                    target,
                    (fl, fr),
                    gates.get_mut(i).filter(|_| lane),
                    ramps,
                    bus_l,
                    bus_r,
                    used,
                    content,
                    out_l,
                    out_r,
                );
            }
        }
        cables.clear_keys(n);
        cables.delayed = delays;
        for &i in order.iter().take(*span) {
            if delays && comp.is_removed(i) {
                continue;
            }
            let (Some(&is_used), Some(&chain_no), Some(&target), Some((fl, fr)), Some(stats)) = (
                used.get(i),
                route.get(i),
                output.get(i),
                faders.get_mut(i),
                stats.get_mut(i),
            ) else {
                continue; // kann nicht vorkommen, `order` haelt nur Indizes unter PLAN_MIX_TRACKS
            };
            if delays {
                cables.delay_keys(comp, i, n);
            }
            let mut chain = None;
            if let Some(c) = chain_no
                && let (Some(ch), Some(quiet), Some(asleep), Some(stale)) = (
                    chains.get_mut(c),
                    quiet.get_mut(c),
                    asleep.get_mut(c),
                    stale.get_mut(c),
                )
            {
                if n > 0 {
                    ch.prime();
                }
                if is_used || cables.has_key(i, n) {
                    wake(ch, asleep, quiet, stale);
                }
                if !ch.is_idle() && !*asleep {
                    chain = Some((ch, quiet, asleep, stale));
                }
            }
            let sends = SendCtx {
                routes: send_to.get(i * MAX_SENDS..(i + 1) * MAX_SENDS),
                src: i,
                n,
            };
            if !is_used && chain.is_none() {
                // Auch was von weiteren Ausgaengen noch in den Leitungen steckt.
                if delays {
                    delayed_cables(cables, comp, i, n, false, bus_l, bus_r, used, content);
                }
                fl.snap();
                fr.snap();
                let Some(ramps) = send_ramps.get_mut(i * MAX_SENDS..(i + 1) * MAX_SENDS) else {
                    continue; // kann nicht vorkommen
                };
                // Was noch in den Leitungen steckt, klingt aus.
                let (mut pre_tail, mut post_tail) = (false, false);
                if delays {
                    if comp.feed(i, true, |k| sends.pre(k), None, n) == Feed::Delayed {
                        pre_tail = true;
                        delayed_sends(comp, &sends, ramps, true, bus_l, bus_r, used, content);
                    }
                    if comp.feed(i, false, |k| sends.pre(k), None, n) == Feed::Delayed {
                        post_tail = true;
                        match target {
                            None => comp.read_out(i, n, |k, l, r| add_frame(out_l, out_r, k, l, r)),
                            Some(b) => {
                                claim(bus_l, bus_r, used, content, b);
                                if let (Some(dl), Some(dr)) =
                                    (bus_at(bus_l, b, n), bus_at(bus_r, b, n))
                                {
                                    comp.read_out(i, n, |k, l, r| add_frame(dl, dr, k, l, r));
                                }
                            }
                        }
                        delayed_sends(comp, &sends, ramps, false, bus_l, bus_r, used, content);
                    } else {
                        comp.snap_track(i);
                    }
                }
                for (k, (left, right)) in ramps.iter_mut().enumerate() {
                    let tail = match sends.pre(k) {
                        Some(true) => pre_tail,
                        Some(false) => post_tail,
                        None => false,
                    };
                    if !tail {
                        left.snap();
                        right.snap();
                        if delays && sends.pre(k).is_some() {
                            comp.snap_send(i, k);
                        }
                    }
                }
                continue;
            }
            let at = i * NOTE_BLOCK;
            if !is_used {
                // Reine Fahne: der Bus bekam im Stueck nichts, die Kette laeuft mit Stille, und
                // die Spur hat Inhalt (ein Mute faehrt die Rampe).
                if let Some(l) = bus_l.get_mut(at..at + n) {
                    l.fill(0.0);
                }
                if let Some(r) = bus_r.get_mut(at..at + n) {
                    r.fill(0.0);
                }
                if let Some(c) = content.get_mut(i) {
                    *c = true;
                }
            }
            if let Some(b) = target {
                claim(bus_l, bus_r, used, content, b);
            }
            // Pre Fader: die Kette sieht den Bus mit allen Eingaengen vor Pegel, Pan, Mute und
            // Solo.
            let tapped = chain.is_some();
            if let Some((chain, quiet, asleep, stale)) = chain {
                let (Some(bl), Some(br)) = (bus_l.get_mut(at..at + n), bus_r.get_mut(at..at + n))
                else {
                    continue; // kann nicht vorkommen, die Busse fassen `NOTE_BLOCK` Frames
                };
                if cables.touch(i) {
                    cables.clear_taps(i, n);
                }
                let sung = if mask_has(&sung, i) { heard } else { 0 };
                let live = mask_has(&monitored, i) && chain.is_live();
                let mut wired = TrackCables {
                    cables,
                    track: i,
                    guides: guides.map(|g| g.late(comp.arrival(i, live) + sung)),
                };
                chain.process_wired(bl, br, &mut wired);
                if !is_used {
                    // Ist die Fahne lange genug verklungen, schlaeft die Kette.
                    let loud = bl.iter().chain(br.iter()).any(|s| s.abs() > TAIL_FLOOR)
                        || cables.is_loud(i, n);
                    if loud || chain.holds_notes() {
                        *quiet = 0;
                    } else {
                        *quiet = quiet.saturating_add(n as u32);
                        // Die Haltezeit der Kette erst nach der Grundzeit ausrechnen.
                        if *quiet >= base
                            && *quiet
                                >= hold_frames(TAIL_BASE_MS + chain.silent_gap_ms(), frames_per_ms)
                        {
                            *asleep = true;
                            chain.reset_light();
                            *stale = true;
                            *stale_pending = true;
                        }
                    }
                }
            }
            cables.store_key(i, bus_l.get(at..at + n), bus_r.get(at..at + n));
            if delays {
                delayed_cables(cables, comp, i, n, tapped, bus_l, bus_r, used, content);
            } else if tapped {
                for (k, target) in cables.targets(i) {
                    claim(bus_l, bus_r, used, content, target);
                    let tap = cables.tap(k, n);
                    if let (Some((l, r)), Some(dl), Some(dr)) =
                        (tap, bus_at(bus_l, target, n), bus_at(bus_r, target, n))
                    {
                        add_into(l, r, dl, dr);
                    }
                }
            }
            // Send Abgriff vor dem Fader: nach den Inserts, vor Pegel, Pan, Mute und Solo.
            if let Some(ramps) = send_ramps.get_mut(i * MAX_SENDS..(i + 1) * MAX_SENDS) {
                let feed = if delays {
                    let signal = bus_l.get(at..at + n).zip(bus_r.get(at..at + n));
                    comp.feed(i, true, |k| sends.pre(k), signal, n)
                } else {
                    Feed::Direct
                };
                match feed {
                    Feed::Direct => send_taps(&sends, ramps, true, bus_l, bus_r, used, content),
                    Feed::Delayed => {
                        delayed_sends(comp, &sends, ramps, true, bus_l, bus_r, used, content);
                    }
                    Feed::Nothing => {}
                }
            }
            // Fader auf dem Bus selbst, danach geht er additiv in sein Ziel.
            {
                let (Some(bl), Some(br)) = (bus_l.get_mut(at..at + n), bus_r.get_mut(at..at + n))
                else {
                    continue; // kann nicht vorkommen
                };
                let gate = gates.get_mut(i);
                apply_fader(
                    bl,
                    br,
                    (fl, fr),
                    stats,
                    sweep.get(i).copied().flatten().zip(gate),
                );
            }
            let feed = if delays {
                let signal = bus_l.get(at..at + n).zip(bus_r.get(at..at + n));
                comp.feed(i, false, |k| sends.pre(k), signal, n)
            } else {
                Feed::Direct
            };
            match (target, feed) {
                (_, Feed::Nothing) => {}
                (None, Feed::Direct) => {
                    if let (Some(bl), Some(br)) = (bus_l.get(at..at + n), bus_r.get(at..at + n)) {
                        add_into(bl, br, out_l, out_r);
                    }
                }
                (Some(b), Feed::Direct) => {
                    if let (Some((sl, dl)), Some((sr, dr))) =
                        (split_pair(bus_l, i, b, n), split_pair(bus_r, i, b, n))
                    {
                        add_into(sl, sr, dl, dr);
                    }
                }
                (None, Feed::Delayed) => {
                    comp.read_out(i, n, |k, l, r| add_frame(out_l, out_r, k, l, r));
                }
                (Some(b), Feed::Delayed) => {
                    if let (Some(dl), Some(dr)) = (bus_at(bus_l, b, n), bus_at(bus_r, b, n)) {
                        comp.read_out(i, n, |k, l, r| add_frame(dl, dr, k, l, r));
                    }
                }
            }
            // Send Abgriff nach dem Fader: mit Pegel, Pan, Mute und Solo.
            if let Some(ramps) = send_ramps.get_mut(i * MAX_SENDS..(i + 1) * MAX_SENDS) {
                match feed {
                    Feed::Direct => send_taps(&sends, ramps, false, bus_l, bus_r, used, content),
                    Feed::Delayed => {
                        delayed_sends(comp, &sends, ramps, false, bus_l, bus_r, used, content);
                    }
                    Feed::Nothing => {}
                }
            }
        }
        // Puffer eingeschlafener Ketten nach und nach loeschen, nie alle in einem Stueck.
        // Der Lauf ueber alle Ketten nur, wenn eine ansteht. Er hoert erst auf, wenn er ohne
        // Abbruch durch ist (dann steht keine mehr an).
        if *stale_pending {
            let mut budget = BUFFER_RESETS_PER_CHUNK;
            let mut cut = false;
            for ((ch, stale), &asleep) in chains.iter_mut().zip(stale.iter_mut()).zip(asleep.iter())
            {
                if budget == 0 {
                    cut = true;
                    break;
                }
                if *stale && asleep {
                    ch.reset_buffers();
                    *stale = false;
                    budget -= 1;
                }
            }
            *stale_pending = cut;
        }
    }

    /// Schreibt die seit dem letzten Aufruf gesammelten Werte in die Meter der Plan Spuren, als
    /// ein Stueck von `frames` Frames. Spuren ohne Signal messen Stille.
    pub(crate) fn commit_meters(&mut self, meters: &mut MeterWriter, frames: usize) {
        // Die Spuren des Stuecks und die davor, deren Meter noch ausklingt.
        let end = self.span.max(self.meter_span);
        let mut live = 0;
        for (i, stats) in self.stats.iter_mut().enumerate().take(end) {
            if meters.commit_plan(i, stats, frames) {
                live = i + 1;
            }
            *stats = ChunkStats::default();
        }
        self.meter_span = live;
    }
}

/// Schluessel und Abgriffe eines Stuecks. Alles ist beim Anlegen reserviert.
struct PlanCables {
    keys: [PlanKey; PLAN_MAX_CABLES],
    key_len: usize,
    taps: [PlanTap; PLAN_MAX_CABLES],
    tap_len: usize,
    /// Signal der Quellen nach ihren Inserts, `NOTE_BLOCK` Frames je Spur.
    key_l: Box<[f32]>,
    key_r: Box<[f32]>,
    /// Dieselben Signale so spaet, wie sie am Platz gebraucht werden, `NOTE_BLOCK` Frames je
    /// Schluessel. Gelten nur mit `delayed`.
    late_l: Box<[f32]>,
    late_r: Box<[f32]>,
    delayed: bool,
    /// Die weiteren Ausgaenge der Spur, die gerade rechnet, `NOTE_BLOCK` Frames je Abgriff.
    tap_l: Box<[f32]>,
    tap_r: Box<[f32]>,
}

impl PlanCables {
    fn new() -> Self {
        let zeros = |blocks: usize| vec![0.0; blocks * NOTE_BLOCK].into_boxed_slice();
        Self {
            keys: [PlanKey {
                track: 0,
                slot: 0,
                source: 0,
            }; PLAN_MAX_CABLES],
            key_len: 0,
            taps: [PlanTap {
                track: 0,
                slot: 0,
                output: 0,
                target: 0,
            }; PLAN_MAX_CABLES],
            tap_len: 0,
            key_l: zeros(PLAN_MIX_TRACKS),
            key_r: zeros(PLAN_MIX_TRACKS),
            late_l: zeros(PLAN_MAX_CABLES),
            late_r: zeros(PLAN_MAX_CABLES),
            delayed: false,
            tap_l: zeros(PLAN_MAX_CABLES),
            tap_r: zeros(PLAN_MAX_CABLES),
        }
    }

    /// Uebernimmt die Kabel von `plan`. Ohne gueltige Reihenfolge gelten keine, wie bei Ausgaengen.
    fn begin(&mut self, plan: &Plan) {
        let valid = plan.mix_order.len() == plan.tracks.len().min(PLAN_MIX_TRACKS);
        self.key_len = 0;
        self.tap_len = 0;
        if !valid {
            return;
        }
        for (to, from) in self.keys.iter_mut().zip(&plan.keys) {
            *to = *from;
            self.key_len += 1;
        }
        for (to, from) in self.taps.iter_mut().zip(&plan.taps) {
            *to = *from;
            self.tap_len += 1;
        }
    }

    fn keys(&self) -> &[PlanKey] {
        self.keys.get(..self.key_len).unwrap_or_default()
    }

    fn taps(&self) -> &[PlanTap] {
        self.taps.get(..self.tap_len).unwrap_or_default()
    }

    fn is_source(&self, track: usize) -> bool {
        self.keys().iter().any(|k| k.source == track)
    }

    /// Ob an der Spur ein Kabel haengt. Ihr Signal wird dann auch bei Fader 0 gebraucht.
    fn touch(&self, track: usize) -> bool {
        self.is_source(track)
            || self.keys().iter().any(|k| k.track == track)
            || self.taps().iter().any(|t| t.track == track)
    }

    /// Eine Quelle, die im Stueck nicht rechnet, liefert Stille.
    fn clear_keys(&mut self, n: usize) {
        for k in self.keys.iter().take(self.key_len) {
            for buf in [&mut self.key_l, &mut self.key_r] {
                if let Some(b) = bus_at(buf, k.source, n) {
                    b.fill(0.0);
                }
            }
        }
    }

    fn clear_taps(&mut self, track: usize, n: usize) {
        for (k, tap) in self.taps.iter().enumerate().take(self.tap_len) {
            if tap.track != track {
                continue;
            }
            for buf in [&mut self.tap_l, &mut self.tap_r] {
                if let Some(b) = bus_at(buf, k, n) {
                    b.fill(0.0);
                }
            }
        }
    }

    /// Ob ein Platz der Spur gerade einen hoerbaren Schluessel bekommt.
    fn has_key(&self, track: usize, n: usize) -> bool {
        let mut keys = self.keys().iter().enumerate();
        keys.any(|(k, key)| {
            let (l, r, at) = self.key_at(k, key);
            key.track == track && (is_loud(l, at, n) || is_loud(r, at, n))
        })
    }

    /// Puffer und Platz darin fuer den Schluessel `k`.
    fn key_at(&self, k: usize, key: &PlanKey) -> (&[f32], &[f32], usize) {
        if self.delayed {
            (&self.late_l, &self.late_r, k)
        } else {
            (&self.key_l, &self.key_r, key.source)
        }
    }

    /// Verzoegert die Schluessel der Spur, bevor ihre Kette rechnet.
    fn delay_keys(&mut self, comp: &mut Compensation, track: usize, n: usize) {
        for (k, key) in self.keys.iter().enumerate().take(self.key_len) {
            if key.track != track {
                continue;
            }
            let (from, to) = (key.source * NOTE_BLOCK, k * NOTE_BLOCK);
            let (Some(sl), Some(sr), Some(dl), Some(dr)) = (
                self.key_l.get(from..from + n),
                self.key_r.get(from..from + n),
                self.late_l.get_mut(to..to + n),
                self.late_r.get_mut(to..to + n),
            ) else {
                continue; // kann nicht vorkommen
            };
            let sounds = sl.iter().chain(sr).any(|s| *s != 0.0);
            let signal = sounds.then_some((sl, sr));
            let heard = comp.run_key(k, signal, n, |f, l, r| {
                if let (Some(dl), Some(dr)) = (dl.get_mut(f), dr.get_mut(f)) {
                    (*dl, *dr) = (l, r);
                }
            });
            if !heard {
                dl.fill(0.0);
                dr.fill(0.0);
            }
        }
    }

    /// Ob die Kette der Spur wegen eines Kabels wach bleiben muss, nach ihrem Stueck.
    fn is_loud(&self, track: usize, n: usize) -> bool {
        let tap = |k| is_loud(&self.tap_l, k, n) || is_loud(&self.tap_r, k, n);
        self.has_key(track, n) || self.targets(track).any(|(k, _)| tap(k))
    }

    /// Merkt das Signal der Spur, wenn jemand darauf hoert.
    fn store_key(&mut self, track: usize, left: Option<&[f32]>, right: Option<&[f32]>) {
        if !self.is_source(track) {
            return;
        }
        for (buf, src) in [(&mut self.key_l, left), (&mut self.key_r, right)] {
            if let Some(src) = src
                && let Some(b) = bus_at(buf, track, src.len())
            {
                b.copy_from_slice(src);
            }
        }
    }

    /// Nummer und Ziel jedes Abgriffs der Spur.
    fn targets(&self, track: usize) -> impl Iterator<Item = (usize, usize)> + use<'_> {
        let taps = self.taps().iter().enumerate();
        taps.filter(move |(_, t)| t.track == track)
            .map(|(k, t)| (k, t.target))
    }

    fn tap(&self, k: usize, n: usize) -> Option<(&[f32], &[f32])> {
        let at = k * NOTE_BLOCK;
        Some((self.tap_l.get(at..at + n)?, self.tap_r.get(at..at + n)?))
    }
}

/// Die Kabel aus Sicht der Kette einer Spur.
struct TrackCables<'a> {
    cables: &'a mut PlanCables,
    track: usize,
    guides: Option<GuideView<'a>>,
}

impl Cables for TrackCables<'_> {
    fn guides(&self) -> Option<GuideView<'_>> {
        self.guides
    }

    fn key(
        &self,
        slot: usize,
        _sidechain: Option<usize>,
        range: Range<usize>,
    ) -> Option<(&[f32], &[f32])> {
        let mut keys = self.cables.keys().iter().enumerate();
        let (k, key) = keys.find(|(_, k)| k.track == self.track && k.slot == slot)?;
        let (left, right, at) = self.cables.key_at(k, key);
        let at = at * NOTE_BLOCK;
        let range = at + range.start..at + range.end;
        Some((left.get(range.clone())?, right.get(range)?))
    }

    fn fade_taps(&mut self, slot: usize, range: Range<usize>, gains: &[f32]) {
        let PlanCables {
            taps,
            tap_len,
            tap_l,
            tap_r,
            ..
        } = &mut *self.cables;
        for (k, tap) in taps.iter().enumerate().take(*tap_len) {
            if tap.track != self.track || tap.slot != slot {
                continue;
            }
            let at = k * NOTE_BLOCK;
            for buf in [&mut *tap_l, &mut *tap_r] {
                if let Some(buf) = buf.get_mut(at + range.start..at + range.end) {
                    for (x, g) in buf.iter_mut().zip(gains) {
                        *x *= g;
                    }
                }
            }
        }
    }

    fn take_taps(&mut self, slot: usize, range: Range<usize>, fx: &mut ExternalInsert) {
        let PlanCables {
            taps,
            tap_len,
            tap_l,
            tap_r,
            ..
        } = &mut *self.cables;
        for (k, tap) in taps.iter().enumerate().take(*tap_len) {
            let at = k * NOTE_BLOCK;
            let range = at + range.start..at + range.end;
            if tap.track == self.track
                && tap.slot == slot
                && let (Some(l), Some(r)) = (tap_l.get_mut(range.clone()), tap_r.get_mut(range))
            {
                fx.tap(tap.output, l, r);
            }
        }
    }
}

/// Ob der Puffer der Nummer `at` mehr als Stille enthaelt.
fn is_loud(buf: &[f32], at: usize, n: usize) -> bool {
    let at = at * NOTE_BLOCK;
    let part = buf.get(at..at + n);
    part.is_some_and(|b| b.iter().any(|s| s.abs() > TAIL_FLOOR))
}

/// Die weiteren Ausgaenge der Spur `i` durch ihre Leitungen auf ihre Ziele. `fresh`, wenn ihre
/// Kette im Stueck gerechnet hat, sonst klingt nur aus, was noch drin steckt.
#[allow(clippy::too_many_arguments)]
fn delayed_cables(
    cables: &PlanCables,
    comp: &mut Compensation,
    i: usize,
    n: usize,
    fresh: bool,
    bus_l: &mut [f32],
    bus_r: &mut [f32],
    used: &mut [bool],
    content: &mut [bool],
) {
    for (k, target) in cables.targets(i) {
        if !fresh && !comp.cable_holds(k) {
            continue; // sonst hielte der Abgriff sein Ziel fuer immer wach
        }
        claim(bus_l, bus_r, used, content, target);
        if let (Some(dl), Some(dr)) = (bus_at(bus_l, target, n), bus_at(bus_r, target, n)) {
            let signal = cables.tap(k, n).filter(|_| fresh);
            comp.run_cable(k, signal, n, |f, l, r| add_frame(dl, dr, f, l, r));
        }
    }
}

/// Weckt eine Kette. Stehen ihre grossen Puffer noch zum Loeschen an, geschieht das jetzt, damit
/// keine alte Fahne wieder auftaucht.
fn wake(chain: &mut InsertChain, asleep: &mut bool, quiet: &mut u32, stale: &mut bool) {
    if *stale {
        chain.reset_buffers();
        *stale = false;
    }
    *asleep = false;
    *quiet = 0;
}

/// Frames je Millisekunde. Eine kaputte Rate (die Engine prueft sie schon) nimmt 48 kHz statt einer
/// Haltezeit von 0 oder unendlich.
fn ramp_frames_per_ms(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate.min(1.0e6) / 1000.0
    } else {
        48.0
    }
}

/// Eine Zeit in ms als Frames, gesaettigt.
fn hold_frames(ms: f32, frames_per_ms: f32) -> u32 {
    // `as` saettigt, beide Werte sind endlich und nicht negativ.
    (ms * frames_per_ms).ceil() as u32
}

/// Fuehrt den Bus ueber die Fader (an Ort und Stelle) und sammelt die Werte nach dem Fader.
///
/// Mit `sweep` (eine Lane fuehrt die Spur) laeuft der Faktor linear vom Anfangs zum Endwert: der
/// erste Frame hat den Anfangswert, der Endwert gilt im ersten Frame des naechsten Stuecks (das
/// den Endwert als Anfangswert nimmt), dazu das Tor von Mute und Solo (eigene Rampe, nicht ans
/// Stueck gebunden). Danach steht die Rampe auf dem Endwert. Sonst geht sie ihren Weg.
fn apply_fader(
    bl: &mut [f32],
    br: &mut [f32],
    (fl, fr): (&mut Ramp, &mut Ramp),
    stats: &mut ChunkStats,
    sweep: Option<(Sweep, &mut Ramp)>,
) {
    let Some((sweep, gate)) = sweep else {
        for (l, r) in bl.iter_mut().zip(br.iter_mut()) {
            *l *= fl.tick();
            *r *= fr.tick();
            stats.add(*l, *r);
        }
        return;
    };
    let n = bl.len().min(br.len());
    let inv = 1.0 / n.max(1) as f32;
    let ((l0, l1), (r0, r1)) = (sweep.left, sweep.right);
    for (k, (l, r)) in bl.iter_mut().zip(br.iter_mut()).enumerate() {
        let x = k as f32 * inv;
        let g = gate.tick();
        *l *= (l0 + (l1 - l0) * x) * g;
        *r *= (r0 + (r1 - r0) * x) * g;
        stats.add(*l, *r);
    }
    fl.set_target(l1);
    fl.snap();
    fr.set_target(r1);
    fr.snap();
}

/// Anfangs und Endfaktor (links, rechts) einer Spur, deren Pegel (dB) oder Pan eine Lane fuehrt:
/// `gain` und `pan` sind je (Anfang, Ende), `None` heisst der feste Wert der Spur. Pegel unter
/// [`LANE_SILENT_DB`] ist stumm, ueber `MAX_TRACK_GAIN` wird begrenzt, nicht endliche Werte
/// zaehlen als 0 dB und Mitte.
fn lane_factors(
    track: &PlanTrack,
    gain: Option<(f32, f32)>,
    pan: Option<(f32, f32)>,
) -> ((f32, f32), (f32, f32)) {
    let gain_of = |db: f32| db_gain(db, MAX_TRACK_GAIN);
    let pan_of = |p: f32| {
        if p.is_finite() {
            p.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };
    let (g0, g1) = gain.map_or((track.gain, track.gain), |(a, b)| (gain_of(a), gain_of(b)));
    let (p0, p1) = pan.map_or((track.pan, track.pan), |(a, b)| (pan_of(a), pan_of(b)));
    (pan_gains(p0, g0), pan_gains(p1, g1))
}

/// Hoechste Verstaerkung der Master Stufe (+6 dB), wie `MASTER_GAIN_MAX` der Bruecke.
const MASTER_MAX_GAIN: f32 = 2.0;

/// Ein Override, der gerade zur Kurve zurueckgleitet.
#[derive(Clone, Copy)]
struct Release {
    /// Anteil des Live Werts am Anfang und am Ende des Stuecks (1 bis 0).
    w: (f32, f32),
    /// Live Wert eines Insert Parameters, NaN ohne.
    live: f32,
}

impl Release {
    /// Mischt Anfang und Ende der Kurve mit dem Live Wert.
    fn mix(self, (v0, v1): (f32, f32), live: f32) -> (f32, f32) {
        (
            live * self.w.0 + v0 * (1.0 - self.w.0),
            live * self.w.1 + v1 * (1.0 - self.w.1),
        )
    }

    /// Wert eines Insert Parameters am Ende des Stuecks. Ohne bekannten Live Wert gilt die Kurve.
    fn insert(self, curve: f32) -> f32 {
        if self.live.is_finite() {
            self.live * self.w.1 + curve * (1.0 - self.w.1)
        } else {
            curve
        }
    }
}

/// Lineare Verstaerkung als Pegel in dB, begrenzt auf [`LANE_SILENT_DB`] bis
/// [`MAX_TRACK_GAIN`] in dB. Stille und nicht endliche Werte geben [`LANE_SILENT_DB`].
fn gain_db(gain: f32) -> f32 {
    if gain.is_finite() && gain > 0.0 {
        (20.0 * gain.log10()).clamp(LANE_SILENT_DB, LANE_MAX_DB)
    } else {
        LANE_SILENT_DB
    }
}

/// Pegel einer Lane in dB als lineare Verstaerkung, hoechstens `max`. Pegel bis
/// [`LANE_SILENT_DB`] ist stumm, nicht endliche Werte zaehlen als 0 dB.
fn db_gain(db: f32, max: f32) -> f32 {
    if !db.is_finite() {
        1.0
    } else if db <= LANE_SILENT_DB {
        0.0
    } else {
        10.0f32.powf(db / 20.0).min(max)
    }
}

/// Setzt `slot` auf `value`, wenn es ihn gibt und noch nichts drin steht: je Ziel gilt die erste
/// Lane.
/// Setzt die ersten `n` Eintraege auf den Standardwert (`None`, `false`), der Rest bleibt.
fn clear<T: Default>(slice: &mut [T], n: usize) {
    for v in slice.iter_mut().take(n) {
        *v = T::default();
    }
}

fn set_first<T>(slot: Option<&mut Option<T>>, value: T) {
    if let Some(slot) = slot
        && slot.is_none()
    {
        *slot = Some(value);
    }
}

/// Schickt `value` an den Parameter `(slot, param)` der Kette, wenn dort ein Effekt der Art `kind`
/// steckt und der Wert nicht schon gesendet ist. Ein abgelehnter Wert (nicht endlich) bleibt
/// ungesendet.
fn push_param(
    chain: &mut InsertChain,
    last: &mut f32,
    (slot, param, kind): (u8, u8, InsertKind),
    value: f32,
) {
    if *last == value
        || chain.kind(usize::from(slot)) != Some(kind)
        || chain.switches_latency(usize::from(slot), param)
    {
        return;
    }
    if chain.set_param(usize::from(slot), param, value) {
        *last = value;
    }
}

/// Schickt `value` an den Parameter der fremden Instanz im Platz, wenn er nicht schon gesendet
/// ist. Nimmt sie ihn nicht an, kommt er mit dem naechsten Stueck wieder.
fn push_external(chain: &mut InsertChain, last: &mut f32, (slot, param): (u8, u32), value: f32) {
    if *last != value && chain.set_external_param(usize::from(slot), param, value) {
        *last = value;
    }
}

/// Addiert `src` in `dst`.
fn add_into(src_l: &[f32], src_r: &[f32], dst_l: &mut [f32], dst_r: &mut [f32]) {
    for (d, s) in dst_l.iter_mut().zip(src_l) {
        *d += s;
    }
    for (d, s) in dst_r.iter_mut().zip(src_r) {
        *d += s;
    }
}

/// Markiert den Bus `b` als benutzt und leert ihn beim ersten Zugriff im Stueck, wie
/// [`PlanMixer::bus`].
fn claim(bus_l: &mut [f32], bus_r: &mut [f32], used: &mut [bool], content: &mut [bool], b: usize) {
    if let Some(u) = used.get_mut(b)
        && !*u
    {
        *u = true;
        let at = b * NOTE_BLOCK;
        if let Some(l) = bus_l.get_mut(at..at + NOTE_BLOCK) {
            l.fill(0.0);
        }
        if let Some(r) = bus_r.get_mut(at..at + NOTE_BLOCK) {
            r.fill(0.0);
        }
    }
    if let Some(c) = content.get_mut(b) {
        *c = true;
    }
}

/// Die Sends einer Quelle fuer ein Stueck.
struct SendCtx<'a> {
    routes: Option<&'a [SendRoute]>,
    src: usize,
    n: usize,
}

impl SendCtx<'_> {
    /// Ob der Send auf Platz `k` vor dem Fader abgreift, `None` fuer einen freien Platz.
    fn pre(&self, k: usize) -> Option<bool> {
        self.routes
            .and_then(|r| r.get(k).copied().flatten())
            .map(|(_, pre)| pre)
    }
}

/// Die ersten `n` Frames des Busses `b`.
fn bus_at(buf: &mut [f32], b: usize, n: usize) -> Option<&mut [f32]> {
    let at = b.checked_mul(NOTE_BLOCK)?;
    buf.get_mut(at..at + n)
}

/// Addiert einen Frame in `left` und `right`.
fn add_frame(left: &mut [f32], right: &mut [f32], k: usize, l: f32, r: f32) {
    if let (Some(dl), Some(dr)) = (left.get_mut(k), right.get_mut(k)) {
        *dl += l;
        *dr += r;
    }
}

/// Wie [`send_taps`], aber aus der Verzoegerungsleitung des Abgriffs (Latenzausgleich).
#[allow(clippy::too_many_arguments)]
fn delayed_sends(
    comp: &mut Compensation,
    ctx: &SendCtx<'_>,
    ramps: &mut [(Ramp, Ramp)],
    pre: bool,
    bus_l: &mut [f32],
    bus_r: &mut [f32],
    used: &mut [bool],
    content: &mut [bool],
) {
    let Some(routes) = ctx.routes else { return };
    for (k, (route, ramp)) in routes.iter().zip(ramps.iter_mut()).enumerate() {
        let Some((b, is_pre)) = *route else { continue };
        if is_pre != pre {
            continue;
        }
        if send_off(ramp) {
            comp.snap_send(ctx.src, k);
            continue;
        }
        claim(bus_l, bus_r, used, content, b);
        let (Some(dl), Some(dr)) = (bus_at(bus_l, b, ctx.n), bus_at(bus_r, b, ctx.n)) else {
            continue; // kann nicht vorkommen, `normalize` verwirft Ziele ausserhalb
        };
        comp.read_send(ctx.src, k, pre, ctx.n, |f, l, r| {
            add_frame(dl, dr, f, l * ramp.0.tick(), r * ramp.1.tick());
        });
    }
}

/// Spielt eine geloeschte Spur ein Stueck weit aus ihren Leitungen aus, mit ihrem letzten Weg
/// (`target` und `ctx`). Im Bus liegt hoechstens noch die Ausblendung des alten Plans, dazu bei
/// einer geloeschten Gruppe, was ihre Mitglieder noch ausblenden. `gate` ist das Tor von Mute und
/// Solo, falls eine Lane die Spur fuehrte.
#[allow(clippy::too_many_arguments)]
fn drain_removed(
    comp: &mut Compensation,
    ctx: &SendCtx<'_>,
    target: Exit,
    (fl, fr): (&mut Ramp, &mut Ramp),
    mut gate: Option<&mut Ramp>,
    ramps: &mut [(Ramp, Ramp)],
    bus_l: &mut [f32],
    bus_r: &mut [f32],
    used: &mut [bool],
    content: &mut [bool],
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    let (i, n) = (ctx.src, ctx.n);
    let at = i * NOTE_BLOCK;
    let tail = used.get_mut(i).is_some_and(std::mem::take);
    let pre = {
        let signal = tail
            .then(|| bus_l.get(at..at + n).zip(bus_r.get(at..at + n)))
            .flatten();
        comp.feed(i, true, |k| ctx.pre(k), signal, n)
    };
    match pre {
        Feed::Direct => send_taps(ctx, ramps, true, bus_l, bus_r, used, content),
        Feed::Delayed => delayed_sends(comp, ctx, ramps, true, bus_l, bus_r, used, content),
        Feed::Nothing => {}
    }
    if tail && let (Some(l), Some(r)) = (bus_at(bus_l, i, n), bus_at(bus_r, i, n)) {
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let g = gate.as_deref_mut().map_or(1.0, Ramp::tick);
            *l *= fl.tick() * g;
            *r *= fr.tick() * g;
        }
    }
    let post = {
        let signal = tail
            .then(|| bus_l.get(at..at + n).zip(bus_r.get(at..at + n)))
            .flatten();
        comp.feed(i, false, |k| ctx.pre(k), signal, n)
    };
    match (target, post) {
        (Exit::Dropped, _) | (_, Feed::Nothing) => {}
        (Exit::Master, Feed::Direct) => {
            if let (Some(l), Some(r)) = (bus_l.get(at..at + n), bus_r.get(at..at + n)) {
                add_into(l, r, out_l, out_r);
            }
        }
        (Exit::Bus(b), Feed::Direct) => {
            claim(bus_l, bus_r, used, content, b);
            if let (Some((sl, dl)), Some((sr, dr))) =
                (split_pair(bus_l, i, b, n), split_pair(bus_r, i, b, n))
            {
                add_into(sl, sr, dl, dr);
            }
        }
        (Exit::Master, Feed::Delayed) => {
            comp.read_out(i, n, |k, l, r| add_frame(out_l, out_r, k, l, r));
        }
        (Exit::Bus(b), Feed::Delayed) => {
            claim(bus_l, bus_r, used, content, b);
            if let (Some(dl), Some(dr)) = (bus_at(bus_l, b, n), bus_at(bus_r, b, n)) {
                comp.read_out(i, n, |k, l, r| add_frame(dl, dr, k, l, r));
            }
        }
        (Exit::Fading(b), Feed::Direct) => {
            let fade = comp.take_fade(i, n);
            claim(bus_l, bus_r, used, content, b);
            if let (Some((sl, dl)), Some((sr, dr))) =
                (split_pair(bus_l, i, b, n), split_pair(bus_r, i, b, n))
            {
                for (k, (&l, &r)) in sl.iter().zip(sr.iter()).enumerate() {
                    let g = fade_gain(fade, k);
                    add_frame(dl, dr, k, l * g, r * g);
                }
            }
        }
        (Exit::Fading(b), Feed::Delayed) => {
            let fade = comp.take_fade(i, n);
            claim(bus_l, bus_r, used, content, b);
            if let (Some(dl), Some(dr)) = (bus_at(bus_l, b, n), bus_at(bus_r, b, n)) {
                comp.read_out(i, n, |k, l, r| {
                    let g = fade_gain(fade, k);
                    add_frame(dl, dr, k, l * g, r * g);
                });
            }
        }
    }
    match post {
        Feed::Direct => send_taps(ctx, ramps, false, bus_l, bus_r, used, content),
        Feed::Delayed => delayed_sends(comp, ctx, ramps, false, bus_l, bus_r, used, content),
        Feed::Nothing => {}
    }
    if pre == Feed::Nothing && post == Feed::Nothing {
        comp.finish_removed(i);
    }
}

/// Faktor der Ausblendung im Frame `k` eines Stuecks, das mit `left` verbleibenden Frames beginnt.
fn fade_gain(left: u32, k: usize) -> f32 {
    left.saturating_sub(k as u32) as f32 / PLAN_FADE_FRAMES as f32
}

/// Faktor links und rechts eines Sends: Balance. Die Mitte gibt auf beiden Seiten genau `level`
/// (bitgleich zum Abgriff ohne Panorama), ein Ausschlag daempft nur die Gegenseite, linear bis 0.
/// Nicht endlich zaehlt als Mitte.
fn balance_gains(pan: f32, level: f32) -> (f32, f32) {
    let pan = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (level * (1.0 - pan).min(1.0), level * (1.0 + pan).min(1.0))
}

/// Ob ein Send ohne Rampe auf beiden Seiten auf 0 steht.
fn send_off((left, right): &(Ramp, Ramp)) -> bool {
    left.is_settled() && right.is_settled() && left.get() == 0.0 && right.get() == 0.0
}

/// Mischt die Sends der Quelle, deren Abgriff `pre` entspricht, mit Pegel und Balance in die Busse
/// ihrer Ziele. Ein Send, dessen Rampen auf 0 stehen, rechnet nicht und weckt sein Ziel nicht.
fn send_taps(
    ctx: &SendCtx<'_>,
    ramps: &mut [(Ramp, Ramp)],
    pre: bool,
    bus_l: &mut [f32],
    bus_r: &mut [f32],
    used: &mut [bool],
    content: &mut [bool],
) {
    let Some(routes) = ctx.routes else { return };
    for (route, ramp) in routes.iter().zip(ramps.iter_mut()) {
        let Some((b, is_pre)) = *route else { continue };
        if is_pre != pre || send_off(ramp) {
            continue;
        }
        claim(bus_l, bus_r, used, content, b);
        let (Some((sl, dl)), Some((sr, dr))) = (
            split_pair(bus_l, ctx.src, b, ctx.n),
            split_pair(bus_r, ctx.src, b, ctx.n),
        ) else {
            continue; // kann nicht vorkommen, `normalize` verwirft `b == src`
        };
        for (((dl, dr), &l), &r) in dl
            .iter_mut()
            .zip(dr.iter_mut())
            .zip(sl.iter())
            .zip(sr.iter())
        {
            *dl += l * ramp.0.tick();
            *dr += r * ramp.1.tick();
        }
    }
}

/// Bus `src` und Bus `dst` getrennt veraenderlich aus einem Puffer mit `NOTE_BLOCK` Frames je Bus,
/// je `n` Frames. `None`, wenn beide gleich sind oder ausserhalb liegen.
fn split_pair(
    buf: &mut [f32],
    src: usize,
    dst: usize,
    n: usize,
) -> Option<(&mut [f32], &mut [f32])> {
    let (s, d) = (src.checked_mul(NOTE_BLOCK)?, dst.checked_mul(NOTE_BLOCK)?);
    if src < dst {
        let (lo, hi) = buf.split_at_mut_checked(d)?;
        Some((lo.get_mut(s..s + n)?, hi.get_mut(..n)?))
    } else if dst < src {
        let (lo, hi) = buf.split_at_mut_checked(s)?;
        Some((hi.get_mut(..n)?, lo.get_mut(d..d + n)?))
    } else {
        None
    }
}

/// Ob eine Spur zu hoeren ist: nicht stumm und, wenn irgendeine Spur Solo hat, selbst Solo.
pub(crate) fn audible(track: &PlanTrack, any_solo: bool) -> bool {
    !track.mute && (!any_solo || track.solo)
}

/// Setzt einen Live Wert in `track`, begrenzt wie `Plan::normalize`. Nicht endliche Werte
/// aendern nichts.
pub(crate) fn apply(track: &mut PlanTrack, value: PlanTrackValue) {
    match value {
        PlanTrackValue::Gain(g) if g.is_finite() => track.gain = g.clamp(0.0, MAX_TRACK_GAIN),
        PlanTrackValue::Pan(p) if p.is_finite() => track.pan = p.clamp(-1.0, 1.0),
        PlanTrackValue::SendLevel(slot, l) if l.is_finite() => {
            if let Some(Some(s)) = track.sends.get_mut(slot) {
                s.level = l.clamp(0.0, MAX_TRACK_GAIN);
            }
        }
        PlanTrackValue::SendPan(slot, p) if p.is_finite() => {
            if let Some(Some(s)) = track.sends.get_mut(slot) {
                s.pan = p.clamp(-1.0, 1.0);
            }
        }
        PlanTrackValue::Gain(_)
        | PlanTrackValue::Pan(_)
        | PlanTrackValue::SendLevel(..)
        | PlanTrackValue::SendPan(..) => {}
        PlanTrackValue::Mute(m) => track.mute = m,
        PlanTrackValue::Solo(s) => track.solo = s,
        PlanTrackValue::Instrument(i) => track.instrument = i,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(m: &PlanMixer) -> usize {
        m.override_len
    }

    fn plan_of(tracks: usize) -> Plan {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); tracks];
        p
    }

    #[test]
    fn only_the_tracks_of_the_plan_run_and_lost_ones_are_cleaned_up_once() {
        let mut m = PlanMixer::new(48_000.0);
        let mut p = plan_of(8);
        m.begin(&p);
        assert_eq!(m.span, 8, "ein Plan mit 8 Spuren rechnet 8 Busse");
        p = plan_of(PLAN_MIX_TRACKS + 5);
        m.begin(&p);
        assert_eq!(m.span, PLAN_MIX_TRACKS, "nie mehr als der Mixer fasst");
        p = plan_of(8);
        m.begin(&p);
        assert_eq!(
            m.span, PLAN_MIX_TRACKS,
            "die verlorenen Spuren werden aufgeraeumt"
        );
        m.begin(&p);
        assert_eq!(m.span, 8, "danach kosten sie nichts");
    }

    #[test]
    fn a_bus_past_the_span_runs_along_and_is_cleaned_up_in_the_next_chunk() {
        let mut m = PlanMixer::new(48_000.0);
        let p = plan_of(4);
        m.begin(&p);
        assert!(m.bus(20, 16).is_some());
        assert_eq!(m.span, 21);
        assert_eq!(&m.order[..21], &(0..21).collect::<Vec<_>>()[..]);
        m.begin(&p);
        assert_eq!(m.span, 21, "aufgeraeumt wird im naechsten Stueck");
        assert!(m.used.iter().all(|&u| !u));
        m.begin(&p);
        assert_eq!(m.span, 4);
    }

    #[test]
    fn an_override_is_kept_by_id_until_its_release_is_over() {
        let mut m = PlanMixer::new(48_000.0);
        m.set_override(5, true);
        m.set_override(5, true);
        assert_eq!(count(&m), 1, "dieselbe Kennung gilt einmal");
        // Aus ohne vorherigen Override tut nichts.
        m.set_override(6, false);
        assert_eq!(count(&m), 1);
        m.set_override(5, false);
        // Halbe Gleitzeit: noch da, mit halbem Anteil.
        m.advance_overrides((m.release_frames / 2.0) as usize);
        assert_eq!(count(&m), 1);
        assert!(m.overrides[0].weight > 0.4 && m.overrides[0].weight < 0.6);
        // Wieder an: voller Anteil, ohne Gleiten.
        m.set_override(5, true);
        m.advance_overrides(100_000);
        assert_eq!(count(&m), 1);
        assert_eq!(m.overrides[0].weight, 1.0);
        // Aus und lange genug: weg.
        m.set_override(5, false);
        m.advance_overrides(m.release_frames as usize + 1);
        assert_eq!(count(&m), 0);
    }

    #[test]
    fn a_full_table_ignores_further_overrides_and_frees_places_in_any_order() {
        let mut m = PlanMixer::new(48_000.0);
        for id in 0..PLAN_MAX_LANES as u32 + 20 {
            m.set_override(id, true);
        }
        assert_eq!(count(&m), PLAN_MAX_LANES);
        for id in (0..PLAN_MAX_LANES as u32).step_by(2) {
            m.set_override(id, false);
        }
        m.advance_overrides(m.release_frames as usize + 1);
        assert_eq!(count(&m), PLAN_MAX_LANES / 2);
        // Die uebrigen haben nur ungerade Kennungen und sind noch an.
        assert!(
            m.overrides[..count(&m)]
                .iter()
                .all(|e| e.id % 2 == 1 && e.on)
        );
        m.set_override(1_000, true);
        assert_eq!(count(&m), PLAN_MAX_LANES / 2 + 1);
    }

    #[test]
    fn gain_db_inverts_db_gain_inside_the_range() {
        for db in [-60.0f32, -20.0, -6.0, 0.0, 6.0, 12.0] {
            let back = gain_db(db_gain(db, MAX_TRACK_GAIN));
            assert!((back - db).abs() < 1e-3, "{db}: {back}");
        }
        assert_eq!(gain_db(0.0), LANE_SILENT_DB);
        assert_eq!(gain_db(f32::NAN), LANE_SILENT_DB);
    }
}
