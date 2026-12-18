//! Der Thread, dem die cpal Streams gehören.
//!
//! Ein `cpal::Stream` ist nicht `Send`: wer ihn erzeugt, muss ihn auch wieder fallen lassen.
//! Damit die Oberfläche beim Neustart der Ausgabe nicht blockiert (ein Gerät zu öffnen kann
//! hunderte Millisekunden dauern), erzeugt und hält ein eigener Thread alle Streams.
//! Die Oberfläche schickt ihm Aufträge ([`StreamHost::run`]) und liest die Antwort später
//! aus einem Kanal. Mit dem Drop des Hosts endet der Thread und mit ihm der Ton.
//!
//! Dieser Thread ist kein Audio Thread: er darf allokieren und sperren. Die Audio Callbacks
//! laufen in Threads von cpal und unterliegen den Regeln aus dem Audio Thread.

use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use crate::input_channels::InputChannels;

/// Ein Bereich unterstützter Stream Konfigurationen eines Geräts, ohne cpal Typen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigRange {
    /// Kanalzahl.
    pub channels: u16,
    /// Kleinste Rate in Hz.
    pub min_rate: u32,
    /// Größte Rate in Hz.
    pub max_rate: u32,
    /// Ob das Sample Format f32 ist. Nur das spielt die Bridge.
    pub f32: bool,
    /// Bereich der festen Puffergrößen, `None` wenn der Host ihn nicht nennt.
    pub buffer: Option<(u32, u32)>,
}

/// Was geöffnet werden soll. `None` heißt Standard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamPlan {
    /// Name des Ausgabegeräts, `None` für das Standardgerät.
    pub output: Option<String>,
    /// Sample Rate in Hz, `None` für die des Geräts.
    pub sample_rate: Option<u32>,
    /// Feste Puffergröße in Samples, `None` für die des Treibers.
    pub buffer: Option<u32>,
}

/// Kanalzahl und Rate, mit denen der Stream geöffnet wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// Kanalzahl.
    pub channels: u16,
    /// Sample Rate in Hz.
    pub sample_rate: u32,
}

/// Wählt Kanalzahl und Rate für `plan` aus den Bereichen eines Geräts. `default` ist die
/// Kanalzahl und Rate der Voreinstellung des Geräts, falls sie f32 ist.
///
/// Ohne Wunsch gilt die Voreinstellung. Mit Wunsch muss ein f32 Bereich die Rate und den
/// Puffer enthalten, bevorzugt mit der Kanalzahl der Voreinstellung, dann Stereo, dann der
/// kleinsten. Ein Puffer ohne bekannten Bereich wird nicht abgelehnt, das entscheidet cpal.
pub fn pick_format(
    ranges: &[ConfigRange],
    default: Option<(u16, u32)>,
    plan: &StreamPlan,
) -> Result<Format, String> {
    let buffer = floor_buffer(plan.buffer);
    let rate = match (plan.sample_rate, default) {
        (Some(rate), _) => rate,
        (None, Some((_, rate))) => rate,
        (None, None) => {
            return Err(
                "das Gerät nutzt kein f32 Format, bitte PipeWire oder PulseAudio ALSA Plugin nutzen"
                    .to_owned(),
            );
        }
    };
    let by_rate: Vec<&ConfigRange> = ranges
        .iter()
        .filter(|r| r.f32 && (r.min_rate..=r.max_rate).contains(&rate))
        .collect();
    if by_rate.is_empty() {
        return Err(format!("{rate} Hz wird vom Gerät nicht unterstützt"));
    }
    let fits_buffer = |r: &&ConfigRange| match (buffer, r.buffer) {
        // Bis 64 Frames meldet kein Bereich, was PipeWire oder der Treiber wirklich schafft: die
        // Größen werden versucht, die kleinen müssen sich bewähren (siehe `SAFE_BUFFER`).
        (Some(n), Some((lo, hi))) if n > SAFE_BUFFER => (lo..=hi).contains(&n),
        _ => true,
    };
    let candidates: Vec<&ConfigRange> = by_rate.iter().copied().filter(fits_buffer).collect();
    if candidates.is_empty() {
        let (lo, hi) = by_rate
            .iter()
            .filter_map(|r| r.buffer)
            .fold((u32::MAX, 0), |(lo, hi), (a, b)| (lo.min(a), hi.max(b)));
        return Err(format!(
            "Puffer {} wird bei {rate} Hz nicht unterstützt, möglich sind {lo} bis {hi}",
            buffer.unwrap_or(0)
        ));
    }
    let preferred = |channels: u16| candidates.iter().find(|r| r.channels == channels);
    let chosen = default
        .and_then(|(c, _)| preferred(c))
        .or_else(|| preferred(2))
        .or_else(|| candidates.iter().min_by_key(|r| r.channels))
        .ok_or_else(|| "keine passende Konfiguration".to_owned())?;
    Ok(Format {
        channels: chosen.channels,
        sample_rate: rate,
    })
}

/// Die größte Kanalzahl, die ein f32 Bereich des Geräts bei `rate` bietet, 0 ohne Bereich.
pub fn max_channels(ranges: &[ConfigRange], rate: u32) -> u16 {
    ranges
        .iter()
        .filter(|r| r.f32 && (r.min_rate..=r.max_rate).contains(&rate))
        .map(|r| r.channels)
        .max()
        .unwrap_or(0)
}

/// Hebt die Kanalzahl von `format` auf mindestens `need`, wenn ein f32 Bereich bei dieser Rate
/// es erlaubt (der mit der kleinsten ausreichenden Kanalzahl). Sonst bleibt `format`.
pub fn widen_format(ranges: &[ConfigRange], format: Format, need: u16) -> Format {
    if format.channels >= need {
        return format;
    }
    ranges
        .iter()
        .filter(|r| {
            r.f32 && r.channels >= need && (r.min_rate..=r.max_rate).contains(&format.sample_rate)
        })
        .map(|r| r.channels)
        .min()
        .map_or(format, |channels| Format { channels, ..format })
}

