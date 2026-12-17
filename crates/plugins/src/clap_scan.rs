//! Kind Seite des Scans für CLAP: lädt eine `*.clap` Datei mit clack-host und liest die
//! Beschreibungen ihrer Plugins.
//!
//! Nur für den Scanner Prozess `rustdaw-plugin-scan` gedacht. Das Laden führt fremden Code aus,
//! der abstürzen oder hängen kann, deshalb darf diese Funktion nie im Prozess der DAW laufen
//! (ADR 0023).

use std::ffi::CStr;
use std::path::Path;

use clack_host::prelude::PluginEntry;

use crate::info::{PluginFormat, PluginInfo};

/// Höchstens so viele Plugins je Datei. Schützt vor einer Fabrik, die eine unsinnige Anzahl
/// meldet.
pub const MAX_PLUGINS: usize = 1024;

/// Lädt `path` und liefert alle Plugins seiner Plugin Fabrik, höchstens [`MAX_PLUGINS`].
/// Plugins ohne ID werden übergangen. Die Audio Ports bleiben leer (siehe ADR 0023).
///
/// Der Eintrag wird danach absichtlich nicht freigegeben, also weder `clap_entry.deinit` noch
/// `dlclose`: der Scanner endet ohnehin gleich, und ein Plugin, das erst beim Aufräumen
/// abstürzt, soll das schon gelesene Ergebnis nicht kosten.
///
/// # Safety
///
/// Das Laden ruft fremden Code auf (`clap_entry.init` und die Plugin Fabrik), der gegen die
/// CLAP Regeln verstoßen, abstürzen, hängen oder Speicher des Prozesses beliebig verändern kann.
/// Das lässt sich vom Host aus nicht absichern. Aufrufen nur in einem eigenen Scanner Prozess,
/// der nichts anderes tut und nach dem Auslesen endet, nie im Prozess der DAW.
pub unsafe fn scan_clap_file(path: &Path) -> Result<Vec<PluginInfo>, String> {
    // SAFETY: Der Aufrufer garantiert nach `# Safety`, dass dies ein eigener Scanner Prozess ist,
    // undefiniertes Verhalten des Plugins trifft also nur ihn, und die DAW wertet einen Absturz
    // als fehlgeschlagenen Scan (siehe `scanner::run_scan`). Der Eintrag wird nie freigegeben
    // und lebt damit länger als alle Beschreibungen, die `describe` aus ihm liest.
    let entry = unsafe { PluginEntry::load(path) }
        .map_err(|e| format!("{} ist kein ladbares CLAP: {e}", path.display()))?;
    let result = describe(&entry, path);
    std::mem::forget(entry);
    result
}

/// Liest die Plugins aus der Plugin Fabrik eines geladenen Eintrags.
fn describe(entry: &PluginEntry, path: &Path) -> Result<Vec<PluginInfo>, String> {
    let factory = entry
        .get_plugin_factory()
        .ok_or_else(|| format!("{} hat keine Plugin Fabrik", path.display()))?;
    let text = |s: Option<&CStr>| s.map(|s| s.to_string_lossy().into_owned());
    let mut plugins = Vec::new();
    for descriptor in factory.plugin_descriptors().take(MAX_PLUGINS) {
        let Some(id) = text(descriptor.id()).filter(|id| !id.is_empty()) else {
            continue;
        };
        plugins.push(PluginInfo {
            format: PluginFormat::Clap,
            path: path.to_path_buf(),
            name: text(descriptor.name()).unwrap_or_else(|| id.clone()),
            id,
            vendor: text(descriptor.vendor()).unwrap_or_default(),
            version: text(descriptor.version()).unwrap_or_default(),
            features: descriptor
                .features()
                .map(|f| f.to_string_lossy().into_owned())
                .collect(),
            audio_ports: None,
        });
    }
    Ok(plugins)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::tests::temp_dir;

    #[test]
    fn a_file_that_is_no_library_is_an_error() {
        let dir = temp_dir("notclap");
        let path = dir.join("fake.clap");
        std::fs::write(&path, b"kein ELF").unwrap();
        // SAFETY: Keine der Dateien ist eine Bibliothek, `dlopen` scheitert, bevor fremder Code
        // läuft. Der Test braucht deshalb keinen eigenen Prozess.
        unsafe {
            assert!(scan_clap_file(&path).is_err());
            assert!(scan_clap_file(&dir.join("fehlt.clap")).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ein Plugin aus clack-plugin, im selben Prozess geladen, ohne Datei.
    mod stub {
        use clack_plugin::prelude::*;

        pub struct Stub;
        pub struct StubShared;
        pub struct StubProcessor;

        impl PluginShared<'_> for StubShared {}

        impl Plugin for Stub {
            type AudioProcessor<'a> = StubProcessor;
            type Shared<'a> = StubShared;
            type MainThread<'a> = ();
        }

        impl DefaultPluginFactory for Stub {
            fn get_descriptor() -> PluginDescriptor {
                use clack_plugin::plugin::features::{AUDIO_EFFECT, STEREO};
                PluginDescriptor::new("org.rustdaw.stub", "Stub Effekt")
                    .with_vendor("rustdaw")
                    .with_version("0.1.0")
                    .with_features([AUDIO_EFFECT, STEREO])
            }

            fn new_shared(_host: HostSharedHandle<'_>) -> Result<StubShared, PluginError> {
                Ok(StubShared)
            }

            fn new_main_thread<'a>(
                _host: HostMainThreadHandle<'a>,
                _shared: &'a StubShared,
            ) -> Result<(), PluginError> {
                Ok(())
            }
        }

        impl<'a> PluginAudioProcessor<'a, StubShared, ()> for StubProcessor {
            fn activate(
                _host: HostAudioProcessorHandle<'a>,
                _main_thread: &(),
                _shared: &'a StubShared,
                _audio_config: PluginAudioConfiguration,
            ) -> Result<Self, PluginError> {
                Ok(Self)
            }

            fn process(
                &mut self,
                _process: Process,
                _audio: Audio,
                _events: Events,
            ) -> Result<ProcessStatus, PluginError> {
                Ok(ProcessStatus::Sleep)
            }
        }

        pub type Entry = SinglePluginEntry<Stub>;
    }

    #[test]
    fn descriptors_of_a_loaded_entry_become_plugin_infos() {
        let entry = PluginEntry::load_from_clack::<stub::Entry>(c"/stub/stub.clap").unwrap();
        let got = describe(&entry, Path::new("/stub/stub.clap")).unwrap();
        assert_eq!(
            got,
            vec![PluginInfo {
                format: PluginFormat::Clap,
                path: "/stub/stub.clap".into(),
                id: "org.rustdaw.stub".into(),
                name: "Stub Effekt".into(),
                vendor: "rustdaw".into(),
                version: "0.1.0".into(),
                features: vec!["audio-effect".into(), "stereo".into()],
                audio_ports: None,
            }]
        );
        assert!(got[0].is_effect());
    }
}
