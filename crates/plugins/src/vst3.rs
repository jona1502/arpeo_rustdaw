//! Was Scanner und Host Prozess über VST3 gemeinsam wissen: ein Bündel laden und die Plugins
//! seiner Fabrik beschreiben.
//!
//! Ein Bündel ist unter Linux ein Ordner `X.vst3` mit der Bibliothek
//! `Contents/x86_64-linux/X.so`. Ihr Laden führt fremden Code aus, deshalb läuft es nur im Scanner
//! und im Host Prozess, nie in der DAW (ADR 0059).

use std::ffi::{CStr, OsStr, c_char, c_void};
use std::path::{Path, PathBuf};

use ::vst3::ComPtr;
use ::vst3::Steinberg::{
    IPluginFactory, IPluginFactory2, IPluginFactory2Trait, IPluginFactory3, IPluginFactory3Trait,
    IPluginFactoryTrait, PClassInfo, PClassInfo2, PClassInfoW, PFactoryInfo, TUID, kResultOk,
};
use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

use crate::clap_scan::MAX_PLUGINS;
use crate::info::{PluginFormat, PluginInfo};

/// Kategorie der Klassen, die Klang machen. Die übrigen sind ihre Bedienung.
const AUDIO_CLASS: &str = "Audio Module Class";

/// Die Bibliothek im Bündel. Heißt sie anders als der Ordner, gilt die einzige vorhandene.
fn library_path(bundle: &Path) -> Result<PathBuf, String> {
    let dir = bundle
        .join("Contents")
        .join(format!("{}-linux", std::env::consts::ARCH));
    let stem = bundle.file_stem().unwrap_or_default();
    let mut name = stem.to_os_string();
    name.push(".so");
    let wanted = dir.join(name);
    if wanted.is_file() {
        return Ok(wanted);
    }
    let entries = std::fs::read_dir(&dir)
        .map_err(|_| format!("keine Bibliothek für {}", std::env::consts::ARCH))?;
    let mut found = entries
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension() == Some(OsStr::new("so")));
    match (found.next(), found.next()) {
        (Some(only), None) => Ok(only),
        _ => Err("Bibliothek im Bündel nicht eindeutig".to_owned()),
    }
}

/// Lädt die Bibliothek eines Bündels und holt ihre Fabrik. Sie wird nie wieder entladen, der
/// Prozess endet vorher.
///
/// # Safety
///
/// Führt fremden Code aus, der sich an nichts halten muss. Nur in einem eigenen Prozess, der
/// abstürzen darf, nie in der DAW.
pub(crate) unsafe fn load_factory(bundle: &Path) -> Result<ComPtr<IPluginFactory>, String> {
    let path = library_path(bundle)?;
    // SAFETY: Vertrag der Funktion. Name und Form der Einstiege schreibt VST3 vor, `ModuleEntry`
    // bekommt wie verlangt den Griff von `dlopen`. `GetPluginFactory` gibt eine Referenz ab.
    unsafe {
        let library = Library::open(Some(&path), RTLD_NOW | RTLD_LOCAL)
            .map_err(|e| format!("{} ist nicht ladbar: {e}", path.display()))?;
        let handle = library.into_raw();
        let library = std::mem::ManuallyDrop::new(Library::from_raw(handle));
        type Entry = unsafe extern "C" fn(*mut c_void) -> bool;
        type Get = unsafe extern "C" fn() -> *mut IPluginFactory;
        if let Ok(entry) = library.get::<Entry>(b"ModuleEntry\0")
            && !entry(handle)
        {
            return Err("Plugin lehnt das Laden ab".to_owned());
        }
        let get = library
            .get::<Get>(b"GetPluginFactory\0")
            .map_err(|_| "keine VST3 Fabrik".to_owned())?;
        ComPtr::from_raw(get()).ok_or_else(|| "keine VST3 Fabrik".to_owned())
    }
}

/// Eine Klasse der Fabrik, die Klang macht.
pub(crate) struct Class {
    pub(crate) cid: TUID,
    pub(crate) name: String,
    vendor: String,
    version: String,
    categories: String,
}

/// Die Kennung als 32 Ziffern, so steht sie in Projekten.
pub(crate) fn id_text(cid: &TUID) -> String {
    cid.iter().map(|&b| format!("{:02X}", b as u8)).collect()
}

/// Text aus einem Feld fester Länge, auch ohne NUL am Ende.
fn text(field: &[c_char]) -> String {
    let bytes: Vec<u8> = field.iter().map(|&c| c as u8).collect();
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
}

/// Dasselbe für UTF-16.
pub(crate) fn wide_text(field: &[u16]) -> String {
    let end = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    String::from_utf16_lossy(&field[..end]).trim().to_owned()
}

