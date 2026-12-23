//! Updates from the project's GitHub Releases, pre-releases included.
//!
//! The newest release above this version is found through GitHub's API. Its download for this
//! system (the macOS zip with `rekordcraft.app`, or the Windows zip with `rekordcraft.exe`) is
//! fetched with the system's `curl`, checked against the release's `SHA256SUMS`, unpacked next
//! to the installed app and swapped in for it; a restart then opens the new version.
//! Nothing is replaced unless the download matches its checksum and unpacks into the
//! expected app.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use eframe::egui;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const REPO: &str = "dan1luv/rekordcraft";
/// Where people can download a release by hand.
pub const RELEASES_PAGE: &str = "https://github.com/dan1luv/rekordcraft/releases";

/// This build's version, or for testing the one `REKORDCRAFT_UPDATE_TEST_VERSION` names (an
/// older version makes the newest release look like an update).
fn current_version() -> String {
    std::env::var("REKORDCRAFT_UPDATE_TEST_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string())
}

// ---------------------------------------------------------------------------------------------
// Releases
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    html_url: String,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

/// A release newer than this build, with its download for this system.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    pub title: String,
    pub notes: String,
    pub prerelease: bool,
    pub page: String,
    /// The zip for this system: name, address, size in bytes.
    download: Option<(String, String, u64)>,
    sums_url: Option<String>,
}

/// `v1.2.3` or `1.2.3` (anything after a `-` or `+` ignored) as numbers.
fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let v = (parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?);
    parts.next().is_none().then_some(v)
}

/// The name of this system's download for `version`, as scripts/release-*.sh name them.
fn asset_name(version: &str) -> Option<String> {
    if cfg!(target_os = "macos") {
        Some(format!("rekordcraft-{version}-macos.zip"))
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some(format!("rekordcraft-{version}-windows-x64.zip"))
    } else {
        None
    }
}

/// The newest published release above `current` in GitHub's release list (JSON), if any.
fn newest_release(json: &str, current: &str) -> Result<Option<Release>, String> {
    let list: Vec<ApiRelease> = serde_json::from_str(json).map_err(|e| format!("GitHub's answer could not be read: {e}"))?;
    let Some(cur) = parse_version(current) else { return Err(format!("This version ({current}) cannot be compared")) };
    let best = list
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| Some((parse_version(&r.tag_name)?, r)))
        .filter(|(v, _)| *v > cur)
        .max_by_key(|(v, _)| *v);
    Ok(best.map(|((a, b, c), r)| {
        let version = format!("{a}.{b}.{c}");
        let download = asset_name(&version).and_then(|n| r.assets.iter().find(|x| x.name == n)).map(|x| (x.name.clone(), x.browser_download_url.clone(), x.size));
        let sums_url = r.assets.iter().find(|x| x.name == "SHA256SUMS").map(|x| x.browser_download_url.clone());
        Release {
            title: r.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("rekordcraft {version}")),
            notes: plain_notes(r.body.as_deref().unwrap_or_default()),
            prerelease: r.prerelease,
            page: r.html_url.clone(),
            version,
            download,
            sums_url,
        }
    }))
}

