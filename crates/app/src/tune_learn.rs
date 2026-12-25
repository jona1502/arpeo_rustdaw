//! Lerndurchlauf für Tune (ADR 0074): wie weit eine Stimme durchweg neben den Noten liegt.
//!
//! Tune lernt das beim Hören, braucht dafür aber ein paar Noten. Bis dahin gingen sie auf die
//! falsche Note, und ein Export (beginnt ohne Wissen) klänge anders als die zweite Wiedergabe.
//! [`learn`] rechnet darum das ganze Material der Spur einmal bis vor Tune und misst dort. Den
//! Wert bekommt Tune mit `SetInsertMiss`, dann stimmt schon die erste Note, und Wiedergabe,
//! Export und Einfrieren rechnen mit demselben Wert.
//!
//! * **Export und Einfrieren** rufen [`learn_all`] vor dem Rendern.
//! * **Wiedergabe.** [`TuneLearner`] rechnet in einem eigenen Thread. Play wartet nie darauf: bis
//!   der Wert da ist, lernt Tune beim Hören. Ändern sich Clips, Effekte davor oder die Tonart,
//!   rechnet er neu.
//! * **Ohne Wert** bleibt es beim Lernen beim Hören: Aufnahme und Mithören ohne Material, Tonart
//!   "Auto", Melodie als Ziel, eine Lane auf der Tonart, MIDI Spuren, Busse und der Master.
//! * **Mehrere Stimmen auf einer Spur.** Widerspricht das Gehörte dem Wert klar, gilt in Tune das
//!   Gehörte.
//! * **Plugins des Systems** vor Tune rechnen beim Lernen nicht mit, sie ändern die Tonhöhe kaum
//!   je, und ihre Instanzen gehören der Wiedergabe.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustdaw_dsp::rack::{RackKind, tuner};
use rustdaw_engine::InsertKind;
use rustdaw_model::{AssetId, AutoMode, AutoTarget, ClipContent, Project, Slot, TrackId};

use crate::clip_loader::ClipLoader;
use crate::export::render::{Audio, ExportJob, Length, render, span};
use crate::freeze::InsertSetting;
use crate::plan_build::AssetTiming;

/// So lange müssen Regler und Clips ruhen, bevor der Thread rechnet.
const QUIET: Duration = Duration::from_millis(250);
/// So lange wartet der Thread höchstens auf das Laden der Dateien.
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);

fn is_tune(insert: &InsertSetting) -> bool {
    insert.kind == InsertKind::Rack(RackKind::Tuner) && insert.plugin.is_none()
}

/// Nur was vor dem Platz `slot` der Spur zu hören ist, als eigenes Projekt. `None`, wenn es dort
/// nichts Festes zu lernen gibt.
fn before(project: &Project, track: TrackId, slot: usize) -> Option<Project> {
    let mut t = project.track(track)?.clone();
    t.clips
        .retain(|c| matches!(c.content, ClipContent::Audio { .. }));
    if t.clips.is_empty() {
        return None;
    }
    let mut knob_moves = false;
    t.lanes.retain(|lane| match lane.target {
        AutoTarget::Insert {
            track: of,
            slot: at,
            param,
        } if of == track && lane.mode != AutoMode::Off && !lane.points.is_empty() => {
            let at = usize::from(at);
            knob_moves |= at == slot && tuner::tells(param.0 as usize);
            at < slot
        }
        _ => false,
    });
    if knob_moves {
        return None;
    }
    // Alles hinter dem Platz und alles, was man nicht hört, soll kein neues Lernen auslösen.
    (t.volume_db, t.pan, t.mute, t.solo) = (0.0, 0.0, false, false);
    (t.output, t.sends) = (None, Default::default());
    (t.rec_arm, t.input, t.frozen) = (false, None, None);
    (t.name, t.color) = Default::default();
    t.take_groups.clear();
    t.inserts = std::array::from_fn(|_| Slot::Empty);
    let mut alone = Project::new("");
    alone.tempo_map = project.tempo_map.clone();
    alone.tracks = vec![t];
    Some(alone)
}

/// Eine Frage an [`measure`], gleiche Fragen haben dieselbe Antwort.
#[derive(Clone, Debug, PartialEq)]
struct Question {
    /// Aus [`before`].
    project: Project,
    /// Eingebaute Effekte vor Tune.
    inserts: Vec<InsertSetting>,
    /// Alle Regler von Tune, auf Startwert, was nicht zählt.
    knobs: Vec<f32>,
    sample_rate: u32,
}

