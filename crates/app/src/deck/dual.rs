//! DUAL PLAYER: the 2 PLAYER layout (see `two`) with rekordbox's mixing controls: beat jump at
//! CUE / PLAY, DUAL CONTROL between the players, a column with A-GAIN and the HIGH / MID / LOW
//! mutes around the crossfader, KEY SYNC and the key shift in the titles.
//!
//! Places follow the picture in rekordbox's manual (p. 63), scaled to the 2 PLAYER panel.

use super::two::{text_box, Place, BLUE, BOX, LW};
use super::*;
use rekordcraft_engine::control::{db2ratio, ratio2db};

/// The column between CUE / PLAY and the waveforms.
pub(super) const MIXER_W: f32 = 60.0;

pub(super) const PLACE_A: Place = Place { cue_y: 129.0, play_y: 168.0, ..two::PLACE_A };
pub(super) const PLACE_B: Place = Place { cue_y: 304.0, play_y: 343.0, ..two::PLACE_B };

/// The top of each player's beat jump, and its mixer's level, knob, A-GAIN and HIGH.
const JUMP_Y: [f32; 2] = [52.0, 227.0];
const MIXER_Y: [[f32; 4]; 2] = [[52.0, 70.0, 90.0, 110.0], [262.0, 280.0, 300.0, 320.0]];

/// The knob's range either way, in dB.
pub(crate) const GAIN_DB: f32 = 12.0;

/// A button on the left of a player.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Press {
    Cue,
    Play,
    /// Beat jump: −1 back, 1 forward.
    Jump(f64),
}

fn e() -> &'static rekordcraft_engine::Engine {
    crate::audio::engine()
}

impl App {
    /// A player's button pressed: with DUAL CONTROL on, both players do it. PLAY starts or
    /// stops them together.
    pub(super) fn player_pressed(&mut self, n: u8, press: Press) {
        let both = self.dual_control && self.prefs.player_layout == PlayerLayout::Dual;
        let play = self.with_deck(n, |s| s.deck.hold.is_some() || !s.player.is_playing());
        for k in [1u8, 2].into_iter().filter(|k| both || *k == n) {
            self.with_deck(k, |s| {
                if s.deck.track_id.is_none() || !s.player.is_ready() {
                    return;
                }
                let (pos, playing) = (s.player.position_s(), s.player.is_playing());
                match press {
                    Press::Cue if s.deck.hold.is_none() => s.cue_pressed(pos, playing),
                    Press::Cue => {}
                    // Held at a cue, it plays on when let go.
                    Press::Play if s.deck.hold.is_some() => s.toggle_play(),
                    Press::Play => s.player.set_playing(play),
                    Press::Jump(dir) => {
                        let to = pos + dir * s.beat_period() * f64::from(s.deck.jump_beats);
                        let dur = s.deck.track_id.and_then(|id| s.analysis_for(id)).map(|a| a.duration_s).filter(|d| *d > 0.0).unwrap_or(s.player.duration_s());
                        s.player.seek(to.clamp(0.0, dur.max(0.0)));
                    }
                }
            });
        }
    }

    /// The two boxes between the players: DUAL CONTROL.
    pub(super) fn dual_control_button(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let c = egui::pos2(rect.left() + LW / 2.0, rect.top() + 205.0);
        let r = ui.interact(egui::Rect::from_center_size(c, Vec2::new(34.0, 26.0)), ui.scope_id().with("dual-control"), egui::Sense::click());
        let color = if self.dual_control {
            theme::ACCENT
        } else if r.hovered() {
            Color32::WHITE
        } else {
            Color32::from_gray(0xc8)
        };
        for d in [-1.0, 1.0] {
            let b = egui::Rect::from_center_size(c + Vec2::new(7.5, 5.0) * d, Vec2::new(14.0, 9.0));
            ui.painter().rect_stroke(b, 0.0, egui::Stroke::new(1.5, color), egui::StrokeKind::Middle);
        }
        if r.on_hover_text("DUAL CONTROL: beat jump, CUE and play / pause of either player act on both").clicked() {
            self.dual_control = !self.dual_control;
        }
    }

