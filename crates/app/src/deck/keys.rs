//! Keyboard shortcuts: rekordbox's "Export (Preset)" key mapping (Preferences › Keyboard).
//!
//! As in rekordbox, a deck key works on player 1; the same key with Shift works on player 2
//! (only when both players are shown). Keys are matched by their place on the keyboard, so
//! they work the same with a Russian or any other layout. Text fields keep their keys.

use super::{PlayerLayout, SideTab};
use crate::browser::PreviewAt;
use crate::{master_gain, App, View, MASTER_UNITY};
use eframe::egui::{self, Key};
use rekordcraft_core::analysis as an;

/// What a player key does.
#[derive(Clone, Copy, PartialEq)]
pub enum DeckCmd {
    PlayPause,
    Cue,
    Quantize,
    MemoryCue,
    LoopIn,
    LoopOut,
    Reloop,
    BeatLoop(f32),
    LoopHalf,
    LoopDouble,
    HotCue(u32),
    ClearHotCue(u32),
    NextMemory,
    PrevMemory,
    DeleteMemory,
    SearchForward,
    SearchBack,
    CueLoopPanel,
    GridPanel,
    CallMemory(usize),
    Tab(SideTab),
    Metronome,
    GridLater,
    GridEarlier,
    GridToPlayhead,
    IntervalWider,
    IntervalNarrower,
    Sync,
    MasterTempo,
    TempoReset,
    BpmUp,
    BpmDown,
}

/// What an application key does.
#[derive(Clone, Copy, PartialEq)]
pub enum AppCmd {
    NextTrack,
    PrevTrack,
    Import,
    Preferences,
    FullScreen,
    Layout(PlayerLayout),
    UndoLoad,
    FindLoaded,
    PreviewPlay,
    PreviewStop,
    SearchCollection,
    VolumeUp,
    VolumeDown,
    Mute,
}

/// A key with the modifiers that must be held (Shift for player 2 is added on top).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Combo {
    pub key: Key,
    pub command: bool,
    pub ctrl: bool,
    pub shift: bool,
}

const fn k(key: Key) -> Combo {
    Combo { key, command: false, ctrl: false, shift: false }
}
const fn cmd(key: Key) -> Combo {
    Combo { key, command: true, ctrl: false, shift: false }
}

impl Combo {
    /// As rekordbox writes it in its key list: ⌘ ⌃ ⇧ and the key.
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push('⌃');
        }
        if self.shift {
            s.push('⇧');
        }
        if self.command {
            s.push('⌘');
        }
        s.push_str(match self.key {
            Key::Space => "Space",
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            Key::Slash => "/",
            Key::Backslash => "\\",
            Key::Semicolon => ";",
            Key::Comma => ",",
            Key::Period => ".",
            Key::OpenBracket => "[",
            other => other.name(),
        });
        s
    }
}

