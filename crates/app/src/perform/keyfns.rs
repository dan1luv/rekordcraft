//! More of the keyboard's functions in PERFORMANCE: the mixer's knobs and faders by steps, the
//! effects, GRID EDIT, loops, the sampler's sequencer and the browser. The steps are rekordbox's:
//! 3 % of a knob's or fader's way (small), 10 % (medium; a knob's large one) and 50 % (large).

use super::*;
use rekordcraft_core::analysis as an;

const SMALL: f64 = 0.03;
const TENTH: f64 = 0.1;
const HALF: f64 = 0.5;
/// Tempo (large), in percent.
const TEMPO_LARGE: f64 = 2.0;

fn step(c: &Control, by: f64) {
    e().controls.set_param(c, (c.get_param() + by).clamp(0.0, 1.0));
}

/// `name_up_small` and the like: the name and the step.
fn stepped(item: &str) -> Option<(&str, f64)> {
    let (rest, size) = item.rsplit_once('_')?;
    let size = match size {
        "small" => SMALL,
        "medium" => TENTH,
        "large" => HALF,
        _ => return None,
    };
    let (name, way) = rest.rsplit_once('_')?;
    match way {
        "up" => Some((name, size)),
        "down" => Some((name, -size)),
        _ => None,
    }
}

/// The number at the end of `item` after `prefix`, from 1 to `last`.
fn number(item: &str, prefix: &str, last: usize) -> Option<usize> {
    item.strip_prefix(prefix)?.parse().ok().filter(|k| (1..=last).contains(k))
}

impl App {
    /// The crossfader by a step; whether `item` is one.
    pub(super) fn crossfader_key(&self, item: &str) -> bool {
        let Some(("crossfader", by)) = stepped(item) else { return false };
        step(&e().master.crossfader, by);
        true
    }

    /// Functions of deck `i`; whether `item` is one.
    pub(super) fn more_deck_keys(&mut self, i: usize, item: &str) -> bool {
        let c = self.perf.decks[i].c();
        // A knob's large step is a fader's medium one.
        let knob = |by: f64| by.clamp(-TENTH, TENTH);
        match item.strip_prefix("rekordcraft_").and_then(stepped) {
            Some(("trim", by)) => step(&c.pregain, knob(by)),
            Some(("fader", by)) => step(&c.volume, by),
            Some(("auto_gain", by)) => self.auto_gain_step(i, knob(by)),
            Some(("tempo", by)) => {
                let by = c.rate_dir.get() * by.signum() * TEMPO_LARGE / (100.0 * c.rate_range.get().max(1e-6));
                e().set(&c.rate, (c.rate.get() + by).clamp(-1.0, 1.0));
            }
            _ => return self.more_deck_functions(i, item),
        }
        true
    }

