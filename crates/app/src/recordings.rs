//! Recordings as rekordbox makes them (manual p. 118-120): a recording may start with the first
//! sound and end after 20 s of silence, and when it has ended it can be separated at its
//! silences, brought to full level, tagged and imported (Preferences › Advanced › Recordings).
//!
//! [`Listener`] runs on the writer's thread and decides what goes into the file; [`finish`] and
//! [`tag`] work on the finished file, on a thread of their own.

use crate::audio::{create_recording, wav_header};
use crate::theme;
use crate::App;
use eframe::egui::{self, RichText};
use rekordcraft_core::export::sanitize;
use rekordcraft_core::library::Track;
use rekordcraft_core::tags::{self, Field};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Preferences › Advanced › Recordings, with rekordbox's names and defaults.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RecordingSettings {
    /// Silence Level Threshold, dB: what is quieter counts as silence.
    pub threshold_db: i32,
    /// Recording starts when: detecting audio input, instead of pressing REC.
    pub start_on_sound: bool,
    /// Recording ends when: detecting 20 s of silence, or REC all the same.
    pub stop_on_silence: bool,
    /// Automatically separate files when silence continues.
    pub separate: bool,
    /// When silence continues for: 1-10 s.
    pub separate_s: u32,
    /// Automatically optimize audio level of a recorded file.
    pub optimize: bool,
    /// Automatically import a recorded file.
    pub import: bool,
    /// Automatically display tag information window of a recorded file.
    pub tag_window: bool,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        RecordingSettings { threshold_db: -38, start_on_sound: true, stop_on_silence: true, separate: true, separate_s: 3, optimize: false, import: false, tag_window: true }
    }
}

impl RecordingSettings {
    fn threshold(&self) -> f32 {
        10f32.powf(self.threshold_db as f32 / 20.0)
    }
}

/// Silence that ends a recording.
const STOP_S: u64 = 20;
/// Bytes of a frame: 24-bit stereo.
const FRAME: u64 = 6;
const HEADER: u64 = 44;
/// Where the optimized level's loudest sample is: -0.3 dB, clear of clipping when converted.
const FULL: f64 = 0.966;

/// Follows the sound of a recording: when it starts and ends, and where it can be separated.
pub struct Listener {
    threshold: f32,
    stop: Option<u64>,
    separate: Option<u64>,
    /// Frames kept of what comes before a sound, so that its attack is whole.
    lead: usize,
    /// While waiting for the first sound: the last frames of the silence.
    before: VecDeque<[f32; 2]>,
    waiting: bool,
    heard: bool,
    quiet: u64,
    frames: u64,
    cuts: Vec<u64>,
}

impl Listener {
    pub fn new(s: &RecordingSettings, rate: u32) -> Listener {
        let rate = u64::from(rate);
        Listener {
            threshold: s.threshold(),
            stop: s.stop_on_silence.then_some(STOP_S * rate),
            separate: s.separate.then_some(u64::from(s.separate_s.clamp(1, 10)) * rate),
            lead: rate as usize / 5,
            before: VecDeque::new(),
            waiting: s.start_on_sound,
            heard: false,
            quiet: 0,
            frames: 0,
            cuts: vec![],
        }
    }

    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// Frames in the file so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Where the file can be separated, in frames.
    pub fn into_cuts(self) -> Vec<u64> {
        self.cuts
    }

    /// Take new sound and put what belongs in the file into `out`. False when the recording
    /// has come to its end.
    pub fn take(&mut self, new: &[[f32; 2]], out: &mut Vec<[f32; 2]>) -> bool {
        for f in new {
            let sound = f[0].abs().max(f[1].abs()) > self.threshold;
            if self.waiting {
                if !sound {
                    if self.before.len() == self.lead {
                        self.before.pop_front();
                    }
                    self.before.push_back(*f);
                    continue;
                }
                self.waiting = false;
                self.frames = self.before.len() as u64;
                out.extend(self.before.drain(..));
            }
            if sound {
                if self.heard && self.separate.is_some_and(|s| self.quiet >= s) {
                    self.cuts.push(self.frames - self.quiet.min(self.lead as u64));
                }
                (self.heard, self.quiet) = (true, 0);
            } else {
                self.quiet += 1;
            }
            out.push(*f);
            self.frames += 1;
            if self.heard && self.stop.is_some_and(|s| self.quiet >= s) {
                return false;
            }
        }
        true
    }
}