/// Player keys: (rekordbox command id, what it is called there, key, command).
/// The id of the same command on player 2 is this one + 0x100.
pub const DECK_KEYS: &[(u16, &str, Combo, DeckCmd)] = &[
    (0x3006, "Play / Pause", k(Key::Space), DeckCmd::PlayPause),
    (0x301c, "Quantize", k(Key::Q), DeckCmd::Quantize),
    (0x3007, "Cue", k(Key::C), DeckCmd::Cue),
    (0x3024, "Memory Cue", k(Key::M), DeckCmd::MemoryCue),
    (0x300a, "Loop In", k(Key::I), DeckCmd::LoopIn),
    (0x300b, "Loop Out", k(Key::O), DeckCmd::LoopOut),
    (0x300c, "Reloop / Exit", k(Key::R), DeckCmd::Reloop),
    (0x3012, "1 Beat Loop", k(Key::Num4), DeckCmd::BeatLoop(1.0)),
    (0x3013, "2 Beat Loop", k(Key::Num5), DeckCmd::BeatLoop(2.0)),
    (0x3014, "4 Beat Loop", k(Key::Num6), DeckCmd::BeatLoop(4.0)),
    (0x3015, "8 Beat Loop", k(Key::Num7), DeckCmd::BeatLoop(8.0)),
    (0x3016, "16 Beat Loop", k(Key::Num8), DeckCmd::BeatLoop(16.0)),
    (0x3017, "32 Beat Loop", k(Key::Num9), DeckCmd::BeatLoop(32.0)),
    (0x3018, "Loop 1/2", k(Key::Slash), DeckCmd::LoopHalf),
    (0x3019, "Loop x2", k(Key::Backslash), DeckCmd::LoopDouble),
    (0x301e, "Hot Cue A", k(Key::Num1), DeckCmd::HotCue(1)),
    (0x301f, "Hot Cue B", k(Key::Num2), DeckCmd::HotCue(2)),
    (0x3020, "Hot Cue C", k(Key::Num3), DeckCmd::HotCue(3)),
    (0x3039, "Call Next Memory Cue", k(Key::N), DeckCmd::NextMemory),
    (0x303a, "Call Previous Memory Cue", k(Key::B), DeckCmd::PrevMemory),
    (0x303b, "Delete Memory Cue", k(Key::X), DeckCmd::DeleteMemory),
    (0x3008, "Search Forward", k(Key::ArrowRight), DeckCmd::SearchForward),
    (0x3009, "Search Backward", k(Key::ArrowLeft), DeckCmd::SearchBack),
    (0x3025, "Memory Cue 1", k(Key::A), DeckCmd::CallMemory(0)),
    (0x3026, "Memory Cue 2", k(Key::S), DeckCmd::CallMemory(1)),
    (0x3027, "Memory Cue 3", k(Key::D), DeckCmd::CallMemory(2)),
    (0x3028, "Memory Cue 4", k(Key::F), DeckCmd::CallMemory(3)),
    (0x3029, "Memory Cue 5", k(Key::G), DeckCmd::CallMemory(4)),
    (0x302a, "Memory Cue 6", k(Key::H), DeckCmd::CallMemory(5)),
    (0x302b, "Memory Cue 7", k(Key::J), DeckCmd::CallMemory(6)),
    (0x302c, "Memory Cue 8", k(Key::K), DeckCmd::CallMemory(7)),
    (0x302d, "Memory Cue 9", k(Key::L), DeckCmd::CallMemory(8)),
    (0x302e, "Memory Cue 10", k(Key::Semicolon), DeckCmd::CallMemory(9)),
    (0x303f, "Show Memory Cues", k(Key::F10), DeckCmd::Tab(SideTab::Memory)),
    (0x3040, "Show Hot Cues", k(Key::F11), DeckCmd::Tab(SideTab::HotCue)),
    (0x3041, "Show Info", k(Key::F12), DeckCmd::Tab(SideTab::Info)),
    (0x3043, "Move Beat Grid Right", cmd(Key::ArrowRight), DeckCmd::GridLater),
    (0x3044, "Move Beat Grid Left", cmd(Key::ArrowLeft), DeckCmd::GridEarlier),
    (0x3045, "Move Beat Grid to Center", cmd(Key::Backslash), DeckCmd::GridToPlayhead),
    (0x304b, "Beat Sync", k(Key::F1), DeckCmd::Sync),
    (0x304d, "Master Tempo", k(Key::F2), DeckCmd::MasterTempo),
    (0x304e, "Tempo Reset", k(Key::F3), DeckCmd::TempoReset),
    (0x3051, "BPM +", k(Key::F7), DeckCmd::BpmUp),
    (0x3052, "BPM −", k(Key::F6), DeckCmd::BpmDown),
];

/// Player-1-only keys (rekordbox has no player 2 version of these).
pub const DECK1_KEYS: &[(u16, &str, Combo, DeckCmd)] = &[
    (0x3021, "Clear Hot Cue A", cmd(Key::Num1), DeckCmd::ClearHotCue(1)),
    (0x3022, "Clear Hot Cue B", cmd(Key::Num2), DeckCmd::ClearHotCue(2)),
    (0x3023, "Clear Hot Cue C", cmd(Key::Num3), DeckCmd::ClearHotCue(3)),
    (0x303c, "Cue / Loop panel", cmd(Key::C), DeckCmd::CueLoopPanel),
    (0x303e, "Adjust BPM / Beat Grid", cmd(Key::G), DeckCmd::GridPanel),
    (0x3042, "Metronome", k(Key::F9), DeckCmd::Metronome),
    (0x3046, "Increase Beat Interval", Combo { key: Key::Period, command: false, ctrl: false, shift: true }, DeckCmd::IntervalWider),
    (0x3047, "Decrease Beat Interval", Combo { key: Key::Comma, command: false, ctrl: false, shift: true }, DeckCmd::IntervalNarrower),
];