impl Question {
    fn new(
        project: &Project,
        track: TrackId,
        sample_rate: u32,
        inserts: &[InsertSetting],
        slot: usize,
    ) -> Option<Self> {
        let tune = inserts.iter().find(|i| i.slot == slot && is_tune(i))?;
        let params = RackKind::Tuner.params();
        let knobs = (params.iter().enumerate())
            .map(|(i, p)| {
                let value = tune.values.get(i).copied().filter(|_| tuner::tells(i));
                value.unwrap_or(p.default)
            })
            .collect();
        Some(Self {
            project: before(project, track, slot)?,
            inserts: (inserts.iter())
                .filter(|i| i.slot < slot && !i.bypass && i.plugin.is_none())
                .cloned()
                .collect(),
            knobs,
            sample_rate,
        })
    }

    /// Rechnet das Material und misst. `None` ohne klares Ergebnis oder wenn `go_on` abbricht.
    fn measure(
        &self,
        assets: &[AssetTiming],
        audio: &mut Audio,
        go_on: &dyn Fn() -> bool,
    ) -> Option<f32> {
        let track = self.project.tracks.first()?.id;
        let job = ExportJob {
            project: &self.project,
            assets,
            sample_rate: self.sample_rate,
            inserts: &[(track, self.inserts.clone())],
            master_inserts: &[],
            master_gain: 1.0,
            rack: None,
        };
        let range = span(&job, false).ok()?;
        let length = Length::Exact(usize::try_from(range.1).ok()?);
        let x = render(&job, None, range, length, audio, &|_| go_on()).ok()?;
        go_on().then_some(())?;
        tuner::miss(&x.left, &x.right, self.sample_rate as f32, &self.knobs)
    }
}

/// Lernt für jedes Tune in `inserts` aus dem Material seiner Spur und trägt den Wert in
/// `InsertSetting::miss` ein. `go_on` liefert `false`, um abzubrechen.
pub fn learn_all(
    project: &Project,
    assets: &[AssetTiming],
    sample_rate: u32,
    inserts: &mut [(TrackId, Vec<InsertSetting>)],
    audio: &mut Audio,
    go_on: &dyn Fn() -> bool,
) {
    for (track, set) in inserts {
        // Von vorn: ein zweites Tune hört, was das erste mit seinem Wert daraus macht.
        let mut slots: Vec<usize> = set.iter().filter(|i| is_tune(i)).map(|i| i.slot).collect();
        slots.sort_unstable();
        for slot in slots {
            let miss = Question::new(project, *track, sample_rate, set, slot)
                .and_then(|q| q.measure(assets, audio, go_on));
            for i in set.iter_mut().filter(|i| i.slot == slot) {
                i.miss = miss;
            }
        }
    }
}

/// Der Stand des Songs für [`TuneLearner`].
#[derive(Clone, Debug)]
pub struct Material {
    /// Das Projekt, wie die laufende Engine es bekommt.
    pub project: Arc<Project>,
    /// Dauer und Ticks der Audio Dateien.
    pub assets: Arc<Vec<AssetTiming>>,
    /// Pfad je Audio Datei.
    pub paths: Arc<HashMap<AssetId, PathBuf>>,
    /// Abtastrate der Engine.
    pub sample_rate: u32,
}

/// Spur und Platz eines Tune.
pub type Place = (TrackId, usize);

struct Job {
    place: Place,
    id: u64,
    question: Question,
    material: Material,
}

struct Answer {
    place: Place,
    id: u64,
    miss: Option<f32>,
}

/// Lernt im Hintergrund für die Wiedergabe, siehe Moduldoku. Lebt in der Brücke.
#[derive(Default)]
pub struct TuneLearner {
    material: Option<Material>,
    /// Die letzte Frage je Tune mit ihrer Nummer.
    asked: HashMap<Place, (u64, Question)>,
    /// Dieselben Nummern für den Thread: eine Frage, die hier fehlt, rechnet er nicht weiter.
    wanted: Arc<Mutex<HashMap<Place, u64>>>,
    next: u64,
    /// Fragen ohne Antwort.
    #[cfg(test)]
    waiting: std::collections::HashSet<Place>,
    /// Der Thread, gestartet mit der ersten Frage.
    worker: Option<(Sender<Job>, Receiver<Answer>)>,
}

impl TuneLearner {
    /// Ein neuer Stand des Songs, wirkt mit dem nächsten [`TuneLearner::ask`].
    pub fn set_material(&mut self, material: Material) {
        self.material = Some(material);
    }

