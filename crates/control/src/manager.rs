//! Finding controllers, opening them with a mapping, and running them on one thread: MIDI
//! ports through midir, HID devices through hidapi.

use crate::learn::{self, MidiSetting};
use crate::mapping::{Mapping, Protocol, SettingValue};
use crate::script::{Level, LogLine, Reader};
use crate::session::Session;
use crate::surface::{AppAction, Surface};
use rekordcraft_engine::control::Registry;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CLIENT: &str = "rekordcraft";
/// Lines of log kept per controller for the settings window.
const LOG_LINES: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Midi,
    Hid,
}

/// A controller that is plugged in.
#[derive(Clone, Debug)]
pub struct Device {
    pub kind: Kind,
    /// What the user sees: the MIDI port's name, or the HID device's product name.
    pub name: String,
    /// Stays the same across reconnects: the port name, or `vid:pid:interface`.
    pub key: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface: i32,
    path: Option<CString>,
}

/// An open controller, as the settings window shows it.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub device: String,
    pub mapping: String,
    pub scripts: bool,
    pub error: Option<String>,
    pub messages_in: u64,
    pub messages_out: u64,
    pub log: VecDeque<LogLine>,
}

enum Cmd {
    Open { device: Device, mapping: Box<Mapping>, settings: HashMap<String, SettingValue>, user: MidiSetting },
    Close(String),
    /// The user's MIDI setting changed.
    User(String, MidiSetting),
    /// Hand over the next press or turn instead of acting on it: the kind of control awaited,
    /// and whether it is for a pad mode.
    Learn(Option<(String, learn::Kind, bool)>),
}

pub struct Controllers {
    pub surface: Arc<Surface>,
    pub mappings: Vec<Mapping>,
    /// Mapping files that did not parse.
    pub broken: Vec<String>,
    tx: Sender<Cmd>,
    status: Arc<Mutex<BTreeMap<String, Status>>>,
    /// What the controller thread last found plugged in.
    found: Arc<Mutex<Option<Vec<Device>>>>,
    /// Codes learned, oldest first.
    learned: Arc<Mutex<Vec<u16>>>,
    /// Called on the controller thread when a controller sent something or the app has work.
    waker: Waker,
}

type Waker = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

/// The shortest time between two wake-ups of the app (a jog wheel sends hundreds a second).
const WAKE_EVERY: Duration = Duration::from_millis(8);
/// One more wake-up this long after the last input: what the audio thread did with it (a
/// hot cue set, a track started) shows a buffer or two later.
const WAKE_AFTER: Duration = Duration::from_millis(60);

/// Where the bundled mappings are: next to the app (`Contents/Resources/controllers` on macOS,
/// `controllers` beside the program elsewhere), or in the source tree when run from it.
pub fn system_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for d in [dir.join("../Resources/controllers"), dir.join("controllers")] {
                if d.join("common-controller-scripts.js").is_file() {
                    return d;
                }
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/controllers")
}