/// A finished recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub path: PathBuf,
    pub rate: u32,
    pub frames: u64,
    /// Where it can be separated, in frames.
    pub cuts: Vec<u64>,
    /// Frames the writer was too slow for.
    pub lost: u64,
}

impl Take {
    /// The parts between the cuts: first frame and length.
    fn parts(&self) -> Vec<(u64, u64)> {
        let ends = self.cuts.iter().copied().chain([self.frames]);
        let starts = [0].into_iter().chain(self.cuts.iter().copied());
        starts.zip(ends).map(|(a, b)| (a, b - a)).collect()
    }
}

/// Read `len` frames from `start` on, in pieces.
fn pieces(f: &mut std::fs::File, start: u64, len: u64, mut each: impl FnMut(&mut [u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    f.seek(SeekFrom::Start(HEADER + start * FRAME))?;
    let mut buf = vec![0u8; FRAME as usize * 65_536];
    let mut left = len * FRAME;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        f.read_exact(&mut buf[..n])?;
        each(&mut buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}

fn sample(b: &[u8; 3]) -> i32 {
    i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8
}

/// How much louder a part can be; `None` leaves it as it is (silence, or loud enough).
fn gain(f: &mut std::fs::File, (start, len): (u64, u64), threshold: f32) -> std::io::Result<Option<f64>> {
    let mut peak = 0;
    pieces(f, start, len, |b| {
        peak = b.as_chunks().0.iter().map(|s| sample(s).abs()).fold(peak, i32::max);
        Ok(())
    })?;
    let peak = f64::from(peak) / 8_388_607.0;
    Ok((peak > f64::from(threshold) && peak < FULL * 0.999).then_some(FULL / peak))
}

/// Separate a recording into its parts and bring each to full level, as asked. The recording
/// is replaced only when every new file is complete; the files that are there then.
pub fn finish(take: &Take, separate: bool, optimize: bool, threshold: f32) -> Result<Vec<PathBuf>, String> {
    let mut made = Vec::new();
    let done = finished(take, separate, optimize, threshold, &mut made);
    if done.is_err() {
        for p in &made {
            let _ = std::fs::remove_file(p);
        }
    }
    done.map_err(|e| format!("{}: {e}", take.path.display()))
}

fn finished(take: &Take, separate: bool, optimize: bool, threshold: f32, made: &mut Vec<PathBuf>) -> std::io::Result<Vec<PathBuf>> {
    let separate = separate && !take.cuts.is_empty();
    let parts = if separate { take.parts() } else { vec![(0, take.frames)] };
    let mut f = std::fs::File::open(&take.path)?;
    let dir = take.path.parent().unwrap_or(Path::new(""));
    let stem = take.path.file_stem().unwrap_or_default().to_string_lossy();
    for (n, part) in parts.into_iter().enumerate() {
        let gain = if optimize { gain(&mut f, part, threshold)? } else { None };
        if !separate && gain.is_none() {
            return Ok(vec![take.path.clone()]);
        }
        let (path, file) = create_recording(dir, &format!("{stem} {:02}.wav", n + 1))?;
        made.push(path);
        let mut out = std::io::BufWriter::new(file);
        out.write_all(&wav_header(take.rate, (part.1 * FRAME) as u32))?;
        pieces(&mut f, part.0, part.1, |b| {
            if let Some(g) = gain {
                for s in b.as_chunks_mut::<3>().0 {
                    let v = (f64::from(sample(s)) * g).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                    s.copy_from_slice(&v.to_le_bytes()[..3]);
                }
            }
            out.write_all(b)
        })?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    }
    drop(f);
    if separate {
        std::fs::remove_file(&take.path)?;
        return Ok(made.clone());
    }
    // The same recording, louder: it keeps its name.
    std::fs::rename(&made[0], &take.path)?;
    Ok(vec![take.path.clone()])
}

/// What the tag window asks for.
#[derive(Clone, Default, Debug)]
pub struct Info {
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: String,
    pub comment: String,
    /// One for each file.
    pub titles: Vec<String>,
}

/// Write the information into the files and move each to `<dir>/<artist>/<album>`, where
/// rekordbox shows a tagged recording. Returns where each file is now, and what went wrong.
pub fn tag(dir: &Path, files: &[PathBuf], info: &Info) -> (Vec<PathBuf>, Vec<String>) {
    let mut errors = vec![];
    let now = files
        .iter()
        .enumerate()
        .map(|(n, path)| {
            let title = info.titles.get(n).map_or("", |t| t.trim());
            tag_one(dir, path, title, info).unwrap_or_else(|e| {
                errors.push(format!("{}: {e}", path.display()));
                path.clone()
            })
        })
        .collect();
    (now, errors)
}

fn tag_one(dir: &Path, path: &Path, title: &str, info: &Info) -> Result<PathBuf, String> {
    let t = Track {
        path: path.to_path_buf(),
        title: title.into(),
        artist: info.artist.clone(),
        album: info.album.clone(),
        genre: info.genre.clone(),
        comment: info.comment.clone(),
        year: info.year.trim().parse().unwrap_or(0),
        ..Default::default()
    };
    end_with_a_tag(path).map_err(|e| e.to_string())?;
    tags::write(&t, &[Field::Title, Field::Artist, Field::Album, Field::Genre, Field::Year, Field::Comment]).map_err(|e| format!("{e:#}"))?;
    let (artist, album) = (info.artist.trim(), info.album.trim());
    let mut to = dir.to_path_buf();
    if !artist.is_empty() || !album.is_empty() {
        to.push(sanitize(artist, "Unknown Artist"));
    }
    if !album.is_empty() {
        to.push(sanitize(album, "Unknown Album"));
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = sanitize(title, &stem);
    if to.join(format!("{name}.wav")) == path {
        return Ok(path.to_path_buf());
    }
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    // The name is taken first, so that no other file is ever replaced.
    let (free, _) = create_recording(&to, &format!("{name}.wav")).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(path, &free) {
        let _ = std::fs::remove_file(&free);
        return Err(e.to_string());
    }
    Ok(free)
}

/// Put an empty tag at the end of a new recording. The tag writer replaces one there in place;
/// without it, it would read the whole file, up to 4 GB, into memory.
fn end_with_a_tag(path: &Path) -> std::io::Result<()> {
    let mut f = std::fs::File::options().read(true).write(true).open(path)?;
    let len = f.seek(SeekFrom::End(0))?;
    f.write_all(b"id3 \x0a\0\0\0ID3\x04\0\0\0\0\0\0")?;
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&((len + 18 - 8) as u32).to_le_bytes())
}

enum Step {
    /// Just ended.
    New,
    /// Will you save the separate recorded files?
    Ask,
    Finishing(Receiver<Result<Vec<PathBuf>, String>>),
    Info(Vec<PathBuf>, Info),
    Tagging(Receiver<(Vec<PathBuf>, Vec<String>)>),
}

/// A recording that has ended and is not put away yet.
pub struct Ended {
    take: Take,
    step: Step,
}

fn on_thread<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

fn clock(frames: u64, rate: u32) -> String {
    let s = frames / u64::from(rate.max(1));
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl App {
    /// Take in a recording that has just ended.
    pub(crate) fn recording_ended(&mut self, take: Take) {
        self.status = format!("Recorded {}", take.path.display());
        if take.lost > 0 {
            self.status = format!("Recording issue: {} saved with {} missing audio frames", take.path.display(), take.lost);
        }
        self.recordings.push_back(Ended { take, step: Step::New });
    }

    fn finish_recording(&self, take: &Take, separate: bool, ctx: &egui::Context) -> Step {
        let s = &self.prefs.settings.recording;
        let (take, optimize, threshold) = (take.clone(), s.optimize, s.threshold());
        Step::Finishing(on_thread(ctx, move || finish(&take, separate, optimize, threshold)))
    }

    /// The windows after a recording: separate it, its information. One recording at a time.
    pub(crate) fn recording_windows(&mut self, ctx: &egui::Context) {
        let Some(Ended { take, step }) = self.recordings.pop_front() else { return };
        let next = match step {
            Step::New if take.cuts.is_empty() => Some(self.finish_recording(&take, false, ctx)),
            Step::New => Some(Step::Ask),
            Step::Ask => match separate_window(ctx, &take) {
                Some(yes) => Some(self.finish_recording(&take, yes, ctx)),
                None => Some(Step::Ask),
            },
            Step::Finishing(rx) => match rx.try_recv() {
                Ok(done) => {
                    // The recording itself is still there when this failed.
                    let files = done.unwrap_or_else(|e| {
                        self.status = format!("Recording issue: {e}");
                        vec![take.path.clone()]
                    });
                    if files.len() > 1 {
                        self.status = format!("Recorded {} files in {}", files.len(), take.path.parent().unwrap_or(Path::new("")).display());
                    }
                    if self.prefs.settings.recording.tag_window {
                        let titles = files.iter().map(|f| f.file_stem().unwrap_or_default().to_string_lossy().into_owned()).collect();
                        Some(Step::Info(files, Info { titles, ..Default::default() }))
                    } else {
                        self.recording_saved(&files);
                        None
                    }
                }
                Err(TryRecvError::Empty) => {
                    if self.prefs.settings.recording.optimize {
                        self.status = "Optimizing audio level of a recorded file…".into();
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    Some(Step::Finishing(rx))
                }
                Err(TryRecvError::Disconnected) => {
                    self.status = format!("Recording issue: {} is kept as it was recorded", take.path.display());
                    None
                }
            },
            Step::Info(files, mut info) => match info_window(ctx, &files, &mut info) {
                None => Some(Step::Info(files, info)),
                Some(false) => {
                    self.recording_saved(&files);
                    None
                }
                Some(true) => {
                    let dir = take.path.parent().unwrap_or(Path::new("")).to_path_buf();
                    Some(Step::Tagging(on_thread(ctx, move || tag(&dir, &files, &info))))
                }
            },
            Step::Tagging(rx) => match rx.try_recv() {
                Ok((files, errors)) => {
                    self.status = match files.as_slice() {
                        [one] => format!("Recorded {}", one.display()),
                        _ => format!("Recorded {} files", files.len()),
                    };
                    if !errors.is_empty() {
                        self.status = format!("Recording information not saved: {}", errors.join("; "));
                    }
                    self.recording_saved(&files);
                    None
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    Some(Step::Tagging(rx))
                }
                Err(TryRecvError::Disconnected) => None,
            },
        };
        if let Some(step) = next {
            self.recordings.push_front(Ended { take, step });
        }
    }

    /// The files are as they stay: import them, if wanted.
    fn recording_saved(&mut self, files: &[PathBuf]) {
        if !self.prefs.settings.recording.import {
            return;
        }
        // Into the collection only, whatever playlist is open.
        let added = self.lib.import_paths(files);
        self.status.push_str(&format!(", {} imported", added.len()));
        self.save();
        if self.prefs.settings.auto_analyze {
            self.analyze(added);
        }
    }
}

fn window(title: &str) -> egui::Window<'_> {
    egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
}

fn separate_window(ctx: &egui::Context, take: &Take) -> Option<bool> {
    let mut answer = None;
    window("Recording").show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label("You can separate the recorded file and save them as follows:");
        ui.add_space(6.0);
        let stem = take.path.file_stem().unwrap_or_default().to_string_lossy();
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            egui::Grid::new("recording-parts").num_columns(2).striped(true).spacing([40.0, 4.0]).show(ui, |ui| {
                for (n, (_, len)) in take.parts().into_iter().enumerate() {
                    ui.label(format!("{stem} {:02}.wav", n + 1));
                    ui.label(clock(len, take.rate));
                    ui.end_row();
                }
            });
        });
        ui.add_space(6.0);
        ui.label("Will you save the separate recorded files?");
        ui.label(RichText::new("If you click \"No\", the recorded file will be saved as a whole.").color(theme::DIM).size(11.0));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("No").clicked() {
                answer = Some(false);
            }
            if ui.add(egui::Button::new("Yes").fill(theme::ACCENT_DARK)).clicked() {
                answer = Some(true);
            }
        });
    });
    answer
}