/// Liest die Klassen der Fabrik.
pub(crate) fn classes(factory: &ComPtr<IPluginFactory>) -> Vec<Class> {
    let second = factory.cast::<IPluginFactory2>();
    let third = factory.cast::<IPluginFactory3>();
    // SAFETY: Alle Strukturen bestehen aus Zahlen, null ist für sie gültig. Die Fabrik füllt sie
    // und lebt so lange wie der Prozess.
    unsafe {
        let mut info: PFactoryInfo = std::mem::zeroed();
        factory.getFactoryInfo(&mut info);
        let maker = text(&info.vendor);
        let count = factory.countClasses().clamp(0, MAX_PLUGINS as i32);
        let mut out = Vec::new();
        for index in 0..count {
            let mut plain: PClassInfo = std::mem::zeroed();
            if factory.getClassInfo(index, &mut plain) != kResultOk
                || text(&plain.category) != AUDIO_CLASS
            {
                continue;
            }
            let mut class = Class {
                cid: plain.cid,
                name: text(&plain.name),
                vendor: String::new(),
                version: String::new(),
                categories: String::new(),
            };
            let mut more: PClassInfo2 = std::mem::zeroed();
            if let Some(f) = &second
                && f.getClassInfo2(index, &mut more) == kResultOk
            {
                class.vendor = text(&more.vendor);
                class.version = text(&more.version);
                class.categories = text(&more.subCategories);
            }
            let mut wide: PClassInfoW = std::mem::zeroed();
            if let Some(f) = &third
                && f.getClassInfoUnicode(index, &mut wide) == kResultOk
            {
                class.name = wide_text(&wide.name);
                class.vendor = wide_text(&wide.vendor);
            }
            if class.vendor.is_empty() {
                class.vendor.clone_from(&maker);
            }
            out.push(class);
        }
        out
    }
}

/// Übersetzt die Unterkategorien (`Instrument|Synth`) in die Kategorien, die Arpeo von CLAP kennt.
fn features(categories: &str) -> Vec<String> {
    let has = |name: &str| categories.split('|').any(|c| c.trim() == name);
    let kind = if has("Instrument") {
        "instrument"
    } else if has("Analyzer") {
        "analyzer"
    } else if has("Fx") {
        "audio-effect"
    } else {
        return Vec::new();
    };
    vec![kind.to_owned()]
}

/// Lädt das Bündel unter `path` und beschreibt seine Plugins.
///
/// # Safety
///
/// Wie bei [`crate::clap_scan::scan_clap_file`]: nur im eigenen Scanner Prozess.
pub unsafe fn scan_bundle(path: &Path) -> Result<Vec<PluginInfo>, String> {
    // SAFETY: Vertrag der Funktion.
    let factory = unsafe { load_factory(path) }?;
    let found = classes(&factory).into_iter().map(|class| PluginInfo {
        format: PluginFormat::Vst3,
        path: path.to_path_buf(),
        id: id_text(&class.cid),
        name: class.name,
        vendor: class.vendor,
        version: class.version,
        features: features(&class.categories),
        audio_ports: None,
    });
    let found = found.collect();
    // Eine Fabrik, die erst beim Freigeben abstürzt, soll das Ergebnis nicht kosten.
    std::mem::forget(factory);
    Ok(found)
}

/// Text hinter einem Zeiger des Plugins.
///
/// # Safety
///
/// `text` ist null oder zeigt auf einen Text mit NUL, der während des Aufrufs lebt.
pub(crate) unsafe fn owned(text: *const c_char) -> std::ffi::CString {
    if text.is_null() {
        return std::ffi::CString::default();
    }
    // SAFETY: Vertrag der Funktion.
    unsafe { CStr::from_ptr(text) }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::tests::temp_dir;

    #[test]
    fn the_library_is_found_by_name_or_as_the_only_one() {
        let bundle = temp_dir("vst3-path").join("Hall.vst3");
        assert!(library_path(&bundle).is_err());
        let arch = format!("Contents/{}-linux", std::env::consts::ARCH);
        let dir = bundle.join(arch);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(library_path(&bundle).is_err());
        std::fs::write(dir.join("other.so"), "").unwrap();
        assert_eq!(library_path(&bundle), Ok(dir.join("other.so")));
        std::fs::write(dir.join("third.so"), "").unwrap();
        assert!(library_path(&bundle).is_err());
        std::fs::write(dir.join("Hall.so"), "").unwrap();
        assert_eq!(library_path(&bundle), Ok(dir.join("Hall.so")));
        // SAFETY: Leere Dateien sind keine Bibliothek, es läuft kein fremder Code.
        assert!(unsafe { scan_bundle(&bundle) }.is_err());
        let _ = std::fs::remove_dir_all(bundle.parent().unwrap());
    }

    #[test]
    fn texts_and_categories() {
        assert_eq!(text(&[65, 66, 0, 67]), "AB");
        assert_eq!(text(&[65, 66]), "AB");
        assert_eq!(wide_text(&[0xe4, 0, 1]), "ä");
        assert_eq!(features("Fx|Reverb"), ["audio-effect"]);
        assert_eq!(features("Instrument|Synth"), ["instrument"]);
        assert_eq!(features("Fx|Analyzer"), ["analyzer"]);
        assert!(features("Spatial").is_empty());
        assert_eq!(
            id_text(&::vst3::uid(0x0102_0304, 0, 0, 0xff)),
            "010203040000000000000000000000FF"
        );
    }
}
