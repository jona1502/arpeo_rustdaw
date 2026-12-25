//! Gestreamte Bereiche (ADR 0026, Nachtrag "Einbindung in den Plan"): derselbe Klang wie aus dem
//! Speicher, Suche und Schleife nach der Quittung, Unterlauf bei stehendem Lese Thread.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, FadeShape, FrameSource, Plan,
    PlanTrack, RegionFade, StreamCell, StreamKey, TempoTable, demo_engine,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const SR: u32 = 48_000;
const LEN: usize = 200_000;

fn sig(i: usize) -> f32 {
    0.05 + 0.2 * ((i * 7919) % 1000) as f32 / 1000.0
}

fn data() -> (Vec<f32>, Vec<f32>) {
    (
        (0..LEN).map(sig).collect(),
        (0..LEN).map(|i| -0.5 * sig(i)).collect(),
    )
}

/// Beobachtung und Steuerung einer Test Quelle von aussen.
#[derive(Default)]
struct Probe {
    /// Zahl der angeforderten Suchen.
    seeks: AtomicU64,
    /// Zahl der Unterlaeufe.
    underruns: AtomicU64,
    /// Der "Lese Thread" steht: Suchen werden nicht quittiert, Lesen liefert nichts.
    starved: AtomicBool,
}

/// Quelle aus dem Speicher mit dem Verhalten des echten Stroms: eine Suche gilt erst nach
/// `ack_after` Abfragen von `ready` als quittiert.
struct MemSource {
    frames: Vec<f32>,
    pos: u64,
    want: Option<(u64, u32)>,
    ack_after: u32,
    probe: Arc<Probe>,
}

impl MemSource {
    fn new(start: u64, ack_after: u32, probe: Arc<Probe>) -> Self {
        let (l, r) = data();
        Self {
            frames: l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).collect(),
            pos: start,
            want: None,
            ack_after,
            probe,
        }
    }
}

impl FrameSource for MemSource {
    fn position(&mut self) -> u64 {
        self.pos
    }

    fn ready(&mut self) -> bool {
        if let Some((target, polls)) = &mut self.want {
            if self.probe.starved.load(Ordering::Relaxed) {
                return false;
            }
            if *polls < self.ack_after {
                *polls += 1;
                return false;
            }
            self.pos = *target;
            self.want = None;
        }
        true
    }

    fn seek(&mut self, frame: u64) {
        self.probe.seeks.fetch_add(1, Ordering::Relaxed);
        self.want = Some((frame, 0));
    }

    fn read(&mut self, out: &mut [f32]) -> usize {
        if self.probe.starved.load(Ordering::Relaxed) {
            self.probe.underruns.fetch_add(1, Ordering::Relaxed);
            return 0;
        }
        let at = self.pos as usize * 2;
        let n = (out.len() / 2 * 2).min(self.frames.len().saturating_sub(at));
        out[..n].copy_from_slice(&self.frames[at..at + n]);
        self.pos += (n / 2) as u64;
        n / 2
    }
}

fn memory() -> Arc<ClipAudio> {
    let (l, r) = data();
    Arc::new(ClipAudio::new(l, r))
}

const KEY: StreamKey = StreamKey { file: 1, offset: 0 };

fn streamed(start: u64, ack_after: u32, probe: &Arc<Probe>) -> (Arc<ClipAudio>, StreamCell) {
    let audio = Arc::new(ClipAudio::streamed(LEN));
    let cell = StreamCell::new(
        &audio,
        StreamKey {
            offset: start,
            ..KEY
        },
        Box::new(MemSource::new(start, ack_after, Arc::clone(probe))),
        Box::new(()),
    )
    .unwrap();
    (audio, cell)
}

fn fade() -> RegionFade {
    RegionFade {
        in_len: 300,
        out_len: 500,
        out_from: 2_500,
        shape: FadeShape::EqualPower,
    }
}