    /// Fragt nach jedem Tune in `tunes` (Spur, Platz, alle Inserts der Spur), wenn sich seit der
    /// letzten Frage etwas geändert hat. Liefert die Plätze, deren alter Wert nicht mehr gilt.
    pub fn ask(&mut self, tunes: Vec<(Place, Vec<InsertSetting>)>) -> Vec<Place> {
        let Some(material) = &self.material else {
            return Vec::new();
        };
        let mut stale = Vec::new();
        let mut asked = HashMap::new();
        let mut jobs = Vec::new();
        for (place, inserts) in tunes {
            let old = self.asked.remove(&place);
            let new = Question::new(
                &material.project,
                place.0,
                material.sample_rate,
                &inserts,
                place.1,
            );
            let Some(question) = new else {
                stale.push(place);
                continue;
            };
            if let Some((id, old)) = old {
                if old == question {
                    asked.insert(place, (id, old));
                    continue;
                }
                // Andere Clips singt meist dieselbe Stimme, bis zur Antwort hilft der alte Wert.
                // Bei einer anderen Tonart gilt er nicht.
                if old.knobs != question.knobs {
                    stale.push(place);
                }
            }
            self.next += 1;
            asked.insert(place, (self.next, question.clone()));
            jobs.push(Job {
                place,
                id: self.next,
                question,
                material: material.clone(),
            });
        }
        stale.extend(self.asked.drain().map(|(place, _)| place));
        self.asked = asked;
        *lock(&self.wanted) = (self.asked.iter()).map(|(p, (id, _))| (*p, *id)).collect();
        #[cfg(test)]
        {
            self.waiting.retain(|p| self.asked.contains_key(p));
            self.waiting.extend(jobs.iter().map(|j| j.place));
        }
        if !jobs.is_empty() {
            if self.worker.is_none() {
                self.worker = start(Arc::clone(&self.wanted));
            }
            if let Some((tx, _)) = &self.worker {
                for job in jobs {
                    let _ = tx.send(job);
                }
            }
        }
        stale
    }

    /// Neue Antworten, die noch gelten.
    pub fn answers(&mut self) -> Vec<(Place, Option<f32>)> {
        let Some((_, rx)) = &self.worker else {
            return Vec::new();
        };
        let known: Vec<_> = (rx.try_iter())
            .filter(|a| (self.asked.get(&a.place)).is_some_and(|(id, _)| *id == a.id))
            .map(|a| (a.place, a.miss))
            .collect();
        #[cfg(test)]
        known.iter().for_each(|(place, _)| {
            self.waiting.remove(place);
        });
        known
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.waiting.is_empty()
    }
}

impl Drop for TuneLearner {
    fn drop(&mut self) {
        lock(&self.wanted).clear();
    }
}

fn lock(wanted: &Mutex<HashMap<Place, u64>>) -> std::sync::MutexGuard<'_, HashMap<Place, u64>> {
    wanted.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Startet den Thread. Er endet, wenn der [`TuneLearner`] fällt.
fn start(wanted: Arc<Mutex<HashMap<Place, u64>>>) -> Option<(Sender<Job>, Receiver<Answer>)> {
    let (tx, jobs) = mpsc::channel::<Job>();
    let (done, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("arpeo-tune".to_owned())
        .spawn(move || {
            let mut open: Vec<Job> = Vec::new();
            loop {
                let next = if open.is_empty() {
                    jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    jobs.recv_timeout(QUIET)
                };
                match next {
                    Ok(job) => {
                        open.retain(|o| o.place != job.place);
                        open.push(job);
                        continue;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                let job = open.remove(0);
                let go_on = || lock(&wanted).get(&job.place) == Some(&job.id);
                if !go_on() {
                    continue;
                }
                let miss = work(&job, &go_on);
                let (place, id) = (job.place, job.id);
                if done.send(Answer { place, id, miss }).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some((tx, rx))
}

/// Lädt die Dateien der Spur ganz in den Speicher und rechnet.
fn work(job: &Job, go_on: &dyn Fn() -> bool) -> Option<f32> {
    let mut loader = ClipLoader::new(job.question.sample_rate, 1).ok()?;
    loader.set_stream_threshold(f64::INFINITY);
    for clip in &job.question.project.tracks.first()?.clips {
        if let ClipContent::Audio { asset, .. } = clip.content
            && let Some(path) = job.material.paths.get(&asset)
        {
            loader.request(asset, path);
        }
    }
    loader.wait_idle(LOAD_TIMEOUT);
    let mut audio = |a| loader.source(a);
    (job.question).measure(&job.material.assets, &mut audio, go_on)
}

#[cfg(test)]
#[path = "tune_learn_tests.rs"]
mod tests;
