//! The CUE Analysis Playlist (rekordbox's manual, p. 43): Intelligent Cue's Auto learns from the
//! cues of the tracks in it. It is first under Playlists, with its Start button in the row.
//!
//! In rekordbox's library it is the playlist with the id 200000, which rekordbox makes itself, so
//! with one library it is that very one. Without rekordbox it is made here once Auto is chosen.

use eframe::egui::{self, Color32, Sense};
use rekordcraft_core::intelligent_cue::Trend;
use rekordcraft_core::library::CUE_PLAYLIST;

use crate::App;

impl App {
    /// The CUE Analysis Playlist, if Preferences › View › Layout shows it.
    pub(crate) fn cue_playlist(&self) -> Option<u32> {
        self.prefs.settings.cue_playlist.then(|| self.lib.cue_playlist())?
    }

    /// Make the playlist where rekordbox has none to share.
    pub(crate) fn cue_playlist_tick(&mut self) {
        let s = &self.prefs.settings;
        if s.cue_playlist && s.intelligent_cue.enabled && s.intelligent_cue.auto && self.lib.rekordbox_base.is_none() && self.lib.cue_playlist().is_none() {
            self.lib.new_node(CUE_PLAYLIST, 0, false);
            self.save();
        }
    }

    /// Whether Start does something: with tracks it learns from them, without it forgets.
    fn cue_trend_ready(&self, playlist: u32) -> bool {
        let empty = self.lib.playlists.iter().find(|p| p.id == playlist).is_none_or(|p| p.track_ids.is_empty());
        !self.learning_cues && !self.jobs.busy() && (!empty || self.prefs.cue_trend.is_some())
    }

    /// Start, at the right of the playlist's row.
    pub(crate) fn cue_start_button(&mut self, ui: &mut egui::Ui, row: egui::Rect, playlist: u32) {
        let right = row.right() - if self.prefs.settings.tree_counts { 42.0 } else { 8.0 };
        let r = egui::Rect::from_min_max(egui::pos2(right - 46.0, row.top() + 2.0), egui::pos2(right, row.bottom() - 2.0));
        let on = self.cue_trend_ready(playlist);
        let resp = ui.interact(r, ui.scope_id().with("cue-trend-start"), if on { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, "Start"));
        let ink = Color32::from_gray(if !on { 0x60 } else if resp.hovered() { 0xff } else { 0xd0 });
        ui.painter().rect_filled(r, 1.0, Color32::from_gray(0x26));
        ui.painter().rect_stroke(r, 1.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Start", egui::FontId::proportional(11.5), ink);
        let hint = "Learns where you put cues from the tracks of this playlist, 30 or more, for Intelligent Cue's Auto. Click again after adding or removing tracks; with no tracks in it, it forgets.";
        if resp.on_hover_text(hint).clicked() {
            self.learn_cues(playlist);
        }
    }

    fn learn_cues(&mut self, playlist: u32) {
        let ids = self.lib.playlists.iter().find(|p| p.id == playlist).map(|p| p.track_ids.clone()).unwrap_or_default();
        if ids.is_empty() {
            self.prefs.cue_trend = None;
            self.save_prefs();
            self.status = "Initialized personal CUE Tendency information".into();
            return;
        }
        self.learning_cues = true;
        self.jobs.learn_cues(self.lib.clone(), ids);
    }

    pub(crate) fn cues_learnt(&mut self, r: Result<Trend, String>) {
        self.learning_cues = false;
        self.status = match r {
            Ok(t) if t.tracks == 0 => "No CUE points to learn from: the tracks need analysis, and cues on the first beat of a bar".into(),
            Ok(t) => {
                let s = format!("Generated personal CUE Tendency information from {} track(s)", t.tracks);
                self.prefs.cue_trend = Some(t);
                self.save_prefs();
                s
            }
            Err(e) => format!("Could not analyze the CUE points: {e}"),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    fn app() -> (App, tempfile::TempDir) {
        let mut app = App::test_app();
        let dir = tempfile::tempdir().unwrap();
        app.lib = Library::open(dir.path()).unwrap();
        app.lib.tracks = vec![Track { id: 1, title: "T".into(), ..Default::default() }];
        (app, dir)
    }

    #[test]
    fn the_playlist_is_made_for_auto_only_and_stays_as_it_is() {
        let (mut app, _dir) = app();
        app.cue_playlist_tick();
        assert_eq!(app.cue_playlist(), None, "Intelligent Cue is off");
        app.prefs.settings.intelligent_cue.enabled = true;
        app.prefs.settings.intelligent_cue.auto = true;
        app.cue_playlist_tick();
        app.cue_playlist_tick();
        let id = app.cue_playlist().unwrap();
        assert_eq!(app.lib.playlists.len(), 1, "made once");
        let ctx = egui::Context::default();
        app.sidebar_action(&ctx, crate::sidebar::Action::StartRename(id));
        app.sidebar_action(&ctx, crate::sidebar::Action::Delete(id));
        assert!(app.renaming.is_none() && app.confirm.is_none());
        app.prefs.settings.cue_playlist = false;
        assert_eq!(app.cue_playlist(), None, "hidden");
    }

    #[test]
    fn start_learns_forgets_and_says_when_there_is_nothing_to_learn() {
        let (mut app, _dir) = app();
        let id = app.lib.create_playlist(CUE_PLAYLIST);
        assert!(!app.cue_trend_ready(id), "nothing in it, nothing to forget");
        app.lib.playlist_mut(id).unwrap().track_ids = vec![1];
        assert!(app.cue_trend_ready(id));
        app.learn_cues(id);
        assert!(!app.cue_trend_ready(id), "at it already");
        for _ in 0..500 {
            app.handle_messages();
            if !app.learning_cues {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.status.starts_with("No CUE points") && app.prefs.cue_trend.is_none(), "{}", app.status);
        let mut trend = Trend::default();
        trend.tracks = 31;
        app.cues_learnt(Ok(trend));
        assert!(app.status.contains("31") && app.prefs.cue_trend.is_some());
        app.lib.playlist_mut(id).unwrap().track_ids.clear();
        assert!(app.cue_trend_ready(id));
        app.learn_cues(id);
        assert!(app.prefs.cue_trend.is_none());
    }
}
