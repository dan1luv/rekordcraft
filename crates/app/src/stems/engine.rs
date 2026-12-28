//! Getting Stemd for STEMS, as rekordbox gets its STEMS Engine: switching the function on
//! without it asks to download it; No switches the function off again. Choosing a model Stemd does
//! not have yet asks too, and No goes back to the one before.
//!
//! One known Stemd release is downloaded from its GitHub page, checked against the checksum
//! below and unpacked into rekordcraft's own data folder; nothing is installed in the system.
//! Its first start then downloads the separation model.

use super::{ensure, find, lock, status, Config, Model, Status, HOME_PAGE};
use crate::update::{command, download, run, sha256_file};
use crate::StemsSettings;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

const DOWNLOADING: &str = "Downloading STEMS Engine";

/// A download: its address, size and SHA-256.
#[derive(Clone, Copy)]
struct Package {
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

/// The Stemd release rekordcraft was tested with, for this system. There is none for Intel Macs.
const PACKAGE: Option<Package> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some(Package {
        url: "https://github.com/NTSR-Division/stemd/releases/download/v0.3.0/stemd-0.3.0-macos-arm64.dmg",
        size: 53_509_602,
        sha256: "990f37b6be342e5efcd4922a05aba50e26459bb5e1c9ca90d34a946744763e9e",
    })
} else if cfg!(all(windows, target_arch = "x86_64")) {
    Some(Package {
        url: "https://github.com/NTSR-Division/stemd/releases/download/v0.3.0/stemd-0.3.0-windows-x64.zip",
        size: 142_323_855,
        sha256: "45edd6a0480dc4c9b845592a0063dadbba4655b49a22412e4eb9fae0d12cf6f5",
    })
} else {
    None
};

/// What has to be downloaded.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Missing {
    program: bool,
    model: Option<Model>,
}

impl Missing {
    fn of(config: &Config) -> Missing {
        // An open Stemd is used as it is.
        if super::health(super::USER_PORT, super::LOADING).is_some() {
            return Missing::default();
        }
        Missing { program: find(config).is_none(), model: (!config.model.there()).then_some(config.model) }
    }

    fn any(self) -> bool {
        self != Missing::default()
    }

    fn bytes(self) -> u64 {
        PACKAGE.filter(|_| self.program).map_or(0, |p| p.size) + self.model.map_or(0, Model::size)
    }
}

/// Where rekordcraft keeps the Stemd it downloaded.
fn folder() -> PathBuf {
    rekordcraft_core::library::Library::default_root().join("stemd")
}

/// The program in [`folder`].
pub(super) fn own_program() -> PathBuf {
    folder().join(if cfg!(windows) { "stemd-server.exe" } else { "Stemd.app/Contents/MacOS/stemd" })
}

#[derive(Clone, PartialEq, Debug)]
enum State {
    Hidden,
    Ask(Missing),
    /// What is being done, how many bytes are there, and of how many.
    Working(&'static str, u64, u64),
    Failed(String),
    Done,
}

/// The question, the download and its window.
pub struct Setup {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    /// What was last looked for while STEMS was on; `None` while it is off.
    seen: Option<Config>,
    /// The last model that was there, to go back to.
    before: Option<Model>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { state: Arc::new(Mutex::new(State::Hidden)), cancel: Default::default(), seen: None, before: None }
    }
}

impl Setup {
    /// Whether the decks may use Stemd: nothing is downloaded before the user agreed.
    pub fn ready(&self, s: &StemsSettings) -> bool {
        s.enabled && self.there(s)
    }

    /// Whether Stemd may be used, by the decks or for the vocal analysis.
    pub fn there(&self, s: &StemsSettings) -> bool {
        s.needed() && self.seen.as_ref() == Some(&s.config()) && *lock(&self.state) == State::Hidden
    }

    /// Look for Stemd and the model when STEMS is switched on or one of them is changed, and
    /// ask when something is missing.
    fn look(&mut self, s: &StemsSettings, missing: impl Fn(&Config) -> Missing) {
        if !s.needed() {
            (self.seen, self.before) = (None, None);
            return;
        }
        let config = s.config();
        if self.seen.as_ref() == Some(&config) {
            return;
        }
        let m = missing(&config);
        self.seen = Some(config);
        // A download for the settings before is of no use now.
        self.cancel.store(true, Relaxed);
        self.state = Arc::new(Mutex::new(if m.any() { State::Ask(m) } else { State::Hidden }));
        if !m.any() {
            self.before = Some(s.model);
        }
    }