fn region(audio: Arc<ClipAudio>, offset: u64, len: u64, fade: RegionFade) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        start_sample: 1_000,
        len_samples: len,
        source_offset_samples: offset,
        gain: 0.8,
        fade,
        track: 0,
        audio,
    }
}

fn mem(offset: u64, len: u64, fade: RegionFade) -> (AudioRegion, Vec<StreamCell>) {
    (region(memory(), offset, len, fade), vec![])
}

fn strm(
    start: u64,
    ack: u32,
    probe: &Arc<Probe>,
    len: u64,
    fade: RegionFade,
) -> (AudioRegion, Vec<StreamCell>) {
    let (audio, cell) = streamed(start, ack, probe);
    (region(audio, start, len, fade), vec![cell])
}

fn setup(
    r: (AudioRegion, Vec<StreamCell>),
    loop_range: Option<(u64, u64)>,
) -> (Engine, CommandSender) {
    let (r, streams) = r;
    let (mut e, mut tx) = demo_engine(SR as f32);
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![PlanTrack::default()];
    p.regions = vec![r];
    p.streams = streams;
    p.loop_range = loop_range;
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(Box::new(p)).unwrap();
    if loop_range.is_some() {
        tx.send(Command::SetLoop { on: true }).unwrap();
    }
    e.render(&mut [0.0; 2]);
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v.abs()).sum()
}

#[test]
fn streamed_region_is_bit_identical_with_offset_and_fades() {
    for block in [1usize, 37, 256, 1000] {
        let probe = Arc::new(Probe::default());
        // Quelle steht schon am Offset, wie nach einem Voraus Suchen der Steuerseite.
        let (mut a, mut ta) = setup(mem(777, 3_000, fade()), None);
        let (mut b, mut tb) = setup(strm(777, 0, &probe, 3_000, fade()), None);
        ta.send(Command::Play).unwrap();
        tb.send(Command::Play).unwrap();
        let x = render(&mut a, 6_000, block);
        let y = render(&mut b, 6_000, block);
        assert!(energy(&x) > 100.0, "Referenz ist nicht still");
        assert_eq!(x, y, "Block {block}");
        assert_eq!(probe.seeks.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn seek_into_streamed_region_matches_memory_after_acknowledgement() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm(0, 3, &probe, len, RegionFade::NONE), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let _ = (render(&mut a, 3_000, 256), render(&mut b, 3_000, 256));
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Seek { tick: 40_000 }).unwrap();
    }
    let x = render(&mut a, 20_000, 256);
    let y = render(&mut b, 20_000, 256);
    assert!(
        probe.seeks.load(Ordering::Relaxed) >= 1,
        "Suche angefordert"
    );
    // Bis zur Quittung (Einblenden, Vorlauf der Suche) darf es still sein, nie falsch.
    let cut = 10_000 * 2;
    assert_eq!(x[cut..], y[cut..]);
    assert!(energy(&y[cut..]) > 100.0);
    assert!(
        // Die ersten Frames nach dem Seek sind die Ueberblendung, in der der neue Strom noch
        // schweigt, der Schweif aber klingt.
        y[800..cut]
            .chunks(2)
            .zip(x[800..cut].chunks(2))
            .all(|(g, e)| g == [0.0, 0.0] || g == e),
        "vor der Quittung nur Stille oder die richtigen Samples"
    );
}

#[test]
fn loop_wraps_into_streamed_region() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let lp = Some((1_000, 31_000));
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), lp);
    let (mut b, mut tb) = setup(strm(0, 2, &probe, len, RegionFade::NONE), lp);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let x = render(&mut a, 100_000, 256);
    let y = render(&mut b, 100_000, 256);
    assert!(
        probe.seeks.load(Ordering::Relaxed) >= 2,
        "je Runde eine Suche"
    );
    // Jede Runde hat ihren Anfang verloren (Vorlauf der Suche), der Rest klingt gleich.
    for round in 1..3 {
        let from = (round * 30_000 + 12_000) * 2;
        let to = ((round + 1) * 30_000) * 2;
        assert_eq!(x[from..to], y[from..to], "Runde {round}");
    }
}

