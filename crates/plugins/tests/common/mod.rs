//! Gemeinsames für die Tests mit dem echten Host Prozess und den Test Plugins aus
//! `examples/test_plugins.rs`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use rustdaw_plugins::client::{
    Control, HostCommand, HostConfig, PluginAudio, PluginControl, Processed, spawn,
};

pub const GAIN_ID: &str = "org.rustdaw.test.gain";
pub const MONO_ID: &str = "org.rustdaw.test.mono";
pub const SYNTH_ID: &str = "org.rustdaw.test.synth";
pub const GAIN: u32 = 1;
pub const SLEEP: u32 = 2;
pub const LATENCY: u32 = 64;

pub fn host() -> HostCommand {
    HostCommand::new(env!("CARGO_BIN_EXE_rustdaw-plugin-host"))
}

/// Die Test Plugins, gebaut von `cargo test` als Beispiel. Cargo legt Beispiele unter
/// `target/<profil>/examples` ab, neben den Programmen wie dem Host.
pub fn test_plugins() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_rustdaw-plugin-host"))
        .parent()
        .unwrap()
        .join("examples/libtest_plugins.so");
    assert!(
        path.is_file(),
        "{} fehlt, erst `cargo build -p rustdaw-plugins --examples` (macht `cargo test` mit)",
        path.display()
    );
    path
}

pub fn start(id: &str, max_frames: u32) -> (PluginControl, PluginAudio) {
    spawn(
        &host(),
        &HostConfig::new(test_plugins(), id, 48_000.0, max_frames),
    )
    .unwrap()
}

/// Ein Stereo Block mit unterschiedlichen Werten je Kanal und Frame.
pub fn ramp(frames: usize) -> (Vec<f32>, Vec<f32>) {
    let left = (0..frames).map(|i| i as f32 / frames as f32).collect();
    let right = (0..frames).map(|i| -(i as f32) / frames as f32).collect();
    (left, right)
}

/// Beschreibung der Plugins aus `examples/test_lv2.rs`.
const LV2_TTL: &str = r#"
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix doap: <http://usefulinc.com/ns/doap#> .
@prefix foaf: <http://xmlns.com/foaf/0.1/> .
@prefix atom: <http://lv2plug.in/ns/ext/atom#> .
@prefix midi: <http://lv2plug.in/ns/ext/midi#> .
@prefix time: <http://lv2plug.in/ns/ext/time#> .
@prefix pset: <http://lv2plug.in/ns/ext/presets#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix ui: <http://lv2plug.in/ns/extensions/ui#> .
@prefix units: <http://lv2plug.in/ns/extensions/units#> .
@prefix urid: <http://lv2plug.in/ns/ext/urid#> .