    /// No: back to the model before, or STEMS off.
    fn refuse(&mut self, s: &mut StemsSettings) {
        self.cancel.store(true, Relaxed);
        self.state = Arc::new(Mutex::new(State::Hidden));
        self.seen = None;
        match self.before {
            Some(m) if m != s.model => s.model = m,
            _ => (s.enabled, s.vocal) = (false, false),
        }
    }

    /// The window, while there is something to ask or show.
    pub fn show(&mut self, ctx: &egui::Context, s: &mut StemsSettings) {
        self.look(s, Missing::of);
        let state = lock(&self.state).clone();
        let (mut yes, mut no) = (false, false);
        let mut open = true;
        match &state {
            State::Hidden => return,
            State::Done => {
                *lock(&self.state) = State::Hidden;
                self.before = Some(s.model);
                return;
            }
            _ => {}
        }
        egui::Window::new("STEMS Engine").open(&mut open).collapsible(false).resizable(false).default_width(420.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let small = |ui: &mut egui::Ui, t: &str| ui.label(egui::RichText::new(t).small());
            match &state {
                State::Ask(m) if m.program && PACKAGE.is_none() => {
                    ui.label("There is no STEMS Engine for this computer.");
                    ui.add_space(4.0);
                    small(ui, "rekordcraft separates tracks with Stemd, which needs a Mac with Apple silicon, or Windows.");
                    ui.add_space(8.0);
                    no = ui.button("Close").clicked();
                }
                State::Ask(m) => {
                    let what = if m.program { "No data for STEMS Engine." } else { "The STEMS Engine does not have this model yet." };
                    ui.label(format!("{what}\nDo you want to download it?   (File size: {} MB)", m.bytes() / 1_000_000));
                    ui.add_space(4.0);
                    if m.program {
                        small(ui, "The engine is Stemd, a separate free program:");
                        if ui.link(egui::RichText::new(HOME_PAGE).small()).clicked() {
                            crate::platform::open(HOME_PAGE);
                        }
                    }
                    let back = self.before.filter(|b| *b != s.model);
                    if back.is_none() {
                        // The first time: which model. Another choice is looked for anew.
                        small(ui, "Its model (this can be changed later in Preferences > Extensions > STEMS):");
                        for x in Model::ALL {
                            ui.radio_value(&mut s.model, x, format!("{x:?}, {} MB", x.size() / 1_000_000));
                        }
                    }
                    small(ui, &format!("{} The model is {}.", s.model.about(), s.model.licence()));
                    ui.add_space(4.0);
                    small(ui, &back.map_or("*Selecting [No] changes the STEMS function and the Vocal analysis to disabled.".into(), |b| format!("*Selecting [No] keeps the {b:?} model.")));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        yes = ui.button("Yes").clicked();
                        no = ui.button("No").clicked();
                    });
                }
                State::Working(what, got, total) => {
                    ui.label(*what);
                    let (got, total) = ((*got).min(*total), (*total).max(1));
                    ui.add(egui::ProgressBar::new(got as f32 / total as f32).text(format!("{} / {} MB", got / 1_000_000, total / 1_000_000)));
                    ui.add_space(8.0);
                    no = ui.button("Cancel").clicked();
                }
                State::Failed(e) => {
                    ui.label("Failed to download the STEMS Engine.\nRetry now?");
                    small(ui, e);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        yes = ui.button("Yes").clicked();
                        no = ui.button("No").clicked();
                    });
                }
                State::Hidden | State::Done => {}
            }
        });
        if yes {
            // The downloaded one is used, not a program chosen by hand that is not there.
            if find(&s.config()).is_none() {
                s.program = None;
            }
            self.seen = Some(s.config());
            self.start(s.config(), ctx.clone());
        } else if no || !open {
            self.refuse(s);
        }
    }

    fn start(&mut self, config: Config, ctx: egui::Context) {
        // Each attempt has its own state, so a cancelled one can say nothing any more.
        self.state = Arc::new(Mutex::new(State::Working(DOWNLOADING, 0, 0)));
        self.cancel = Arc::new(AtomicBool::new(false));
        let (state, cancel) = (self.state.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let total = Missing::of(&config).bytes();
            let say = |what: &'static str, got: u64| {
                *lock(&state) = State::Working(what, got, total);
                ctx.request_repaint();
            };
            let done = get(&config, &folder(), &say, &|| !cancel.load(Relaxed));
            *lock(&state) = match done {
                Ok(()) => State::Done,
                Err(e) => State::Failed(e),
            };
            ctx.request_repaint();
        });
    }
}

