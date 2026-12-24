//! Presets von CLAP Plugins über `preset-discovery` (ADR 0065).
//!
//! Die Fabrik in der Datei des Plugins nennt Orte: das Plugin selbst, Dateien oder Ordner. Zu
//! jedem Ort zählt sie dessen Presets auf und sagt, für welche Plugins sie gelten.

use std::ffi::{CStr, CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use clack_extensions::preset_discovery::factory::PresetDiscoveryFactory;
use clack_extensions::preset_discovery::indexer::IndexerImpl;
use clack_extensions::preset_discovery::metadata_receiver::MetadataReceiverImpl;
use clack_extensions::preset_discovery::preset_data::{
    FileType, Flags, Location, LocationInfo, Soundpack,
};
use clack_extensions::preset_discovery::provider::Provider;
use clack_host::prelude::{HostError, HostInfo, PluginEntry};
use clack_host::utils::{Timestamp, UniversalPluginId};

use crate::control::MAX_PRESETS;
use crate::preset_files::{SEARCH_TIME, files, stem};

/// So viele Orte und Endungen darf eine Quelle höchstens nennen.
const MAX_DECLARED: usize = 1024;

/// Ein Preset und wie das Plugin es findet.
pub(crate) struct Preset {
    pub(crate) name: String,
    /// `None` für das Plugin selbst.
    file: Option<CString>,
    key: Option<CString>,
}

impl Preset {
    pub(crate) fn location(&self) -> Location<'_> {
        let file = self.file.as_deref();
        file.map_or(Location::Plugin, |path| Location::File { path })
    }

    pub(crate) fn key(&self) -> Option<&CStr> {
        self.key.as_deref()
    }
}

/// Alle Presets für das Plugin `id`, nach Namen sortiert.
pub(crate) fn find(entry: &PluginEntry, id: &str, host: &HostInfo) -> Vec<Preset> {
    let until = Instant::now() + SEARCH_TIME;
    let mut found = Vec::new();
    let Some(factory) = entry.get_factory::<PresetDiscoveryFactory>() else {
        return found;
    };
    for provider in factory.provider_descriptors() {
        let Some(name) = provider.id() else {
            continue;
        };
        let Ok(mut provider) = Provider::instantiate(Places::default(), entry, name, host) else {
            continue;
        };
        let places = std::mem::take(provider.indexer_mut());
        let mut read = |file: Option<CString>, fallback: String| {
            if found.len() >= MAX_PRESETS || Instant::now() >= until {
                return;
            }
            let mut reader = Reader {
                id,
                file,
                fallback,
                current: None,
                found: &mut found,
            };
            let file = reader.file.clone();
            let place = file.as_deref();
            let place = place.map_or(Location::Plugin, |path| Location::File { path });
            provider.get_metadata(place, &mut reader);
            reader.finish();
        };
        if places.plugin {
            read(None, "Ohne Namen".to_owned());
        }
        for path in files(&places.roots, until, |path| places.wants(path)) {
            let name = places.bare(&path).unwrap_or_else(|| stem(&path));
            if let Ok(path) = CString::new(path.into_os_string().into_encoded_bytes()) {
                read(Some(path), name);
            }
        }
    }
    found.sort_by_cached_key(|p| p.name.to_lowercase());
    found
}

/// Was eine Quelle beim Anlegen nennt.
#[derive(Default)]
struct Places {
    plugin: bool,
    roots: Vec<PathBuf>,
    /// Endungen ohne Punkt. Leer gilt jede Datei.
    endings: Vec<Vec<u8>>,
    /// Eine Art von Datei ohne Endung: auch dann gilt jede.
    any: bool,
}

impl Places {
    fn wants(&self, path: &Path) -> bool {
        self.any || self.endings.is_empty() || self.bare(path).is_some()
    }