/// Ob `wanted` das Standardgerät meint: kein Name oder der Name, den der Host für sein
/// Standardgerät nennt (`default_name`).
///
/// Dann öffnet [`open_output`] das Standardgerät direkt. Die Suche nach Namen ginge über alle
/// Geräte des Hosts, und ALSA öffnet dabei jedes einmal: das kostet Zeit und schreibt für
/// Geräte, die PipeWire belegt hält, "unable to open slave" auf stderr.
pub fn is_default_output(wanted: Option<&str>, default_name: Option<&str>) -> bool {
    match wanted {
        None => true,
        Some(name) => default_name == Some(name),
    }
}

/// Die Umgebungsvariable, aus der das ALSA Plugin von PipeWire beim Öffnen eines Geräts das
/// Ziel liest (`target.object` des Streams). Leer heißt: kein Ziel, das Standardgerät.
pub const TARGET_VAR: &str = "PIPEWIRE_NODE";

/// Die Umgebungsvariable von libpipewire für die Latenz eines Streams (`node.latency`).
pub const LATENCY_VAR: &str = "PIPEWIRE_LATENCY";

/// Die Umgebungsvariable von libpipewire für zusätzliche Eigenschaften des Clients.
pub const PROPS_VAR: &str = "PIPEWIRE_PROPS";

/// Wohin der Stream geht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Der Systemstandard: das ALSA Gerät `default`, PipeWire wählt das Standardgerät.
    System,
    /// Ein PipeWire Gerät mit diesem `node.name`, über das ALSA Gerät `default`.
    Node(String),
    /// Ein ALSA Gerät mit diesem Namen, ohne Ziel für PipeWire.
    Alsa(String),
}

/// Wohin die Auswahl `output` den Stream schickt: ohne Auswahl und mit `default` an den
/// Systemstandard, mit [`crate::system_audio::NODE_PREFIX`] an ein PipeWire Gerät, sonst an das
/// ALSA Gerät dieses Namens.
pub fn route_of(output: Option<&str>) -> Route {
    match output {
        None | Some(crate::audio_conf::SYSTEM_DEFAULT) => Route::System,
        Some(key) => match crate::system_audio::node_of(key) {
            Some(node) => Route::Node(node.to_owned()),
            None => Route::Alsa(key.to_owned()),
        },
    }
}

/// Der Wert für [`TARGET_VAR`] bei dieser Route: der Knoten, sonst leer (kein Ziel).
pub fn target_value(route: &Route) -> &str {
    match route {
        Route::Node(node) => node,
        Route::System | Route::Alsa(_) => "",
    }
}

/// Legt [`TARGET_VAR`] leer an, falls es fehlt. Nur am Anfang von `main` aufrufen, bevor es
/// weitere Threads gibt.
///
/// Danach ändert [`set_target`] nur noch den Wert eines vorhandenen Eintrags der Umgebung. glibc
/// ersetzt dabei einen Zeiger in der bestehenden Liste und gibt alte Texte nie frei, ein Thread,
/// der gleichzeitig `getenv` ruft, sieht den alten oder den neuen Wert. Ein neuer Eintrag
/// dagegen kann die Liste neu anlegen und die alte freigeben.
///
/// Legt ebenso [`LATENCY_VAR`] leer an, aus demselben Grund (siehe [`set_latency`]).
pub fn prepare_target() {
    for var in [TARGET_VAR, LATENCY_VAR] {
        if std::env::var_os(var).is_none() {
            // SAFETY: Läuft am Anfang von `main`, bevor ein weiterer Thread existiert, also
            // liest und schreibt niemand gleichzeitig die Umgebung.
            unsafe { std::env::set_var(var, "") };
        }
    }
    // Der Name, unter dem der Stream in pavucontrol und qpwgraph steht.
    if std::env::var_os(PROPS_VAR).is_none() {
        // SAFETY: wie oben, am Anfang von `main` ohne weitere Threads.
        unsafe { std::env::set_var(PROPS_VAR, "application.name=Arpeo") };
    }
}

/// Setzt das Ziel für den nächsten Stream, den das ALSA Plugin von PipeWire öffnet. Nur im
/// Thread des Hosts direkt vor dem Öffnen aufrufen. Ist der Wert schon gesetzt, bleibt die
/// Umgebung unberührt, ebenso wenn ein leerer Wert gewünscht ist und die Variable fehlt (dann
/// hat `main` [`prepare_target`] nicht gerufen, etwa im Binary `daw`, und es gibt nichts zu tun).
fn set_target(value: &str) {
    match std::env::var_os(TARGET_VAR) {
        Some(current) if current == value => {}
        None if value.is_empty() => {}
        _ => {
            // SAFETY: Rusts eigene Zugriffe auf die Umgebung sind über eine Sperre der
            // Standardbibliothek geordnet. Offen sind nur C Bibliotheken, die gleichzeitig
            // `getenv` rufen. `prepare_target` hat den Eintrag beim Start angelegt, glibc
            // ersetzt hier nur dessen Zeiger und gibt alte Texte nicht frei (siehe dort), ein
            // gleichzeitiges `getenv` liest also einen gültigen Text. Ohne `prepare_target`
            // fehlt diese Zusicherung, deshalb ruft jedes Binary, das PipeWire Geräte öffnet,
            // es am Anfang von `main` (heute nur `gui`, `daw` öffnet nur den Standard).
            unsafe { std::env::set_var(TARGET_VAR, value) };
        }
    }
}