#[test]
fn underrun_is_counted_and_silent_while_worker_is_paused() {
    let probe = Arc::new(Probe::default());
    let (mut b, mut tb) = setup(strm(0, 0, &probe, 100_000, RegionFade::NONE), None);
    tb.send(Command::Play).unwrap();
    let ok = render(&mut b, 4_000, 256);
    assert!(energy(&ok) > 10.0);
    probe.starved.store(true, Ordering::Relaxed);
    let silent = render(&mut b, 4_000, 256);
    // Die Engine hat Latenz (Begrenzer), der Anfang des Abschnitts ist noch das Ende davor.
    assert_eq!(energy(&silent[1_000..]), 0.0);
    assert!(probe.underruns.load(Ordering::Relaxed) > 0);
    probe.starved.store(false, Ordering::Relaxed);
    let back = render(&mut b, 30_000, 256);
    assert!(
        energy(&back[40_000..]) > 10.0,
        "spielt nach dem Unterlauf weiter"
    );
}

/// Plan wie `setup` baut ihn, fuer einen Tausch.
fn swap_plan(id: u32, r: (AudioRegion, Vec<StreamCell>)) -> Box<Plan> {
    let (r, streams) = r;
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![PlanTrack::default()];
    p.regions = vec![r];
    p.streams = streams;
    Box::new(p)
}

#[test]
fn plan_swap_mid_region_hands_the_running_stream_over_without_a_gap() {
    let (old_probe, new_probe) = (Arc::new(Probe::default()), Arc::new(Probe::default()));
    let len = 100_000;
    let (mut a, mut ta) = setup(mem(777, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm(777, 0, &old_probe, len, RegionFade::NONE), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let mut x = render(&mut a, 3_000, 256);
    let mut y = render(&mut b, 3_000, 256);
    // Der neue Plan bringt einen frischen Strom mit, der noch am Anfang der Datei steht. Haette
    // die Engine ihn benutzt, muesste er suchen (und der Bereich schwiege).
    ta.set_plan(swap_plan(2, mem(777, len, RegionFade::NONE)))
        .unwrap();
    let (audio, _) = streamed(777, 0, &new_probe);
    let fresh = StreamCell::new(
        &audio,
        StreamKey {
            file: 1,
            offset: 777,
        },
        Box::new(MemSource::new(0, 0, Arc::clone(&new_probe))),
        Box::new(()),
    )
    .unwrap();
    tb.set_plan(swap_plan(
        2,
        (region(audio, 777, len, RegionFade::NONE), vec![fresh]),
    ))
    .unwrap();
    x.extend(render(&mut a, 6_000, 256));
    y.extend(render(&mut b, 6_000, 256));
    // Ab dem Ende der Ueberblendung klingt es wie ohne Tausch.
    let from = 2 * (3_000 + 300);
    assert_eq!(x[from..], y[from..]);
    assert!(energy(&y[from..]) > 100.0);
    assert_eq!(old_probe.seeks.load(Ordering::Relaxed), 0);
    assert_eq!(
        new_probe.seeks.load(Ordering::Relaxed),
        0,
        "frischer Strom blieb ungenutzt"
    );
}

/// Wie `strm`, dazu der Kopf der Quelle `[head_from, head_from + head_len)` im Speicher.
fn strm_head(
    start: u64,
    ack: u32,
    probe: &Arc<Probe>,
    len: u64,
    head: (usize, usize),
) -> (AudioRegion, Vec<StreamCell>) {
    let (r, mut cells) = strm(start, ack, probe, len, RegionFade::NONE);
    let (l, rr) = data();
    let (from, n) = head;
    cells[0].set_head(
        from as u64,
        l[from..from + n].to_vec(),
        rr[from..from + n].to_vec(),
    );
    (r, cells)
}

#[test]
fn seek_while_stopped_positions_the_stream_before_play() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm(0, 3, &probe, len, RegionFade::NONE), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Seek { tick: 40_000 }).unwrap();
    }
    let _ = (render(&mut a, 2_000, 256), render(&mut b, 2_000, 256));
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let x = render(&mut a, 6_000, 256);
    let y = render(&mut b, 6_000, 256);
    // Ohne Vorab Suche waere der Bereich rund 100 ms (4 800 Frames) still.
    let cut = 2 * 1_500;
    assert!(energy(&y[cut..]) > 100.0);
    assert_eq!(x[cut..], y[cut..]);
}

