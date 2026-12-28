//! Preferences › Controller › Deck to Others (rekordbox's manual, pp. 233–238), and what they do
//! to the PERFORMANCE decks. EXPORT's players keep the engine's own values.

use super::{card, check, note, radio, sub, toggle};
use crate::deck::dual::GAIN_DB;
use crate::App;
use eframe::egui::{self, Color32, RichText};
use rekordcraft_engine::control::{db2ratio, ratio2db, Control};

/// The Output Levels, in dB; 0 is NONE.
const LEVELS: [i8; 8] = [-21, -18, -15, -12, -9, -6, -3, 0];
const LEVELS_EXTERNAL: [i8; 8] = [-12, -9, -6, -3, 0, 3, 6, 9];
/// The channel fader curves: their names and the power the fader's gain is taken to.
const FADER_CURVES: [(&str, f64); 3] = [("Slow rise, then steep near the top", 2.0), ("Normal", 1.0), ("Steep rise near the bottom", 0.5)];

/// Vinyl Speed Adjust: the milliseconds between standing and normal speed at every 16th place of
/// its knobs (0–255), as rekordbox's; close to at once up to 11.
const VINYL_MS: [f64; 17] = [1.0, 10.0, 20.0, 40.0, 60.0, 110.0, 150.0, 240.0, 330.0, 510.0, 690.0, 1040.0, 1410.0, 2110.0, 2850.0, 4240.0, 5630.0];
/// AUTO BEAT LOOP: the button's loop in beats, 0 the length set on the deck.
const AUTO_LOOPS: [(u8, &str); 7] = [(0, "Loop for specified beats"), (1, "1 Beat Loop"), (2, "2 Beat Loop"), (4, "4 Beat Loop"), (8, "8 Beat Loop"), (16, "16 Beat Loop"), (32, "32 Beat Loop")];

/// A Vinyl Speed Adjust knob's time in milliseconds, 0 for at once.
fn vinyl_ms(knob: u8) -> f64 {
    if knob < 12 {
        return 0.0;
    }
    let (k, part) = (usize::from(knob / 16), f64::from(knob % 16) / 16.0);
    ((VINYL_MS[k] + (VINYL_MS[k + 1] - VINYL_MS[k]) * part) / 10.0).round() * 10.0
}

/// One kind of quantize: whether it is on, and its beat length, as the 1/`part` of a beat.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Beats {
    pub on: bool,
    pub part: u8,
}

impl Beats {
    const fn on(part: u8) -> Self {
        Beats { on: true, part }
    }

    /// In beats, 0 when off, as the engine has it.
    fn unit(self) -> f64 {
        if self.on {
            1.0 / f64::from(self.part.max(1))
        } else {
            0.0
        }
    }
}

/// QUANTIZE, for the decks whose Q is on.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct QuantizeSettings {
    /// Jump before reaching the next beat, rather than when it comes.
    pub at_once: bool,
    pub snap: Beats,
    pub hot_cue: Beats,
    /// LOOP/SAMPLER(LOOP).
    pub looping: Beats,
    pub reverse: Beats,
    pub sequencer: Beats,
    /// Q turns quantize on or off for all decks and the sampler.
    pub all_decks: bool,
}