    /// Beat jump and the mixer of the player in `self.deck`.
    pub(super) fn dual_left(&mut self, ui: &mut egui::Ui, rect: egui::Rect, n: u8, v: &View) -> Option<Press> {
        let i = usize::from(n - 1);
        let mut press = None;
        let y = rect.top() + JUMP_Y[i];
        let x = rect.left() + LW / 2.0;
        for (dx, icon, dir, id, tip) in [(-15.0, Icon::Back, -1.0, "jump-back", "Beat jump back"), (15.0, Icon::Forward, 1.0, "jump-fwd", "Beat jump forward")] {
            let b = egui::Rect::from_center_size(egui::pos2(x + dx, y + 9.0), Vec2::new(26.0, 18.0));
            let r = row_box(ui, b, id, BOX, v.loaded);
            draw_icon(ui.painter(), b, icon, Color32::from_gray(if v.loaded { 0xe0 } else { 0x60 }));
            if r.on_hover_text(format!("{tip} {}", fmt_jump(self.deck.jump_beats))).clicked() {
                press = Some(Press::Jump(dir));
            }
        }
        let size = egui::Rect::from_min_size(egui::pos2(x - 28.0, y + 21.0), Vec2::new(56.0, 24.0));
        self.jump_size(ui, size);
        self.dual_mixer(ui, rect.left() + LW + MIXER_W / 2.0, rect.top(), &MIXER_Y[i], v);
        press
    }