#[test]
fn seek_while_playing_resumes_within_a_few_blocks() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm(0, 3, &probe, len, RegionFade::NONE), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let _ = (render(&mut a, 3_000, 256), render(&mut b, 3_000, 256));
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Seek { tick: 40_000 }).unwrap();
    }
    let x = render(&mut a, 8_000, 256);
    let y = render(&mut b, 8_000, 256);
    let cut = 2 * 2_000;
    assert!(energy(&y[cut..]) > 100.0);
    assert_eq!(x[cut..], y[cut..]);
}

#[test]
fn loop_wrap_plays_from_the_head_cache_while_the_stream_refills() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let lp = Some((1_000, 31_000));
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), lp);
    // Kopf: die ersten 12 000 Frames ab dem Schleifenanfang (Quelle ab 0).
    let (mut b, mut tb) = setup(strm_head(0, 2, &probe, len, (0, 12_000)), lp);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let x = render(&mut a, 105_000, 256);
    let y = render(&mut b, 105_000, 256);
    // Ohne Kopf fehlen nach jedem Wechsel rund 4 800 Frames, mit Kopf nur die Ueberblendung.
    for wrap in [31_000usize, 61_000, 91_000] {
        let (from, to) = (2 * (wrap + 300), 2 * (wrap + 11_000));
        assert!(energy(&y[from..to]) > 100.0, "Wechsel bei {wrap}");
        assert_eq!(x[from..to], y[from..to], "Wechsel bei {wrap}");
    }
    // Hinter dem Kopf uebernimmt der Strom ohne Luecke, nach der Suche auf sein Ende.
    let to = 2 * 60_000;
    assert_eq!(x[2 * 44_000..to], y[2 * 44_000..to]);
}

#[test]
fn head_cache_covers_a_starved_stream_until_it_ends() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let lp = Some((1_000, 31_000));
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), lp);
    let (mut b, mut tb) = setup(strm_head(0, 2, &probe, len, (0, 12_000)), lp);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let mut x = render(&mut a, 31_000 + 500, 256);
    let mut y = render(&mut b, 31_000 + 500, 256);
    probe.starved.store(true, Ordering::Relaxed);
    x.extend(render(&mut a, 8_000, 256));
    y.extend(render(&mut b, 8_000, 256));
    let (from, to) = (2 * (31_000 + 500), 2 * (31_000 + 8_500));
    assert_eq!(x[from..to], y[from..to]);
}

/// Derselbe Bereich an anderer Stelle im Song, als Plan `id`. Der Strom behaelt seinen Schluessel.
fn moved(id: u32, (mut r, cells): (AudioRegion, Vec<StreamCell>), start: u64) -> Box<Plan> {
    r.start_sample = start;
    swap_plan(id, (r, cells))
}