pub const APP_KEYS: &[(u16, &str, Combo, AppCmd)] = &[
    (0x7000, "Search in Collection", Combo { key: Key::F, command: false, ctrl: true, shift: false }, AppCmd::SearchCollection),
    (0x7001, "Preview: Play / Pause", cmd(Key::P), AppCmd::PreviewPlay),
    (0x7002, "Preview: Stop", cmd(Key::OpenBracket), AppCmd::PreviewStop),
    (0x2000, "Import Track", cmd(Key::O), AppCmd::Import),
    (0x200a, "Preferences", cmd(Key::Comma), AppCmd::Preferences),
    (0xb04e, "Full Screen", Combo { key: Key::F, command: true, ctrl: false, shift: true }, AppCmd::FullScreen),
    (0xb040, "1 Player", cmd(Key::Num7), AppCmd::Layout(PlayerLayout::One)),
    (0xb043, "2 Players", cmd(Key::Num8), AppCmd::Layout(PlayerLayout::Two)),
    (0xb041, "Simple Player", cmd(Key::Num9), AppCmd::Layout(PlayerLayout::Simple)),
    (0xb042, "Full Browser", cmd(Key::Num0), AppCmd::Layout(PlayerLayout::FullBrowser)),
    (0xb137, "Undo Track Load", cmd(Key::Z), AppCmd::UndoLoad),
    (0xb139, "Find Last Loaded Track", cmd(Key::L), AppCmd::FindLoaded),
    (0x301a, "Next Track", cmd(Key::ArrowDown), AppCmd::NextTrack),
    (0x301b, "Previous Track", cmd(Key::ArrowUp), AppCmd::PrevTrack),
    (0x3003, "Volume Up", cmd(Key::F12), AppCmd::VolumeUp),
    (0x3004, "Volume Down", cmd(Key::F11), AppCmd::VolumeDown),
    (0x3005, "Mute", cmd(Key::F10), AppCmd::Mute),
];

/// Overrides indexed by command id. Player 2 keeps its Shift modifier.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Bindings(std::collections::BTreeMap<u16, (String, bool, bool)>);

impl Bindings {
    pub fn get(&self, id: u16, default: Combo) -> Combo {
        self.0.get(&id).and_then(|(name, command, ctrl)| {
            Some(Combo { key: Key::from_name(name)?, command: *command, ctrl: *ctrl, shift: false })
        }).unwrap_or(default)
    }

    pub fn assign(&mut self, id: u16, key: Key, m: egui::Modifiers) -> Result<(), &'static str> {
        if m.alt || m.shift || matches!(key, Key::Tab | Key::Enter | Key::Delete | Key::Backspace | Key::Escape) {
            return Err("Choose another key. Shift is reserved for the second deck.");
        }
        let combo = Combo { key, command: m.command, ctrl: m.ctrl && !m.command, shift: false };
        if (combo.command && matches!(key, Key::F | Key::A | Key::Q | Key::W | Key::V | Key::X))
            || matches!(key, Key::ArrowUp | Key::ArrowDown)
            || APP_KEYS.iter().any(|(_, _, c, _)| Combo { shift: false, ..*c } == combo)
            || DECK1_KEYS.iter().any(|(_, _, c, _)| Combo { shift: false, ..*c } == combo)
            || DECK_KEYS.iter().any(|(other, _, c, _)| *other != id && self.get(*other, *c) == combo)
        {
            return Err("This key combination is already assigned.");
        }
        self.0.insert(id, (key.name().to_owned(), combo.command, combo.ctrl));
        Ok(())
    }
}

/// The player key pressed: player 1 for the key as written, player 2 for it with Shift (only
/// when both players are shown).
fn deck_key(bindings: &Bindings, key: Key, m: egui::Modifiers, two: bool) -> Option<(u8, DeckCmd)> {
    let hit = |c: &Combo, shift: bool| c.key == key && c.command == m.command && c.ctrl == (m.ctrl && !m.command) && shift == m.shift;
    DECK_KEYS.iter().find_map(|(id, _, default, d)| {
        let c = &bindings.get(*id, *default);
        if hit(c, c.shift) {
            Some((1u8, *d))
        } else if m.shift && !c.shift && hit(c, true) {
            two.then_some((2u8, *d))
        } else {
            None
        }
    })
}