/// Setzt [`LATENCY_VAR`] für den nächsten Stream: `value` bei einem PipeWire Stream mit festem
/// Puffer, sonst leer. Nur im Thread des Hosts direkt vor dem Öffnen aufrufen, nach
/// [`prepare_target`] (gleiche Begründung wie bei [`set_target`]: der Eintrag existiert, nur sein
/// Zeiger wird ersetzt, ein paralleles `getenv` liest einen gültigen Text). Ein leerer Wert ist
/// für libpipewire kein gültiges `node.latency` und wird ignoriert, das ALSA Plugin wählt dann
/// wie zuvor.
fn set_latency(value: &str) {
    match std::env::var_os(LATENCY_VAR) {
        Some(current) if current == value => {}
        None if value.is_empty() => {}
        _ => {
            // SAFETY: wie in `set_target`.
            unsafe { std::env::set_var(LATENCY_VAR, value) };
        }
    }
}

/// Ob ein PipeWire Gerät da ist, nach der Antwort von `pw-dump`. Lässt sich PipeWire nicht
/// fragen, wird es versucht: der Stream öffnet dann und PipeWire wählt notfalls selbst.
pub fn check_node(
    system: Result<crate::system_audio::SystemNodes, crate::system_audio::ToolError>,
    node: &str,
) -> Result<(), String> {
    match system {
        Ok(nodes) if nodes.sink(node).is_none() => Err(format!(
            "Gerät \"{node}\" ist nicht angeschlossen oder PipeWire kennt es nicht"
        )),
        _ => Ok(()),
    }
}

/// Ein Auftrag für den Thread.
type Job = Box<dyn FnOnce(&mut Slot) + Send>;

/// Der Thread und sein Auftragskanal.
pub struct StreamHost {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl StreamHost {
    /// Startet den Thread. Gelingt das nicht, tut [`StreamHost::run`] nichts: die Aufträge
    /// werden verworfen und ihre Antwortkanäle schließen sich, der Aufrufer sieht das als Fehler.
    pub fn spawn() -> Self {
        let (tx, rx) = channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("arpeo-streams".to_owned())
            .spawn(move || {
                let mut slot = Slot::default();
                // Endet, wenn der Host fällt und alle Aufträge abgearbeitet sind.
                for job in rx {
                    job(&mut slot);
                }
            })
            .ok();
        Self {
            jobs: thread.is_some().then_some(tx),
            thread,
        }
    }

    /// Schickt einen Auftrag an den Thread. Er läuft dort in der Reihenfolge des Eingangs und
    /// bekommt den Platz für den aktuellen Stream.
    pub fn run(&self, job: impl FnOnce(&mut Slot) + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            // Ein Fehler hieße: der Thread ist weg, der Auftrag fällt mit dem Fehler weg.
            let _ = jobs.send(Box::new(job));
        }
    }
}

impl Drop for StreamHost {
    fn drop(&mut self) {
        // Den Kanal schließen, damit der Thread nach den letzten Aufträgen endet.
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Der Platz für den laufenden Stream im Thread des Hosts.
#[derive(Default)]
pub struct Slot {
    stream: Option<cpal::Stream>,
    /// Der Eingabestream einer laufenden Aufnahme, unabhängig vom Ausgang.
    input: Option<cpal::Stream>,
}

impl Slot {
    /// Ersetzt den Stream. Der alte endet erst jetzt, nachdem der neue schon spielt, damit ein
    /// gescheiterter Wechsel nie im Stillstand endet.
    pub fn replace(&mut self, stream: cpal::Stream) {
        self.stream = Some(stream);
    }

    /// Hält den Eingabestream einer Aufnahme. Ein alter endet damit.
    pub fn set_input(&mut self, stream: cpal::Stream) {
        self.input = Some(stream);
    }

    /// Beendet den Eingabestream. Danach ruft cpal den Eingabe Callback nicht mehr.
    pub fn stop_input(&mut self) {
        self.input = None;
    }

    /// Ob ein Stream läuft.
    pub fn has_stream(&self) -> bool {
        self.stream.is_some()
    }
}

/// Der Audio Callback: füllt einen Block interleaved f32. Dazu kommt die Zeit vom Aufruf bis zur
/// Wiedergabe des ersten Samples, wie der Treiber sie meldet, `None` ohne Angabe.
pub type Callback = Box<dyn FnMut(&mut [f32], Option<std::time::Duration>) + Send>;

/// Der Eingabe Callback: bekommt einen Block interleaved f32 und die Zeit vom Erfassen des
/// ersten Samples bis zum Aufruf, wie der Treiber sie meldet (`None` ohne Angabe).
pub type InputCallback = Box<dyn FnMut(&[f32], Option<std::time::Duration>) + Send>;

/// Was tatsächlich geöffnet wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    /// Name des Hosts, etwa "ALSA".
    pub host: String,
    /// Name des Geräts.
    pub device: String,
    /// Sample Rate in Hz.
    pub sample_rate: u32,
    /// Kanalzahl.
    pub channels: u16,
    /// Feste Puffergröße, `None` beim Treiber Standard.
    pub buffer: Option<u32>,
}

/// Die feste Größe für cpal zu einem Puffer von `buffer` Frames, `None` für den Standard.
///
/// cpal 0.18 setzt mit `BufferSize::Fixed(n)` unter ALSA die Periode auf `n` Frames, also die
/// Frames je Callback, und den Puffer des Treibers auf zwei Perioden. cpal 0.15 setzte mit
/// derselben Zahl den ganzen Puffer (vier Perioden zu `n / 4`). Der Puffer im Fenster ist
/// jetzt die Periode: Perioden unter 64 Frames öffnen über das ALSA Plugin von PipeWire ohne
/// `PIPEWIRE_LATENCY` ohne Fehler, rufen den Callback aber nur einmal auf (Stille, siehe
/// [`latency_value`] und [`crate::buffer_watch`]), und die Bereiche, die cpal 0.18
/// nennt, sind Bereiche der Periode (siehe [`ranges_of`]). Ein halbierter Puffer hätte die
/// Latenz von cpal 0.15 gehalten, Puffer 64 aber verstummen lassen.
pub fn cpal_buffer(buffer: Option<u32>) -> cpal::BufferSize {
    floor_buffer(buffer).map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed)
}