    fn more_deck_functions(&mut self, i: usize, item: &str) -> bool {
        match item {
            "rekordcraft_grid_right_large" => self.key_grid(i, |s, k, _| an::shift_sections(s, k, 20.0)),
            "rekordcraft_grid_left_large" => self.key_grid(i, |s, k, _| an::shift_sections(s, k, -20.0)),
            "rekordcraft_grid_widen_large" | "rekordcraft_grid_narrow_large" => {
                let by = if item.contains("widen") { -0.1 } else { 0.1 };
                self.key_grid(i, |s, k, t| {
                    let bpm = s[k].bpm + by;
                    an::set_section_bpm(s, k, t, bpm)
                });
            }
            "rekordcraft_grid_tap" => {
                let now = self.ctx.input(|i| i.time);
                self.grid_edit(i, |app, pos, _| app.tap(now, pos));
            }
            "rekordcraft_grid_from" => self.grid_edit(i, |app, pos, a| {
                app.deck.grid_marker = Some(a.snap_to_beat(pos * 1000.0) / 1000.0);
            }),
            "rekordcraft_grid_whole" => self.grid_edit(i, |app, pos, a| {
                app.deck.grid_marker = None;
                if a.sections().len() > 1 {
                    app.grid_op(pos, |s, _, t| an::remove_sections_after(s, t));
                }
            }),
            "rekordcraft_grid_undo" => self.grid_edit(i, |app, _, _| app.grid_undo(false)),
            "rekordcraft_grid_redo" => self.grid_edit(i, |app, _, _| app.grid_undo(true)),
            "rekordcraft_grid_lock" => {
                if let Some(t) = self.perf.decks[i].track.and_then(|id| self.lib.track_mut(id)) {
                    t.grid_locked = !t.grid_locked;
                    self.save();
                }
            }
            "rekordcraft_auto_cue" => {
                let mut on = [1u8, 2, 3, 4].map(|n| self.auto_cue_setting(n).0);
                on[i] = !on[i];
                self.prefs.settings.auto_cue = Some(on);
                self.status = format!("Auto Cue of deck {}: {}", i + 1, if on[i] { "on" } else { "off" });
                self.save_prefs();
            }
            "rekordcraft_memory_panel" => {
                let d = &mut self.perf.decks[i];
                d.grid_tab = false;
                d.pad_mode = PadMode::MemoryCue;
            }
            _ => {
                if let Some(k) = number(item, "rekordcraft_memory_delete_", 10) {
                    if let Some(at) = self.memory_cues(i).get(k - 1).map(|c| c.time_ms) {
                        self.edit_memory_cue(i, |cues| cues.retain(|c| c.hot_cue != 0 || c.time_ms != at));
                    }
                } else if let Some(k) = number(item, "rekordcraft_memory_loop_", 10) {
                    if let Some(at) = self.memory_cues(i).get(k - 1).map(|c| c.time_ms) {
                        self.edit_memory_cue(i, |cues| rekordcraft_core::anlz::toggle_active_loop(cues, 0, at));
                    }
                } else if let Some(k) = number(item, "rekordcraft_hotcue_loop_", 16) {
                    let k = k as u32;
                    self.edit_memory_cue(i, |cues| {
                        if let Some(at) = cues.iter().find(|c| c.hot_cue == k).map(|c| c.time_ms) {
                            rekordcraft_core::anlz::toggle_active_loop(cues, k, at);
                        }
                    });
                } else {
                    return false;
                }
            }
        }
        true
    }

    /// GRID EDIT on deck `i`, unless its grid is locked or it has none.
    fn grid_edit(&mut self, i: usize, f: impl FnOnce(&mut App, f64, &an::Analysis)) {
        let d = &self.perf.decks[i];
        let pos = d.player.position_s();
        let Some(a) = d.track.filter(|_| d.player.is_ready()).and_then(|id| self.analysis_for(id)) else { return };
        self.swap_grid_state(i);
        if !self.grid_locked() {
            f(self, pos, &a);
        }
        self.swap_grid_state(i);
    }

    /// Functions of FX unit `n` (from 0); whether `item` is one.
    pub(super) fn fx_unit_key(&mut self, n: usize, item: &str) -> bool {
        let unit = &e().fx.units[n];
        if item.starts_with("group_") {
            // Decks and the sampler add up, the master goes alone.
            let Some(route) = unit.routes.iter().position(|c| c.key.item == item) else { return false };
            if route == 4 && self.external_mixer() {
                return true;
            }
            assign(unit, route);
            return true;
        }
        let opts = self.release_opts();
        let ctx = self.ctx.clone();
        // One for the master has settings and a tempo of its own.
        let at = if opts.one { 2 } else { n };
        let (kind, beat) = release_state(&ctx, at);
        match item {
            "rekordcraft_release_next" => ctx.data_mut(|d| d.insert_persisted(release_ids(at).0, (kind + 1) % RELEASE_FX.len())),
            "rekordcraft_release_up" => ctx.data_mut(|d| d.insert_persisted(release_ids(at).1, (beat + 1).min(RELEASE_BEATS.len() - 1))),
            "rekordcraft_release_down" => ctx.data_mut(|d| d.insert_persisted(release_ids(at).1, beat.saturating_sub(1))),
            "rekordcraft_release_fire" => {
                let beats = RELEASE_BEATS[beat];
                if opts.one {
                    let tap = ctx.data(|d| d.get_temp(release_tap_id())).unwrap_or_default();
                    release_fx_fire(&ctx, &[0, 1, 2, 3], kind, beats, tap, opts);
                } else {
                    release_fx_fire(&ctx, &release_decks(unit), kind, beats, unit.tap_bpm.get(), opts);
                }
            }
            _ => return false,
        }
        true
    }