/// Release notes as plain text: GitHub's Markdown without heading marks, bold and code ticks.
fn plain_notes(md: &str) -> String {
    md.replace("\r\n", "\n")
        .lines()
        .map(|l| l.trim_start_matches('#').trim_start().replace("**", "").replace('`', ""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The SHA-256 (lower-case hex) `SHA256SUMS` lists for `file`.
fn listed_sum(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let hash = it.next()?;
        let name = it.next()?.trim_start_matches('*');
        (name == file && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    })
}

pub(crate) fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------------------------------------
// Downloads and processes
// ---------------------------------------------------------------------------------------------

pub(crate) fn command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashing up behind the app.
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Run a command; its error output becomes the error.
pub(crate) fn run(mut c: Command, what: &str) -> Result<Vec<u8>, String> {
    let out = c.output().map_err(|e| format!("{what}: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { format!("{what} failed ({})", out.status) } else { format!("{what}: {err}") })
    }
}

/// `curl` with HTTPS only, following GitHub's redirects to its file hosts.
fn curl() -> Command {
    let mut c = command("curl");
    c.args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--proto-redir", "=https"]);
    c.args(["--user-agent", concat!("rekordcraft/", env!("CARGO_PKG_VERSION"))]);
    c
}

/// Download `url` into `to`. `progress` gets the bytes so far and says whether to go on.
pub(crate) fn download(url: &str, to: &Path, progress: impl Fn(u64) -> bool) -> Result<(), String> {
    let mut c = curl();
    c.args(["--connect-timeout", "30", "--output"]).arg(to).arg(url);
    let mut child = c.spawn().map_err(|e| format!("Download: {e}"))?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() { Ok(()) } else { Err(format!("The download failed ({status}).")) };
        }
        if !progress(std::fs::metadata(to).map(|m| m.len()).unwrap_or(0)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The download was stopped.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

fn fetch_text(url: &str) -> Result<String, String> {
    let mut c = curl();
    c.args(["--max-time", "30", "--header", "Accept: application/vnd.github+json", url]);
    let out = run(c, "Download")?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn check() -> Result<Option<Release>, String> {
    let json = fetch_text(&format!("https://api.github.com/repos/{REPO}/releases?per_page=30"))?;
    newest_release(&json, &current_version())
}

// ---------------------------------------------------------------------------------------------
// Installing
// ---------------------------------------------------------------------------------------------

/// The installed app this process runs from: `rekordcraft.app` on macOS, the `.exe` on
/// Windows. `None` when run from a build folder, which updates must not touch.
fn installed_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    if exe.components().any(|c| c.as_os_str() == "target") {
        return None;
    }
    if cfg!(target_os = "macos") {
        // …/rekordcraft.app/Contents/MacOS/rekordcraft
        let app = exe.parent()?.parent()?.parent()?.to_path_buf();
        (app.extension()? == "app").then_some(app)
    } else {
        Some(exe)
    }
}

/// A folder beside the installed app for unpacking (same volume, so the swap is a rename).
fn staging_dir(app: &Path) -> PathBuf {
    app.with_file_name(format!(".rekordcraft-update-{}", std::process::id()))
}

/// What a finished install leaves for the restart: the app to open and the folder to delete
/// once this process has quit.
#[derive(Debug, Clone)]
pub struct Installed {
    app: PathBuf,
    staging: PathBuf,
}

/// Download, verify, unpack and swap in `r`. `progress` gets the bytes downloaded so far.
fn install(r: &Release, progress: impl Fn(u64)) -> Result<Installed, String> {
    let app = installed_app().ok_or("This copy runs from a build folder, not an installed app; download the update by hand.")?;
    let (name, url, size) = r.download.clone().ok_or("This release has no download for this system.")?;
    let sums_url = r.sums_url.clone().ok_or("This release has no SHA256SUMS to check the download against.")?;
    let expected = listed_sum(&fetch_text(&sums_url)?, &name).ok_or_else(|| format!("SHA256SUMS does not list {name}."))?;

    let staging = staging_dir(&app);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("No permission to update the app in {}: {e}", app.parent().unwrap_or(&app).display()))?;
    let result = (|| {
        let zip = staging.join(&name);
        download(&url, &zip, |got| {
            progress(got.min(size));
            true
        })?;
        progress(size);
        let got = sha256_file(&zip).map_err(|e| e.to_string())?;
        if got != expected {
            return Err(format!("The download does not match its checksum (expected {expected}, got {got}); nothing was changed."));
        }
        unpack_and_swap(&app, &staging, &zip, &r.version)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

#[cfg(target_os = "macos")]
fn unpack_and_swap(app: &Path, staging: &Path, zip: &Path, version: &str) -> Result<Installed, String> {
    let out = staging.join("new");
    let mut c = command("ditto");
    c.args(["-x", "-k"]).arg(zip).arg(&out);
    run(c, "Unpack")?;
    let new_app = out.join("rekordcraft.app");
    let mut c = command("/usr/libexec/PlistBuddy");
    c.args(["-c", "Print CFBundleShortVersionString"]).arg(new_app.join("Contents/Info.plist"));
    let got = String::from_utf8_lossy(&run(c, "Read the new app's version")?).trim().to_string();
    if got != version {
        return Err(format!("The download holds version {got}, not {version}; nothing was changed."));
    }
    let mut c = command("codesign");
    c.args(["--verify", "--deep"]).arg(&new_app);
    run(c, "Check the new app's signature")?;
    // The old app moves aside (this process keeps running from it) and the new one takes its
    // place; if that fails, the old one goes back.
    let old = staging.join("old.app");
    std::fs::rename(app, &old).map_err(|e| format!("No permission to replace {}: {e}", app.display()))?;
    if let Err(e) = std::fs::rename(&new_app, app) {
        let _ = std::fs::rename(&old, app);
        return Err(format!("Could not put the new app in place: {e}"));
    }
    let _ = command("xattr").args(["-dr", "com.apple.quarantine"]).arg(app).status();
    Ok(Installed { app: app.to_path_buf(), staging: staging.to_path_buf() })
}

#[cfg(windows)]
fn unpack_and_swap(app: &Path, staging: &Path, zip: &Path, version: &str) -> Result<Installed, String> {
    let out = staging.join("new");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // tar.exe (bsdtar) has come with Windows 10 since 1803 and reads zip files.
    let mut c = command("tar");
    c.arg("-xf").arg(zip).arg("-C").arg(&out);
    run(c, "Unpack")?;
    let new_exe = out.join(format!("rekordcraft-{version}-windows-x64")).join("rekordcraft.exe");
    if !new_exe.is_file() {
        return Err("The download holds no rekordcraft.exe; nothing was changed.".into());
    }
    // A running .exe can be renamed but not overwritten: the old one moves aside and is
    // deleted at the next start.
    let old = old_exe(app);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(app, &old).map_err(|e| format!("No permission to replace {}: {e}", app.display()))?;
    if let Err(e) = std::fs::rename(&new_exe, app) {
        let _ = std::fs::rename(&old, app);
        return Err(format!("Could not put the new program in place: {e}"));
    }
    Ok(Installed { app: app.to_path_buf(), staging: staging.to_path_buf() })
}

#[cfg(not(any(target_os = "macos", windows)))]
fn unpack_and_swap(_: &Path, _: &Path, _: &Path, _: &str) -> Result<Installed, String> {
    Err("Updates are not supported on this system.".into())
}

#[cfg(windows)]
fn old_exe(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

/// Start the new version once this process has quit, and clean up after the install.
fn relaunch(i: &Installed) -> Result<(), String> {
    let pid = std::process::id();
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; rm -rf \"$1\"; open \"$2\""
        );
        command("sh").arg("-c").arg(script).arg("sh").arg(&i.staging).arg(&i.app).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        let q = |p: &Path| p.display().to_string().replace('\'', "''");
        let script = format!(
            "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; Remove-Item -Recurse -Force -LiteralPath '{}' -ErrorAction SilentlyContinue; Start-Process -FilePath '{}'",
            q(&i.staging),
            q(&i.app)
        );
        command("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (pid, i);
    Ok(())
}

/// At start: remove what an earlier update left behind (a staging folder whose process is
/// gone, the old Windows .exe).
pub fn clean_up() {
    let Some(app) = installed_app() else { return };
    #[cfg(windows)]
    let _ = std::fs::remove_file(old_exe(&app));
    let Some(dir) = app.parent() else { return };
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let me = staging_dir(&app);
    for e in rd.flatten() {
        let p = e.path();
        let ours = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(".rekordcraft-update-"));
        if ours && p != me {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The updater the app drives
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading { release: Release, got: u64, total: u64 },
    Installed(Release, Installed),
    Failed(String),
}

pub struct Updater {
    state: Arc<Mutex<State>>,
    /// The window is shown (a check by hand, or an update found).
    open: bool,
    /// The check was asked for in the menu: "up to date" and errors are shown too.
    manual: bool,
}

/// What the window asks the app to do.
pub enum Action {
    /// Don't offer this version again.
    Skip(String),
    /// Quit so the new version can start.
    Restart,
}

impl Default for Updater {
    fn default() -> Self {
        Updater { state: Arc::new(Mutex::new(State::Idle)), open: false, manual: false }
    }
}

impl Updater {
    fn set(state: &Arc<Mutex<State>>, ctx: &egui::Context, s: State) {
        *state.lock().unwrap() = s;
        ctx.request_repaint();
    }

    fn busy(&self) -> bool {
        matches!(*self.state.lock().unwrap(), State::Checking | State::Downloading { .. })
    }

    /// Look for a newer release in the background. `manual`: from the menu, so the window
    /// opens at once and says when there is nothing new.
    pub fn check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.busy() {
            self.open |= manual;
            return;
        }
        if matches!(*self.state.lock().unwrap(), State::Installed(..)) {
            self.open = true;
            return;
        }
        self.manual = manual;
        self.open = manual;
        let state = self.state.clone();
        let ctx = ctx.clone();
        Self::set(&state, &ctx, State::Checking);
        std::thread::spawn(move || {
            let s = match check() {
                Ok(Some(r)) => State::Available(r),
                Ok(None) => State::UpToDate,
                Err(e) => State::Failed(e),
            };
            Self::set(&state, &ctx, s);
        });
    }

    fn download(&mut self, ctx: &egui::Context, release: Release) {
        let state = self.state.clone();
        let ctx = ctx.clone();
        let total = release.download.as_ref().map_or(0, |d| d.2);
        Self::set(&state, &ctx, State::Downloading { release: release.clone(), got: 0, total });
        std::thread::spawn(move || {
            let progress = |got: u64| Self::set(&state, &ctx, State::Downloading { release: release.clone(), got, total });
            let s = match install(&release, progress) {
                Ok(i) => State::Installed(release.clone(), i),
                Err(e) => State::Failed(e),
            };
            Self::set(&state, &ctx, s);
        });
    }

    /// The update window. `skipped`: a version the user chose not to install; an update
    /// found at start is not shown for it.
    pub fn window(&mut self, ctx: &egui::Context, skipped: &str) -> Option<Action> {
        let state = self.state.lock().unwrap().clone();
        if !self.open {
            // A check at start opens the window only for a new version not skipped.
            match &state {
                State::Available(r) if !self.manual && r.version != skipped => self.open = true,
                _ => return None,
            }
        }
        let mut action = None;
        let mut open = true;
        let mut close = false;
        let mut start: Option<Release> = None;
        egui::Window::new("Software Update")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let current = current_version();
                match &state {
                    State::Idle | State::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Looking for updates…");
                        });
                    }
                    State::UpToDate => {
                        ui.label(format!("rekordcraft {current} is the newest version."));
                    }
                    State::Failed(e) => {
                        ui.label("The update could not be done.");
                        ui.label(egui::RichText::new(e).small());
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Open the releases page").clicked() {
                                crate::platform::open(RELEASES_PAGE);
                            }
                            if ui.button("Close").clicked() {
                                close = true;
                            }
                        });
                    }
                    State::Available(r) => {
                        ui.label(egui::RichText::new(&r.title).strong());
                        ui.label(format!("You have {current}.{}", if r.prerelease { " This is a pre-release." } else { "" }));
                        if !r.notes.trim().is_empty() {
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                ui.label(&r.notes);
                            });
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let can = r.download.is_some() && r.sums_url.is_some() && installed_app().is_some();
                            if ui.add_enabled(can, egui::Button::new("Install and Restart")).clicked() {
                                start = Some(r.clone());
                            }
                            if ui.button("Release page").clicked() {
                                crate::platform::open(&r.page);
                            }
                            if ui.button("Skip This Version").clicked() {
                                action = Some(Action::Skip(r.version.clone()));
                                close = true;
                            }
                            if ui.button("Later").clicked() {
                                close = true;
                            }
                        });
                        if installed_app().is_none() {
                            ui.label(egui::RichText::new("This copy runs from a build folder: download the update from the release page.").small());
                        }
                    }
                    State::Downloading { release, got, total } => {
                        ui.label(format!("Downloading rekordcraft {}…", release.version));
                        let f = if *total > 0 { *got as f32 / *total as f32 } else { 0.0 };
                        ui.add(egui::ProgressBar::new(f).text(format!("{:.1} / {:.1} MB", *got as f64 / 1e6, *total as f64 / 1e6)));
                    }
                    State::Installed(r, i) => {
                        ui.label(format!("rekordcraft {} is installed. It starts when this one quits.", r.version));
                        ui.add_space(6.0);
                        if ui.button("Restart Now").clicked() {
                            match relaunch(i) {
                                Ok(()) => action = Some(Action::Restart),
                                Err(e) => *self.state.lock().unwrap() = State::Failed(format!("Could not restart: {e}. Quit and open rekordcraft again.")),
                            }
                        }
                    }
                }
            });
        if let Some(r) = start {
            self.download(ctx, r);
        }
        if !open || close {
            self.open = false;
            self.manual = false;
            // Closing the window does not stop a download or forget a finished install.
            let mut s = self.state.lock().unwrap();
            if matches!(*s, State::UpToDate | State::Failed(_)) {
                *s = State::Idle;
            }
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(parse_version("v0.10.0"), Some((0, 10, 0)));
        assert_eq!(parse_version("0.9"), Some((0, 9, 0)));
        assert_eq!(parse_version("v1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(parse_version("v0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("nightly"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    fn release(tag: &str, draft: bool) -> String {
        let v = tag.trim_start_matches('v');
        format!(
            r#"{{"tag_name":"{tag}","name":"rekordcraft {v} (pre-release)","body":"notes","draft":{draft},"prerelease":true,
               "html_url":"https://github.com/{REPO}/releases/tag/{tag}",
               "assets":[{{"name":"rekordcraft-{v}-macos.zip","browser_download_url":"https://x/m.zip","size":10}},
                         {{"name":"rekordcraft-{v}-windows-x64.zip","browser_download_url":"https://x/w.zip","size":20}},
                         {{"name":"SHA256SUMS","browser_download_url":"https://x/sums","size":1}}]}}"#
        )
    }

    #[test]
    fn picks_the_newest_published_release_above_this_one() {
        let json = format!("[{},{},{},{}]", release("v0.9.0", false), release("v0.10.1", true), release("v0.10.0", false), release("v0.8.1", false));
        let r = newest_release(&json, "0.9.0").unwrap().unwrap();
        assert_eq!(r.version, "0.10.0", "the draft 0.10.1 is not offered");
        assert!(r.prerelease);
        assert_eq!(r.sums_url.as_deref(), Some("https://x/sums"));
        if cfg!(any(target_os = "macos", windows)) {
            assert!(r.download.is_some());
        }
        assert!(newest_release(&json, "0.10.0").unwrap().is_none());
        assert!(newest_release("not json", "0.9.0").is_err());
    }

    #[test]
    fn notes_lose_markdown_marks() {
        assert_eq!(plain_notes("## New\r\n- **Bold** and `code`"), "New\n- Bold and code");
    }

    #[test]
    fn reads_sums_in_shasum_format() {
        let sums = "5cd65ebd037ca130aa74c360171e314f2359ba5d904b560c081784c1daa5cd65  rekordcraft-0.8.1-macos.dmg\n\
                    491C4BB28C270E828B41958472A17CE8A37407DB60467BF23D719EC185AF8DA0 *rekordcraft-0.8.1-macos.zip\n";
        assert_eq!(listed_sum(sums, "rekordcraft-0.8.1-macos.zip").as_deref(), Some("491c4bb28c270e828b41958472a17ce8a37407db60467bf23d719ec185af8da0"));
        assert!(listed_sum(sums, "rekordcraft-0.8.1-windows-x64.zip").is_none());
    }

    #[test]
    fn hashes_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
