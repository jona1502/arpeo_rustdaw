#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::import::{AssetInfo, AssetTable};
    use rustdaw_model::{
        AssetId, Clip, ClipContent, ClipId, Fades, Project, Rgb, Tick, Track, TrackKind,
    };

    /// Eine 10 s lange Datei, die bei 120 BPM importiert wurde (19200 Ticks).
    fn file(path: &str, seconds: f64, nominal: u64) -> AssetInfo {
        AssetInfo {
            path: PathBuf::from(path),
            duration_seconds: seconds,
            nominal_ticks: Tick(nominal),
            peaks: Vec::new(),
            detail: None,
        }
    }

    fn audio_clip(id: u32, asset: AssetId, start: u64, length: u64, offset: u64) -> Clip {
        Clip {
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                asset,
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        }
    }

    fn midi_clip(id: u32) -> Clip {
        Clip {
            id: ClipId(id),
            start: Tick::ZERO,
            length: Tick(1920),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    /// Projekt bei 120 BPM (1 s = 1920 Ticks) mit den Clips auf einer Audio Spur.
    fn project_with(clips: Vec<Clip>) -> Project {
        let mut project = Project::new("t");
        let id = project.next_track_id();
        let mut track = Track::new(id, "1", Rgb(1, 2, 3), TrackKind::Audio);
        track.clips = clips;
        project.tracks.push(track);
        project
    }

    fn setup(clip: impl FnOnce(AssetId) -> Clip, seconds: f64, nominal: u64) -> (Project, AssetTable) {
        let mut assets = AssetTable::new();
        let id = assets.register(file("/m/pad.wav", seconds, nominal));
        (project_with(vec![clip(id)]), assets)
    }

    fn request(path: &str, src_start: f64, len: f64, start: u64, end: u64) -> ChordRequest {
        ChordRequest {
            path: PathBuf::from(path),
            src_start_sec: src_start,
            len_sec: len,
            clip_start: Tick(start),
            clip_end: Tick(end),
        }
    }

    fn span(start: f64, end: f64, label: Option<&str>) -> ChordSpan {
        ChordSpan {
            start_sec: start,
            end_sec: end,
            label: label.map(str::to_string),
            confidence: 0.8,
        }
    }

    fn report(spans: Vec<ChordSpan>) -> ChordReport {
        ChordReport {
            key: Some("C Dur".to_string()),
            spans,
        }
    }

    // --- Anfrage aus dem gewählten Clip ---

    #[test]
    fn a_whole_file_clip_covers_its_duration() {
        // Clip ab 2 s, 2 s lang, ohne Versatz.
        let (project, assets) = setup(|a| audio_clip(1, a, 3840, 3840, 0), 10.0, 19_200);
        let req = chord_request(&project, &assets, Some(ClipId(1))).expect("request");
        assert_eq!(req.path, PathBuf::from("/m/pad.wav"));
        assert!((req.src_start_sec - 0.0).abs() < 1e-9);
        assert!((req.len_sec - 2.0).abs() < 1e-9);
        assert_eq!((req.clip_start, req.clip_end), (Tick(3840), Tick(7680)));
    }

    #[test]
    fn the_offset_follows_the_nominal_ticks_of_the_file() {
        // Die Datei ist 5 s lang und hat 19200 nominale Ticks: 1920 Ticks Versatz sind 0,5 s.
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 3840, 1920), 5.0, 19_200);
        let req = chord_request(&project, &assets, Some(ClipId(1))).expect("request");
        assert!((req.src_start_sec - 0.5).abs() < 1e-9, "{}", req.src_start_sec);
        assert!((req.len_sec - 2.0).abs() < 1e-9);
    }

    #[test]
    fn the_length_stops_at_the_end_of_the_file() {
        // 3 s Datei, 2 s Versatz: nur 1 s Material bleibt, obwohl der Clip 4 s lang ist.
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 7680, 3840), 3.0, 5760);
        let req = chord_request(&project, &assets, Some(ClipId(1))).expect("request");
        assert!((req.src_start_sec - 2.0).abs() < 1e-9, "{}", req.src_start_sec);
        assert!((req.len_sec - 1.0).abs() < 1e-9, "{}", req.len_sec);
    }

    #[test]
    fn no_selection_midi_and_unknown_files_give_no_request() {
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 1920, 0), 10.0, 19_200);
        assert!(chord_request(&project, &assets, None).is_none());
        assert!(chord_request(&project, &assets, Some(ClipId(9))).is_none());
        assert!(chord_request(&project, &AssetTable::new(), Some(ClipId(1))).is_none());
        let midi = project_with(vec![midi_clip(2)]);
        assert!(chord_request(&midi, &assets, Some(ClipId(2))).is_none());
    }

    #[test]
    fn an_offset_past_the_file_gives_no_request() {
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 1920, 19_200), 5.0, 19_200);
        assert!(chord_request(&project, &assets, Some(ClipId(1))).is_none());
    }

    // --- Schlüssel des Zwischenspeichers ---

    #[test]
    fn the_key_is_path_plus_range() {
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840).key();
        // Ein Versatz der Clipposition auf der Zeitleiste ändert die Analyse nicht.
        assert_eq!(a, request("/m/a.wav", 0.0, 2.0, 7680, 11_520).key());
        assert_ne!(a, request("/m/b.wav", 0.0, 2.0, 0, 3840).key());
        assert_ne!(a, request("/m/a.wav", 0.5, 2.0, 0, 3840).key());
        assert_ne!(a, request("/m/a.wav", 0.0, 1.5, 0, 3840).key());
    }

    #[test]
    fn the_key_ignores_rounding_noise_below_a_millisecond() {
        let a = request("/m/a.wav", 0.5, 2.0, 0, 3840).key();
        let b = request("/m/a.wav", 0.500_000_1, 1.999_999_9, 0, 3840).key();
        assert_eq!(a, b);
    }

    // --- Abschnitte auf die Zeitleiste legen ---

    #[test]
    fn spans_start_at_the_clip_not_at_the_file() {
        let tempo = Project::new("t").tempo_map;
        // Clip ab 2 s (Tick 3840), Material ab 1 s: der erste Abschnitt beginnt am Clipanfang.
        let req = request("/m/a.wav", 1.0, 2.0, 3840, 7680);
        let r = report(vec![
            span(0.0, 1.0, Some("C")),
            span(1.0, 2.0, Some("G")),
        ]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].start, blocks[0].end), (Tick(3840), Tick(5760)));
        assert_eq!((blocks[1].start, blocks[1].end), (Tick(5760), Tick(7680)));
        assert_eq!(blocks[0].label.as_deref(), Some("C"));
        assert_eq!(blocks[1].label.as_deref(), Some("G"));
    }

    #[test]
    fn blocks_are_cut_at_the_clip_end() {
        let tempo = Project::new("t").tempo_map;
        // Clip nur 1,5 s lang, die Analyse reicht darüber hinaus.
        let req = request("/m/a.wav", 0.0, 1.5, 0, 2880);
        let r = report(vec![
            span(0.0, 1.0, Some("C")),
            span(1.0, 3.0, Some("F")),
            span(3.0, 4.0, Some("G")),
        ]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1].end, Tick(2880));
    }

    #[test]
    fn no_chord_spans_stay_as_blocks_without_a_label() {
        let tempo = Project::new("t").tempo_map;
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let r = report(vec![span(0.0, 1.0, None), span(1.0, 2.0, Some("Am"))]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks[0].label, None);
        assert_eq!(blocks[1].label.as_deref(), Some("Am"));
    }

    #[test]
    fn empty_and_backwards_spans_are_dropped() {
        let tempo = Project::new("t").tempo_map;
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let r = report(vec![
            span(0.5, 0.5, Some("C")),
            span(1.0, 0.5, Some("D")),
            span(1.0, 2.0, Some("E")),
        ]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].label.as_deref(), Some("E"));
    }

    #[test]
    fn the_tempo_map_decides_the_ticks() {
        let mut project = Project::new("t");
        project.tempo_map = rustdaw_model::TempoMap::new(60.0, rustdaw_model::TimeSig::COMMON);
        // Bei 60 BPM ist 1 s ein Viertel, also 960 Ticks.
        let req = request("/m/a.wav", 0.0, 2.0, 960, 2880);
        let r = report(vec![span(0.0, 1.0, Some("C")), span(1.0, 2.0, Some("G"))]);
        let blocks = blocks(&r, &req, &project.tempo_map);
        assert_eq!((blocks[0].start, blocks[0].end), (Tick(960), Tick(1920)));
        assert_eq!(blocks[1].end, Tick(2880));
    }

    #[test]
    fn positions_read_as_bar_and_beat() {
        let tempo = Project::new("t").tempo_map;
        assert_eq!(position_label(&tempo, Tick::ZERO), "1.1");
        assert_eq!(position_label(&tempo, Tick(960)), "1.2");
        assert_eq!(position_label(&tempo, Tick(3840)), "2.1");
    }

    // --- Zwischenspeicher ---

    fn ready(label: &str) -> Arc<ChordReport> {
        Arc::new(report(vec![span(0.0, 1.0, Some(label))]))
    }

    #[test]
    fn the_cache_returns_what_it_stored() {
        let mut cache = ChordCache::new(2);
        let key = request("/m/a.wav", 0.0, 1.0, 0, 1920).key();
        assert!(cache.get(&key).is_none());
        cache.insert(key.clone(), ready("C"));
        assert_eq!(cache.get(&key).expect("hit").spans[0].label.as_deref(), Some("C"));
    }

    #[test]
    fn the_cache_drops_the_oldest_entry_when_full() {
        let mut cache = ChordCache::new(2);
        let k = |p: &str| request(p, 0.0, 1.0, 0, 1920).key();
        cache.insert(k("/m/a.wav"), ready("A"));
        cache.insert(k("/m/b.wav"), ready("B"));
        cache.insert(k("/m/c.wav"), ready("C"));
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&k("/m/a.wav")).is_none());
        assert!(cache.get(&k("/m/b.wav")).is_some());
        assert!(cache.get(&k("/m/c.wav")).is_some());
    }

    #[test]
    fn inserting_a_key_twice_replaces_it() {
        let mut cache = ChordCache::new(2);
        let key = request("/m/a.wav", 0.0, 1.0, 0, 1920).key();
        cache.insert(key.clone(), ready("old"));
        cache.insert(key.clone(), ready("new"));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(&key).expect("hit").spans[0].label.as_deref(), Some("new"));
    }

    // --- Ablauf Anfrage, Analyse, Ergebnis ---

    #[test]
    fn without_a_request_the_panel_asks_for_a_clip() {
        let mut flow = ChordFlow::new();
        assert_eq!(flow.update(None), None);
        assert_eq!(*flow.panel(), ChordPanel::NoClip);
    }

    #[test]
    fn a_new_request_starts_one_analysis_and_shows_the_wait() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        assert_eq!(flow.update(Some(&req)), Some(req.key()));
        assert_eq!(*flow.panel(), ChordPanel::Analyzing);
        // Jeder weitere Takt mit derselben Anfrage startet nichts.
        assert_eq!(flow.update(Some(&req)), None);
        assert_eq!(*flow.panel(), ChordPanel::Analyzing);
    }

    #[test]
    fn the_result_arrives_and_is_shown() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&req));
        assert!(flow.finish(req.key(), Ok(ready("C"))));
        assert!(matches!(flow.panel(), ChordPanel::Ready(_)));
        assert_eq!(flow.update(Some(&req)), None);
    }

    #[test]
    fn a_failure_is_shown_and_not_retried_every_tick() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&req));
        flow.finish(req.key(), Err("kaputt".to_string()));
        assert_eq!(*flow.panel(), ChordPanel::Failed("kaputt".to_string()));
        assert_eq!(flow.update(Some(&req)), None);
    }

    #[test]
    fn a_cached_result_needs_no_analysis() {
        let mut flow = ChordFlow::new();
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let b = request("/m/b.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&a));
        flow.finish(a.key(), Ok(ready("A")));
        flow.update(Some(&b));
        flow.finish(b.key(), Ok(ready("B")));
        // Zurück zu a: aus dem Speicher, sofort fertig.
        assert_eq!(flow.update(Some(&a)), None);
        match flow.panel() {
            ChordPanel::Ready(r) => assert_eq!(r.spans[0].label.as_deref(), Some("A")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_late_result_for_an_old_request_is_cached_but_not_shown() {
        let mut flow = ChordFlow::new();
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let b = request("/m/b.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&a));
        flow.update(Some(&b));
        assert!(!flow.finish(a.key(), Ok(ready("A"))));
        assert_eq!(*flow.panel(), ChordPanel::Analyzing);
        // Später bei a angekommen kostet es keine Analyse mehr.
        assert_eq!(flow.update(Some(&a)), None);
        assert!(matches!(flow.panel(), ChordPanel::Ready(_)));
    }

    #[test]
    fn losing_the_clip_resets_the_panel_and_a_return_restarts_nothing_cached() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&req));
        flow.finish(req.key(), Ok(ready("A")));
        assert_eq!(flow.update(None), None);
        assert_eq!(*flow.panel(), ChordPanel::NoClip);
        assert_eq!(flow.update(Some(&req)), None);
        assert!(matches!(flow.panel(), ChordPanel::Ready(_)));
    }

    #[test]
    fn a_failed_request_is_tried_again_after_the_clip_changed_and_returned() {
        let mut flow = ChordFlow::new();
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&a));
        flow.finish(a.key(), Err("x".to_string()));
        flow.update(None);
        assert_eq!(flow.update(Some(&a)), Some(a.key()));
    }

    #[test]
    fn the_default_analyzer_reports_that_nothing_is_attached() {
        let err = NoAnalyzer
            .analyze(Path::new("/m/a.wav"), 0.0, 1.0)
            .expect_err("no analysis");
        assert!(err.contains("keine"));
    }
}