    /// Functions of the sequencer; whether `item` is one.
    pub(super) fn sequencer_key(&mut self, item: &str) {
        match item {
            "play" => self.play_sequence(),
            "previous" => self.step_pattern(false),
            "next" => self.step_pattern(true),
            "record" => self.record_sequence(),
            "save" => self.save_sequence(),
            "delete" => self.delete_sequence(),
            "mute" | "erase" => {
                let mode = if item == "mute" { sampler::SlotMode::Mute } else { sampler::SlotMode::Erase };
                let s = &mut self.perf.sampler;
                s.mode = if s.mode == mode { sampler::SlotMode::Play } else { mode };
            }
            _ => {}
        }
    }

    /// Functions of the browser and the panels; whether `item` is one.
    pub(super) fn more_app_keys(&mut self, item: &str) -> bool {
        use crate::browser::Side;
        use crate::menubar::Cmd;
        use crate::sidebar::Section;
        let ctx = self.ctx.clone();
        match item {
            "layout_browse" => self.run_menu(&ctx, Cmd::PerfLayout(None)),
            "hide_pads" => self.toggle_pads(),
            "shortcuts" => self.toggle_shortcuts(),
            "full_screen" => self.run_menu(&ctx, Cmd::FullScreen),
            "auto_analysis_on" | "auto_analysis_off" => {
                self.prefs.settings.auto_analyze = item == "auto_analysis_on";
                self.status = format!("Auto Analysis: {}", if self.prefs.settings.auto_analyze { "on" } else { "off" });
                self.save_prefs();
            }
            "renumber" => self.run_menu(&ctx, Cmd::Renumber),
            "category_filter" => {
                self.prefs.category_filter ^= true;
                self.save_prefs();
            }
            "track_filter" => {
                self.prefs.track_filter ^= true;
                self.save_prefs();
            }
            "related" | "suggestion" => {
                self.prefs.sidebar_section = if item == "related" { Section::Related } else { Section::Suggestion };
                self.save_prefs();
            }
            "suggestion_panel" => self.toggle_side(Some(Side::Sampler)),
            "request_catalog" => self.show_palette(1),
            "tag_list_add" => {
                let ids = self.selected_tracks();
                self.add_to_tag_list(&ids);
            }
            "request_catalog_add" => {
                let ids = self.selected_tracks();
                self.add_to_request_catalog(&ids);
            }
            "sampler_quantize" => {
                self.prefs.perf_sampler_q ^= true;
                self.save_prefs();
            }
            "sampler_sync" => {
                self.prefs.perf_sampler_sync ^= true;
                self.save_prefs();
            }
            "sampler_master" => self.sampler_master(),
            _ => {
                if let Some(k) = number(item, "stem_fx_", 4) {
                    self.stem_part(0, k + 3);
                } else if let Some(k) = number(item, "cfx_", 4) {
                    let c = &e().cfx.channels[k - 1].enabled;
                    e().set(c, f64::from(!c.get_bool()));
                } else if let Some(k) = number(item, "shortcut_open_", 8) {
                    self.open_shortcut(k - 1);
                } else if let Some(k) = number(item, "shortcut_add_", 8) {
                    self.add_selected_to(self.shortcut_playlist(k - 1));
                } else if let Some(k) = number(item, "palette_bank_", 3) {
                    self.show_palette(k as u8 + 1);
                } else if let Some(id) = number(item, "palette_open_", 4).map(|k| self.palette_list(k - 1)) {
                    if let Some(id) = id {
                        self.set_view(crate::View::Playlist(id));
                    }
                } else if let Some(id) = number(item, "palette_add_", 4).map(|k| self.palette_list(k - 1)) {
                    self.add_selected_to(id);
                } else {
                    return false;
                }
            }
        }
        true
    }

    fn show_palette(&mut self, src: u8) {
        self.prefs.palette_src = src;
        self.prefs.show_palette = true;
        self.save_prefs();
    }

    /// The playlist on tab `k` of the palette's bank.
    fn palette_list(&self, k: usize) -> Option<u32> {
        let bank = usize::from(self.prefs.palette_src.clamp(2, 4)) * 4 - 8;
        let id = self.prefs.palette.get(bank + k).copied().flatten()?;
        self.lib.playlists.iter().any(|p| p.id == id && !p.is_folder).then_some(id)
    }