    /// Der Name der Datei ohne die genannte Endung. Die darf selbst Punkte haben.
    fn bare(&self, path: &Path) -> Option<String> {
        let name = path.file_name()?.as_bytes();
        let cut = |ending: &Vec<u8>| {
            let at = name.len().checked_sub(ending.len() + 1)?;
            let (bare, end) = name.split_at_checked(at)?;
            let fits = end.strip_prefix(b".")?.eq_ignore_ascii_case(ending);
            fits.then(|| String::from_utf8_lossy(bare).into_owned())
        };
        self.endings.iter().find_map(cut)
    }
}

impl IndexerImpl for Places {
    fn declare_filetype(&mut self, file_type: FileType) -> Result<(), HostError> {
        match file_type.file_extension {
            Some(ending) if self.endings.len() < MAX_DECLARED => {
                let ending = ending.to_bytes();
                let bare = ending.strip_prefix(b".").unwrap_or(ending);
                self.endings.push(bare.to_vec());
            }
            Some(_) => {}
            None => self.any = true,
        }
        Ok(())
    }

    fn declare_location(&mut self, location: LocationInfo) -> Result<(), HostError> {
        match location.location.file_path() {
            None => self.plugin = true,
            Some(path) => {
                let path = PathBuf::from(OsStr::from_bytes(path.to_bytes()));
                if path.is_absolute() && self.roots.len() < MAX_DECLARED {
                    self.roots.push(path);
                }
            }
        }
        Ok(())
    }

    fn declare_soundpack(&mut self, _soundpack: Soundpack) -> Result<(), HostError> {
        Ok(())
    }
}

/// Ein Preset, zu dem noch Angaben kommen.
struct Current {
    preset: Preset,
    /// Ob es für dieses Plugin gilt, `None`, solange es keines nennt.
    ours: Option<bool>,
}

/// Sammelt die Presets eines Orts.
struct Reader<'a> {
    id: &'a str,
    file: Option<CString>,
    /// Name für ein Preset ohne eigenen.
    fallback: String,
    current: Option<Current>,
    found: &'a mut Vec<Preset>,
}

impl Reader<'_> {
    /// Übernimmt das letzte Preset. Nennt es kein Plugin, gilt es für alle in der Datei.
    fn finish(&mut self) {
        if let Some(done) = self.current.take()
            && done.ours != Some(false)
            && self.found.len() < MAX_PRESETS
        {
            self.found.push(done.preset);
        }
    }
}

impl MetadataReceiverImpl for Reader<'_> {
    /// Eine unlesbare Datei fehlt nur in der Liste.
    fn on_error(&mut self, _error_code: i32, _error_message: Option<&CStr>) {}

    fn begin_preset(
        &mut self,
        name: Option<&CStr>,
        load_key: Option<&CStr>,
    ) -> Result<(), HostError> {
        self.finish();
        if self.found.len() >= MAX_PRESETS {
            return Err(HostError::Message("zu viele Presets"));
        }
        let name = name.map(|n| n.to_string_lossy().trim().to_owned());
        self.current = Some(Current {
            preset: Preset {
                name: name
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| self.fallback.clone()),
                file: self.file.clone(),
                key: load_key.map(CStr::to_owned),
            },
            ours: None,
        });
        Ok(())
    }

    fn add_plugin_id(&mut self, plugin_id: UniversalPluginId) {
        if let Some(current) = &mut self.current {
            let ours = plugin_id.abi == c"clap" && plugin_id.id.to_bytes() == self.id.as_bytes();
            current.ours = Some(current.ours == Some(true) || ours);
        }
    }

    fn set_soundpack_id(&mut self, _soundpack_id: &CStr) {}

    fn set_flags(&mut self, _flags: Flags) {}

    fn add_creator(&mut self, _creator: &CStr) {}

    fn set_description(&mut self, _description: &CStr) {}

    fn set_timestamps(&mut self, _created: Option<Timestamp>, _modified: Option<Timestamp>) {}

    fn add_feature(&mut self, _feature: &CStr) {}

    fn add_extra_info(&mut self, _key: &CStr, _value: &CStr) {}
}