impl Default for QuantizeSettings {
    fn default() -> Self {
        QuantizeSettings { at_once: true, snap: Beats::on(1), hot_cue: Beats::on(4), looping: Beats::on(1), reverse: Beats::on(1), sequencer: Beats::on(4), all_decks: false }
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ControllerSettings {
    /// Eject/Load Lock: nothing is loaded to a deck that plays.
    pub load_lock: bool,
    pub needle_lock: bool,
    /// Memory Cue Call Lock.
    pub memory_lock: bool,
    /// Load Setting: a loaded track starts at its first memory or hot cue.
    pub load_first_cue: bool,
    /// Vinyl Speed Adjust, Touch/Brake and Release/Start, of decks 1 and 3 and of 2 and 4.
    pub vinyl_brake: [u8; 2],
    pub vinyl_start: [u8; 2],
    /// JOG Rotation Speed: 45 rpm instead of 33⅓.
    pub jog_45: bool,
    /// The jog turned on a stopped deck and let go: back to the cue point.
    pub jog_return: bool,
    /// AUTO BEAT LOOP, a length of `AUTO_LOOPS`.
    pub auto_loop: u8,
    /// Continuous Playing.
    pub continuous: bool,
    /// Sync Type: BPM SYNC instead of BEAT SYNC.
    pub bpm_sync: bool,
    /// Allow BEAT/BPM SYNC with double/half BPM.
    pub sync_multiples: bool,
    pub auto_gain: bool,
    /// EQ/ISOLATOR: the isolator instead of the EQ.
    pub isolator: bool,
    /// EQ Type: DJM-900NXS instead of DJM-900NXS2.
    pub eq_nxs: bool,
    /// Channel Fader Curve, an index into `FADER_CURVES`.
    pub fader_curve: u8,
    /// CROSSFADER Curve: 0 a smooth mix … 100 a cut.
    pub crossfader_curve: u8,
    /// Output Level of the decks in dB.
    pub output_level: i8,
    /// The same for Mixer Mode External.
    pub output_level_external: i8,
    /// RELEASE FX, Unit Number: one, for the master, instead of two.
    pub release_one: bool,
    /// Apply RELEASE FX on CFX.
    pub release_cfx: bool,
    /// Enable MERGE FX.
    pub merge_fx: bool,
    /// Stop playing the operating deck after MERGE FX finishes.
    pub merge_stop: bool,
    pub quantize: QuantizeSettings,
    /// Ableton Link: Start Stop Sync, and the small window shown as Link is turned on.
    pub link_start_stop: bool,
    pub link_panel: bool,
}

impl Default for ControllerSettings {
    fn default() -> Self {
        ControllerSettings {
            load_lock: false,
            needle_lock: false,
            memory_lock: false,
            load_first_cue: false,
            vinyl_brake: [0; 2],
            vinyl_start: [0; 2],
            jog_45: false,
            jog_return: true,
            auto_loop: 0,
            continuous: false,
            bpm_sync: false,
            sync_multiples: true,
            auto_gain: false,
            isolator: false,
            eq_nxs: false,
            fader_curve: 1,
            crossfader_curve: 0,
            output_level: 0,
            output_level_external: 0,
            release_one: false,
            release_cfx: false,
            merge_fx: false,
            merge_stop: false,
            quantize: Default::default(),
            link_start_stop: false,
            link_panel: false,
        }
    }
}

impl ControllerSettings {
    pub(super) fn reset_deck(&mut self) {
        let d = Self::default();
        *self = ControllerSettings { auto_gain: self.auto_gain, isolator: self.isolator, eq_nxs: self.eq_nxs, fader_curve: self.fader_curve, crossfader_curve: self.crossfader_curve, output_level: self.output_level, release_one: self.release_one, release_cfx: self.release_cfx, merge_fx: self.merge_fx, merge_stop: self.merge_stop, quantize: self.quantize.clone(), ..d };
    }

    pub(super) fn reset_mixer(&mut self) {
        let d = Self::default();
        (self.isolator, self.eq_nxs) = (d.isolator, d.eq_nxs);
        (self.auto_gain, self.fader_curve, self.crossfader_curve) = (d.auto_gain, d.fader_curve, d.crossfader_curve);
        (self.output_level, self.output_level_external) = (d.output_level, d.output_level_external);
    }

    pub(super) fn reset_effect(&mut self) {
        let d = Self::default();
        (self.release_one, self.release_cfx, self.merge_fx, self.merge_stop) = (d.release_one, d.release_cfx, d.merge_fx, d.merge_stop);
    }
}

/// The engine's crossfader slope (Mixxx's `xFaderCurve`, 1 … 1000) for a curve of 0–100.
fn crossfader_slope(curve: u8) -> f64 {
    1000f64.powf(f64::from(curve.min(100)) / 100.0)
}

fn e() -> &'static rekordcraft_engine::Engine {
    crate::audio::engine()
}

fn set(c: &Control, v: f64) {
    if c.get() != v {
        e().set(c, v);
    }
}

impl App {
    pub(super) fn page_controller_deck(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("These are for the decks of PERFORMANCE mode; Auto Cue is for EXPORT's players too.").size(12.0).color(Color32::from_gray(0xa8)));
        let c = &mut self.prefs.settings.controller;
        for (title, value) in [("Eject/Load Lock", &mut c.load_lock), ("Needle Lock", &mut c.needle_lock), ("Memory Cue Call Lock", &mut c.memory_lock)] {
            card(ui, title, |ui| {
                radio(ui, value, false, "Unlock");
                radio(ui, value, true, "Lock while a track is playing");
            });
        }
        card(ui, "Load", |ui| {
            sub(ui, "Load Setting");
            check(ui, &mut c.load_first_cue, "Playback starts at Memory/Hot Cue nearest to the beginning of the track");
            note(ui, "A track without cues is cued as Auto Cue says.");
        });
        self.card_auto_cue(ui);
        let s = &mut self.prefs.settings;
        let c = &mut s.controller;
        card(ui, "Vinyl Speed Adjust", |ui| {
            for (title, knobs, about) in [
                ("Touch/Brake", &mut c.vinyl_brake, "How long the deck takes to stop when PLAY/PAUSE is pressed or the top of the jog is touched"),
                ("Release/Start", &mut c.vinyl_start, "How long it takes to get up to speed when PLAY/PAUSE is pressed or the jog is let go"),
            ] {
                sub(ui, title);
                for (name, v) in ["Deck1,3", "Deck2,4"].into_iter().zip(knobs) {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.label(name);
                        ui.spacing_mut().slider_width = 220.0;
                        ui.add(egui::Slider::new(v, 0..=255).show_value(false)).on_hover_text(about);
                        let ms = vinyl_ms(*v);
                        ui.label(RichText::new(if ms > 0.0 { format!("{:.2} s", ms / 1000.0) } else { "at once".into() }).size(12.0).color(Color32::from_gray(0x90)));
                    });
                }
            }
            note(ui, "A deck in BEAT SYNC with another one starts at once, to come in on the beat.");
        });
        card(ui, "JOG", |ui| {
            sub(ui, "JOG Rotation Speed");
            radio(ui, &mut c.jog_45, false, "33rpm");
            radio(ui, &mut c.jog_45, true, "45rpm");
            check(ui, &mut c.jog_return, "After turning on the cue button and spinning the jog,\nthe track returns to the cue point and pause.");
        });
        card(ui, "Continuous Playing", |ui| {
            check(ui, &mut c.continuous, "Automatically load tracks in a list and have them play continuously one after another");
            note(ui, "When a track ends, its deck loads and plays the next one of the list it was loaded from.");
        });
        card(ui, "BEAT/BPM SYNC", |ui| {
            sub(ui, "Sync Type");
            radio(ui, &mut c.bpm_sync, false, "BEAT SYNC");
            radio(ui, &mut c.bpm_sync, true, "BPM SYNC");
            check(ui, &mut c.sync_multiples, "Allow BEAT/BPM SYNC with double/half BPM");
        });
        card(ui, "HOT CUE", |ui| {
            toggle(ui, &mut s.smart_cue, "Overwrite the current Cue with a Hot Cue (Smart Cue)");
            toggle(ui, &mut s.gate_cue, "Gate playback during Pause (Gate Cue)");
        });
        let c = &mut s.controller;
        card(ui, "AUTO BEAT LOOP", |ui| {
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                let name = |beats: u8| AUTO_LOOPS.iter().find(|l| l.0 == beats).map_or("", |l| l.1);
                egui::ComboBox::from_id_salt("auto_beat_loop").width(200.0).selected_text(name(c.auto_loop)).show_ui(ui, |ui| {
                    for (beats, name) in AUTO_LOOPS {
                        ui.selectable_value(&mut c.auto_loop, beats, name);
                    }
                });
            });
            note(ui, "The loop of the controller's auto beat loop button. For specified beats is the length shown on the deck.");
        });
    }

    /// Auto Cue, which follows rekordbox's own setting until one is chosen here.
    fn card_auto_cue(&mut self, ui: &mut egui::Ui) {
        let mut on = [1u8, 2, 3, 4].map(|n| self.auto_cue_setting(n).0);
        let mut level = self.auto_cue_setting(1).1;
        let (on0, level0) = (on, level);
        card(ui, "Auto Cue", |ui| {
            ui.label(RichText::new("When a track is loaded, the cue point is set where the sound starts (or at the first memory cue with MEMORY); off, it is the start of the track. Until changed here, rekordbox's own setting is used.").size(12.0).color(Color32::from_gray(0xa8)));
            ui.horizontal(|ui| {
                for (i, o) in on.iter_mut().enumerate() {
                    ui.checkbox(o, format!("Deck {}", i + 1));
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Auto Cue Level");
                for (i, db) in rekordcraft_core::rbbrowse::AUTO_CUE_LEVELS.iter().enumerate() {
                    ui.radio_value(&mut level, i as u8, format!("{db}dB"));
                }
                ui.radio_value(&mut level, rekordcraft_core::rbbrowse::AUTO_CUE_MEMORY, "MEMORY");
            });
        });
        if on != on0 {
            self.prefs.settings.auto_cue = Some(on);
        }
        if level != level0 {
            self.prefs.settings.auto_cue_level = Some(level);
        }
    }

    pub(super) fn page_controller_mixer(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("These are for the decks of PERFORMANCE mode.").size(12.0).color(Color32::from_gray(0xa8)));
        let external = self.prefs.settings.external_mixer;
        let c = &mut self.prefs.settings.controller;
        card(ui, "Auto Gain", |ui| {
            radio(ui, &mut c.auto_gain, true, "Enable");
            radio(ui, &mut c.auto_gain, false, "Disable");
            note(ui, "Brings the tracks loaded to the decks to the same volume. The knob on GRID EDIT changes a track's gain.");
        });
        card(ui, "EQ/ISOLATOR", |ui| {
            radio(ui, &mut c.isolator, false, "EQ");
            radio(ui, &mut c.isolator, true, "ISOLATOR");
            note(ui, "What HIGH, MID and LOW do. EQ: from -26 to +6 dB. ISOLATOR: from silence to +6 dB, each band on its own.");
            let eq = !c.isolator;
            ui.add_enabled_ui(eq, |ui| {
                sub(ui, "EQ Type");
                radio(ui, &mut c.eq_nxs, true, "DJM-900NXS");
                radio(ui, &mut c.eq_nxs, false, "DJM-900NXS2");
            });
        });
        card(ui, "Channel Fader Curve", |ui| {
            for (k, (name, _)) in FADER_CURVES.iter().enumerate() {
                radio(ui, &mut c.fader_curve, k as u8, name);
            }
        });
        card(ui, "CROSSFADER Curve", |ui| {
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label("Smooth");
                ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(60.0);
                ui.add(egui::Slider::new(&mut c.crossfader_curve, 0..=100).show_value(false));
                ui.label("Cut");
            });
        });
        card(ui, "Output Level", |ui| {
            // Each Mixer Mode has its own.
            let (levels, level) = if external { (LEVELS_EXTERNAL, &mut c.output_level_external) } else { (LEVELS, &mut c.output_level) };
            for db in levels {
                radio(ui, level, db, &if db == 0 { "NONE".into() } else { format!("{db:+} dB") });
            }
            note(ui, "Lower it if the limiter works a lot with several decks or effects on.");
        });
        let m = &mut self.prefs.settings.mic;
        card(ui, "Microphone Input", |ui| {
            sub(ui, "Talkover Mode");
            radio(ui, &mut m.advanced, true, "Advanced");
            radio(ui, &mut m.advanced, false, "Normal");
            note(ui, "How TALKOVER lowers the other sound while someone speaks. Advanced: only its middle range. Normal: all of it.");
            sub(ui, "Talkover Level");
            for db in rekordcraft_engine::mic::TALKOVER_DB {
                radio(ui, &mut m.talkover_db, db, &format!("{db} dB"));
            }
        });
    }

    pub(super) fn page_controller_sampler(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.prefs.settings.sampler;
        card(ui, "SLOT", |ui| {
            radio(ui, &mut s.sixteen, false, "8");
            radio(ui, &mut s.sixteen, true, "16");
            note(ui, "With 16, the pads of decks 1 and 3 have slots 1–8 and those of decks 2 and 4 slots 9–16.");
            check(ui, &mut s.slot_lock, "Do not overwrite the loaded Slot");
            note(ui, "Tracks and captures then go into empty slots only.");
        });
        card(ui, "Capture", |ui| {
            sub(ui, "Location of Files");
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                let folder = s.capture_dir();
                let path = folder.display().to_string();
                let w = (ui.available_width() - 90.0).max(0.0);
                ui.add_sized([w, 22.0], egui::Label::new(RichText::new(&path).monospace().size(11.5)).truncate()).on_hover_text(&path);
                if ui.button("Browse").clicked() {
                    if let Some(folder) = rfd::FileDialog::new().set_directory(folder).pick_folder() {
                        s.folder = Some(folder);
                    }
                }
            });
            sub(ui, "Location of a Bank for Slicer Capture");
            ui.horizontal(|ui| {
                ui.add_space(30.0);
                egui::ComboBox::from_id_salt("slicer_bank").width(120.0).selected_text(format!("Bank {}", s.slicer_bank)).show_ui(ui, |ui| {
                    for bank in 1..=4 {
                        ui.selectable_value(&mut s.slicer_bank, bank, format!("Bank {bank}"));
                    }
                });
            });
            note(ui, "For SlicerCapture on a controller or a key: the eight slices of SLICER go to the deck's half of this bank.");
            check(ui, &mut s.loop_to_empty, "Capture the loop in an empty slot");
            note(ui, "During loop playback, by its pad on the controller or a click on the slot.");
        });
        card(ui, "Auto Panel Mode", |ui| {
            check(ui, &mut s.auto_panel, "Show the sampler deck when the controller's SAMPLER button is pressed");
            note(ui, "Another pad mode on the controller hides it again.");
        });
        card(ui, "SEQUENCER", |ui| {
            sub(ui, "Sequence Load");
            check(ui, &mut s.sequence_play, "Load the sequence and automatically play.");
            note(ui, "The whole sequence plays as a loop on the deck it is dropped on.");
        });
    }

    pub(super) fn page_controller_effect(&mut self, ui: &mut egui::Ui) {
        let c = &mut self.prefs.settings.controller;
        card(ui, "RELEASE FX", |ui| {
            sub(ui, "Unit Number");
            radio(ui, &mut c.release_one, true, "1");
            radio(ui, &mut c.release_one, false, "2");
            note(ui, "1: one RELEASE FX for the whole mix, right of FX2. 2: one each in FX1 and FX2, for their decks.");
            check(ui, &mut c.release_cfx, "Apply RELEASE FX on CFX");
            note(ui, "RELEASE FX then turns SOUND COLOR FX off too.");
        });
        card(ui, "MERGE FX", |ui| {
            check(ui, &mut c.merge_fx, "Enable MERGE FX");
            note(ui, "Shows the MFX panel under the effects of PERFORMANCE mode.");
            check(ui, &mut c.merge_stop, "Stop playing the operating deck after MERGE FX finishes");
        });
    }

    pub(super) fn page_controller_mpl(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.prefs.settings.mpl;
        card(ui, "MIX POINT LINK", |ui| {
            check(ui, &mut s.enable, "Enable MIX POINT LINK Function");
            note(ui, "Its panel is the second icon of the top bar in PERFORMANCE mode, with the horizontal layouts.");
        });
        ui.add_enabled_ui(s.enable, |ui| {
            card(ui, "MIX IN/MIX OUT", |ui| {
                sub(ui, "Default MIX POINT Setting");
                radio(ui, &mut s.default_in, true, "MIX IN");
                radio(ui, &mut s.default_in, false, "MIX OUT");
                check(ui, &mut s.auto_switch, "Automatically switches between MIX IN/MIX OUT");
                note(ui, "After a click on the waveform has set one point, the next click sets the other.");
            });
            card(ui, "Time scale", |ui| {
                check(ui, &mut s.time, "Display time");
            });
            card(ui, "Grids display", |ui| {
                check(ui, &mut s.grid, "Display grids");
                check(ui, &mut s.grid_near, "Display only when waveform is enlarged");
            });
            card(ui, "Automatic BEAT/BPM SYNC Setting", |ui| {
                check(ui, &mut s.bpm_sync, "Automatically changes the BEAT/BPM SYNC setting");
                note(ui, "With BEAT SYNC on, linking a track without a constant BPM switches the Sync Type to BPM SYNC.");
            });
            card(ui, "Zoom range", |ui| {
                check(ui, &mut s.zoom_limit, "Automatically limits the zoom out range");
                note(ui, "The wheel over the tracks' lines zooms; it stops when the whole tracks are in view.");
            });
        });
    }

    pub(super) fn page_controller_others(&mut self, ui: &mut egui::Ui) {
        let q = &mut self.prefs.settings.controller.quantize;
        card(ui, "QUANTIZE", |ui| {
            ui.label(RichText::new("These are for the decks of PERFORMANCE mode whose Q is on.").size(12.0).color(Color32::from_gray(0xa8)));
            sub(ui, "Mode");
            check(ui, &mut q.at_once, "Jump before reaching the next beat.");
            note(ui, "On, a hot cue or a loop called while playing jumps at once and lands in time. Off, the deck plays on and jumps to the point when it reaches the next beat. HOT CUE and LOOP/SAMPLER(LOOP) below set the beat length.");
            sub(ui, "Type");
            for (name, beats, finest, about) in [
                ("SNAP", &mut q.snap, 16, "Where cues, hot cues and loop points are set"),
                ("HOT CUE", &mut q.hot_cue, 16, "Calling a hot cue while playing"),
                ("LOOP/SAMPLER(LOOP)", &mut q.looping, 16, "RELOOP, hot cue loops, the start of a beat loop, and the sampler's Loop slots"),
                ("REVERSE", &mut q.reverse, 16, "Turning REVERSE on waits for the beat"),
                ("SEQUENCER", &mut q.sequencer, 32, "Hits recorded by the sampler's sequencer"),
            ] {
                let row = ui.horizontal(|ui| {
                    let left = ui.cursor().left();
                    toggle(ui, &mut beats.on, name);
                    ui.add_space((left + 250.0 - ui.cursor().left()).max(0.0));
                    let on = beats.on;
                    ui.add_enabled_ui(on, |ui| {
                        egui::ComboBox::from_id_salt(name).width(70.0).selected_text(format!("1/{}", beats.part)).show_ui(ui, |ui| {
                            for part in [32, 16, 8, 4, 2, 1].into_iter().filter(|p| *p <= finest) {
                                ui.selectable_value(&mut beats.part, part, format!("1/{part}"));
                            }
                        });
                    });
                    ui.label(RichText::new("beat").size(12.0).color(Color32::from_gray(0x90)));
                });
                row.response.on_hover_text(about);
            }
            sub(ui, "Setting");
            radio(ui, &mut q.all_decks, true, "All Decks");
            radio(ui, &mut q.all_decks, false, "Each Deck / Sampler Deck");
            note(ui, "Whether a deck's or the sampler's Q is for all of them or for itself.");
        });
        let s = &mut self.prefs.settings.controller;
        card(ui, "Ableton Link", |ui| {
            check(ui, &mut s.link_start_stop, "Enable Start Stop Sync.");
            note(ui, "The decks and the sampler sequence that are on LINK start and stop together, with the other apps on Ableton Link that have it on too.");
            check(ui, &mut s.link_panel, "Show the Ableton Link subscreen when Ableton Link is enabled.");
            note(ui, "LINK in the top bar of PERFORMANCE turns Ableton Link on; a right-click on it shows or hides the subscreen.");
        });
    }

    /// All Decks: a Q turned on or off, on the screen, a key or a controller, is for every deck
    /// and the sampler.
    fn quantize_together(&mut self) {
        if !(self.performance() && self.prefs.settings.controller.quantize.all_decks) {
            self.perf.quantize_was = None;
            return;
        }
        let decks = [1, 2, 3, 4].map(|n| &e().deck(rekordcraft_engine::Channel::Deck(n)).quantize);
        let sampler = self.prefs.perf_sampler_q;
        let now = [decks[0].get_bool(), decks[1].get_bool(), decks[2].get_bool(), decks[3].get_bool(), sampler];
        let changed = self.perf.quantize_was.and_then(|was| (0..now.len()).find(|&k| was[k] != now[k]));
        self.perf.quantize_was = Some(now);
        let Some(on) = changed.map(|k| now[k]) else { return };
        for c in decks {
            set(c, f64::from(u8::from(on)));
        }
        self.perf.quantize_was = Some([on; 5]);
        if sampler != on {
            self.prefs.perf_sampler_q = on;
            self.save_prefs();
        }
    }

    /// Per frame, whatever the mode: these settings in the engine for the PERFORMANCE decks, its
    /// own values for EXPORT's players.
    pub(crate) fn sync_controller_prefs(&mut self) {
        // Not running yet: nothing to set, and the engine is not started for it.
        if !crate::audio::engine_running() {
            return;
        }
        if self.external_mixer() && self.automix_on() {
            self.automix_stop();
        }
        let neutral = ControllerSettings::default();
        let c = if self.performance() { &self.prefs.settings.controller } else { &neutral };
        let external = self.external_mixer();
        let st = &self.prefs.settings;
        if external != e().is_external() || external && self.perf.external_pairs != st.external_pairs {
            self.perf.external_pairs = st.external_pairs;
            e().set_external(external.then_some(&st.external_pairs));
        }
        if external {
            // The whole mix is not made here: no effects on it.
            for u in &e().fx.units {
                set(&u.routes[4], 0.0);
            }
        }
        // Only when it changes here: a controller's booth knob sets it as well.
        if self.perf.booth_level != Some(st.booth_level) {
            self.perf.booth_level = Some(st.booth_level);
            e().set(&e().master.booth_gain, db2ratio(f64::from(st.booth_level)));
        }
        let m = &e().master;
        let mfx = &e().merge;
        let merge = c.merge_fx && !external;
        if merge && !mfx.on.get_bool() {
            // Its samples are drawn the first time.
            std::thread::spawn(rekordcraft_engine::merge::kit);
        }
        set(&mfx.on, f64::from(u8::from(merge)));
        set(&mfx.stop_deck, f64::from(u8::from(c.merge_stop)));
        set(&m.bpm_sync, f64::from(u8::from(c.bpm_sync)));
        // DUAL PLAYER's HIGH, MID and LOW switch their bands off.
        let eq = if !self.performance() || c.isolator { 0.0 } else if c.eq_nxs { 1.0 } else { 2.0 };
        set(&e().deck(rekordcraft_engine::Channel::Deck(1)).eq_mode, eq);
        set(&m.sampler_slots, self.prefs.settings.sampler.slots() as f64);
        set(&m.sync_multiples, f64::from(u8::from(c.sync_multiples)));
        set(&m.fader_curve, FADER_CURVES.get(usize::from(c.fader_curve)).map_or(1.0, |f| f.1));
        let level = if external { c.output_level_external.clamp(-12, 9) } else { c.output_level.clamp(-21, 0) };
        set(&m.deck_level, db2ratio(f64::from(level)));
        let (q, s) = (&m.quantize, &c.quantize);
        set(&q.wait, f64::from(u8::from(!s.at_once)));
        for (c, beats) in [(&q.snap, s.snap), (&q.hotcue, s.hot_cue), (&q.looping, s.looping), (&q.reverse, s.reverse), (&q.sequencer, s.sequencer)] {
            set(c, beats.unit());
        }
        // Only when it changes here: a controller with a curve knob sets it as well.
        if self.perf.crossfader_curve != c.crossfader_curve {
            self.perf.crossfader_curve = c.crossfader_curve;
            e().set(&m.xfader_curve, crossfader_slope(c.crossfader_curve));
        }
        for n in 1..=4 {
            let d = e().deck(rekordcraft_engine::Channel::Deck(n));
            let side = usize::from(n - 1) % 2;
            set(&d.needle_lock, f64::from(u8::from(c.needle_lock)));
            set(&d.vinyl_brake, vinyl_ms(c.vinyl_brake[side]));
            set(&d.vinyl_start, vinyl_ms(c.vinyl_start[side]));
            set(&d.p.jog_45, f64::from(u8::from(c.jog_45)));
            set(&d.p.jog_return, f64::from(u8::from(c.jog_return)));
            set(&d.auto_loop_beats, f64::from(c.auto_loop));
            // The waveform runs out with the sound.
            if d.gliding.get_bool() {
                self.ctx.request_repaint();
            }
        }
        self.quantize_together();
    }

    /// Continuous Playing: the deck's track ended on its own, so the next one of its list plays.
    pub(crate) fn continuous_tick(&mut self, i: usize) {
        let on = self.prefs.settings.controller.continuous;
        let d = &mut self.perf.decks[i];
        let playing = d.player.is_ready() && d.player.is_playing();
        let stopped = std::mem::replace(&mut d.was_playing, playing) && !playing;
        // Automix loads its two decks itself.
        let on = on && !(i < 2 && self.automix_on());
        let d = &self.perf.decks[i];
        // A sample put there by a pad is not one of a list.
        if on && stopped && !d.scratch.on_deck() && d.player.is_ready() && d.c().end_of_track.get_bool() {
            self.play_next(i);
        }
    }

    /// Continuous Playing goes on while the window is hidden, when no frame is drawn. True when
    /// this is to be called again soon.
    pub(crate) fn continuous_hidden(&mut self, hidden: bool) -> bool {
        if !hidden || !self.performance() || !(self.prefs.settings.controller.continuous || self.automix_on()) || !crate::audio::engine_running() {
            self.perf.hidden_tick = None;
            return false;
        }
        let now = std::time::Instant::now();
        let dt = self.perf.hidden_tick.replace(now).map_or(0.0, |t| (now - t).as_secs_f64().min(1.0));
        self.perf_decks_tick(dt);
        self.automix_on() || self.perf.decks.iter().any(|d| d.player.is_playing() || d.player.is_loading() || d.autoplay)
    }

    /// Load and play the track after the one on the deck (index `i`) in the list it was loaded
    /// from, else in the list on screen; nothing after the last one.
    pub(crate) fn play_next(&mut self, i: usize) {
        let Some(id) = self.perf.decks[i].track else { return };
        let mut list = std::mem::take(&mut self.perf.decks[i].list);
        if !list.contains(&id) {
            list = self.visible_tracks();
        }
        let Some(at) = list.iter().position(|x| *x == id) else { return };
        let focus = self.list_focus;
        // A track deleted since then is passed over.
        for next in &list[at + 1..] {
            if self.perf_load(i as u8 + 1, *next) {
                self.perf.decks[i].autoplay = true;
                break;
            }
        }
        self.list_focus = focus;
        self.perf.decks[i].list = list;
    }

    /// Auto Gain: the deck's (index `i`) level follows its track.
    pub(crate) fn auto_gain_tick(&mut self, i: usize) {
        let track = self.perf.decks[i].track.filter(|_| self.prefs.settings.controller.auto_gain);
        let Some(id) = track else {
            let d = &mut self.perf.decks[i];
            if d.gain_set.take().is_some() {
                e().controls.reset(&d.c().auto_gain);
            }
            return;
        };
        let mut asked = self.perf.decks[i].gain_asked;
        let db = self.track_gain(id, &mut asked);
        let d = &mut self.perf.decks[i];
        d.gain_asked = asked;
        if d.gain_set != Some((id, db)) {
            d.gain_set = Some((id, db));
            e().set(&d.c().auto_gain, db2ratio(f64::from(db)));
        }
    }

    /// Deck `i`'s Auto Gain by a step of its knob, kept with the track.
    pub(crate) fn auto_gain_step(&mut self, i: usize, by: f64) {
        let d = &self.perf.decks[i];
        let Some(id) = d.track.filter(|_| self.prefs.settings.controller.auto_gain && d.player.is_ready()) else { return };
        let c = &d.c().auto_gain;
        crate::audio::engine().controls.set_param(c, (c.get_param() + by).clamp(0.0, 1.0));
        let now = (ratio2db(c.get()) as f32).clamp(-GAIN_DB, GAIN_DB);
        if let Some(t) = self.lib.track_mut(id) {
            t.auto_gain = Some(now);
        }
        self.perf.decks[i].gain_set = Some((id, now));
        self.save();
    }

    /// GRID EDIT's Auto Gain knob of the deck (index `i`): the gain is kept with the track.
    pub(crate) fn auto_gain_knob(&mut self, ui: &mut egui::Ui, i: usize, center: egui::Pos2, r: f32) {
        let on = self.prefs.settings.controller.auto_gain;
        let track = self.perf.decks[i].track.filter(|_| on && self.perf.decks[i].player.is_ready());
        let c = self.perf.decks[i].c();
        let db = |c: &Control| (ratio2db(c.get()) as f32).clamp(-GAIN_DB, GAIN_DB);
        let before = db(&c.auto_gain);
        let tip = if on { format!("Auto Gain: {before:+.1} dB, kept with the track.\nDrag up or down; double-click: back to the analysed level.") } else { "Auto Gain is off (Preferences › Controller › Mixer)".into() };
        ui.add_enabled_ui(track.is_some(), |ui| crate::perform::knob(ui, center, r, &c.auto_gain, &tip));
        let Some(id) = track else { return };
        let over = ui.rect_contains_pointer(egui::Rect::from_center_size(center, egui::Vec2::splat(r * 2.0 + 4.0)));
        let now = db(&c.auto_gain);
        if over && ui.input(|inp| inp.pointer.button_double_clicked(egui::PointerButton::Primary)) {
            if let Some(t) = self.lib.track_mut(id) {
                t.auto_gain = None;
            }
            self.perf.decks[i].gain_set = None;
            self.perf.decks[i].gain_unsaved = true;
        } else if (now - before).abs() > 1e-4 {
            if let Some(t) = self.lib.track_mut(id) {
                t.auto_gain = Some(now);
            }
            self.perf.decks[i].gain_set = Some((id, now));
            self.perf.decks[i].gain_unsaved = true;
        }
        if self.perf.decks[i].gain_unsaved && !ui.input(|inp| inp.pointer.primary_down()) {
            self.perf.decks[i].gain_unsaved = false;
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rekordcraft_core::analysis::{self as an, Analysis};
    use rekordcraft_core::anlz::Cue;
    use rekordcraft_core::library::{Library, Track};

    fn frame(app: &mut App, ctx: &egui::Context) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0));
        app.sync_controller_prefs();
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.perf_tick(ui)).textures_delta.clear();
    }

    fn until(app: &mut App, ctx: &egui::Context, what: &str, done: impl Fn(&App) -> bool) {
        for _ in 0..800 {
            frame(app, ctx);
            if done(app) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never: {what}");
    }

    /// Three short tracks; the first has a hot cue at 0.5 s and a memory cue at 1 s.
    fn app(dir: &std::path::Path) -> (App, egui::Context, [u32; 3]) {
        let mut app = App::test_app();
        app.lib = Library::open(dir).unwrap();
        app.prefs.settings.auto_cue = Some([false; 4]);
        let ids = [("A", -4.0), ("B", 2.0), ("C", 0.0)].map(|(name, gain)| {
            let path = crate::audio::write_wav(dir, &format!("{name}.wav"), 44_100, &vec![0.1; 2 * 44_100 * 3]).unwrap();
            let cues = if name == "A" { vec![Cue::point(1, 500), Cue::point(0, 1000)] } else { Vec::new() };
            let id = app.lib.add_track(Track { path, title: name.into(), bpm: 120.0, analyzed: true, cues, ..Default::default() });
            let a = Analysis { bpm: 120.0, duration_s: 3.0, auto_gain: Some(gain), three_band: vec![1; 9000], wave: an::WAVE, ..Default::default() };
            app.lib.store_analysis(id, &a).unwrap();
            id
        });
        (app, egui::Context::default(), ids)
    }

    /// Play deck 1, then have its track end, as the audio thread (not there in tests) says it.
    fn play_out(app: &mut App, ctx: &egui::Context) {
        app.perf.decks[0].player.set_playing(true);
        frame(app, ctx);
        let c = app.perf.decks[0].c();
        c.end_of_track.publish(1.0);
        c.play.publish(0.0);
        frame(app, ctx);
        c.end_of_track.publish(0.0);
    }

    fn done(mut app: App) {
        app.prefs.settings.controller = Default::default();
        app.sync_controller_prefs();
        for i in 0..4 {
            app.auto_gain_tick(i);
            app.perf.decks[i].player.unload();
            // The engine is shared by the tests: a deck left playing makes the preview refuse.
            app.perf.decks[i].c().play.publish(0.0);
        }
    }

    #[test]
    fn locks_hold_only_a_playing_deck() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, ids) = app(dir.path());
        app.prefs.settings.controller = ControllerSettings { load_lock: true, memory_lock: true, load_first_cue: true, ..Default::default() };
        assert!(app.perf_load(1, ids[0]));
        until(&mut app, &ctx, "at the first cue", |a| (a.perf.decks[0].player.position_s() - 0.5).abs() < 0.01);
        let memory = Cue::point(0, 1000);
        app.call_memory_cue(0, &memory);
        assert!((app.perf.decks[0].player.position_s() - 1.0).abs() < 0.01, "called while stopped");
        app.perf.decks[0].player.seek(0.0);
        app.perf.decks[0].player.set_playing(true);
        app.call_memory_cue(0, &memory);
        assert!(app.perf.decks[0].player.position_s() < 0.8, "not called while playing");
        assert!(!app.perf_load(1, ids[1]) && app.perf.decks[0].track == Some(ids[0]));
        // A controller's load and play: from the cue, once the track is decoded.
        app.controller_load(2, ids[0], true);
        until(&mut app, &ctx, "deck 2 plays", |a| a.perf.decks[1].player.is_playing());
        assert!((app.perf.decks[1].player.position_s() - 0.5).abs() < 0.2);
        app.prefs.settings.controller.load_lock = false;
        assert!(app.perf_load(1, ids[1]) && app.perf.decks[0].track == Some(ids[1]));
        done(app);
    }

    #[test]
    fn continuous_playing_goes_through_the_list_and_stops_at_its_end() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, ids) = app(dir.path());
        app.prefs.settings.controller = ControllerSettings { continuous: true, load_first_cue: true, ..Default::default() };
        let list = app.visible_tracks();
        let (last, before) = (list[2], list[1]);
        // The file of the middle one does not open: it is passed over.
        std::fs::remove_file(&app.lib.track(before).unwrap().path).unwrap();
        assert!(list.iter().all(|id| ids.contains(id)));
        app.perf_load(1, list[0]);
        until(&mut app, &ctx, "loaded", |a| a.perf.decks[0].player.is_ready());
        app.search = "not this list any more".into();
        play_out(&mut app, &ctx);
        until(&mut app, &ctx, "the last one plays", |a| a.perf.decks[0].track == Some(last) && a.perf.decks[0].player.is_playing());
        // The window hidden: no frames, and it goes on all the same.
        app.prefs.settings.controller.load_first_cue = false;
        app.perf_load(1, list[0]);
        app.perf.decks[0].list = list.clone();
        until(&mut app, &ctx, "loaded again", |a| a.perf.decks[0].player.is_ready());
        app.perf.decks[0].player.set_playing(true);
        assert!(app.continuous_hidden(true));
        let c = app.perf.decks[0].c();
        c.end_of_track.publish(1.0);
        c.play.publish(0.0);
        for _ in 0..800 {
            if !app.continuous_hidden(true) || app.perf.decks[0].player.is_playing() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        c.end_of_track.publish(0.0);
        assert!(app.perf.decks[0].track == Some(last) && app.perf.decks[0].player.is_playing());
        assert!(!app.continuous_hidden(false));
        // Stopped by hand, nothing is loaded; ended, there is no next one.
        app.perf.decks[0].player.set_playing(false);
        frame(&mut app, &ctx);
        assert_eq!(app.perf.decks[0].track, Some(last));
        play_out(&mut app, &ctx);
        assert!(app.perf.decks[0].track == Some(last) && !app.perf.decks[0].player.is_loading());
        done(app);
    }

    #[test]
    fn mixer_settings_reach_the_engine_in_performance_only() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ctx, ids) = app(dir.path());
        app.perf_load(1, ids[0]);
        frame(&mut app, &ctx);
        let (m, c) = (&e().master, app.perf.decks[0].c());
        assert_eq!(c.auto_gain.get(), 1.0, "off at first");
        app.prefs.settings.controller = ControllerSettings { auto_gain: true, output_level: -6, fader_curve: 2, crossfader_curve: 100, bpm_sync: true, needle_lock: true, sync_multiples: false, ..Default::default() };
        frame(&mut app, &ctx);
        assert!((ratio2db(c.auto_gain.get()) + 4.0).abs() < 0.01);
        assert!((ratio2db(m.deck_level.get()) + 6.0).abs() < 0.01);
        assert_eq!((m.fader_curve.get(), m.bpm_sync.get(), m.sync_multiples.get(), c.needle_lock.get()), (0.5, 1.0, 0.0, 1.0));
        assert!((m.xfader_curve.get() - 1000.0).abs() < 1e-6);
        // A gain of the track's own goes before the analysed one.
        app.lib.track_mut(ids[0]).unwrap().auto_gain = Some(3.0);
        frame(&mut app, &ctx);
        assert!((ratio2db(c.auto_gain.get()) - 3.0).abs() < 0.01);
        app.set_mode(crate::perform::Mode::Export);
        app.sync_controller_prefs();
        assert_eq!((c.auto_gain.get(), m.deck_level.get(), m.fader_curve.get(), m.xfader_curve.get(), m.bpm_sync.get(), m.sync_multiples.get(), c.needle_lock.get()), (1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 0.0));
        done(app);
    }

    #[test]
    fn quantize_settings_reach_the_engine_and_the_page_resets() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.set_mode(crate::perform::Mode::Performance);
        let off = Beats { on: false, part: 4 };
        app.prefs.settings.controller = ControllerSettings { load_lock: true, quantize: QuantizeSettings { at_once: false, snap: off, hot_cue: Beats::on(16), sequencer: Beats::on(32), ..Default::default() }, ..Default::default() };
        app.sync_controller_prefs();
        let q = &e().master.quantize;
        let now = || [&q.wait, &q.snap, &q.hotcue, &q.looping, &q.reverse, &q.sequencer].map(|c| c.get());
        assert_eq!(now(), [1.0, 0.0, 1.0 / 16.0, 1.0, 1.0, 1.0 / 32.0]);
        // The other pages leave them alone.
        let quantize = app.prefs.settings.controller.quantize.clone();
        (app.prefs_cat, app.prefs_tab) = (4, 0);
        app.reset_page();
        assert!(app.prefs.settings.controller.quantize == quantize);
        app.prefs_tab = 5;
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 700.0));
        let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        for text in ["Jump before reaching the next beat.", "SNAP", "LOOP/SAMPLER(LOOP)", "1/32", "All Decks"] {
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text)), "{text}");
        }
        app.reset_page();
        app.sync_controller_prefs();
        assert_eq!(now(), [0.0, 1.0, 0.25, 1.0, 1.0, 0.25]);
        done(app);
    }

    #[test]
    fn q_is_for_all_decks_when_set_so() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.set_mode(crate::perform::Mode::Performance);
        let q = |n: u8| &e().deck(rekordcraft_engine::Channel::Deck(n)).quantize;
        (1..=4).for_each(|n| e().set(q(n), 1.0));
        e().set(q(2), 0.0);
        app.prefs.perf_sampler_q = true;
        app.sync_controller_prefs();
        e().set(q(3), 0.0);
        app.sync_controller_prefs();
        assert!(q(1).get_bool() && app.prefs.perf_sampler_q, "each deck by itself");
        // Chosen: nothing changes until a Q is pressed.
        app.prefs.settings.controller.quantize.all_decks = true;
        app.sync_controller_prefs();
        assert!(q(1).get_bool() && !q(2).get_bool());
        e().set(q(1), 0.0);
        app.sync_controller_prefs();
        assert!((1..=4).all(|n| !q(n).get_bool()) && !app.prefs.perf_sampler_q);
        app.prefs.perf_sampler_q = true;
        app.sync_controller_prefs();
        assert!((1..=4).all(|n| q(n).get_bool()));
        done(app);
    }

    #[test]
    fn the_pages_reset_their_own_settings() {
        let mut app = App::test_app();
        let all = ControllerSettings { load_lock: true, continuous: true, auto_gain: true, output_level: -9, ..Default::default() };
        app.prefs.settings.controller = all.clone();
        app.prefs_cat = 4;
        app.prefs_tab = 0;
        app.reset_page();
        assert!(app.prefs.settings.controller == ControllerSettings { load_lock: false, continuous: false, ..all.clone() });
        app.prefs.settings.controller = all.clone();
        app.prefs_tab = 1;
        app.reset_page();
        assert!(app.prefs.settings.controller == ControllerSettings { auto_gain: false, output_level: 0, ..all });
        let effect = ControllerSettings { release_one: true, release_cfx: true, merge_fx: true, load_lock: true, ..Default::default() };
        app.prefs.settings.controller = effect.clone();
        app.prefs_tab = 0;
        app.reset_page();
        assert!(app.prefs.settings.controller == ControllerSettings { load_lock: false, ..effect.clone() });
        app.prefs_tab = 3;
        app.prefs.settings.controller = effect;
        app.reset_page();
        assert!(app.prefs.settings.controller == ControllerSettings { load_lock: true, ..Default::default() });
        // Settings saved before these were there.
        assert!(serde_json::from_str::<crate::Settings>("{}").unwrap().controller == Default::default());
    }

    #[test]
    fn vinyl_jog_and_auto_loop_reach_the_decks() {
        assert_eq!([0, 11, 12, 64, 128, 255].map(vinyl_ms), [0.0, 0.0, 10.0, 60.0, 330.0, 5540.0]);
        assert!((12..255).all(|k| vinyl_ms(k) <= vinyl_ms(k + 1)));
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.set_mode(crate::perform::Mode::Performance);
        let d = |n: u8| e().deck(rekordcraft_engine::Channel::Deck(n));
        let now = |n: u8| [&d(n).vinyl_brake, &d(n).vinyl_start, &d(n).p.jog_45, &d(n).p.jog_return, &d(n).auto_loop_beats].map(|c| c.get());
        app.sync_controller_prefs();
        assert_eq!(now(1), [0.0, 0.0, 0.0, 1.0, 0.0]);
        let c = &mut app.prefs.settings.controller;
        (c.vinyl_brake, c.vinyl_start, c.jog_45, c.jog_return, c.auto_loop) = ([128, 0], [0, 64], true, false, 8);
        app.sync_controller_prefs();
        assert_eq!([1, 2, 3, 4].map(now), [[330.0, 0.0, 1.0, 0.0, 8.0], [0.0, 60.0, 1.0, 0.0, 8.0], [330.0, 0.0, 1.0, 0.0, 8.0], [0.0, 60.0, 1.0, 0.0, 8.0]]);
        (app.prefs_cat, app.prefs_tab) = (4, 0);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 2000.0));
        let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        for text in ["Vinyl Speed Adjust", "0.33 s", "at once", "45rpm", "8 Beat Loop"] {
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text)), "{text}");
        }
        // EXPORT's players keep their own ways.
        app.set_mode(crate::perform::Mode::Export);
        app.sync_controller_prefs();
        assert_eq!(now(1), [0.0, 0.0, 0.0, 1.0, 0.0]);
        done(app);
    }

    #[test]
    fn the_mix_point_link_page_draws_and_resets() {
        let mut app = App::test_app();
        app.prefs.settings.mpl = crate::perform::MplSettings { enable: true, default_in: true, auto_switch: false, time: false, grid: false, grid_near: false, bpm_sync: true, zoom_limit: false };
        (app.prefs_cat, app.prefs_tab) = (4, 4);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 1000.0));
        let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        for text in ["Enable MIX POINT LINK Function", "Default MIX POINT Setting", "Display time", "Display grids", "Automatically limits the zoom out range"] {
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text)), "{text}");
        }
        app.reset_page();
        assert!(app.prefs.settings.mpl == Default::default());
    }

    #[test]
    fn the_others_page_resets_link_too() {
        let mut app = App::test_app();
        let c = &mut app.prefs.settings.controller;
        (c.link_start_stop, c.link_panel, c.quantize.at_once) = (true, true, false);
        (app.prefs_cat, app.prefs_tab) = (4, 5);
        app.reset_page();
        let c = &app.prefs.settings.controller;
        assert!(!c.link_start_stop && !c.link_panel && c.quantize.at_once);
    }

    #[test]
    fn the_eq_is_the_players_isolator_and_the_decks_choice() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        let mode = |app: &mut App| {
            app.sync_controller_prefs();
            e().deck(rekordcraft_engine::Channel::Deck(3)).eq_mode.get()
        };
        app.prefs.mode = crate::perform::Mode::Export;
        assert_eq!(mode(&mut app), 0.0, "EXPORT");
        app.prefs.mode = crate::perform::Mode::Performance;
        assert_eq!(mode(&mut app), 2.0, "DJM-900NXS2 at first");
        app.prefs.settings.controller.eq_nxs = true;
        assert_eq!(mode(&mut app), 1.0);
        app.prefs.settings.controller.isolator = true;
        assert_eq!(mode(&mut app), 0.0);
        (app.prefs_cat, app.prefs_tab) = (4, 1);
        app.reset_page();
        assert_eq!(mode(&mut app), 2.0);
        done(app);
    }

    #[test]
    fn the_sampler_page_draws_and_resets() {
        let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::test_app();
        app.prefs.settings.sampler = crate::perform::SamplerSettings { slot_lock: true, folder: Some("captures".into()), loop_to_empty: false, sequence_play: false, sixteen: false, slicer_bank: 2, auto_panel: true };
        (app.prefs_cat, app.prefs_tab) = (4, 2);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 900.0));
        let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| app.prefs_page(ui));
        for text in ["Do not overwrite the loaded Slot", "captures", "Bank 2", "Auto Panel Mode", "Capture the loop in an empty slot", "Load the sequence and automatically play."] {
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == text)), "{text}");
        }
        app.reset_page();
        assert!(app.prefs.settings.sampler == Default::default());
    }
}