impl Controllers {
    /// Register the extra controls, read the mappings (bundled, then the user's own in
    /// `user_dir`, which win on the same file name) and start the controller thread.
    pub fn start(reg: Arc<Registry>, user_dir: &Path) -> Controllers {
        let surface = Surface::register(&reg);
        let system = system_dir();
        let (mut mappings, mut broken) = crate::mapping::scan(&system, &system);
        let (user, bad) = crate::mapping::scan(user_dir, &system);
        broken.extend(bad);
        for m in user {
            let file = m.path.file_name().map(|f| f.to_owned());
            mappings.retain(|o| o.path.file_name().map(|f| f.to_owned()) != file);
            mappings.push(m);
        }
        mappings.sort_by_key(|m| m.name.to_lowercase());
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(BTreeMap::new()));
        let st = status.clone();
        let sf = surface.clone();
        let found = Arc::new(Mutex::new(None));
        let fd = found.clone();
        let hid_maps: Vec<Mapping> = mappings.iter().filter(|m| m.protocol == Protocol::Hid).cloned().collect();
        let waker: Waker = Arc::new(Mutex::new(None));
        let wk = waker.clone();
        let learned = Arc::new(Mutex::new(Vec::new()));
        let ln = learned.clone();
        std::thread::Builder::new()
            .name("controllers".into())
            .spawn(move || run(rx, reg, sf, st, fd, hid_maps, (wk, ln)))
            .expect("controller thread");
        Controllers { surface, mappings, broken, tx, status, found, learned, waker }
    }

    /// Controllers plugged in, as the controller thread last found them (every two seconds):
    /// every MIDI input port, and HID devices some mapping is for. Empty until the first look.
    ///
    /// The looking is done on the controller thread: on macOS hidapi runs the run loop while
    /// it enumerates, which must not happen on the UI thread inside a frame.
    pub fn devices(&mut self) -> Vec<Device> {
        self.found.lock().unwrap().clone().unwrap_or_default()
    }

    /// Whether the controller thread has looked for devices yet.
    pub fn scanned(&self) -> bool {
        self.found.lock().unwrap().is_some()
    }

    /// The mappings that can drive a device: HID mappings made for it, or every MIDI mapping.
    pub fn mappings_for(&self, dev: &Device) -> Vec<usize> {
        (0..self.mappings.len())
            .filter(|&i| match dev.kind {
                Kind::Midi => self.mappings[i].protocol == Protocol::Midi,
                Kind::Hid => hid_matches(&self.mappings[i], dev),
            })
            .collect()
    }

    /// The mapping that looks made for a device: the HID one that names it, or the MIDI one
    /// whose name shares the most words with the port's name.
    pub fn suggest(&self, dev: &Device) -> Option<usize> {
        match dev.kind {
            Kind::Hid => self.mappings_for(dev).into_iter().next(),
            Kind::Midi => {
                let port = words(&dev.name);
                if port.is_empty() {
                    return None;
                }
                let mut best: Option<(usize, f64)> = None;
                for i in self.mappings_for(dev) {
                    let m = &self.mappings[i];
                    let file = m.path.file_name().and_then(|f| f.to_str()).unwrap_or("");
                    let mut names = words(&m.name);
                    names.extend(words(file));
                    let hit = port.iter().filter(|w| names.contains(w)).count();
                    // Every word of the port name must be in the mapping's name ("DDJ-400" is
                    // in "Pioneer DDJ-400"); fewer extra words wins.
                    if hit < port.len() {
                        continue;
                    }
                    let extra = words(&m.name).iter().filter(|w| !port.contains(w)).count();
                    let score = hit as f64 - extra as f64 * 0.01;
                    if best.is_none_or(|(_, s)| score > s) {
                        best = Some((i, score));
                    }
                }
                best.map(|(i, _)| i)
            }
        }
    }

    /// Open a controller with a mapping, or with none: only the user's MIDI setting then.
    pub fn open(&self, dev: &Device, mapping: Option<usize>, settings: HashMap<String, SettingValue>, user: MidiSetting) {
        let m = mapping.and_then(|i| self.mappings.get(i)).cloned().unwrap_or_else(Mapping::blank);
        let _ = self.tx.send(Cmd::Open { device: dev.clone(), mapping: Box::new(m), settings, user });
    }

    /// Give an open controller the changed MIDI setting.
    pub fn set_user(&self, key: &str, user: MidiSetting) {
        let _ = self.tx.send(Cmd::User(key.to_string(), user));
    }

    /// Wait for a press or turn on controller `key`, or stop waiting. While it waits, what the
    /// controller sends does nothing else.
    pub fn learn(&self, what: Option<(String, learn::Kind, bool)>) {
        self.learned.lock().unwrap().clear();
        let _ = self.tx.send(Cmd::Learn(what));
    }

    /// The codes learned since the last call.
    pub fn take_learned(&self) -> Vec<u16> {
        std::mem::take(&mut *self.learned.lock().unwrap())
    }

    pub fn close(&self, key: &str) {
        let _ = self.tx.send(Cmd::Close(key.to_string()));
    }

    /// Whether a working controller's name has one of `names` in it.
    pub fn any_named(&self, names: &[&str]) -> bool {
        self.status.lock().unwrap().values().any(|s| s.error.is_none() && names.iter().any(|n| s.device.contains(n)))
    }

    /// Open controllers by device key.
    /// Whether some controller is open and working (no copy of the logs, for every frame).
    pub fn any_open(&self) -> bool {
        self.status.lock().unwrap().values().any(|s| s.error.is_none())
    }

    pub fn status(&self) -> BTreeMap<String, Status> {
        self.status.lock().unwrap().clone()
    }

    pub fn take_app_actions(&self) -> Vec<AppAction> {
        self.surface.take_app_actions()
    }

    /// Have `wake` called (on the controller thread) when a controller sends something or
    /// there are app actions to take, so the app can redraw only then.
    pub fn set_waker(&self, wake: impl Fn() + Send + 'static) {
        *self.waker.lock().unwrap() = Some(Box::new(wake));
    }
}