/// Some(true) to save the information, Some(false) to leave the files as they are.
fn info_window(ctx: &egui::Context, files: &[PathBuf], info: &mut Info) -> Option<bool> {
    let mut answer = ctx.input(|i| i.key_pressed(egui::Key::Escape)).then_some(false);
    window("Recorded File Information").show(ctx, |ui| {
        ui.set_width(460.0);
        let field = |ui: &mut egui::Ui, name: &str, text: &mut String| {
            ui.label(name);
            ui.add(egui::TextEdit::singleline(text).desired_width(350.0));
            ui.end_row();
        };
        egui::Grid::new("recording-info").num_columns(2).min_col_width(80.0).show(ui, |ui| {
            if let [title] = info.titles.as_mut_slice() {
                field(ui, "Title", title);
            }
            field(ui, "Artist", &mut info.artist);
            field(ui, "Album", &mut info.album);
            field(ui, "Genre", &mut info.genre);
            field(ui, "Year", &mut info.year);
            field(ui, "Comment", &mut info.comment);
        });
        if files.len() > 1 {
            ui.add_space(6.0);
            ui.label("Titles");
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                egui::Grid::new("recording-titles").num_columns(2).min_col_width(80.0).show(ui, |ui| {
                    for (n, title) in info.titles.iter_mut().enumerate() {
                        field(ui, &format!("{:02}", n + 1), title);
                    }
                });
            });
        }
        info.year.retain(|c| c.is_ascii_digit());
        info.year.truncate(4);
        ui.add_space(4.0);
        let what = match files {
            [one] => format!("{}. With an artist or album, it goes", file_name(one)),
            _ => format!("{} files. With an artist or album, they go", files.len()),
        };
        ui.label(RichText::new(format!("{what} into a folder of that name in Recordings.")).color(theme::DIM).size(11.0));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").on_hover_text("Keep the recording without this information").clicked() {
                answer = Some(false);
            }
            if ui.add(egui::Button::new("OK").fill(theme::ACCENT_DARK)).clicked() {
                answer = Some(true);
            }
        });
    });
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1000;

    fn set(f: impl FnOnce(&mut RecordingSettings)) -> RecordingSettings {
        let mut s = RecordingSettings::default();
        f(&mut s);
        s
    }

    /// `ms` of a level, at 1000 frames a second.
    fn level(v: f32, ms: usize) -> Vec<[f32; 2]> {
        vec![[v, -v]; ms]
    }

    fn listen(s: &RecordingSettings, sound: &[Vec<[f32; 2]>]) -> (Vec<[f32; 2]>, Vec<u64>, bool) {
        let mut l = Listener::new(s, RATE);
        let (mut out, mut on) = (vec![], true);
        // In small pieces, as the engine hands them over.
        for p in sound.concat().chunks(37) {
            on = l.take(p, &mut out);
            if !on {
                break;
            }
        }
        assert_eq!(l.frames(), out.len() as u64);
        (out, l.into_cuts(), on)
    }

    #[test]
    fn starts_with_the_first_sound_and_ends_after_20_s_of_silence() {
        let s = RecordingSettings::default();
        let sound = [level(0.001, 5000), level(0.5, 1000), level(0.0, 25_000), level(0.5, 10)];
        let (out, cuts, on) = listen(&s, &sound);
        assert!(!on);
        // 200 ms from before the sound, the sound, 20 s.
        assert_eq!(out.len(), 200 + 1000 + 20_000);
        assert_eq!((out[199], out[200]), ([0.001, -0.001], [0.5, -0.5]));
        assert!(cuts.is_empty(), "silence at the end separates nothing");
        // By hand: from REC to REC, however quiet.
        let by_hand = set(|s| (s.start_on_sound, s.stop_on_silence) = (false, false));
        assert_eq!(listen(&by_hand, &sound).0.len(), 31_010);
        // Started by hand, a silence before any sound does not end it.
        let start = set(|s| s.start_on_sound = false);
        assert!(listen(&start, &[level(0.0, 30_000)]).2);
        // Nothing but silence: nothing is recorded.
        assert!(listen(&s, &[level(0.01, 30_000)]).0.is_empty());
    }

    #[test]
    fn separates_at_silences_that_are_long_enough() {
        let sound = [level(0.5, 1000), level(0.0, 2900), level(0.5, 1000), level(0.005, 3000), level(0.5, 1000)];
        assert_eq!(listen(&RecordingSettings::default(), &sound).1, [7700], "just before the last sound");
        assert_eq!(listen(&set(|s| s.separate_s = 1), &sound).1, [3700, 7700]);
        assert!(listen(&set(|s| s.separate = false), &sound).1.is_empty());
        // A lower threshold hears the quiet part.
        assert!(listen(&set(|s| s.threshold_db = -60), &sound).1.is_empty());
    }

    fn recording(dir: &Path, sound: &[Vec<[f32; 2]>], cuts: Vec<u64>) -> Take {
        let samples: Vec<f32> = sound.concat().into_iter().flatten().collect();
        let path = crate::audio::write_wav(dir, "mix.wav", RATE, &samples).unwrap();
        Take { path, rate: RATE, frames: samples.len() as u64 / 2, cuts, lost: 0 }
    }

    fn read(p: &Path) -> Vec<i32> {
        std::fs::read(p).unwrap()[44..].as_chunks().0.iter().map(sample).collect()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut n: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| file_name(&e.unwrap().path())).collect();
        n.sort();
        n
    }

    #[test]
    fn the_parts_together_are_the_recording() {
        let dir = tempfile::tempdir().unwrap();
        let sound = [level(0.5, 1000), level(0.0, 3000), level(0.25, 700)];
        let take = recording(dir.path(), &sound, vec![3800]);
        let whole = read(&take.path);
        std::fs::write(dir.path().join("mix 01.wav"), b"mine").unwrap();
        let files = finish(&take, true, false, 0.01).unwrap();
        assert_eq!(names(dir.path()), ["mix 01 (2).wav", "mix 01.wav", "mix 02.wav"]);
        assert_eq!(std::fs::read(dir.path().join("mix 01.wav")).unwrap(), b"mine");
        assert_eq!(files.iter().flat_map(|f| read(f)).collect::<Vec<_>>(), whole);
        assert_eq!(read(&files[1]).len(), 900 * 2);
    }

    #[test]
    fn optimizing_brings_each_part_to_full_level() {
        let dir = tempfile::tempdir().unwrap();
        let take = recording(dir.path(), &[level(0.5, 1000), level(0.1, 1000)], vec![1000]);
        // As a whole: the balance between the parts stays, and so does the name.
        assert_eq!(finish(&take, false, true, 0.01).unwrap(), std::slice::from_ref(&take.path));
        let s = read(&take.path);
        let near = |v: i32, to: f64| (f64::from(v) / 8_388_607.0 - to).abs() < 1e-5;
        assert!(near(s[0], FULL) && near(s[1], -FULL) && near(s[2000], FULL / 5.0));
        assert_eq!(names(dir.path()), ["mix.wav"]);
        // A second time there is nothing left to do.
        assert_eq!(finish(&take, false, true, 0.01).unwrap(), std::slice::from_ref(&take.path));
        assert_eq!(read(&take.path), s);
        for f in finish(&take, true, true, 0.01).unwrap() {
            assert!(near(read(&f)[0], FULL));
        }
        // Silence is not blown up.
        let quiet = recording(dir.path(), &[level(0.001, 100)], vec![]);
        finish(&quiet, false, true, 0.01).unwrap();
        assert!(near(read(&quiet.path)[0], 0.001));
    }

    #[test]
    fn a_failure_keeps_the_recording_and_leaves_no_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut take = recording(dir.path(), &[level(0.5, 1000)], vec![500]);
        // More than the file holds.
        take.frames = 2000;
        assert!(finish(&take, true, false, 0.01).is_err());
        assert_eq!(names(dir.path()), ["mix.wav"]);
    }

    #[test]
    fn information_goes_into_the_file_and_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let take = recording(dir.path(), &[level(0.5, 1001)], vec![]);
        let sound = read(&take.path);
        let info = Info { artist: "Night/Ferry".into(), album: "Side A".into(), genre: "House".into(), year: "1998".into(), comment: "vinyl".into(), titles: vec!["Paper Lanterns".into()] };
        let (files, errors) = tag(dir.path(), std::slice::from_ref(&take.path), &info);
        assert!(errors.is_empty(), "{errors:?}");
        let rel = files[0].strip_prefix(dir.path()).unwrap();
        assert_eq!((rel.components().count(), file_name(&files[0])), (3, "Paper Lanterns.wav".into()));
        assert!(!take.path.exists());
        let mut lib = rekordcraft_core::library::Library::open(&dir.path().join("lib")).unwrap();
        let id = lib.import_paths(&files)[0];
        let t = lib.track(id).unwrap();
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str(), t.genre.as_str(), t.year, t.comment.as_str()), ("Paper Lanterns", "Night/Ferry", "Side A", "House", 1998, "vinyl"));
        // The sound is as it was, and the file's length is right.
        let bytes = std::fs::read(&files[0]).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize + 8, bytes.len());
        assert_eq!(bytes[44..44 + sound.len() * 3].as_chunks().0.iter().map(sample).collect::<Vec<_>>(), sound);
        assert!((t.duration_s - 1.001).abs() < 0.01, "{}", t.duration_s);
        // A second one of the same name does not replace it; without information it stays put.
        let other = recording(dir.path(), &[level(0.25, 10)], vec![]);
        assert_eq!(file_name(&tag(dir.path(), std::slice::from_ref(&other.path), &info).0[0]), "Paper Lanterns (2).wav");
        let third = recording(dir.path(), &[level(0.25, 10)], vec![]);
        assert_eq!(tag(dir.path(), std::slice::from_ref(&third.path), &Info { titles: vec!["mix".into()], ..Default::default() }).0, [third.path]);
    }

    /// From the end of a recording to its files, through both windows.
    #[test]
    fn the_windows_after_a_recording() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
        let mut app = App::test_app();
        let dir = tempfile::tempdir().unwrap();
        let library = tempfile::tempdir().unwrap();
        app.lib = rekordcraft_core::library::Library::open(library.path()).unwrap();
        app.prefs.settings.recording.import = true;
        app.prefs.settings.auto_analyze = false;
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let take = recording(dir.path(), &[level(0.5, 1000), level(0.0, 3000), level(0.5, 700)], vec![3800]);
        app.recording_ended(take);
        let mut click: Option<egui::Pos2> = None;
        let mut seen = vec![];
        for _ in 0..400 {
            let events = click.take().map_or(vec![], |pos| {
                let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                vec![egui::Event::PointerMoved(pos), b(true), b(false)]
            });
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.recording_windows(ui.ctx()));
            out.textures_delta.clear();
            let at = |text: &str| {
                out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() / 2.0),
                    _ => None,
                })
            };
            for (window, button) in [("Will you save the separate recorded files?", "Yes"), ("Titles", "OK")] {
                if at(window).is_some() && !seen.contains(&window) {
                    // The window may still be finding its size: click once it stands.
                    if ctx.cumulative_pass_nr() % 4 == 0 {
                        click = at(button);
                        seen.push(window);
                    }
                }
            }
            if app.recordings.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.recordings.is_empty(), "still open after {seen:?}");
        assert_eq!(names(dir.path()), ["mix 01.wav", "mix 02.wav"]);
        assert_eq!(app.lib.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["mix 01", "mix 02"]);
    }
}