    /// A-GAIN and the 3 BAND EQ mutes. The gain is the track's own and is kept with it; the
    /// mutes belong to the player.
    fn dual_mixer(&mut self, ui: &mut egui::Ui, x: f32, top: f32, y: &[f32; 4], v: &View) {
        let c = self.player.controls();
        self.apply_auto_gain();
        let db = (ratio2db(c.pregain.get()) as f32).clamp(-GAIN_DB, GAIN_DB);
        let label = |ui: &egui::Ui, y: f32, t: String| ui.painter().text(egui::pos2(x, top + y), egui::Align2::CENTER_CENTER, t, theme::bold(9.5), Color32::from_gray(if v.loaded { 0xe0 } else { 0x60 }));
        label(ui, y[0], format!("{db:.1}dB"));
        label(ui, y[2], "A-GAIN".into());
        let center = egui::pos2(x, top + y[1]);
        ui.add_enabled_ui(v.loaded, |ui| crate::perform::knob(ui, center, 9.0, &c.pregain, "AUTO GAIN: the track's level, kept with the track.\nDrag up or down; double-click: back to the analysed level."));
        if let Some(id) = self.deck.track_id.filter(|_| v.loaded) {
            let over = ui.rect_contains_pointer(egui::Rect::from_center_size(center, Vec2::splat(22.0)));
            if over && ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
                self.set_auto_gain(id, None);
                self.save();
            } else {
                let now = (ratio2db(c.pregain.get()) as f32).clamp(-GAIN_DB, GAIN_DB);
                if (now - db).abs() > 1e-4 {
                    self.set_auto_gain(id, Some(now));
                    self.deck.gain_unsaved = true;
                }
                if self.deck.gain_unsaved && !ui.input(|i| i.pointer.primary_down()) {
                    self.deck.gain_unsaved = false;
                    self.save();
                }
            }
        }
        for (k, (band, name)) in [(2, "HIGH"), (1, "MID"), (0, "LOW")].into_iter().enumerate() {
            let kill = &c.eq_kill[band];
            let on = kill.get_bool();
            let r = egui::Rect::from_center_size(egui::pos2(x, top + y[3] + 19.0 * k as f32), Vec2::new(44.0, 16.0));
            if text_box(ui, r, name, name, if on { BLUE } else { BOX }, true).on_hover_text(format!("Mute the {} range", ["low", "middle", "high"][band])).clicked() {
                e().set(kill, if on { 0.0 } else { 1.0 });
            }
        }
    }

    /// Set the auto gain of a track by hand, or give it back to the analysis.
    fn set_auto_gain(&mut self, id: u32, db: Option<f32>) {
        if let Some(t) = self.lib.track_mut(id) {
            t.auto_gain = db;
        }
        if let Some(db) = db {
            self.deck.gain_set = Some((id, db));
        } else {
            self.deck.gain_set = None;
            self.apply_auto_gain();
        }
    }

    /// Bring the player to its track's auto gain when the track or its gain changed (a
    /// controller's trim moves it from there). A track analysed before gains were is measured.
    fn apply_auto_gain(&mut self) {
        let Some(id) = self.deck.track_id else { return };
        let mut asked = self.deck.gain_asked;
        let db = self.track_gain(id, &mut asked);
        self.deck.gain_asked = asked;
        if self.deck.gain_set != Some((id, db)) {
            self.deck.gain_set = Some((id, db));
            e().set(&self.player.controls().pregain, db2ratio(f64::from(db)));
        }
    }

    /// A track's auto gain in dB: its own, else the analysed one. One analysed before gains were
    /// is measured, once per loading (`asked`), and is at 0 meanwhile.
    pub(crate) fn track_gain(&mut self, id: u32, asked: &mut Option<u32>) -> f32 {
        let analysis = self.analysis_for(id);
        let own = self.lib.track(id).and_then(|t| t.auto_gain);
        if own.is_none() && *asked != Some(id) && analysis.as_ref().is_some_and(|a| a.auto_gain.is_none()) {
            *asked = Some(id);
            if let Some(path) = self.lib.track(id).map(|t| t.path.clone()) {
                self.jobs.auto_gain(id, path);
            }
        }
        own.or(analysis.and_then(|a| a.auto_gain)).unwrap_or(0.0).clamp(-GAIN_DB, GAIN_DB)
    }

    /// Leaving DUAL PLAYER (or EXPORT from it): the players' level, EQ and key as they were, so
    /// nothing goes on sounding that is no longer on screen.
    pub(crate) fn dual_neutral(&mut self) {
        for d in [&mut self.deck, &mut self.other_deck] {
            d.gain_set = None;
            d.key_sync = false;
        }
        if self.performance() || self.prefs.player_layout != PlayerLayout::Dual {
            return;
        }
        for p in [&self.player, &self.other_player] {
            let c = p.controls();
            for k in c.eq_kill.iter().chain([&c.pregain, &c.p.pitch_adjust]) {
                e().controls.reset(k);
            }
        }
    }

    /// The title of a player: title and artist, the track's own BPM and key, the times, and
    /// KEY SYNC over the key shift.
    pub(super) fn dual_title(&mut self, ui: &mut egui::Ui, center: egui::Rect, title_y: f32, info_y: f32, v: &View) {
        let (cl, cr) = (center.left(), center.right());
        let shift = self.dual_shift();
        let p = ui.painter();
        // The track's own BPM and key, a third of the way in; the artist ends before it.
        let own_x = (cl + (cr - cl) * 0.325).max(cl + 150.0);
        let clipped = |x1: f32, y: f32| p.with_clip_rect(egui::Rect::from_min_max(egui::pos2(cl + 52.0, y - 12.0), egui::pos2(x1, y + 12.0)));
        let dim = Color32::from_gray(0x50);
        if let Some(t) = &v.track {
            clipped(cr - 166.0, title_y).text(egui::pos2(cl + 52.0, title_y), egui::Align2::LEFT_CENTER, t.display_title(), theme::bold(16.0), Color32::WHITE);
            if !self.player.is_loading() {
                clipped(own_x - 6.0, info_y).text(egui::pos2(cl + 52.0, info_y), egui::Align2::LEFT_CENTER, &t.artist, egui::FontId::proportional(12.0), Color32::from_gray(0xd0));
            }
            let r = p.text(egui::pos2(own_x, info_y), egui::Align2::LEFT_CENTER, format_bpm(t.bpm), theme::bold(12.0), Color32::WHITE);
            p.text(egui::pos2(r.right() + 6.0, info_y), egui::Align2::LEFT_CENTER, self.key_display(&t.key), theme::bold(10.0), Color32::from_gray(0xd0));
        }
        let loaded = v.track.is_some();
        let (left, played) = if loaded { (v.dur - v.pos, v.pos) } else { (0.0, 0.0) };
        p.text(egui::pos2(cr - 236.0, info_y), egui::Align2::RIGHT_CENTER, format!("-{}", fmt_clock(left)), theme::bold(15.0), if loaded { Color32::WHITE } else { dim });
        p.text(egui::pos2(cr - 170.0, info_y), egui::Align2::RIGHT_CENTER, fmt_clock(played), theme::bold(15.0), if loaded { Color32::from_gray(0x70) } else { dim });

        let kx = cr - 121.0;
        let sync = egui::Rect::from_center_size(egui::pos2(kx, title_y - 1.0), Vec2::new(66.0, 15.0));
        let on = self.deck.key_sync;
        if text_box(ui, sync, "key-sync", "KEY SYNC", if on { BLUE } else { BOX }, true).on_hover_text("Shift the key to one that mixes with the MASTER player's").clicked() {
            self.deck.key_sync = !on;
            self.other_deck.key_sync = !on;
        }
        for (dx, icon, step, id, tip) in [(-34.0, Icon::Back, -1, "key-down", "Key down a semitone"), (34.0, Icon::Forward, 1, "key-up", "Key up a semitone")] {
            let b = egui::Rect::from_center_size(egui::pos2(kx + dx, info_y), Vec2::new(14.0, 16.0));
            let r = ui.interact(b, ui.scope_id().with(id), if loaded { egui::Sense::click() } else { egui::Sense::hover() });
            draw_icon(ui.painter(), b, icon, if !loaded { dim } else if r.hovered() { Color32::WHITE } else { Color32::from_gray(0xd0) });
            if r.on_hover_text(tip).clicked() {
                self.dual_shift_key(Some(step));
            }
        }
        if let Some(t) = &v.track {
            let p = ui.painter();
            p.text(egui::pos2(kx - 11.0, info_y), egui::Align2::CENTER_CENTER, self.shifted_key(&t.key, shift), theme::bold(11.5), Color32::WHITE);
            p.text(egui::pos2(kx + 16.0, info_y), egui::Align2::CENTER_CENTER, if shift == 0 { "±0".into() } else { format!("{shift:+}") }, theme::bold(11.5), Color32::WHITE);
        }
    }

    /// The key shift of the player in `self.deck`, in semitones.
    pub(super) fn dual_shift(&self) -> i32 {
        self.player.controls().p.pitch_adjust.get().round() as i32
    }

    /// Shift the key by hand (`None`: back to the track's own), which ends KEY SYNC.
    pub(super) fn dual_shift_key(&mut self, step: Option<i32>) {
        self.deck.key_sync = false;
        self.other_deck.key_sync = false;
        let to = step.map_or(0, |s| (self.dual_shift() + s).clamp(-12, 12));
        e().set(&self.player.controls().p.pitch_adjust, f64::from(to));
    }

    /// KEY SYNC, as Performance's: the other player takes the smallest shift that makes its
    /// key mix with the key of the MASTER player (else of the first one playing).
    pub(super) fn dual_key_sync(&mut self) {
        if !self.deck.key_sync {
            return;
        }
        let key = |s: &Self| s.deck.track_id.and_then(|id| s.lib.track(id)).and_then(|t| rekordcraft_core::key::parse_key(&t.key)).filter(|_| s.player.is_ready());
        let master = [1u8, 2].into_iter().find(|n| self.with_deck(*n, |s| s.deck.tempo_master)).or_else(|| [1u8, 2].into_iter().find(|n| self.with_deck(*n, |s| s.player.is_playing())));
        let Some(n) = master else { return };
        let Some((pc, minor)) = self.with_deck(n, |s| key(s).map(|(pc, minor)| ((pc as i32 + s.dual_shift()).rem_euclid(12) as usize, minor))) else { return };
        self.with_deck(3 - n, |s| {
            if let Some(shift) = key(s).and_then(|own| crate::perform::key_sync_shift(own, (pc, minor))) {
                if s.dual_shift() != shift {
                    e().set(&s.player.controls().p.pitch_adjust, f64::from(shift));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 500.0))), ..Default::default() };
        ctx.run_ui(input, |ui| app.two_player(ui)).textures_delta.clear();
    }

    fn click(app: &mut App, ctx: &egui::Context, x: f32, y: f32) {
        let pos = egui::pos2(x, y);
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(app, ctx, vec![button(true)]);
        frame(app, ctx, vec![button(false)]);
        frame(app, ctx, vec![]);
    }

    /// Two loaded players in A minor and B minor, the first one analysed at −4 dB.
    fn app(dir: &std::path::Path) -> (App, egui::Context, [u32; 2]) {
        let mut app = App::test_app();
        app.lib = Library::open(dir).unwrap();
        app.prefs.mode = crate::perform::Mode::Export;
        app.prefs.player_layout = PlayerLayout::Dual;
        let ids = [("One", "Am", -4.0), ("Two", "Bm", 2.0)].map(|(name, key, gain)| {
            let path = crate::audio::write_wav(dir, &format!("{name}.wav"), 44_100, &vec![0.1; 2 * 44_100 * 20]).unwrap();
            let id = app.lib.add_track(Track { path, title: name.into(), key: key.into(), bpm: 120.0, analyzed: true, ..Default::default() });
            let a = Analysis { bpm: 120.0, duration_s: 20.0, auto_gain: Some(gain), three_band: vec![1; 9000], wave: an::WAVE, ..Default::default() };
            app.lib.store_analysis(id, &a).unwrap();
            id
        });
        let ctx = egui::Context::default();
        for n in [1u8, 2] {
            app.with_deck(n, |s| s.load_into_deck(ids[usize::from(n) - 1]));
            app.with_deck(n, |s| s.deck.jump_beats = 4.0);
        }
        for _ in 0..500 {
            frame(&mut app, &ctx, vec![]);
            if app.player.is_ready() && app.other_player.is_ready() {
                return (app, ctx, ids);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the tracks were not decoded");
    }

    fn done(mut app: App) {
        app.set_player_layout(PlayerLayout::One);
        app.eject_deck();
        app.with_deck(2, |s| s.eject_deck());
    }

    #[test]
    fn dual_control_acts_on_both_players() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, _) = app(dir.path());
        let play = (LW / 2.0, PLACE_A.play_y);
        let jump = (LW / 2.0 + 15.0, JUMP_Y[1] + 9.0);

        click(&mut app, &ctx, play.0, play.1);
        assert_eq!((app.player.is_playing(), app.other_player.is_playing()), (true, false));
        click(&mut app, &ctx, LW / 2.0, 205.0);
        assert!(app.dual_control);
        // A plays and B does not: they stop together, then start together.
        click(&mut app, &ctx, play.0, play.1);
        assert_eq!((app.player.is_playing(), app.other_player.is_playing()), (false, false));
        app.player.seek(1.0);
        app.other_player.seek(3.0);
        click(&mut app, &ctx, jump.0, jump.1);
        let at = [app.player.position_s(), app.other_player.position_s()];
        assert!((at[0] - 3.0).abs() < 0.1 && (at[1] - 5.0).abs() < 0.1, "{at:?}");
        click(&mut app, &ctx, play.0, play.1);
        assert_eq!((app.player.is_playing(), app.other_player.is_playing()), (true, true));
        // CUE stops both at their cue points.
        click(&mut app, &ctx, LW / 2.0, PLACE_B.cue_y);
        assert_eq!((app.player.is_playing(), app.other_player.is_playing()), (false, false));
        done(app);
    }

    #[test]
    fn gain_mutes_and_key_are_the_players_and_end_with_the_layout() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, ids) = app(dir.path());
        let (a, b) = (app.player.controls(), app.other_player.controls());
        let db = |c: &rekordcraft_engine::deck::DeckControls| ratio2db(c.pregain.get()) as f32;
        assert!((db(a) + 4.0).abs() < 0.01 && (db(b) - 2.0).abs() < 0.01, "the analysed gains");

        // The knob dragged up: kept with the track.
        let x = LW + MIXER_W / 2.0;
        let (from, to) = (egui::pos2(x, MIXER_Y[0][1]), egui::pos2(x, MIXER_Y[0][1] - 40.0));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&mut app, &ctx, vec![egui::Event::PointerMoved(from)]);
        frame(&mut app, &ctx, vec![button(from, true)]);
        frame(&mut app, &ctx, vec![egui::Event::PointerMoved(to)]);
        frame(&mut app, &ctx, vec![button(to, false)]);
        let set = app.lib.track(ids[0]).unwrap().auto_gain.expect("kept with the track");
        assert!(set > -3.0 && (db(a) - set).abs() < 0.01, "{set}");
        assert_eq!(Library::open(dir.path()).unwrap().track(ids[0]).unwrap().auto_gain, Some(set), "and saved");

        click(&mut app, &ctx, x, MIXER_Y[0][3] + 38.0);
        assert!(a.eq_kill[0].get_bool() && !b.eq_kill[0].get_bool(), "LOW of player A");

        // B minor against the master's A minor: a semitone up, C minor is not next to it …
        app.deck.tempo_master = true;
        app.deck.key_sync = true;
        app.other_deck.key_sync = true;
        frame(&mut app, &ctx, vec![]);
        let want = crate::perform::key_sync_shift((11, true), (9, true)).unwrap();
        assert_ne!(want, 0);
        assert_eq!((a.p.pitch_adjust.get(), b.p.pitch_adjust.get()), (0.0, f64::from(want)));
        // … and shifting by hand ends KEY SYNC.
        app.with_deck(2, |s| s.dual_shift_key(None));
        frame(&mut app, &ctx, vec![]);
        assert_eq!(b.p.pitch_adjust.get(), 0.0);
        app.with_deck(2, |s| s.dual_shift_key(Some(1)));
        assert_eq!(b.p.pitch_adjust.get(), 1.0);

        app.set_player_layout(PlayerLayout::Two);
        for c in [a, b] {
            assert_eq!((c.pregain.get(), c.p.pitch_adjust.get()), (1.0, 0.0));
            assert!(c.eq_kill.iter().all(|k| !k.get_bool()));
        }
        done(app);
    }
}