<urn:arpeo:test:gain> a lv2:Plugin , lv2:AmplifierPlugin ;
  lv2:binary <test.so> ; doap:name "Test Gain" ;
  doap:maintainer [ foaf:name "Arpeo" ] ;
  lv2:minorVersion 2 ; lv2:microVersion 4 ;
  lv2:requiredFeature urid:map ; ui:ui <urn:arpeo:test:gain#ui> ;
  lv2:port
  [ a lv2:AudioPort , lv2:InputPort ; lv2:index 0 ; lv2:symbol "l" ; lv2:name "L" ] ,
  [ a lv2:AudioPort , lv2:InputPort ; lv2:index 1 ; lv2:symbol "side" ; lv2:name "Side" ;
    lv2:portProperty lv2:isSideChain ] ,
  [ a lv2:AudioPort , lv2:InputPort ; lv2:index 2 ; lv2:symbol "r" ; lv2:name "R" ] ,
  [ a lv2:AudioPort , lv2:OutputPort ; lv2:index 3 ; lv2:symbol "ol" ; lv2:name "OL" ] ,
  [ a lv2:AudioPort , lv2:OutputPort ; lv2:index 4 ; lv2:symbol "or" ; lv2:name "OR" ] ,
  [ a lv2:ControlPort , lv2:InputPort ; lv2:index 5 ; lv2:symbol "gain" ; lv2:name "Gain" ;
    lv2:default 1.0 ; lv2:minimum 0.0 ; lv2:maximum 4.0 ; units:unit units:db ] ,
  [ a lv2:ControlPort , lv2:OutputPort ; lv2:index 6 ; lv2:symbol "lat" ; lv2:name "Latency" ;
    lv2:portProperty lv2:reportsLatency ; lv2:designation lv2:latency ] ,
  [ a atom:AtomPort , lv2:InputPort ; lv2:index 7 ; lv2:symbol "ctl" ; lv2:name "Control" ;
    atom:bufferType atom:Sequence ; atom:supports time:Position ] ,
  [ a lv2:ControlPort , lv2:InputPort ; lv2:index 8 ; lv2:symbol "ticks" ; lv2:name "Ticks" ;
    lv2:default 0 ; lv2:minimum 0 ; lv2:maximum 100000 ; lv2:portProperty lv2:integer ;
    lv2:scalePoint [ <http://www.w3.org/2000/01/rdf-schema#label> "nie" ;
      <http://www.w3.org/1999/02/22-rdf-syntax-ns#value> 0 ] ] ,
  [ a lv2:ControlPort , lv2:InputPort ; lv2:index 9 ; lv2:symbol "free" ; lv2:name "Free" ;
    lv2:default 0 ; lv2:minimum 0 ; lv2:maximum 1 ; lv2:portProperty lv2:toggled ;
    lv2:designation lv2:freeWheeling ] ,
  [ a lv2:AudioPort , lv2:OutputPort ; lv2:index 10 ; lv2:symbol "x" ; lv2:name "X" ] .

<urn:arpeo:test:gain#laut> a pset:Preset ; lv2:appliesTo <urn:arpeo:test:gain> ;
  rdfs:label "Laut" ; lv2:port [ lv2:symbol "gain" ; pset:value 3.0 ] .

<urn:arpeo:test:gain#ui> a ui:X11UI ; lv2:binary <test.so> ;
  lv2:requiredFeature ui:parent , ui:idleInterface , ui:portMap .

<urn:arpeo:test:synth> a lv2:Plugin , lv2:InstrumentPlugin ;
  lv2:binary <test.so> ; doap:name "Test Synth" ;
  ui:ui <urn:arpeo:test:synth#ui> ;
  lv2:requiredFeature urid:map ;
  lv2:port
  [ a atom:AtomPort , lv2:InputPort ; lv2:index 0 ; lv2:symbol "midi" ; lv2:name "MIDI" ;
    atom:bufferType atom:Sequence ; atom:supports midi:MidiEvent ;
    lv2:designation lv2:control ] ,
  [ a lv2:AudioPort , lv2:OutputPort ; lv2:index 1 ; lv2:symbol "out" ; lv2:name "Out" ] ,
  [ a lv2:AudioPort , lv2:InputPort ; lv2:index 2 ; lv2:symbol "in" ; lv2:name "In" ] .

<urn:arpeo:test:synth#ui> a ui:Gtk3UI ; lv2:binary <test.so> ;
  lv2:requiredFeature ui:idleInterface ; lv2:optionalFeature ui:noUserResize .

<urn:arpeo:test:broken> a lv2:Plugin ; lv2:binary <test.so> ; doap:name "Test Broken" ;
  lv2:requiredFeature urid:map ;
  lv2:port
  [ a lv2:AudioPort , lv2:OutputPort ; lv2:index 0 ; lv2:symbol "out" ; lv2:name "Out" ] ,
  [ a lv2:ControlPort , lv2:InputPort ; lv2:index 1 ; lv2:symbol "x" ; lv2:name "X" ;
    lv2:default 1.0 ; lv2:minimum 2.0 ; lv2:maximum 0.0 ] .
"#;

/// Ein zweites Bündel nur mit einem Preset, Name und Werte stehen in dessen Datei.
const LV2_PRESETS: [(&str, &str); 2] = [
    (
        "manifest.ttl",
        r#"
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix pset: <http://lv2plug.in/ns/ext/presets#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<urn:arpeo:test:gain#leise> a pset:Preset ; lv2:appliesTo <urn:arpeo:test:gain> ;
  pset:bank <urn:arpeo:test:bank> ; rdfs:seeAlso <leise.ttl> .
<urn:arpeo:test:bank> a pset:Bank ; rdfs:label "Extra" .
"#,
    ),
    (
        "leise.ttl",
        r#"
@prefix lv2: <http://lv2plug.in/ns/lv2core#> .
@prefix pset: <http://lv2plug.in/ns/ext/presets#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<urn:arpeo:test:gain#leise> a pset:Preset ; lv2:appliesTo <urn:arpeo:test:gain> ;
  rdfs:label "Leise" ; lv2:port [ lv2:symbol "gain" ; pset:value 0.5 ] .
"#,
    ),
];

/// Dazu der Effekt noch zweimal, der Sidechain einmal nur an seiner Gruppe und einmal nur an seinem
/// Namen zu erkennen.
fn lv2_ttl() -> String {
    let start = LV2_TTL.find("<urn:arpeo:test:gain> a").unwrap();
    let end = start + LV2_TTL[start..].find(" ] .\n").unwrap() + 5;
    let mark = "lv2:portProperty lv2:isSideChain";
    let copy = |name: &str, port: &str| {
        LV2_TTL[start..end]
            .replace(
                "<urn:arpeo:test:gain>",
                &format!("<urn:arpeo:test:gain-{name}>"),
            )
            .replace(mark, port)
    };
    let group = copy("group", "pg:group <urn:arpeo:test:side>");
    let name = copy("name", "lv2:portProperty lv2:connectionOptional")
        .replace("\"Side\"", "\"Side-Chain 1\"");
    format!(
        "@prefix pg: <http://lv2plug.in/ns/ext/port-groups#> .\n{LV2_TTL}{group}{name}\
         <urn:arpeo:test:side> a pg:InputGroup ; pg:sideChainOf <urn:arpeo:test:main> .\n"
    )
}

pub const LV2_GAIN: &str = "urn:arpeo:test:gain";
pub const LV2_SYNTH: &str = "urn:arpeo:test:synth";

/// Das LV2 Bündel der Test Plugins, je Test Programm einmal geschrieben.
pub fn lv2_bundle() -> PathBuf {
    static BUNDLE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let write = || {
        let library = test_plugins().with_file_name("libtest_lv2.so");
        let name = format!("lv2 bündel {}", std::process::id());
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let presets = dir.join("presets.lv2");
        std::fs::create_dir_all(&presets).unwrap();
        for (file, text) in LV2_PRESETS {
            std::fs::write(presets.join(file), text).unwrap();
        }
        let dir = dir.join("test.lv2");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.ttl"), lv2_ttl()).unwrap();
        let link = dir.join("test.so");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(library, link).unwrap();
        dir
    };
    BUNDLE.get_or_init(write).clone()
}

pub fn start_lv2(id: &str, max_frames: u32) -> (PluginControl, PluginAudio) {
    let config = HostConfig::new(lv2_bundle(), id, 48_000.0, max_frames);
    spawn(&host(), &config).unwrap()
}

pub const VST3_GAIN: &str = "417270656F546573744761696E000001";
pub const VST3_SYNTH: &str = "417270656F5465737453796E74680001";

/// Das VST3 Bündel der Test Plugins, je Test Programm einmal angelegt.
pub fn vst3_bundle() -> PathBuf {
    static BUNDLE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let write = || {
        let library = test_plugins().with_file_name("libtest_vst3.so");
        let name = format!("vst3 bündel {}", std::process::id());
        let bundle = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let bundle = bundle.join("Test.vst3");
        let dir = bundle.join(format!("Contents/{}-linux", std::env::consts::ARCH));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test.so");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(library, link).unwrap();
        bundle
    };
    BUNDLE.get_or_init(write).clone()
}

pub fn start_vst3(id: &str, max_frames: u32) -> (PluginControl, PluginAudio) {
    let config = HostConfig::new(vst3_bundle(), id, 48_000.0, max_frames);
    spawn(&host(), &config).unwrap()
}

/// Pitch und Modulation an einem der Test Synthesizer: Ausgang ist Anschlag mal Pitch (Mitte 1)
/// plus Modulation. Die Note muss klingen, ihr Pegel ist 1.
pub fn check_wheels(audio: &mut PluginAudio) {
    let mut level = |controls: &[(u8, u16)]| {
        for &(number, value) in controls {
            audio.control(Control {
                offset: 0,
                number,
                value,
            });
        }
        let silent = [0.0f32; 64];
        let (mut l, mut r) = (vec![9.0; 64], vec![9.0; 64]);
        let slack = std::time::Duration::from_secs(2);
        let got = audio.process([&silent, &silent], [&mut l, &mut r], slack);
        assert_eq!(got, Processed::Wet);
        l[63]
    };
    assert_eq!(level(&[]), 1.0);
    assert_eq!(level(&[(Control::PITCH, 4096)]), 0.5);
    assert_eq!(level(&[]), 0.5, "bleibt stehen");
    assert_eq!(level(&[(Control::MODULATION, 127)]), 1.5);
    let rest = [
        (Control::PITCH, 100),
        (Control::PITCH, 8192),
        (Control::MODULATION, 0),
    ];
    assert_eq!(level(&rest), 1.0, "der letzte Wert gilt");
    assert_eq!(level(&[(7, 3), (Control::PITCH, u16::MAX)]).floor(), 1.0);
}