/// Ein verschobener Bereich unter dem Abspielkopf klingt nach der Ueberblendung sofort richtig:
/// erst aus dem Kopf im Speicher, dann nahtlos aus dem Strom. Auch mehrmals schnell nacheinander,
/// und der Kopf am Schleifenanfang bleibt daneben erhalten.
#[test]
fn a_moved_region_plays_from_its_head_without_a_gap() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm(0, 6, &probe, len, RegionFade::NONE), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let mut x = render(&mut a, 20_000, 256);
    let mut y = render(&mut b, 20_000, 256);
    let (l, r) = data();
    // Je Tausch: Beginn des Bereichs und wie viel danach gespielt wird.
    for (id, start, frames) in [
        (2u32, 9_000u64, 2_000usize),
        (3, 4_000, 1_000),
        (4, 15_000, 40_000),
    ] {
        let now = x.len() as u64 / 2;
        let src = now as usize - start as usize;
        ta.set_plan(moved(id, mem(0, len, RegionFade::NONE), start))
            .unwrap();
        let (region, mut cells) = strm(0, 6, &probe, len, RegionFade::NONE);
        for range in [src..src + 12_000, 0..3_000] {
            let head = (l[range.clone()].to_vec(), r[range.clone()].to_vec());
            cells[0].set_head(range.start as u64, head.0, head.1);
        }
        tb.set_plan(moved(id, (region, cells), start)).unwrap();
        x.extend(render(&mut a, frames, 256));
        y.extend(render(&mut b, frames, 256));
        let from = 2 * (now as usize + 300);
        assert!(energy(&y[from..]) > 10.0, "Tausch {id}");
        assert_eq!(x[from..], y[from..], "Tausch {id}");
    }
}

/// Waehrend der Ueberblendung klingt der alte Plan weiter, auch wenn sein Strom schon dem neuen
/// gehoert: kein Loch und kein Knacks beim Tausch, auch nicht bei einem zweiten mitten darin.
#[test]
fn a_plan_swap_of_a_stream_has_no_step() {
    for (start, gap) in [
        (1_000u64, 5_000usize),
        (1_000, 100),
        (4_000, 5_000),
        (4_000, 70),
    ] {
        let probe = Arc::new(Probe::default());
        let len = 100_000;
        let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
        let (mut b, mut tb) = setup(strm(0, 6, &probe, len, RegionFade::NONE), None);
        for tx in [&mut ta, &mut tb] {
            tx.send(Command::Play).unwrap();
        }
        let mut x = render(&mut a, 20_000, 128);
        let mut y = render(&mut b, 20_000, 128);
        let (l, r) = data();
        for (id, frames) in [(2u32, gap), (3, 5_000), (4, 20_000)] {
            // Jeder zweite Tausch bringt den Bereich zurueck.
            let start = if id % 2 == 0 { start } else { 1_000 };
            let src = x.len() / 2 - start as usize;
            let (region, mut cells) = strm(0, 6, &probe, len, RegionFade::NONE);
            let head = src..src + 9_000;
            cells[0].set_head(src as u64, l[head.clone()].to_vec(), r[head].to_vec());
            ta.set_plan(moved(id, mem(0, len, RegionFade::NONE), start))
                .unwrap();
            tb.set_plan(moved(id, (region, cells), start)).unwrap();
            x.extend(render(&mut a, frames, 128));
            y.extend(render(&mut b, frames, 128));
        }
        let bad = x.iter().zip(&y).position(|(a, b)| a != b);
        assert_eq!(bad.map(|i| i / 2), None, "Beginn {start}, Abstand {gap}");
    }
}

/// Ein Tausch ohne Bewegung laesst einen Strom laufen, der richtig steht, auch wenn der Kopf am
/// Schleifenanfang seine Stelle noch gerade abdeckt.
#[test]
fn a_running_stream_does_not_jump_to_the_end_of_a_head() {
    let probe = Arc::new(Probe::default());
    let len = 100_000;
    let head = (18_000, 1_200);
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm_head(0, 6, &probe, len, head), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    // Der Bereich beginnt bei 1 000: 200 Frames vor dem Ende des Kopfes.
    let mut x = render(&mut a, 20_000, 128);
    let mut y = render(&mut b, 20_000, 128);
    ta.set_plan(moved(2, mem(0, len, RegionFade::NONE), 1_000))
        .unwrap();
    tb.set_plan(moved(2, strm_head(0, 6, &probe, len, head), 1_000))
        .unwrap();
    x.extend(render(&mut a, 20_000, 128));
    y.extend(render(&mut b, 20_000, 128));
    let bad = x.iter().zip(&y).position(|(a, b)| a != b);
    assert_eq!(bad.map(|i| i / 2), None);
}