impl Drop for Controllers {
    fn drop(&mut self) {
        for k in self.status().keys() {
            self.close(k);
        }
        // Give the scripts' shutdown (LEDs off) a moment.
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn hid_matches(m: &Mapping, d: &Device) -> bool {
    d.kind == Kind::Hid
        && m.protocol == Protocol::Hid
        && m.products.iter().any(|p| {
            p.vendor_id == Some(d.vendor_id)
                && p.product_id == Some(d.product_id)
                && p.usage_page.is_none_or(|u| d.usage_page == 0 || u == d.usage_page)
                && p.usage.is_none_or(|u| d.usage == 0 || u == d.usage)
                && p.interface_number.is_none_or(|i| d.interface < 0 || i == d.interface)
        })
}

/// Lower-case words of a name, without the words every port name has.
fn words(s: &str) -> Vec<String> {
    let s = s.strip_suffix(".midi.xml").unwrap_or(s);
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| !matches!(w.as_str(), "midi" | "port" | "in" | "out" | "usb" | "controller" | "dj" | "1" | "0"))
        .collect()
}

enum Io {
    Midi {
        _input: Option<midir::MidiInputConnection<()>>,
        rx: Receiver<Vec<u8>>,
        output: Option<midir::MidiOutputConnection>,
    },
    Hid(Rc<hidapi::HidDevice>),
}

struct Live {
    session: Session,
    io: Io,
}

/// Every MIDI input port, and the HID devices one of `hid_maps` is for.
fn scan(hid: Option<&mut hidapi::HidApi>, hid_maps: &[Mapping]) -> Vec<Device> {
    let mut out = Vec::new();
    if let Ok(input) = midir::MidiInput::new(CLIENT) {
        for p in input.ports() {
            if let Ok(name) = input.port_name(&p) {
                out.push(Device {
                    kind: Kind::Midi,
                    key: name.clone(),
                    name,
                    vendor_id: 0,
                    product_id: 0,
                    usage_page: 0,
                    usage: 0,
                    interface: -1,
                    path: None,
                });
            }
        }
    }
    if let Some(api) = hid {
        let _ = api.refresh_devices();
        for d in api.device_list() {
            let dev = Device {
                kind: Kind::Hid,
                name: [d.manufacturer_string(), d.product_string()].into_iter().flatten().collect::<Vec<_>>().join(" "),
                key: format!("{:04x}:{:04x}:{}:{:04x}:{:04x}", d.vendor_id(), d.product_id(), d.interface_number(), d.usage_page(), d.usage()),
                vendor_id: d.vendor_id(),
                product_id: d.product_id(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                interface: d.interface_number(),
                path: Some(d.path().to_owned()),
            };
            if hid_maps.iter().any(|m| hid_matches(m, &dev)) && !out.iter().any(|o: &Device| o.key == dev.key) {
                out.push(dev);
            }
        }
    }
    out
}

fn run(
    rx: Receiver<Cmd>,
    reg: Arc<Registry>,
    surface: Arc<Surface>,
    status: Arc<Mutex<BTreeMap<String, Status>>>,
    found: Arc<Mutex<Option<Vec<Device>>>>,
    hid_maps: Vec<Mapping>,
    (waker, learned): (Waker, Arc<Mutex<Vec<u16>>>),
) {
    let mut learning: Option<(String, learn::Kind, bool)> = None;
    let mut live: BTreeMap<String, Live> = BTreeMap::new();
    let mut hid = hidapi::HidApi::new().ok();
    let mut last_scan: Option<Instant> = None;
    let mut woke: Option<Instant> = None;
    let mut unwoken = false;
    let mut follow_up = false;
    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            last_scan = Some(Instant::now());
            let devices = scan(hid.as_mut(), &hid_maps);
            *found.lock().unwrap() = Some(devices);
        }
        loop {
            match rx.try_recv() {
                Ok(Cmd::Open { device, mapping, settings, user }) => {
                    if let Some(mut l) = live.remove(&device.key) {
                        l.session.shutdown();
                        flush(&mut l, &status, &device.key);
                    }
                    let mut st = Status { device: device.name.clone(), mapping: mapping.name.clone(), ..Default::default() };
                    match open(&device, *mapping, &reg, &surface, settings, hid.as_ref()) {
                        Ok(mut l) => {
                            l.session.set_user(user);
                            st.scripts = l.session.scripts_running();
                            status.lock().unwrap().insert(device.key.clone(), st);
                            live.insert(device.key.clone(), l);
                        }
                        Err(e) => {
                            st.error = Some(e);
                            status.lock().unwrap().insert(device.key.clone(), st);
                        }
                    }
                }
                Ok(Cmd::User(key, user)) => {
                    if let Some(l) = live.get_mut(&key) {
                        l.session.set_user(user);
                    }
                }
                Ok(Cmd::Learn(what)) => learning = what,
                Ok(Cmd::Close(key)) => {
                    if let Some(mut l) = live.remove(&key) {
                        l.session.shutdown();
                        flush(&mut l, &status, &key);
                    }
                    status.lock().unwrap().remove(&key);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        let start = Instant::now();
        let mut gone = Vec::new();
        let mut heard = false;
        for (key, l) in live.iter_mut() {
            let mut n = 0u64;
            match &l.io {
                Io::Midi { rx, .. } => {
                    while let Ok(msg) = rx.try_recv() {
                        n += 1;
                        let Some((_, kind, mode)) = learning.as_ref().filter(|w| w.0 == *key) else {
                            l.session.receive(&msg);
                            continue;
                        };
                        if let Some(code) = learn::learned(*kind, &msg) {
                            learned.lock().unwrap().push(code);
                            if *mode {
                                l.session.echo(code);
                            }
                        }
                    }
                }
                Io::Hid(dev) => {
                    let mut buf = [0u8; 1024];
                    for _ in 0..64 {
                        match dev.read_timeout(&mut buf, 0) {
                            Ok(0) => break,
                            Ok(len) => {
                                l.session.receive_report(&buf[..len]);
                                n += 1;
                            }
                            Err(e) => {
                                gone.push((key.clone(), e.to_string()));
                                break;
                            }
                        }
                    }
                }
            }
            l.session.tick();
            heard |= n > 0;
            if n > 0 {
                if let Some(s) = status.lock().unwrap().get_mut(key) {
                    s.messages_in += n;
                }
            }
            flush(l, &status, key);
        }
        surface.process(&reg);
        unwoken |= heard || surface.has_app_actions();
        let since = woke.map(|t| t.elapsed());
        let due = (unwoken && since.is_none_or(|t| t >= WAKE_EVERY)) || (follow_up && since.is_some_and(|t| t >= WAKE_AFTER));
        if due {
            if let Some(wake) = waker.lock().unwrap().as_ref() {
                wake();
            }
            woke = Some(Instant::now());
            follow_up = unwoken;
            unwoken = false;
        }
        for (key, e) in gone {
            if let Some(mut l) = live.remove(&key) {
                l.session.shutdown();
            }
            if let Some(s) = status.lock().unwrap().get_mut(&key) {
                s.error = Some(format!("Disconnected: {e}"));
            }
        }
        let idle = if live.is_empty() { Duration::from_millis(50) } else { Duration::from_millis(1) };
        if let Some(rest) = idle.checked_sub(start.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

/// Send what the session produced and move its log to the status.
fn flush(l: &mut Live, status: &Arc<Mutex<BTreeMap<String, Status>>>, key: &str) {
    let sent = l.session.take_sent();
    let features = l.session.take_features();
    let mut out = 0u64;
    let mut errors = Vec::new();
    match &mut l.io {
        Io::Midi { output: Some(o), .. } => {
            for m in &sent {
                if o.send(m).is_ok() {
                    out += 1;
                }
            }
        }
        Io::Midi { output: None, .. } => {}
        Io::Hid(dev) => {
            for m in &sent {
                match dev.write(m) {
                    Ok(_) => out += 1,
                    Err(e) => errors.push(format!("HID write: {e}")),
                }
            }
            for m in &features {
                if let Err(e) = dev.send_feature_report(m) {
                    errors.push(format!("HID feature report: {e}"));
                }
            }
        }
    }
    let log = l.session.take_log();
    if out == 0 && log.is_empty() && errors.is_empty() {
        return;
    }
    let mut map = status.lock().unwrap();
    let Some(s) = map.get_mut(key) else { return };
    s.messages_out += out;
    for line in log.into_iter().chain(errors.into_iter().take(5).map(|text| LogLine { level: Level::Error, text })) {
        if s.log.len() >= LOG_LINES {
            s.log.pop_front();
        }
        s.log.push_back(line);
    }
}

fn open(
    dev: &Device,
    mapping: Mapping,
    reg: &Arc<Registry>,
    surface: &Arc<Surface>,
    settings: HashMap<String, SettingValue>,
    hid: Option<&hidapi::HidApi>,
) -> Result<Live, String> {
    match dev.kind {
        Kind::Midi => {
            let mut input = midir::MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
            input.ignore(midir::Ignore::None);
            let port = input
                .ports()
                .into_iter()
                .find(|p| input.port_name(p).ok().as_deref() == Some(dev.key.as_str()))
                .ok_or_else(|| format!("{} is not connected", dev.name))?;
            let (tx, rx) = mpsc::channel();
            let conn = input
                .connect(&port, CLIENT, move |_, msg, _| {
                    let _ = tx.send(msg.to_vec());
                }, ())
                .map_err(|e| e.to_string())?;
            let output = midir::MidiOutput::new(CLIENT).ok().and_then(|out| {
                let ports = out.ports();
                let p = ports.iter().find(|p| out.port_name(p).ok().as_deref() == Some(dev.key.as_str())).cloned()?;
                out.connect(&p, CLIENT).ok()
            });
            let session = Session::new(mapping, reg.clone(), Some(surface.clone()), settings, &dev.name, None);
            Ok(Live { session, io: Io::Midi { _input: Some(conn), rx, output } })
        }
        Kind::Hid => {
            let api = hid.ok_or("HID is not available")?;
            let path = dev.path.as_ref().ok_or("no HID path")?;
            let d = Rc::new(api.open_path(path).map_err(|e| e.to_string())?);
            let _ = d.set_blocking_mode(false);
            let rd = d.clone();
            let reader: Reader = Box::new(move |feature, id| {
                let mut buf = vec![0u8; 1024];
                buf[0] = id;
                let n = if feature { rd.get_feature_report(&mut buf) } else { rd.get_input_report(&mut buf) };
                match n {
                    // Mixxx hands scripts the report without its ID.
                    Ok(n) if n > 0 => buf[1..n].to_vec(),
                    _ => Vec::new(),
                }
            });
            let session = Session::new(mapping, reg.clone(), Some(surface.clone()), settings, &dev.name, Some(reader));
            Ok(Live { session, io: Io::Hid(d) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_names_find_their_mapping() {
        let (engine, _core) = rekordcraft_engine::Engine::offline();
        let dir = std::env::temp_dir().join("rekordcraft-no-user-mappings");
        let c = Controllers::start(engine.controls.clone(), &dir);
        let midi = |name: &str| Device {
            kind: Kind::Midi,
            name: name.into(),
            key: name.into(),
            vendor_id: 0,
            product_id: 0,
            usage_page: 0,
            usage: 0,
            interface: -1,
            path: None,
        };
        for (port, want) in [
            ("DDJ-400", "Pioneer DDJ-400"),
            ("DDJ-FLX4", "Pioneer DDJ-FLX4"),
            ("PIONEER DDJ-RB", "Pioneer DDJ-RB"),
            ("DDJ-SB2", "Pioneer DDJ-SB2"),
            ("Mixtrack Platinum FX", "Numark Mixtrack Platinum FX"),
            ("DJControl Inpulse 500", "Hercules DJControl Inpulse 500"),
            ("DENON DJ MC7000", "Denon MC7000"),
        ] {
            let got = c.suggest(&midi(port)).map(|i| c.mappings[i].name.clone());
            assert_eq!(got.as_deref(), Some(want), "{port}");
        }
        assert_eq!(c.suggest(&midi("IAC Driver Bus 1")), None);
    }
}