    /// The selected tracks, in the order of the list.
    fn selected_tracks(&self) -> Vec<u32> {
        self.visible_tracks().into_iter().filter(|id| self.selection.contains(id)).collect()
    }

    fn add_selected_to(&mut self, id: Option<u32>) {
        let ids = self.selected_tracks();
        if id.is_none() || ids.is_empty() || self.protected() {
            return;
        }
        let Some(p) = id.and_then(|id| self.lib.playlist_mut(id)).filter(|p| p.editable()) else { return };
        let n = ids.len();
        p.track_ids.extend(ids);
        self.status = format!("Added {n} track(s) to {}", p.name);
        self.save();
    }

    /// Start or pause recording, whichever is asked, if it is not so already.
    pub(super) fn recording_key(&mut self, on: bool) {
        if (self.perf.recorder.is_some() || self.perf.line.starting()) != on {
            self.toggle_recording();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::library::{Library, Track};

    fn near(c: &Control, to: f64) -> bool {
        (c.get_param() - to).abs() < 1e-6
    }

    #[test]
    fn knobs_and_faders_go_by_rekordboxs_steps() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let c = app.perf.decks[1].c();
        let x = &e().master.crossfader;
        for c in [&c.volume, &c.pregain, x] {
            e().controls.set_param(c, 0.5);
        }
        let run = |app: &mut App, item: &str| drop(app.run_key("[Channel2]", item));
        run(&mut app, "rekordcraft_fader_up_small");
        assert!(near(&c.volume, 0.53));
        run(&mut app, "rekordcraft_fader_down_medium");
        assert!(near(&c.volume, 0.43));
        run(&mut app, "rekordcraft_fader_down_large");
        assert!(near(&c.volume, 0.0), "no lower than the end");
        run(&mut app, "rekordcraft_trim_up_large");
        assert!(near(&c.pregain, 0.6));
        run(&mut app, "rekordcraft_trim_down_small");
        assert!(near(&c.pregain, 0.57));
        app.run_key("[Master]", "crossfader_down_small");
        assert!(near(x, 0.47));
        app.run_key("[Master]", "crossfader_up_large");
        assert!(near(x, 0.97));
        e().controls.reset(&c.rate);
        run(&mut app, "rekordcraft_tempo_up_large");
        assert!((c.rate.get() * c.rate_dir.get() * c.rate_range.get() - 0.02).abs() < 1e-6, "2 %: {}", c.rate.get());
        for c in [&c.volume, &c.pregain, x, &c.rate] {
            e().controls.reset(c);
        }
    }

    #[test]
    fn keys_work_the_fx_units() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let unit = &e().fx.units[1];
        let before: Vec<f64> = unit.routes.iter().map(|c| c.get()).collect();
        unit.routes.iter().for_each(|c| e().set(c, 0.0));
        let on = || (0..unit.routes.len()).filter(|r| unit.routes[*r].get_bool()).collect::<Vec<_>>();
        let g = "[EffectRack1_EffectUnit2]";
        app.run_key(g, "group_[Channel1]_enable");
        app.run_key(g, "group_[Sampler]_enable");
        assert_eq!(on(), [0, SAMPLER_ROUTE]);
        app.run_key(g, "group_[Master]_enable");
        assert_eq!(on(), [4], "the master goes alone");
        let m = &unit.slots[2].meta;
        let was = m.get();
        e().set(m, 0.5);
        app.run_key("[EffectRack1_EffectUnit2_Effect3]", "meta_down_small");
        assert!((m.get() - 0.49).abs() < 1e-6);
        e().set(m, was);
        assert_eq!(release_state(&app.ctx, 1), (0, 4));
        app.run_key(g, "rekordcraft_release_next");
        app.run_key(g, "rekordcraft_release_up");
        assert_eq!(release_state(&app.ctx, 1), (1, 5));
        app.run_key(g, "rekordcraft_release_next");
        app.run_key(g, "rekordcraft_release_next");
        assert_eq!(release_state(&app.ctx, 1), (0, 5));
        assert_eq!(release_state(&app.ctx, 0), (0, 4), "FX1 keeps its own");
        for (c, v) in unit.routes.iter().zip(before) {
            e().set(c, v);
        }
    }

