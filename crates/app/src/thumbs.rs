//! Waveform thumbnails for the track list, loaded in the background and cached next to the
//! analysis (`analysis/<id>.thumb`), so a list of a thousand tracks never parses every
//! analysis on the UI thread.

use rekordcraft_core::analysis::Analysis;
use rekordcraft_core::library::Library;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub struct Thumbs {
    root: PathBuf,
    map: HashMap<u32, Option<Arc<Vec<u8>>>>,
    tx: Sender<u32>,
    rx: Receiver<(u32, Vec<u8>)>,
}

fn thumb_path(root: &std::path::Path, id: u32) -> PathBuf {
    // The extension carries the thumbnail's version: 8 includes the RGB intensity profile.
    root.join("analysis").join(format!("{id}.thumb8"))
}

impl Thumbs {
    pub fn new(root: PathBuf, ctx: eframe::egui::Context) -> Self {
        let (tx, req) = channel::<u32>();
        let (done, rx) = channel();
        let r = root.clone();
        std::thread::spawn(move || {
            for id in req {
                let path = thumb_path(&r, id);
                let t = std::fs::read(&path).ok().filter(|t| t.len() == rekordcraft_core::analysis::THUMB_COLS * rekordcraft_core::analysis::THUMB_STRIDE).unwrap_or_else(|| {
                    let t = Library::load_analysis_at(&r, id).map(|a| a.list_thumb()).unwrap_or_default();
                    if !t.is_empty() {
                        let _ = std::fs::write(&path, &t);
                    }
                    t
                });
                if done.send((id, t)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Thumbs { root, map: HashMap::new(), tx, rx }
    }

    /// Take finished thumbnails.
    pub fn poll(&mut self) {
        for (id, t) in self.rx.try_iter() {
            self.map.insert(id, Some(Arc::new(t)));
        }
    }

    /// The thumbnail if loaded.
    pub fn get(&self, id: u32) -> Option<Arc<Vec<u8>>> {
        self.map.get(&id).cloned().flatten()
    }

    /// Ask for thumbnails not loaded or pending yet.
    pub fn request(&mut self, ids: impl IntoIterator<Item = u32>) {
        for id in ids {
            if let std::collections::hash_map::Entry::Vacant(e) = self.map.entry(id) {
                e.insert(None);
                let _ = self.tx.send(id);
            }
        }
    }

    /// A track was (re)analysed.
    pub fn update(&mut self, id: u32, a: &Analysis) {
        let t = a.list_thumb();
        let _ = std::fs::write(thumb_path(&self.root, id), &t);
        self.map.insert(id, Some(Arc::new(t)));
    }
}

/// What the track list shows of a track on a drive, read from the drive's own files: the
/// waveform preview and cues from its ANLZ files, the cover from `PIONEER/Artwork`.
pub struct DeviceExtra {
    pub thumb: Vec<u8>,
    pub cues: Vec<rekordcraft_core::anlz::Cue>,
    pub art: Option<eframe::egui::TextureHandle>,
}

/// One track on a drive to read: the drive, the ANLZ `.DAT` path and the cover path, both as
/// the drive's database gives them (`/PIONEER/…`).
pub struct DeviceRequest {
    pub root: PathBuf,
    pub analyze_path: String,
    pub artwork: Option<String>,
}

/// [`DeviceExtra`]s, read in the background and kept by drive and ANLZ path until the drive
/// is read again.
pub struct DeviceThumbs {
    map: HashMap<(PathBuf, String), Option<Arc<DeviceExtra>>>,
    tx: Sender<DeviceRequest>,
    rx: Receiver<((PathBuf, String), DeviceExtra)>,
}

fn on_drive(root: &std::path::Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

fn read_device_extra(ctx: &eframe::egui::Context, r: &DeviceRequest) -> DeviceExtra {
    let dat = on_drive(&r.root, &r.analyze_path);
    let read = |ext: &str| std::fs::read(dat.with_extension(ext)).unwrap_or_default();
    let (a, cues) = rekordcraft_core::anlz::read_device(&read("DAT"), &read("EXT"), &read("2EX"));
    // The 240-pixel cover next to the small one, when the drive has it.
    let art = r.artwork.as_deref().and_then(|p| {
        let small = on_drive(&r.root, p);
        let medium = small.with_file_name(format!("{}_m.jpg", small.file_stem()?.to_string_lossy()));
        let bytes = std::fs::read(&medium).or_else(|_| std::fs::read(&small)).ok()?;
        let rgba = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let ci = eframe::egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        Some(ctx.load_texture(format!("devart{}", small.display()), ci, eframe::egui::TextureOptions::LINEAR))
    });
    DeviceExtra { thumb: a.list_thumb(), cues, art }
}

impl DeviceThumbs {
    pub fn new(ctx: eframe::egui::Context) -> Self {
        let (tx, req) = channel::<DeviceRequest>();
        let (done, rx) = channel();
        std::thread::spawn(move || {
            for r in req {
                let extra = read_device_extra(&ctx, &r);
                if done.send(((r.root, r.analyze_path), extra)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        DeviceThumbs { map: HashMap::new(), tx, rx }
    }

    pub fn poll(&mut self) {
        for (key, extra) in self.rx.try_iter() {
            self.map.insert(key, Some(Arc::new(extra)));
        }
    }

    /// What was read for a track, asking for it if it was not yet.
    pub fn get(&mut self, root: &std::path::Path, analyze_path: &str, artwork: Option<&str>) -> Option<Arc<DeviceExtra>> {
        let key = (root.to_path_buf(), analyze_path.to_string());
        if let Some(v) = self.map.get(&key) {
            return v.clone();
        }
        self.map.insert(key, None);
        let _ = self.tx.send(DeviceRequest { root: root.to_path_buf(), analyze_path: analyze_path.to_string(), artwork: artwork.map(str::to_string) });
        None
    }

    /// Forget a drive's tracks (it was read again, written or unplugged).
    pub fn forget(&mut self, root: &std::path::Path) {
        self.map.retain(|k, _| k.0 != root);
    }
}