/// Kleinster Puffer in Frames, den die app öffnet. Darunter gibt es keine Wahl.
pub const MIN_BUFFER: u32 = 16;

/// Ab dieser Größe gilt ein Puffer als sicher. Kleinere (16, 32) können über das ALSA Plugin von
/// PipeWire ohne Fehler öffnen und doch verstummen, sie müssen sich erst bewähren (siehe
/// [`crate::buffer_watch`]) und fallen sonst Stufe für Stufe zurück ([`step_up`]).
pub const SAFE_BUFFER: u32 = 64;

/// Hebt einen festen Puffer unter [`MIN_BUFFER`] auf [`MIN_BUFFER`]. `audio.conf` lässt sich von
/// Hand ändern, und eine Periode von 0 Frames gibt es nicht.
pub fn floor_buffer(buffer: Option<u32>) -> Option<u32> {
    buffer.map(|n| n.max(MIN_BUFFER))
}

/// Die nächste größere Stufe der kleinen Puffer: 16 wird 32, 32 wird 64. `None` ab 64, dort gibt
/// es keinen Rückfall mehr.
pub fn step_up(buffer: u32) -> Option<u32> {
    match buffer {
        0..=15 => Some(16),
        16..=31 => Some(32),
        32..=63 => Some(SAFE_BUFFER),
        _ => None,
    }
}

/// Wie ein Ausgabegerät den kleinen Puffer erreicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// Direktes ALSA Hardware Gerät (`hw:`, `plughw:`, `sysdefault:`, `front:` …): die Periode
    /// geht unmittelbar an den Treiber.
    Hardware,
    /// Der Systemstandard, ein PipeWire Gerät oder das ALSA Gerät `default` / `pipewire`: der
    /// Stream läuft über PipeWire, dessen Graph die Größe bestimmt (siehe [`latency_value`]).
    PipeWire,
    /// Alles andere (`pulse`, `dmix`, `null` …): ohne eigenen Weg zu kleinen Perioden.
    Other,
}

/// Die Art des Geräts zur Auswahl `output` (`None` ist der Systemstandard).
pub fn kind_of(output: Option<&str>) -> OutputKind {
    const HARDWARE: [&str; 7] = [
        "hw:",
        "plughw:",
        "sysdefault:",
        "front:",
        "surround",
        "iec958:",
        "hdmi:",
    ];
    match output {
        None | Some(crate::audio_conf::SYSTEM_DEFAULT | "pipewire") => OutputKind::PipeWire,
        Some(key) if crate::system_audio::node_of(key).is_some() => OutputKind::PipeWire,
        Some(key) if HARDWARE.iter().any(|p| key.starts_with(p)) => OutputKind::Hardware,
        Some(_) => OutputKind::Other,
    }
}

/// Der Wert für `PIPEWIRE_LATENCY`: `<Frames>/<Rate>`, etwa `32/48000`.
///
/// libpipewire liest die Variable beim Anlegen des Streams als `node.latency`, auch für Streams
/// des ALSA Plugins, und setzt damit die Quantum Größe, die der Stream vom Graphen verlangt.
/// Der Graph läuft dann mit dem kleinsten verlangten Quantum, soweit `clock.min-quantum` der
/// Konfiguration (Standard 32) es zulässt. Weniger als das geht nicht: dann läuft der Callback
/// nicht und der Rückfall greift.
pub fn latency_value(buffer: u32, rate: u32) -> String {
    format!("{buffer}/{rate}")
}

/// Die Bereiche eines Geräts aus den cpal Typen. Der Bereich der Puffergröße ist unter ALSA
/// seit cpal 0.18 der Bereich der Periode, passend zu [`cpal_buffer`].
pub fn ranges_of(
    configs: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
) -> Vec<ConfigRange> {
    configs
        .map(|c| ConfigRange {
            channels: c.channels(),
            min_rate: c.min_sample_rate(),
            max_rate: c.max_sample_rate(),
            f32: c.sample_format() == cpal::SampleFormat::F32,
            buffer: match c.buffer_size() {
                cpal::SupportedBufferSize::Range { min, max } => Some((*min, *max)),
                cpal::SupportedBufferSize::Unknown => None,
            },
        })
        .collect()
}

/// Der Name eines Geräts, wie ALSA ihn kennt (`default`, `pipewire`, `hw:CARD=…`).
///
/// Seit cpal 0.18 gibt es `name()` nicht mehr. Die Kennung trägt unter ALSA den Namen des PCM
/// Geräts, so wie ihn cpal 0.15 als Namen nannte, gespeicherte Namen bleiben damit gültig.
/// `description()` wäre der lesbare Text aus den Hinweisen und nicht eindeutig.
pub fn device_name(device: &cpal::Device) -> Option<String> {
    use cpal::traits::DeviceTrait;
    device.id().ok().map(|id| id.id().to_owned())
}

/// Ob `name` einer der Namen `hw:CARD=<Zahl>,…` oder `plughw:CARD=<Zahl>,…` ist.
///
/// cpal 0.18 hängt sie für jede Karte an die Liste der Hinweise an. Dieselben Geräte stehen dort
/// schon unter dem Namen der Karte (`hw:CARD=Generic,DEV=0`), cpal 0.15 kannte nur diese. Die
/// Geräteliste lässt die Zahlennamen weg, damit sie gleich bleibt.
pub fn is_numeric_card_alias(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix("hw:CARD=")
        .or_else(|| name.strip_prefix("plughw:CARD="))
    else {
        return false;
    };
    let card = rest.split_once(',').map_or(rest, |(card, _)| card);
    !card.is_empty() && card.bytes().all(|b| b.is_ascii_digit())
}