/// Try up to `n` times while it is wanted: Stemd stops when the connection breaks during its
/// download, and starts the model over.
fn attempts<T>(n: usize, wanted: &dyn Fn() -> bool, f: impl Fn() -> Result<T, String>) -> Result<T, String> {
    let mut r = f();
    for _ in 1..n {
        if r.is_ok() || !wanted() {
            break;
        }
        r = f();
    }
    r
}

/// Download Stemd into `folder` if there is none, and have it download its model.
fn get(config: &Config, folder: &Path, say: &(dyn Fn(&'static str, u64) + Sync), wanted: &(dyn Fn() -> bool + Sync)) -> Result<(), String> {
    let mut before = 0;
    if find(config).is_none() {
        let p = PACKAGE.ok_or("There is no Stemd for this computer")?;
        install(&p, folder, say, wanted)?;
        before = p.size;
    }
    say(DOWNLOADING, before);
    let ready = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Its messages give the model's per cent.
        scope.spawn(|| {
            while !ready.load(Relaxed) {
                if let Status::Downloading(p) = status() {
                    say(DOWNLOADING, before + config.model.size() * u64::from(p) / 100);
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        let r = attempts(4, wanted, || ensure(config, true, wanted));
        ready.store(true, Relaxed);
        r.map(|_| ())
    })
}

fn install(p: &Package, folder: &Path, say: &(dyn Fn(&'static str, u64) + Sync), wanted: &(dyn Fn() -> bool + Sync)) -> Result<(), String> {
    // Unpacked beside its place, so that only a whole one ever stands there.
    let staging = folder.with_file_name(format!(".stemd-{}", std::process::id()));
    // Left behind when rekordcraft was killed during an earlier download.
    let left = folder.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    for e in left.filter(|e| e.file_name().to_string_lossy().starts_with(".stemd-")) {
        let _ = std::fs::remove_dir_all(e.path());
    }
    std::fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let done = (|| {
        let file = staging.join("download");
        download(p.url, &file, |got| {
            say(DOWNLOADING, got.min(p.size));
            wanted()
        })?;
        if sha256_file(&file).map_err(|e| e.to_string())? != p.sha256 {
            return Err("The download does not match its checksum".into());
        }
        say("Preparing STEMS Engine", p.size);
        let new = unpack(&file, &staging)?;
        if !wanted() {
            return Err("Cancelled".into());
        }
        let _ = std::fs::remove_dir_all(folder);
        std::fs::rename(&new, folder).map_err(|e| format!("{}: {e}", folder.display()))
    })();
    let _ = std::fs::remove_dir_all(&staging);
    done
}

/// Unpack the download; the folder that is to become [`folder`].
#[cfg(target_os = "macos")]
fn unpack(file: &Path, staging: &Path) -> Result<PathBuf, String> {
    let (mount, new) = (staging.join("image"), staging.join("new"));
    std::fs::create_dir_all(&mount).map_err(|e| e.to_string())?;
    let mut c = command("hdiutil");
    c.args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(file);
    run(c, "Open the download")?;
    let app = new.join("Stemd.app");
    let mut c = command("ditto");
    c.arg(mount.join("Stemd.app")).arg(&app);
    let copied = run(c, "Copy Stemd");
    let mut c = command("hdiutil");
    c.args(["detach", "-force"]).arg(&mount);
    let closed = run(c, "Close the download");
    copied.and(closed)?;
    let mut c = command("codesign");
    c.args(["--verify", "--deep", "--strict"]).arg(&app);
    run(c, "Check Stemd's signature")?;
    Ok(new)
}

#[cfg(not(target_os = "macos"))]
fn unpack(file: &Path, staging: &Path) -> Result<PathBuf, String> {
    let out = staging.join("out");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // tar.exe (bsdtar) has come with Windows 10 since 1803 and reads zip files.
    let mut c = command("tar");
    c.arg("-xf").arg(file).arg("-C").arg(&out);
    run(c, "Unpack")?;
    // The zip holds one folder.
    let folders = std::fs::read_dir(&out).map_err(|e| e.to_string())?.flatten().map(|e| e.path());
    folders.chain([out.clone()]).find(|d| d.join("stemd-server.exe").is_file()).ok_or_else(|| "The download holds no stemd-server.exe".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_program_or_model_is_asked_for_before_the_decks_use_it() {
        let mut s = StemsSettings::default();
        let mut setup = Setup::default();
        let asks = |x: &Setup| matches!(*lock(&x.state), State::Ask(_));
        let none = |c: &Config| Missing { program: true, model: Some(c.model) };
        // Fast is there, no other model.
        let fast = |c: &Config| Missing { program: false, model: Some(c.model).filter(|m| *m != Model::Fast) };
        setup.look(&s, none);
        assert!(!asks(&setup) && !setup.ready(&s), "off");
        s.enabled = true;
        assert!(!setup.ready(&s), "not looked for yet");
        setup.look(&s, none);
        assert!(asks(&setup) && !setup.ready(&s));
        // No: off again, and asked the next time.
        setup.refuse(&mut s);
        assert!(!s.enabled && !asks(&setup));
        setup.look(&s, none);
        s.enabled = true;
        setup.look(&s, none);
        assert!(asks(&setup));
        setup.refuse(&mut s);
        setup.look(&s, none);

        s.enabled = true;
        setup.look(&s, fast);
        assert!(setup.ready(&s));
        s.model = Model::Balanced;
        assert!(!setup.ready(&s), "not before it was looked for");
        setup.look(&s, fast);
        assert_eq!(*lock(&setup.state), State::Ask(Missing { program: false, model: Some(Model::Balanced) }));
        // No: the model before, STEMS stays on.
        setup.refuse(&mut s);
        setup.look(&s, fast);
        assert!(s.enabled && s.model == Model::Fast && setup.ready(&s));

        // The vocal analysis needs it too, without STEMS on the decks.
        s.enabled = false;
        setup.look(&s, none);
        s.vocal = true;
        setup.look(&s, none);
        assert!(asks(&setup) && !setup.there(&s));
        setup.refuse(&mut s);
        assert!(!s.vocal);
        setup.look(&s, none);
        s.vocal = true;
        setup.look(&s, fast);
        assert!(setup.there(&s) && !setup.ready(&s));
    }

    #[test]
    fn the_size_counts_what_is_missing() {
        let model = Some(Model::Quality);
        assert_eq!(Missing { program: false, model }.bytes(), 250_585_752);
        assert_eq!(Missing { program: true, model }.bytes(), 250_585_752 + PACKAGE.map_or(0, |p| p.size));
        assert!(!Missing::default().any());
    }

    #[test]
    fn a_failed_download_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("stemd");
        let p = Package { url: "http://127.0.0.1:9/none", size: 1, sha256: "" };
        std::fs::create_dir_all(dir.path().join(".stemd-1/out")).unwrap();
        assert!(install(&p, &folder, &|_, _| (), &|| true).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_broken_connection_is_tried_again() {
        let left = std::cell::Cell::new(3);
        let f = || {
            left.set(left.get() - 1);
            if left.get() == 0 { Ok(()) } else { Err("broken".to_string()) }
        };
        assert_eq!(attempts(4, &|| true, f), Ok(()));
        left.set(9);
        assert!(attempts(4, &|| true, f).is_err());
        assert_eq!(left.get(), 5);
        left.set(9);
        assert!(attempts(4, &|| false, f).is_err());
        assert_eq!(left.get(), 8, "not again once cancelled");
    }

    /// The real download, about 220 MB, into this HOME's data folder.
    #[test]
    #[ignore = "downloads Stemd"]
    fn live_install() {
        let config = Config::default();
        assert!(super::super::find(&config).is_none(), "run with an empty HOME");
        let steps = Mutex::new(Vec::new());
        get(&config, &folder(), &|_, n| lock(&steps).push(n / 1_000_000), &|| true).unwrap();
        lock(&steps).dedup();
        println!("{:?} {:?} {:?}", lock(&steps), find(&config), status());
        assert_eq!(find(&config), Some(own_program()));
        super::super::shutdown();
    }
}