/// Liegt der verschobene Bereich vor dem Abspielkopf, steht sein Strom bereit, wenn er beginnt.
#[test]
fn a_region_moved_ahead_starts_on_time() {
    let probe = Arc::new(Probe::default());
    let len = 60_000;
    let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
    let (mut b, mut tb) = setup(strm(0, 0, &probe, len, RegionFade::NONE), None);
    for tx in [&mut ta, &mut tb] {
        tx.send(Command::Play).unwrap();
    }
    let mut x = render(&mut a, 20_000, 256);
    let mut y = render(&mut b, 20_000, 256);
    ta.set_plan(moved(2, mem(0, len, RegionFade::NONE), 26_000))
        .unwrap();
    tb.set_plan(moved(2, strm(0, 0, &probe, len, RegionFade::NONE), 26_000))
        .unwrap();
    x.extend(render(&mut a, 20_000, 256));
    y.extend(render(&mut b, 20_000, 256));
    let from = 2 * 20_300;
    assert!(energy(&y[from..]) > 100.0);
    assert_eq!(x[from..], y[from..]);
}

#[test]
fn a_starved_stream_stays_locked_to_the_song_position_afterwards() {
    // Mehrere Bereiche, einer davon mit spaetem Lese Thread: nach dem Unterlauf muss er
    // Sample genau auf der Position des Stuecks liegen, nicht um die Dauer der Stille versetzt.
    for (starve_from, starve_len) in [(3_000usize, 700usize), (3_000, 3_000), (3_000, 8_000)] {
        let probe = Arc::new(Probe::default());
        let len = 100_000;
        let (mut a, mut ta) = setup(mem(0, len, RegionFade::NONE), None);
        let (mut b, mut tb) = setup(strm(0, 0, &probe, len, RegionFade::NONE), None);
        for tx in [&mut ta, &mut tb] {
            tx.send(Command::Play).unwrap();
        }
        let mut x = render(&mut a, starve_from, 256);
        let mut y = render(&mut b, starve_from, 256);
        probe.starved.store(true, Ordering::Relaxed);
        x.extend(render(&mut a, starve_len, 256));
        y.extend(render(&mut b, starve_len, 256));
        probe.starved.store(false, Ordering::Relaxed);
        x.extend(render(&mut a, 30_000, 256));
        y.extend(render(&mut b, 30_000, 256));
        // Ab dem Ende der Stille plus Aufholen (Verwerfen, hoechstens eine Suche) ist alles
        // gleich, Sample fuer Sample.
        let from = 2 * (starve_from + starve_len + 12_000);
        assert!(energy(&y[from..]) > 100.0, "Unterlauf {starve_len}");
        assert_eq!(x[from..], y[from..], "Unterlauf {starve_len}");
    }
}

/// `n` Bereiche, die alle bei Frame 1 000 beginnen und aus verschiedenen Offsets (`i * 50`) der
/// Quelle spielen, je mit eigenem Strom (Schluessel `file 1, offset i * 50`). Die Quelle steht auf
/// `at(offset)`: der Offset ("laeuft schon") oder Frame 0 ("frisch").
fn many(n: usize, probes: &[Arc<Probe>], fresh: bool) -> (Vec<AudioRegion>, Vec<StreamCell>) {
    let mut regions = Vec::new();
    let mut cells = Vec::new();
    for (i, probe) in probes.iter().enumerate().take(n) {
        let offset = i as u64 * 50;
        let audio = Arc::new(ClipAudio::streamed(LEN));
        let at = if fresh { 0 } else { offset };
        cells.push(
            StreamCell::new(
                &audio,
                StreamKey { file: 1, offset },
                Box::new(MemSource::new(at, 0, Arc::clone(probe))),
                Box::new(()),
            )
            .unwrap(),
        );
        let mut r = region(audio, offset, 100_000, RegionFade::NONE);
        r.gain = 0.01;
        regions.push(r);
    }
    (regions, cells)
}