/// Das Ausgabegerät mit diesem Namen, oder ohne Namen das Standardgerät. Trägt das
/// Standardgerät den Namen, wird nicht gesucht (siehe [`is_default_output`]).
fn find_output(host: &cpal::Host, name: Option<&str>) -> Result<cpal::Device, String> {
    use cpal::traits::HostTrait;
    let default = host.default_output_device();
    let default_name = default.as_ref().and_then(device_name);
    if is_default_output(name, default_name.as_deref()) {
        return default.ok_or_else(|| "kein Ausgabegerät gefunden".to_owned());
    }
    let Some(name) = name else {
        return Err("kein Ausgabegerät gefunden".to_owned());
    };
    host.output_devices()
        .map_err(|e| format!("Geräte nicht abrufbar: {e}"))?
        .find(|d| device_name(d).is_some_and(|n| n == name))
        .ok_or_else(|| format!("Gerät \"{name}\" nicht gefunden"))
}

/// Das Eingabegerät mit diesem Namen, oder ohne Namen das Standardgerät.
fn find_input(host: &cpal::Host, name: Option<&str>) -> Result<cpal::Device, String> {
    use cpal::traits::HostTrait;
    let Some(name) = name else {
        return host
            .default_input_device()
            .ok_or_else(|| "kein Eingabegerät gefunden".to_owned());
    };
    if host
        .default_input_device()
        .as_ref()
        .and_then(device_name)
        .is_some_and(|d| d == name)
    {
        return host
            .default_input_device()
            .ok_or_else(|| "kein Eingabegerät gefunden".to_owned());
    }
    host.input_devices()
        .map_err(|e| format!("Geräte nicht abrufbar: {e}"))?
        .find(|d| device_name(d).is_some_and(|n| n == name))
        .ok_or_else(|| format!("Gerät \"{name}\" nicht gefunden"))
}

/// Der Text zu einem Fehler beim Bau des Streams. Die beiden häufigen Fälle bekommen einen
/// deutschen Text, alle anderen den von cpal.
pub fn build_error_text(err: &cpal::Error) -> String {
    match err.kind() {
        cpal::ErrorKind::DeviceNotAvailable => "Gerät nicht verfügbar".to_owned(),
        cpal::ErrorKind::UnsupportedConfig => {
            "das Gerät unterstützt diese Konfiguration nicht".to_owned()
        }
        _ => err.to_string(),
    }
}

/// Öffnet und startet einen Ausgabestream für `plan`.
///
/// `make` bekommt Rate und Kanalzahl, die gewählt wurden, und liefert den Callback und einen
/// beliebigen Wert, der mit dem Ergebnis zurückkommt (die Bridge reicht darüber den Zugang zur
/// neuen Engine heraus). Bei einem Fehler an irgendeiner Stelle ist nichts geöffnet.
///
/// Nur im Thread des Hosts aufrufen: der Stream ist nicht `Send`.
pub fn open_output<T>(
    plan: &StreamPlan,
    make: impl FnOnce(u32, u16) -> (Callback, T),
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<(cpal::Stream, Opened, T), String> {
    use cpal::traits::{DeviceTrait, StreamTrait};

    let host = cpal::default_host();
    let route = route_of(plan.output.as_deref());
    if let Route::Node(node) = &route {
        check_node(crate::system_audio::query(), node)?;
    }
    // Das Ziel gilt für das Öffnen des Streams über das ALSA Plugin von PipeWire. Ohne Knoten
    // wird es geleert, sonst landete ein Wechsel zurück zum Standard auf dem alten Gerät.
    set_target(target_value(&route));
    let device = match &route {
        Route::System | Route::Node(_) => find_output(&host, None)?,
        Route::Alsa(name) => find_output(&host, Some(name))?,
    };
    let ranges = ranges_of(
        device
            .supported_output_configs()
            .map_err(|e| format!("Konfigurationen nicht abrufbar: {e}"))?,
    );
    let default = device
        .default_output_config()
        .ok()
        .filter(|c| c.sample_format() == cpal::SampleFormat::F32)
        .map(|c| (c.channels(), c.sample_rate()));
    let format = pick_format(&ranges, default, plan)?;
    // Für PipeWire Streams die Quantum Größe verlangen, bevor das ALSA Plugin den Stream anlegt.
    set_latency(
        &match (kind_of(plan.output.as_deref()), floor_buffer(plan.buffer)) {
            (OutputKind::PipeWire, Some(n)) => latency_value(n, format.sample_rate),
            _ => String::new(),
        },
    );
    let config = cpal::StreamConfig {
        channels: format.channels,
        sample_rate: format.sample_rate,
        buffer_size: cpal_buffer(plan.buffer),
    };
    let (mut callback, extra) = make(format.sample_rate, format.channels);
    let mut realtime = crate::rt_priority::guard(format.sample_rate);
    let channels = usize::from(format.channels).max(1);
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                // Nur der erste Aufruf legt die Thread Kennung ab, befördert wird von einem anderen Thread.
                realtime.tick((data.len() / channels) as u32);
                // Unter ALSA ist das die Verzögerung im Puffer des Treibers (snd_pcm_delay).
                let stamp = info.timestamp();
                callback(data, stamp.playback.checked_duration_since(stamp.callback));
            },
            on_error,
            None,
        )
        .map_err(|e| build_error_text(&e))?;
    stream
        .play()
        .map_err(|e| format!("Stream startet nicht: {e}"))?;
    let opened = Opened {
        host: host.id().name().to_owned(),
        // Die Auswahl, wie sie in der Liste steht: bei einem PipeWire Gerät dessen Schlüssel,
        // nicht der Name des ALSA Geräts, über das es spielt.
        device: plan
            .output
            .clone()
            .unwrap_or_else(|| device_name(&device).unwrap_or_default()),
        sample_rate: format.sample_rate,
        channels: format.channels,
        buffer: floor_buffer(plan.buffer),
    };
    Ok((stream, opened, extra))
}

