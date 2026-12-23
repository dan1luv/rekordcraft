//! Getting Stemd for STEMS, as rekordbox gets its STEMS Engine: switching the function on
//! without it asks to download it; No switches the function off again.
//!
//! One known Stemd release is downloaded from its GitHub page, checked against the checksum
//! below and unpacked into rekordcraft's own data folder; nothing is installed in the system.
//! Its first start then downloads the separation model.

use super::{ensure, find, lock, status, Config, Status, HOME_PAGE};
use crate::update::{command, download, run, sha256_file};
use crate::StemsSettings;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// A download: its address, size and SHA-256.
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

/// What Stemd downloads for a model at its first start, in bytes.
fn model_size(config: &Config) -> u64 {
    if config.quality { 251_000_000 } else { 168_000_000 }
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
    Ask,
    /// What is being done, and how much of all bytes is there.
    Working(&'static str, u64),
    Failed(String),
    Done,
}

/// The question, the download and its window.
pub struct Setup {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    /// The program setting last looked at while STEMS was on; `None` while it is off.
    seen: Option<Option<PathBuf>>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { state: Arc::new(Mutex::new(State::Hidden)), cancel: Default::default(), seen: None }
    }
}

impl Setup {
    /// Look for Stemd when STEMS is switched on (or another program is chosen); without one,
    /// ask. `there`: whether it is found.
    fn look(&mut self, s: &StemsSettings, there: impl Fn() -> bool) {
        if !s.enabled {
            self.seen = None;
            return;
        }
        if self.seen.as_ref() != Some(&s.program) {
            self.seen = Some(s.program.clone());
            if !there() {
                *lock(&self.state) = State::Ask;
            }
        }
    }

    /// The window, while there is something to ask or show. `true` once Stemd is ready.
    pub fn show(&mut self, ctx: &egui::Context, s: &mut StemsSettings) -> bool {
        let config = s.config();
        self.look(s, || find(&config).is_some() || super::health(super::USER_PORT).is_some());
        let state = lock(&self.state).clone();
        let total = PACKAGE.map_or(0, |p| p.size) + model_size(&config);
        let (mut yes, mut no) = (false, false);
        let mut open = true;
        match &state {
            State::Hidden => return false,
            State::Done => {
                *lock(&self.state) = State::Hidden;
                return true;
            }
            _ => {}
        }
        egui::Window::new("STEMS Engine").open(&mut open).collapsible(false).resizable(false).default_width(420.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let small = |ui: &mut egui::Ui, t: &str| ui.label(egui::RichText::new(t).small());
            match &state {
                State::Ask if PACKAGE.is_none() => {
                    ui.label("There is no STEMS Engine for this computer.");
                    ui.add_space(4.0);
                    small(ui, "rekordcraft separates tracks with Stemd, which needs a Mac with Apple silicon, or Windows.");
                    ui.add_space(8.0);
                    no = ui.button("Close").clicked();
                }
                State::Ask => {
                    ui.label(format!("No data for STEMS Engine.\nDo you want to download it?   (File size: {} MB)", total / 1_000_000));
                    ui.add_space(4.0);
                    small(ui, "The engine is Stemd, a separate free program. It downloads its separation model itself; the model's authors allow research (speed) or non-commercial use (sound quality) only.");
                    if ui.link(egui::RichText::new(HOME_PAGE).small()).clicked() {
                        crate::platform::open(HOME_PAGE);
                    }
                    ui.add_space(4.0);
                    small(ui, "*Selecting [No] changes the STEMS function to disabled.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        yes = ui.button("Yes").clicked();
                        no = ui.button("No").clicked();
                    });
                }
                State::Working(what, got) => {
                    ui.label(*what);
                    let got = (*got).min(total);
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
            if find(&config).is_none() {
                s.program = None;
                self.seen = Some(None);
            }
            self.start(s.config(), ctx.clone());
        } else if no || !open {
            self.cancel.store(true, Relaxed);
            *lock(&self.state) = State::Hidden;
            s.enabled = false;
            self.seen = None;
        }
        false
    }

    fn start(&mut self, config: Config, ctx: egui::Context) {
        // Each attempt has its own state, so a cancelled one can say nothing any more.
        self.state = Arc::new(Mutex::new(State::Working("Downloading STEMS Engine", 0)));
        self.cancel = Arc::new(AtomicBool::new(false));
        let (state, cancel) = (self.state.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let say = |what: &'static str, got: u64| {
                *lock(&state) = State::Working(what, got);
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
    const MODEL: &str = "Downloading STEMS Engine";
    say(MODEL, before);
    let ready = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Its messages give the model's per cent.
        scope.spawn(|| {
            while !ready.load(Relaxed) {
                if let Status::Downloading(p) = status() {
                    say(MODEL, before + model_size(config) * u64::from(p) / 100);
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        let r = attempts(4, wanted, || ensure(config, wanted));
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
            say("Downloading STEMS Engine", got.min(p.size));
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
    fn switching_stems_on_without_stemd_asks_once() {
        let mut s = StemsSettings::default();
        let mut setup = Setup::default();
        let is = |x: &Setup, want: State| assert_eq!(*lock(&x.state), want);
        setup.look(&s, || false);
        is(&setup, State::Hidden);
        s.enabled = true;
        setup.look(&s, || true);
        is(&setup, State::Hidden);
        // Another program that is not there; answered, it is not asked again.
        s.program = Some("/nowhere".into());
        setup.look(&s, || false);
        is(&setup, State::Ask);
        *lock(&setup.state) = State::Hidden;
        setup.look(&s, || false);
        is(&setup, State::Hidden);
        // Off and on again asks again.
        s.enabled = false;
        setup.look(&s, || false);
        s.enabled = true;
        setup.look(&s, || false);
        is(&setup, State::Ask);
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
        let last = Mutex::new(("", 0));
        get(&config, &folder(), &|w, n| *lock(&last) = (w, n), &|| true).unwrap();
        println!("{:?} {:?} {:?}", lock(&last), find(&config), status());
        assert_eq!(find(&config), Some(own_program()));
        super::super::shutdown();
    }
}