fn many_plan(id: u32, parts: (Vec<AudioRegion>, Vec<StreamCell>)) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![PlanTrack::default()];
    p.regions = parts.0;
    p.streams = parts.1;
    Box::new(p)
}

fn probes(n: usize) -> Vec<Arc<Probe>> {
    (0..n).map(|_| Arc::new(Probe::default())).collect()
}

#[test]
fn plan_swap_hands_over_every_stream_also_beyond_64() {
    const N: usize = 150;
    let (running, fresh) = (probes(N), probes(N));
    let play = |swap: bool| {
        let (mut e, mut tx) = demo_engine(SR as f32);
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.set_plan(many_plan(1, many(N, &running, false))).unwrap();
        e.render(&mut [0.0; 2]);
        tx.send(Command::Play).unwrap();
        let mut out = render(&mut e, 3_000, 256);
        if swap {
            tx.set_plan(many_plan(2, many(N, &fresh, true))).unwrap();
        }
        out.extend(render(&mut e, 6_000, 256));
        out
    };
    let straight = play(false);
    let swapped = play(true);
    // Ab dem Ende der Ueberblendung klingt es wie ohne Tausch: jeder laufende Strom ist beim
    // neuen Plan angekommen, auch die hinter Index 64.
    let from = 2 * (3_000 + 300);
    assert!(energy(&swapped[from..]) > 10.0);
    assert_eq!(straight[from..], swapped[from..]);
    for (i, p) in fresh.iter().enumerate() {
        assert_eq!(
            p.seeks.load(Ordering::Relaxed),
            0,
            "frischer Strom {i} blieb ungenutzt"
        );
    }
}