/// Öffnet und startet einen Eingabestream für die Auswahl `input` (`None` ist das
/// Standardgerät), bevorzugt mit `rate`. `wanted` ist die Kanalwahl: das Gerät wird mit
/// genug Kanälen geöffnet, und eine Wahl, die es nicht hat, fällt auf die Voreinstellung.
/// `make` bekommt Rate, Kanalzahl des Geräts und die gültige Wahl und liefert den
/// Callback, der interleaved f32 Blöcke (alle Gerätekanäle) bekommt, und einen Wert, der mit
/// dem Ergebnis zurückkommt.
///
/// Der Callback läuft im Audio Thread von cpal: er darf nur in den Ring der Aufnahme schreiben
/// (siehe [`crate::record::InputSink`]). Nur im Thread des Hosts aufrufen.
pub fn open_input<T>(
    input: Option<&str>,
    rate: Option<u32>,
    wanted: Option<InputChannels>,
    make: impl FnOnce(u32, u16, InputChannels) -> (InputCallback, T),
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<(cpal::Stream, T), String> {
    use cpal::traits::{DeviceTrait, StreamTrait};

    let host = cpal::default_host();
    let route = route_of(input);
    set_target(target_value(&route));
    let device = match &route {
        Route::System | Route::Node(_) => find_input(&host, None)?,
        Route::Alsa(name) => find_input(&host, Some(name))?,
    };
    let ranges = ranges_of(
        device
            .supported_input_configs()
            .map_err(|e| format!("Konfigurationen nicht abrufbar: {e}"))?,
    );
    let default = device
        .default_input_config()
        .ok()
        .filter(|c| c.sample_format() == cpal::SampleFormat::F32)
        .map(|c| (c.channels(), c.sample_rate()));
    let plan = |sample_rate| StreamPlan {
        sample_rate,
        ..StreamPlan::default()
    };
    let format = pick_format(&ranges, default, &plan(rate))
        .or_else(|_| pick_format(&ranges, default, &plan(None)))?;
    let device_max = max_channels(&ranges, format.sample_rate).max(format.channels);
    let sel = InputChannels::resolve(wanted, device_max);
    let format = widen_format(&ranges, format, sel.needed());
    let config = cpal::StreamConfig {
        channels: format.channels,
        sample_rate: format.sample_rate,
        buffer_size: cpal::BufferSize::Default,
    };
    let (mut callback, extra) = make(format.sample_rate, format.channels, sel);
    let stream = device
        .build_input_stream(
            config,
            move |data: &[f32], info: &cpal::InputCallbackInfo| {
                let stamp = info.timestamp();
                callback(data, stamp.callback.checked_duration_since(stamp.capture));
            },
            on_error,
            None,
        )
        .map_err(|e| build_error_text(&e))?;
    stream
        .play()
        .map_err(|e| format!("Stream startet nicht: {e}"))?;
    Ok((stream, extra))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};

    #[test]
    fn jobs_run_in_order_on_another_thread() {
        let host = StreamHost::spawn();
        let (tx, rx) = channel();
        for n in 0..5 {
            let tx = tx.clone();
            host.run(move |_| tx.send((n, std::thread::current().id())).unwrap());
        }
        let got: Vec<_> = (0..5).map(|_| rx.recv().unwrap()).collect();
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        assert!(got.iter().all(|g| g.1 != std::thread::current().id()));
        assert!(got.iter().all(|g| g.1 == got[0].1));
    }

    #[test]
    fn the_caller_does_not_wait_for_a_slow_job() {
        let host = StreamHost::spawn();
        let (done_tx, done_rx) = channel();
        let start = std::time::Instant::now();
        host.run(move |_| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            done_tx.send(()).unwrap();
        });
        assert!(start.elapsed() < std::time::Duration::from_millis(100));
        done_rx.recv().unwrap();
    }

    #[test]
    fn dropping_the_host_finishes_pending_jobs_and_ends_the_thread() {
        let log = Arc::new(Mutex::new(Vec::new()));
        {
            let host = StreamHost::spawn();
            for n in 0..3 {
                let log = Arc::clone(&log);
                host.run(move |_| log.lock().unwrap().push(n));
            }
        }
        assert_eq!(*log.lock().unwrap(), [0, 1, 2]);
    }

    #[test]
    fn routes_tell_the_system_default_a_node_and_an_alsa_device_apart() {
        assert_eq!(route_of(None), Route::System);
        assert_eq!(route_of(Some("default")), Route::System);
        assert_eq!(
            route_of(Some("pw-node:alsa_output.usb-Volt")),
            Route::Node("alsa_output.usb-Volt".into())
        );
        assert_eq!(
            route_of(Some("hw:CARD=Generic,DEV=0")),
            Route::Alsa("hw:CARD=Generic,DEV=0".into())
        );
        assert_eq!(route_of(Some("pw-node:")), Route::Alsa("pw-node:".into()));
    }

    #[test]
    fn only_a_node_sets_a_target() {
        assert_eq!(target_value(&Route::Node("x".into())), "x");
        assert_eq!(target_value(&Route::System), "");
        assert_eq!(target_value(&Route::Alsa("hw:0".into())), "");
    }

    #[test]
    fn a_node_pipewire_does_not_know_is_an_error_but_an_unknown_answer_is_not() {
        use crate::system_audio::{Node, SystemNodes, ToolError};
        let system = || SystemNodes {
            sinks: vec![Node {
                name: "alsa_output.usb-Volt".into(),
                label: "Volt 1".into(),
            }],
            ..SystemNodes::default()
        };
        assert_eq!(check_node(Ok(system()), "alsa_output.usb-Volt"), Ok(()));
        let err = check_node(Ok(system()), "alsa_output.weg").unwrap_err();
        assert!(err.contains("alsa_output.weg"), "{err}");
        assert_eq!(
            check_node(Err(ToolError::Missing("pw-dump".into())), "alsa_output.weg"),
            Ok(())
        );
    }

    #[test]
    fn no_name_or_the_default_name_means_the_default_device() {
        assert!(is_default_output(None, Some("default")));
        assert!(is_default_output(None, None));
        assert!(is_default_output(Some("default"), Some("default")));
    }

    #[test]
    fn another_name_or_an_unknown_default_means_a_search() {
        assert!(!is_default_output(Some("pipewire"), Some("default")));
        assert!(!is_default_output(Some("default"), None));
        assert!(!is_default_output(Some("Default"), Some("default")));
    }

    fn range(channels: u16, min: u32, max: u32) -> ConfigRange {
        ConfigRange {
            channels,
            min_rate: min,
            max_rate: max,
            f32: true,
            buffer: Some((64, 4096)),
        }
    }

    #[test]
    fn max_channels_is_the_widest_f32_range_at_the_rate() {
        let mut no_f32 = range(8, 44_100, 48_000);
        no_f32.f32 = false;
        let ranges = [range(2, 44_100, 96_000), range(4, 44_100, 48_000), no_f32];
        assert_eq!(max_channels(&ranges, 48_000), 4);
        assert_eq!(max_channels(&ranges, 96_000), 2);
        assert_eq!(max_channels(&ranges, 8_000), 0);
        assert_eq!(max_channels(&[], 48_000), 0);
    }

    #[test]
    fn widen_format_raises_channels_only_as_far_as_needed() {
        let ranges = [
            range(2, 44_100, 96_000),
            range(8, 44_100, 48_000),
            range(4, 44_100, 48_000),
        ];
        let stereo = Format {
            channels: 2,
            sample_rate: 48_000,
        };
        assert_eq!(widen_format(&ranges, stereo, 2), stereo, "reicht schon");
        assert_eq!(widen_format(&ranges, stereo, 3).channels, 4);
        assert_eq!(widen_format(&ranges, stereo, 5).channels, 8);
        assert_eq!(
            widen_format(&ranges, stereo, 9),
            stereo,
            "mehr gibt es nicht"
        );
        let high = Format {
            channels: 2,
            sample_rate: 96_000,
        };
        assert_eq!(
            widen_format(&ranges, high, 3),
            high,
            "bei 96 kHz nur Stereo"
        );
    }

    fn plan(rate: Option<u32>, buffer: Option<u32>) -> StreamPlan {
        StreamPlan {
            output: None,
            sample_rate: rate,
            buffer,
        }
    }

    #[test]
    fn no_wish_takes_the_device_default() {
        let ranges = [range(2, 44_100, 96_000)];
        let f = pick_format(&ranges, Some((2, 48_000)), &plan(None, None)).unwrap();
        assert_eq!(
            f,
            Format {
                channels: 2,
                sample_rate: 48_000
            }
        );
    }

    #[test]
    fn no_wish_and_no_f32_default_is_an_error_that_says_why() {
        let err = pick_format(&[], None, &plan(None, None)).unwrap_err();
        assert!(err.contains("f32"), "{err}");
    }

    #[test]
    fn a_wished_rate_inside_a_range_is_taken() {
        let ranges = [range(2, 44_100, 96_000)];
        let f = pick_format(&ranges, Some((2, 48_000)), &plan(Some(96_000), None)).unwrap();
        assert_eq!(f.sample_rate, 96_000);
        assert_eq!(f.channels, 2);
    }

    #[test]
    fn a_rate_no_range_contains_is_an_error_naming_the_rate() {
        let ranges = [range(2, 44_100, 48_000)];
        let err = pick_format(&ranges, Some((2, 48_000)), &plan(Some(192_000), None)).unwrap_err();
        assert!(err.contains("192000"), "{err}");
    }

    #[test]
    fn channels_prefer_the_default_then_stereo_then_the_smallest() {
        let ranges = [
            range(8, 48_000, 48_000),
            range(2, 48_000, 48_000),
            range(6, 48_000, 48_000),
        ];
        let rate = plan(Some(48_000), None);
        assert_eq!(
            pick_format(&ranges, Some((6, 48_000)), &rate)
                .unwrap()
                .channels,
            6
        );
        assert_eq!(
            pick_format(&ranges, Some((4, 48_000)), &rate)
                .unwrap()
                .channels,
            2
        );
        assert_eq!(pick_format(&ranges, None, &rate).unwrap().channels, 2);
        let no_stereo = [range(8, 48_000, 48_000), range(6, 48_000, 48_000)];
        assert_eq!(pick_format(&no_stereo, None, &rate).unwrap().channels, 6);
    }

    #[test]
    fn ranges_without_f32_are_ignored() {
        let mut other = range(2, 44_100, 96_000);
        other.f32 = false;
        let err = pick_format(&[other], None, &plan(Some(48_000), None)).unwrap_err();
        assert!(err.contains("48000"), "{err}");
    }

    #[test]
    fn a_buffer_outside_the_range_is_an_error_naming_the_range() {
        let mut r = range(2, 48_000, 48_000);
        r.buffer = Some((128, 512));
        let err = pick_format(&[r], Some((2, 48_000)), &plan(None, Some(1024))).unwrap_err();
        assert!(
            err.contains("1024") && err.contains("128") && err.contains("512"),
            "{err}"
        );
        assert!(pick_format(&[r], Some((2, 48_000)), &plan(None, Some(256))).is_ok());
    }

    #[test]
    fn an_unknown_buffer_range_is_not_rejected_here() {
        let mut r = range(2, 48_000, 48_000);
        r.buffer = None;
        assert!(pick_format(&[r], Some((2, 48_000)), &plan(None, Some(77))).is_ok());
    }

    #[test]
    fn the_buffer_is_the_period_cpal_asks_for() {
        assert_eq!(cpal_buffer(None), cpal::BufferSize::Default);
        assert_eq!(cpal_buffer(Some(64)), cpal::BufferSize::Fixed(64));
        assert_eq!(cpal_buffer(Some(1024)), cpal::BufferSize::Fixed(1024));
    }

    #[test]
    fn a_buffer_below_the_floor_is_raised_to_16() {
        assert_eq!(MIN_BUFFER, 16);
        assert_eq!(floor_buffer(None), None);
        assert_eq!(floor_buffer(Some(0)), Some(16));
        assert_eq!(floor_buffer(Some(16)), Some(16));
        assert_eq!(floor_buffer(Some(32)), Some(32));
        assert_eq!(floor_buffer(Some(77)), Some(77));
        assert_eq!(cpal_buffer(Some(4)), cpal::BufferSize::Fixed(16));
        assert_eq!(cpal_buffer(Some(32)), cpal::BufferSize::Fixed(32));
    }

    #[test]
    fn small_buffers_fall_back_one_step_at_a_time() {
        assert_eq!(step_up(16), Some(32));
        assert_eq!(step_up(32), Some(64));
        assert_eq!(step_up(64), None);
        assert_eq!(step_up(256), None);
        assert_eq!(step_up(0), Some(16));
    }

    #[test]
    fn device_kinds_follow_the_alsa_name() {
        use OutputKind::*;
        assert_eq!(kind_of(None), PipeWire);
        assert_eq!(kind_of(Some("default")), PipeWire);
        assert_eq!(kind_of(Some("pipewire")), PipeWire);
        assert_eq!(kind_of(Some("pw-node:alsa_output.usb-Volt")), PipeWire);
        assert_eq!(kind_of(Some("hw:CARD=Generic,DEV=0")), Hardware);
        assert_eq!(kind_of(Some("plughw:CARD=Generic,DEV=0")), Hardware);
        assert_eq!(kind_of(Some("sysdefault:CARD=Generic")), Hardware);
        assert_eq!(kind_of(Some("front:CARD=Generic,DEV=0")), Hardware);
        assert_eq!(kind_of(Some("hdmi:CARD=NVidia,DEV=0")), Hardware);
        assert_eq!(kind_of(Some("pulse")), Other);
        assert_eq!(kind_of(Some("dmix")), Other);
    }

    #[test]
    fn the_latency_value_is_frames_over_rate() {
        assert_eq!(latency_value(32, 48_000), "32/48000");
        assert_eq!(latency_value(16, 44_100), "16/44100");
        assert_eq!(latency_value(1024, 96_000), "1024/96000");
    }

    #[test]
    fn buffers_up_to_64_are_not_range_checked_but_larger_ones_are() {
        let mut r = range(2, 48_000, 48_000);
        r.buffer = Some((128, 512));
        let ranges = [r];
        let d = Some((2, 48_000));
        assert!(pick_format(&ranges, d, &plan(None, Some(16))).is_ok());
        assert!(pick_format(&ranges, d, &plan(None, Some(32))).is_ok());
        assert!(pick_format(&ranges, d, &plan(None, Some(64))).is_ok());
        assert!(pick_format(&ranges, d, &plan(None, Some(1024))).is_err());
    }

    #[test]
    fn ranges_take_the_period_range_cpal_reports() {
        let configs = [
            cpal::SupportedStreamConfigRange::new(
                2,
                44_100,
                96_000,
                cpal::SupportedBufferSize::Range { min: 32, max: 512 },
                cpal::SampleFormat::F32,
            ),
            cpal::SupportedStreamConfigRange::new(
                1,
                48_000,
                48_000,
                cpal::SupportedBufferSize::Unknown,
                cpal::SampleFormat::I16,
            ),
        ];
        let ranges = ranges_of(configs.into_iter());
        assert_eq!(
            ranges,
            [
                ConfigRange {
                    channels: 2,
                    min_rate: 44_100,
                    max_rate: 96_000,
                    f32: true,
                    buffer: Some((32, 512)),
                },
                ConfigRange {
                    channels: 1,
                    min_rate: 48_000,
                    max_rate: 48_000,
                    f32: false,
                    buffer: None,
                },
            ]
        );
    }

    #[test]
    fn build_errors_get_a_text() {
        assert_eq!(
            build_error_text(&cpal::ErrorKind::DeviceNotAvailable.into()),
            "Gerät nicht verfügbar"
        );
        let unsupported = cpal::Error::with_message(cpal::ErrorKind::UnsupportedConfig, "x");
        assert!(build_error_text(&unsupported).contains("Konfiguration"));
        let other = cpal::Error::with_message(cpal::ErrorKind::DeviceBusy, "busy here");
        assert_eq!(build_error_text(&other), "busy here");
    }

    #[test]
    fn numeric_card_aliases_are_recognised() {
        assert!(is_numeric_card_alias("hw:CARD=0,DEV=0"));
        assert!(is_numeric_card_alias("plughw:CARD=12,DEV=3"));
        assert!(!is_numeric_card_alias("hw:CARD=Generic,DEV=0"));
        assert!(!is_numeric_card_alias("plughw:CARD=Generic,DEV=0"));
        assert!(!is_numeric_card_alias("front:CARD=0,DEV=0"));
        assert!(!is_numeric_card_alias("default"));
        assert!(!is_numeric_card_alias("hw:CARD=,DEV=0"));
        assert!(!is_numeric_card_alias("hw:0,0"));
    }

    #[test]
    fn the_first_range_that_fits_the_buffer_wins() {
        let mut small = range(2, 48_000, 48_000);
        small.buffer = Some((16, 32));
        let mut big = range(6, 48_000, 48_000);
        big.buffer = Some((64, 512));
        let f = pick_format(&[small, big], Some((2, 48_000)), &plan(None, Some(128))).unwrap();
        assert_eq!(f.channels, 6);
    }
}