    #[test]
    fn keys_work_loops_palettes_and_the_sequencer() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::test_app();
        app.lib = Library::open(dir.path()).unwrap();
        let looped = |hot, at| Cue { loop_end_ms: Some(at + 500), ..Cue::point(hot, at) };
        let cues = vec![looped(2, 9000), Cue::point(0, 1000), looped(0, 2000), Cue::point(0, 3000)];
        app.lib.tracks = vec![Track { id: 7, title: "One".into(), cues, ..Default::default() }, Track { id: 8, title: "Two".into(), ..Default::default() }];
        app.perf.decks[0].track = Some(7);
        let deck = |app: &mut App, item: &str| drop(app.run_key("[Channel1]", item));
        let active = |app: &App| app.lib.track(7).unwrap().cues.iter().filter(|c| c.active_loop).map(|c| c.time_ms).collect::<Vec<_>>();
        deck(&mut app, "rekordcraft_memory_loop_1");
        assert!(active(&app).is_empty(), "the first is no loop");
        deck(&mut app, "rekordcraft_memory_loop_2");
        assert_eq!(active(&app), [2000]);
        deck(&mut app, "rekordcraft_hotcue_loop_2");
        assert_eq!(active(&app), [9000]);
        deck(&mut app, "rekordcraft_memory_delete_1");
        assert_eq!(app.memory_cues(0).iter().map(|c| c.time_ms).collect::<Vec<_>>(), [2000, 3000]);
        deck(&mut app, "rekordcraft_grid_lock");
        assert!(app.lib.track(7).unwrap().grid_locked);

        // The selected tracks, to the second bank's third playlist.
        let list = app.lib.create_playlist("List");
        app.prefs.palette = vec![None; 12];
        app.prefs.palette[6] = Some(list);
        app.selection = [8].into_iter().collect();
        let run = |app: &mut App, item: &str| drop(app.run_key("[App]", item));
        run(&mut app, "palette_bank_1");
        run(&mut app, "palette_add_3");
        run(&mut app, "palette_bank_2");
        run(&mut app, "palette_add_3");
        run(&mut app, "palette_add_4");
        assert_eq!(app.lib.playlists.iter().find(|p| p.id == list).unwrap().track_ids, [8]);
        run(&mut app, "tag_list_add");
        assert_eq!(app.prefs.tag_list, [8]);
        run(&mut app, "palette_open_3");
        assert!(app.view == crate::View::Playlist(list));

        // A sequence is saved and deleted.
        app.prefs.perf_sampler_seqs.clear();
        app.prefs.perf_sampler_pattern = 1;
        app.load_pattern(1);
        app.run_key("[Sequencer]", "save");
        assert_eq!(app.prefs.perf_sampler_seqs.len(), 2);
        app.run_key("[Sequencer]", "mute");
        assert!(app.perf.sampler.mode == sampler::SlotMode::Mute);
        app.run_key("[Sequencer]", "mute");
        assert!(app.perf.sampler.mode == sampler::SlotMode::Play);
    }

    /// rekordbox's numbers for them.
    #[test]
    fn rekordboxs_commands_lead_to_them() {
        let to = |id| super::keymap::rekordbox_command(id).map(|(g, i)| g + &i).unwrap_or_default();
        assert_eq!(to(0xd21a), "[Channel3]rekordcraft_fader_down_large");
        assert_eq!(to(0xd005), "[Master]crossfader_up_large");
        assert_eq!(to(0xe110), "[EffectRack1_EffectUnit2_Effect2]meta_down_small");
        assert_eq!(to(0xe022), "[EffectRack1_EffectUnit1_Effect3]beats_down");
        assert_eq!(to(0xe109), "[EffectRack1_EffectUnit2_Effect3]next_effect");
        assert_eq!(to(0xe027), "[App]stem_fx_4");
        assert_eq!(to(0x33d9), "[Channel4]rekordcraft_hotcue_loop_8");
        assert_eq!(to(0x3130), "[Channel2]rekordcraft_memory_delete_2");
        assert_eq!(to(0xf048), "[Channel3]rekordcraft_sequence_load");
        assert_eq!(to(0xb127), "[App]palette_add_4");
    }
}