#[test]
fn plan_swap_matches_streams_by_key_in_any_order_and_starts_the_unmatched() {
    let (old, new) = (probes(5), probes(5));
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    // Alt: Offsets 0, 50, 100, 150, 200. Neu, in anderer Reihenfolge: 200, 100, 999, 0, 123.
    tx.set_plan(many_plan(1, many(5, &old, false))).unwrap();
    e.render(&mut [0.0; 2]);
    let offsets = [200, 100, 999, 0, 123];
    let cells = offsets
        .iter()
        .zip(&new)
        .map(|(&offset, probe)| {
            let audio = Arc::new(ClipAudio::streamed(LEN));
            StreamCell::new(
                &audio,
                StreamKey { file: 1, offset },
                Box::new(MemSource::new(0, 0, Arc::clone(probe))),
                Box::new(()),
            )
            .unwrap()
        })
        .collect();
    tx.set_plan(many_plan(2, (Vec::new(), cells))).unwrap();
    e.render(&mut [0.0; 2]);
    // Wer im alten Plan einen Strom hat (200, 100, 0), bekommt ihn und bleibt unberuehrt. Wer
    // keinen hat (999, 123), startet genau einmal auf seinem Offset.
    let seeks: Vec<u64> = new
        .iter()
        .map(|p| p.seeks.load(Ordering::Relaxed))
        .collect();
    assert_eq!(seeks, [0, 0, 1, 0, 1]);
    for p in &old {
        assert_eq!(p.seeks.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn first_plan_starts_its_streams_on_their_offset() {
    let probe = Arc::new(Probe::default());
    // Die Quelle steht auf Frame 0, der Schluessel sagt 777: die Engine stellt sie vor.
    let audio = Arc::new(ClipAudio::streamed(LEN));
    let cell = StreamCell::new(
        &audio,
        StreamKey {
            file: 1,
            offset: 777,
        },
        Box::new(MemSource::new(0, 0, Arc::clone(&probe))),
        Box::new(()),
    )
    .unwrap();
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.set_plan(many_plan(
        1,
        (
            vec![region(audio, 777, 100_000, RegionFade::NONE)],
            vec![cell],
        ),
    ))
    .unwrap();
    e.render(&mut [0.0; 2]);
    e.render(&mut [0.0; 2]);
    assert_eq!(probe.seeks.load(Ordering::Relaxed), 1);
}

/// `n` gestreamte Bereiche mit den Schluesseln `offset = i * 50`. `order` bestimmt die
/// Reihenfolge, in der die Zellen in `Plan::streams` stehen (die Bereiche bleiben nach Beginn
/// sortiert). `dup` legt je zwei Bereiche denselben Schluessel (und eigene Zellen) an.
fn keyed(
    n: usize,
    probes: &[Arc<Probe>],
    reversed: bool,
    dup: bool,
) -> (Vec<AudioRegion>, Vec<StreamCell>) {
    let mut regions = Vec::new();
    let mut cells = Vec::new();
    for (i, probe) in probes.iter().enumerate().take(n) {
        let offset = (if dup { i / 2 } else { i }) as u64 * 50;
        let audio = Arc::new(ClipAudio::streamed(LEN));
        cells.push(
            StreamCell::new(
                &audio,
                StreamKey { file: 1, offset },
                Box::new(MemSource::new(offset, 0, Arc::clone(probe))),
                Box::new(()),
            )
            .unwrap(),
        );
        let mut r = region(audio, offset, 100_000, RegionFade::NONE);
        r.start_sample = 1_000 + i as u64;
        r.gain = 0.01 * (1 + i % 3) as f32;
        regions.push(r);
    }
    if reversed {
        cells.reverse();
    }
    (regions, cells)
}

/// Seek und Schleife stellen jeden Strom, gleich in welcher Reihenfolge `Plan::streams` ihn
/// fuehrt und ob Schluessel doppelt vorkommen: Ausgabe und Zahl der Suchen sind gleich.
#[test]
fn seek_and_loop_serve_every_region_whatever_the_stream_order() {
    const N: usize = 90;
    for dup in [false, true] {
        let run = |reversed: bool| {
            let ps = probes(N);
            let (mut e, mut tx) = demo_engine(SR as f32);
            tx.send(Command::SetMaster(1.0)).unwrap();
            let mut p = many_plan(1, keyed(N, &ps, reversed, dup));
            p.loop_range = Some((20_000, 30_000));
            tx.set_plan(p).unwrap();
            tx.send(Command::SetLoop { on: true }).unwrap();
            e.render(&mut [0.0; 2]);
            tx.send(Command::Play).unwrap();
            let mut out = render(&mut e, 2_000, 128);
            tx.send(Command::Seek { tick: 15_000 }).unwrap();
            out.extend(render(&mut e, 20_000, 128));
            let seeks: Vec<u64> = ps.iter().map(|p| p.seeks.load(Ordering::Relaxed)).collect();
            (out, seeks)
        };
        let (a, sa) = run(false);
        let (b, sb) = run(true);
        assert!(energy(&a) > 10.0, "dup {dup}: Referenz ist nicht still");
        assert_eq!(a, b, "dup {dup}: Ausgabe");
        assert!(
            sa.iter().all(|&s| s >= 1),
            "dup {dup}: jeder Strom wird gesucht: {sa:?}"
        );
        assert_eq!(sa.iter().sum::<u64>(), sb.iter().sum::<u64>(), "dup {dup}");
    }
}

/// Ein gestreamter Bereich ohne Zelle schweigt, ohne Panic, auch bei Seek und Schleife.
#[test]
fn streamed_region_without_a_cell_is_silent_on_seek_and_loop() {
    let ps = probes(3);
    let (regions, mut cells) = keyed(3, &ps, false, false);
    cells.remove(1);
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    let mut p = many_plan(1, (regions, cells));
    p.loop_range = Some((20_000, 30_000));
    tx.set_plan(p).unwrap();
    tx.send(Command::SetLoop { on: true }).unwrap();
    tx.send(Command::Play).unwrap();
    let _ = render(&mut e, 2_000, 128);
    tx.send(Command::Seek { tick: 15_000 }).unwrap();
    let out = render(&mut e, 20_000, 128);
    assert!(energy(&out) > 1.0);
    assert_eq!(ps[1].seeks.load(Ordering::Relaxed), 0);
}
