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
    root.join("analysis").join(format!("{id}.thumb5"))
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