/// How far one Search step (a key press or its auto-repeat) moves, in seconds.
const SEARCH_STEP_S: f64 = 0.25;

impl App {
    /// Run the shortcuts pressed (and released) this frame.
    pub fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let egui::Event::Key { key, physical_key, pressed, repeat, modifiers: m, .. } = e else { continue };
            if m.alt && !self.performance() {
                continue;
            }
            // The key's place on the keyboard, so ЙЦУКЕН works like QWERTY.
            let key = physical_key.unwrap_or(key);
            let hit = |c: &Combo, shift: bool| c.key == key && c.command == m.command && c.ctrl == (m.ctrl && !m.command) && c.shift == shift;
            // Typed into the track list: Alphabet Search has it (as rekordbox 7). Releases go
            // on, so a key held down before the list was clicked is still let go.
            if pressed && self.alpha_takes(key, m) {
                continue;
            }

            if self.performance() && self.perf_keys(key, m, pressed, repeat) {
                // Only the mapping has it: ⌃Return does not also load the selected track.
                ctx.input_mut(|i| i.events.retain(|x| *x != e));
                continue;
            }
            if pressed && !repeat {
                if let Some((_, _, _, a)) = APP_KEYS.iter().find(|(_, _, c, _)| hit(c, m.shift)) {
                    self.run_app_cmd(ctx, *a);
                    continue;
                }
                if let Some((_, _, _, d)) = DECK1_KEYS.iter().find(|(_, _, c, _)| hit(c, m.shift) && !self.performance()) {
                    self.with_deck(1, |s| s.run_deck_cmd(*d, true));
                    continue;
                }
            }
            if self.performance() {
                continue;
            }
            let two = self.prefs.player_layout.two();
            let found = deck_key(&self.prefs.settings.export_keys, key, m, two);
            let Some((n, d)) = found else { continue };
            let held = matches!(d, DeckCmd::Cue | DeckCmd::HotCue(_));
            let searching = matches!(d, DeckCmd::SearchForward | DeckCmd::SearchBack);
            if !pressed {
                // Let go of CUE / a hot cue: whichever player holds it from a key (Shift may
                // already be up when the key comes up).
                if held {
                    for n in [1u8, 2] {
                        self.with_deck(n, |s| {
                            if s.deck.key_hold {
                                s.hold_released();
                            }
                        });
                    }
                }
                continue;
            }
            if repeat && !searching {
                continue;
            }
            self.with_deck(n, |s| s.run_deck_cmd(d, pressed));
        }
    }

    fn run_app_cmd(&mut self, ctx: &egui::Context, a: AppCmd) {
        match a {
            AppCmd::NextTrack => self.step_track(1),
            AppCmd::PrevTrack => self.step_track(-1),
            AppCmd::Import => {
                if self.import_protected() {
                    return;
                }
                let picked = rfd::FileDialog::new().add_filter("Audio", &rekordcraft_core::library::AUDIO_EXTENSIONS).pick_files();
                self.import(picked.unwrap_or_default());
            }
            AppCmd::Preferences => self.open_preferences(),
            AppCmd::FullScreen => {
                let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
            }
            AppCmd::Layout(l) => {
                self.set_player_layout(l);
                self.save_prefs();
            }
            AppCmd::UndoLoad => {
                if let Some(p) = self.deck.previous {
                    self.load_into_deck(p);
                }
            }
            AppCmd::FindLoaded => {
                if let Some(id) = self.deck.track_id {
                    self.selection = [id].into_iter().collect();
                    self.anchor = Some(id);
                }
            }
            AppCmd::PreviewPlay => {
                if self.preview.is_playing() {
                    self.preview.set_playing(false);
                } else if let Some(id) = self.preview.track_id.filter(|id| self.selection.contains(id)) {
                    let at = self.preview.position_s();
                    self.preview_track(id, Some(PreviewAt::Seconds(at)));
                } else if let Some(id) = self.visible_tracks().into_iter().find(|id| self.selection.contains(id)) {
                    self.preview_track(id, Some(PreviewAt::Fraction(0.0)));
                }
            }
            AppCmd::PreviewStop => self.preview_track(0, None),
            AppCmd::SearchCollection => {
                self.set_view(View::Collection);
                self.focus_search = true;
            }
            AppCmd::VolumeUp => self.set_master_level(self.prefs.master + 0.05),
            AppCmd::VolumeDown => self.set_master_level(self.prefs.master - 0.05),
            AppCmd::Mute => match self.unmute_to.take() {
                Some(k) => self.set_master_level(k),
                None => {
                    self.unmute_to = Some(if self.prefs.master > 0.0 { self.prefs.master } else { MASTER_UNITY });
                    self.set_master_level(0.0);
                }
            },
        }
    }

    fn set_master_level(&mut self, k: f32) {
        let k = k.clamp(0.0, 1.0);
        if k > 0.0 {
            self.unmute_to = None;
        }
        self.prefs.master = k;
        crate::audio::set_master(master_gain(k));
        self.save_prefs();
    }

    /// One player key on the deck now in `self.deck` (see `with_deck`). `pressed` is false
    /// when a held key (CUE, hot cue) is let go.
    fn run_deck_cmd(&mut self, d: DeckCmd, pressed: bool) {
        let loaded = self.deck.track_id.is_some() && self.player.is_ready();
        if !pressed {
            return;
        }
        let pos = self.player.position_s();
        let playing = self.player.is_playing();
        let looping = self.player.looping();
        let memories = || -> Vec<f64> {
            let mut v: Vec<f64> = self
                .deck
                .track_id
                .and_then(|id| self.lib.track(id))
                .map(|t| t.cues.iter().filter(|c| c.hot_cue == 0).map(|c| f64::from(c.time_ms) / 1000.0).collect())
                .unwrap_or_default();
            v.sort_by(f64::total_cmp);
            v
        };
        let can_edit_grid = loaded && !self.grid_locked();
        match d {
            DeckCmd::PlayPause => {
                if self.deck.track_id.is_some() {
                    self.toggle_play();
                }
            }
            // The waveform held by the mouse: the deck is stopped under the hand, though the
            // engine still counts it as playing. CUE sets the cue point there, and the deck
            // stays paused when the waveform is let go, as on a CDJ.
            DeckCmd::Cue if loaded && self.deck.hold.is_none() && self.deck.scrub.is_some() => {
                let at = self.player.scrub_target().unwrap_or(pos);
                self.deck.cue_point = self.quantized(at);
                self.player.scrub_to(self.deck.cue_point);
                self.deck.scrub = Some(false);
            }
            DeckCmd::Cue if loaded && self.deck.hold.is_none() => {
                self.cue_pressed(pos, playing);
                self.deck.key_hold = self.deck.hold.is_some();
            }
            DeckCmd::Quantize => self.deck.quantize = !self.deck.quantize,
            DeckCmd::MemoryCue if loaded => self.add_memory_cue(),
            DeckCmd::LoopIn | DeckCmd::LoopOut | DeckCmd::Reloop if loaded => self.manual_loop_command(d, pos, looping),
            DeckCmd::BeatLoop(beats) if loaded => {
                self.deck.loop_beats = beats;
                let start = match looping {
                    Some((a, _)) => a,
                    None => self.quantized(pos),
                };
                let len = self.beat_period() * f64::from(beats);
                self.set_key_loop(start, start + len);
            }
            DeckCmd::LoopHalf if loaded => {
                self.deck.loop_beats = (self.deck.loop_beats / 2.0).max(0.125);
                self.resize_loop(looping);
            }
            DeckCmd::LoopDouble if loaded => {
                self.deck.loop_beats = (self.deck.loop_beats * 2.0).min(64.0);
                self.resize_loop(looping);
            }
            DeckCmd::HotCue(n) if loaded && self.deck.hold.is_none() => {
                let existing = self.deck.track_id.and_then(|id| self.lib.track(id)).and_then(|t| t.cues.iter().find(|c| c.hot_cue == n).cloned());
                match existing {
                    Some(c) => self.hot_cue_pressed(&c, playing),
                    None => self.set_hot_cue(n),
                }
                self.deck.key_hold = self.deck.hold.is_some();
            }
            DeckCmd::ClearHotCue(n) if loaded => {
                if let Some(cues) = self.deck_cues_mut() {
                    cues.retain(|c| c.hot_cue != n);
                }
                self.save();
            }
            DeckCmd::NextMemory if loaded => {
                if let Some(t) = memories().into_iter().find(|t| *t > pos + 0.05) {
                    self.player.seek(t);
                    self.deck.cue_point = t;
                }
            }
            DeckCmd::PrevMemory if loaded => {
                if let Some(t) = memories().into_iter().rev().find(|t| *t < pos - 0.05) {
                    self.player.seek(t);
                    self.deck.cue_point = t;
                }
            }
            DeckCmd::CallMemory(i) if loaded => {
                if let Some(t) = memories().get(i).copied() {
                    self.player.seek(t);
                    self.deck.cue_point = t;
                }
            }
            DeckCmd::DeleteMemory if loaded => {
                let at_ms = (pos * 1000.0) as i64;
                if let Some(cues) = self.deck_cues_mut() {
                    cues.retain(|c| c.hot_cue != 0 || (i64::from(c.time_ms) - at_ms).abs() > 60);
                }
                self.save();
            }
            DeckCmd::SearchForward if loaded => self.player.seek((pos + SEARCH_STEP_S).min(self.player.duration_s())),
            DeckCmd::SearchBack if loaded => self.player.seek((pos - SEARCH_STEP_S).max(0.0)),
            DeckCmd::CueLoopPanel => self.deck.mode = super::DeckMode::CueLoop,
            DeckCmd::GridPanel => self.deck.mode = super::DeckMode::Grid,
            DeckCmd::Tab(t) => self.deck.side_tab = t,
            DeckCmd::Metronome => self.deck.metronome = !self.deck.metronome,
            DeckCmd::GridLater if can_edit_grid => self.grid_op(pos, |s, k, _| an::shift_sections(s, k, 5.0)),
            DeckCmd::GridEarlier if can_edit_grid => self.grid_op(pos, |s, k, _| an::shift_sections(s, k, -5.0)),
            DeckCmd::GridToPlayhead if can_edit_grid => self.grid_op(pos, |s, k, t| an::set_downbeat(s, k, t)),
            DeckCmd::IntervalWider if can_edit_grid => self.grid_op(pos, |s, k, t| {
                let b = s[k].bpm - 0.01;
                an::set_section_bpm(s, k, t, b)
            }),
            DeckCmd::IntervalNarrower if can_edit_grid => self.grid_op(pos, |s, k, t| {
                let b = s[k].bpm + 0.01;
                an::set_section_bpm(s, k, t, b)
            }),
            DeckCmd::Sync => {
                self.deck.sync = !self.deck.sync;
                if self.deck.sync {
                    self.align_to_other();
                }
            }
            DeckCmd::MasterTempo => self.deck.master_tempo = !self.deck.master_tempo,
            DeckCmd::TempoReset => {
                self.deck.tempo = 1.0;
                self.deck.sync = false;
            }
            DeckCmd::BpmUp | DeckCmd::BpmDown => {
                let base = self.deck.track_id.and_then(|id| self.lib.track(id)).map(|t| f64::from(t.bpm)).filter(|b| *b > 0.0);
                if let Some(b) = base {
                    let step = if d == DeckCmd::BpmUp { 0.1 } else { -0.1 };
                    self.deck.tempo = ((b * self.deck.tempo + step) / b).clamp(0.5, 2.0);
                    self.deck.sync = false;
                }
            }
            _ => {}
        }
    }

    pub(super) fn manual_loop_command(&mut self, command: DeckCmd, pos: f64, looping: Option<(f64, f64)>) {
        match command {
            DeckCmd::LoopIn => self.deck.loop_in = Some(self.quantized(pos)),
            DeckCmd::LoopOut => {
                let b = self.quantized(pos);
                let start = self.deck.loop_in.take().or(looping.map(|(a, _)| a));
                if let Some(a) = start.filter(|a| b > a + 0.01) {
                    let beats = ((b - a) / self.beat_period()).clamp(0.125, 128.0) as f32;
                    self.deck.loop_beats = if beats < 1.0 { 2.0_f32.powf(beats.log2().round()) } else { beats.round() };
                    self.set_key_loop(a, b);
                    if looping.is_none() {
                        self.player.seek(a);
                    }
                }
            }
            DeckCmd::Reloop => match looping {
                Some(l) => {
                    self.deck.last_loop = Some(l);
                    self.player.set_loop(None);
                }
                None => {
                    if let Some((a, b)) = self.deck.last_loop {
                        self.player.set_loop(Some((a, b)));
                        if pos < a || pos > b {
                            self.player.seek(a);
                        }
                    }
                }
            },
            _ => {}
        }
    }

    /// A loop set from the keyboard, remembered for Reloop.
    fn set_key_loop(&mut self, a: f64, b: f64) {
        self.player.set_loop(Some((a, b)));
        self.deck.last_loop = Some((a, b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key combination does one thing, counting Shift (player 2) versions of player keys.
    #[test]
    fn no_key_does_two_things() {
        let mut seen: Vec<(Key, bool, bool, bool, &str)> = Vec::new();
        let mut add = |c: Combo, name: &'static str| {
            let k = (c.key, c.command, c.ctrl, c.shift);
            if let Some(x) = seen.iter().find(|x| (x.0, x.1, x.2, x.3) == k) {
                panic!("{} is both {} and {name}", c.label(), x.4);
            }
            seen.push((k.0, k.1, k.2, k.3, name));
        };
        for (_, n, c, _) in DECK_KEYS {
            add(*c, n);
            add(Combo { shift: true, ..*c }, n);
        }
        for (_, n, c, _) in DECK1_KEYS {
            add(*c, n);
        }
        for (_, n, c, _) in APP_KEYS {
            add(*c, n);
        }
    }

    #[test]
    fn shift_goes_to_player_2() {
        let shift = egui::Modifiers { shift: true, ..Default::default() };
        let none = egui::Modifiers::default();
        let cmd = egui::Modifiers { command: true, mac_cmd: true, ..Default::default() };
        assert_eq!(deck_key(&Bindings::default(), Key::C, none, true).map(|x| x.0), Some(1));
        assert_eq!(deck_key(&Bindings::default(), Key::C, shift, true).map(|x| x.0), Some(2));
        assert!(deck_key(&Bindings::default(), Key::C, shift, false).is_none(), "one player shown: no player 2");
        assert_eq!(deck_key(&Bindings::default(), Key::Num1, shift, true).map(|x| x.0), Some(2));
        assert_eq!(deck_key(&Bindings::default(), Key::ArrowRight, cmd, true).map(|x| x.0), Some(1));
        let shift_cmd = egui::Modifiers { shift: true, ..cmd };
        assert_eq!(deck_key(&Bindings::default(), Key::ArrowRight, shift_cmd, true).map(|x| x.0), Some(2));
        assert!(deck_key(&Bindings::default(), Key::C, cmd, true).is_none(), "⌘C is the Cue/Loop panel, not CUE");
    }
}


#[test]
fn export_binding_survives_reload_and_reserves_second_player() {
    let mut keys = Bindings::default();
    let m = egui::Modifiers::NONE;
    assert!(keys.assign(0x301c, Key::C, m).is_err());
    keys.assign(0x301c, Key::F8, m).unwrap();
    let saved = serde_json::to_string(&keys).unwrap();
    let restored = serde_json::from_str(&saved).unwrap();
    assert!(matches!(deck_key(&restored, Key::F8, egui::Modifiers::SHIFT, true), Some((2, DeckCmd::Quantize))));
    assert!(deck_key(&restored, Key::Q, m, true).is_none());
}

#[test]
fn f2_is_master_tempo_of_its_player() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::test_app();
    app.prefs.mode = crate::perform::Mode::Export;
    app.prefs.player_layout = PlayerLayout::Two;
    (app.deck.tempo_master, app.other_deck.tempo_master) = (false, true);
    let press = |app: &mut App, modifiers| {
        let events = vec![egui::Event::Key { key: Key::F2, physical_key: None, pressed: true, repeat: false, modifiers }];
        drop(egui::Context::default().run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.handle_shortcuts(ui.ctx())));
    };
    press(&mut app, egui::Modifiers::NONE);
    assert_eq!((app.deck.master_tempo, app.other_deck.master_tempo), (true, false));
    assert!(!app.deck.tempo_master && app.other_deck.tempo_master, "the sync's master stays");
    press(&mut app, egui::Modifiers::SHIFT);
    assert_eq!((app.deck.master_tempo, app.other_deck.master_tempo), (true, true));
    press(&mut app, egui::Modifiers::NONE);
    assert_eq!((app.deck.master_tempo, app.other_deck.master_tempo), (false, true));
}
