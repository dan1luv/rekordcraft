//! Controls that Mixxx has and controller mappings use, beyond what the engine registers:
//!
//! - every knob's helper buttons (`crossfader_up`, `pregain_set_default`, `mix_toggle`…),
//!   Mixxx's `PotmeterControls`, acted on in the controller thread;
//! - the library and app controls (`[Library],MoveVertical`, `[ChannelN],LoadSelectedTrack`,
//!   `[Recording],toggle_recording`…), handed to the app as [`AppAction`]s;
//! - old names (`[ChannelN],beatloop_4`, `hotcue_1_activatecue`, `[ChannelN],flanger`);
//! - the effect units' controls the engine leaves out (chain presets, routing of samplers and
//!   inputs it cannot route yet), and helpers on the knobs of its units.

use rekordcraft_engine::control::{Behavior, ButtonMode, ConfigKey, Control, ControlId, Registry};
use rekordcraft_engine::fx;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const PUSH: Behavior = Behavior::BUTTON;
const TOGGLE: Behavior = Behavior::TOGGLE;
const POWER: Behavior = Behavior::Button { mode: ButtonMode::PowerWindow, states: 2 };

/// The pad modes (KEYBOARD, KEY SHIFT, ACTIVE CENSOR, SAMPLE SCRATCH) whose pads have controls of their own.
pub const MODE_PADS: [u8; 4] = [6, 7, 9, 14];

/// What a controller's pad does, in the pad modes that are the app's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadKind {
    /// PAD FX bank 1 or 2: the effect while held.
    Fx(u8),
    /// A slice while held.
    Slicer,
    /// Load and play a sequence.
    SeqCall,
    SeqStop,
    /// What the pad does in the pad mode on screen, or with SHIFT.
    Screen,
    ScreenShift,
    /// ACTIVE STEM and STEM FX of a part: pads 0–3 are vocal, instruments, bass, drums.
    Stem,
    StemFx,
    /// What the pad does in pad mode `n` (as `AppAction::PadMode`), whichever is on screen.
    Mode(u8),
    /// The same with SHIFT.
    ModeShift(u8),
    /// Pad mode `n`'s pages: pad 0 the next, 1 the one before. In PAD FX the beat of the held pads:
    /// 0 longer, 1 shorter.
    Page(u8),
    /// Memory cues: pad 0 calls the next, 1 the one before, 2 sets one, 3 deletes the called one.
    Memory,
}

/// GROOVE CIRCUIT's functions for a controller, as rekordbox has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drum {
    /// Play or stop a slot (0–3) of the bank on screen; during DRUM CAPTURE, capture into it.
    Swap(u8),
    /// Show bank B, or A.
    Bank(bool),
    /// MULTI, or SINGLE.
    Multi(bool),
    Capture,
    /// DRUM CAPTURE's next length.
    CaptureLength,
    /// DRUM RELEASE FX while held.
    Release,
    ReleaseNext,
    /// ROLL or TRANS on the drums while held: an index into the engine's `fx::BEATS`.
    Roll(u8),
    Trans(u8),
}

/// GROOVE CIRCUIT's controls on a deck. Each but the two that only step has a light, `…_lit`.
pub fn drum_controls() -> Vec<(String, Drum)> {
    let mut all: Vec<(String, Drum)> = (0..4).map(|k| (format!("rekordcraft_drum_swap_{}", k + 1), Drum::Swap(k))).collect();
    for (item, drum) in [
        ("bank_a", Drum::Bank(false)),
        ("bank_b", Drum::Bank(true)),
        ("single", Drum::Multi(false)),
        ("multi", Drum::Multi(true)),
        ("capture", Drum::Capture),
        ("capture_length", Drum::CaptureLength),
        ("release_fx", Drum::Release),
        ("release_fx_next", Drum::ReleaseNext),
    ] {
        all.push((format!("rekordcraft_drum_{item}"), drum));
    }
    let beats = fx::BEAT_LABELS.iter().zip(0..).map(|(b, k)| (b.replace('/', "_"), k));
    // The rolls end at 8 beats.
    all.extend(beats.clone().take(fx::BEATS.len() - 1).map(|(b, k)| (format!("rekordcraft_drum_roll_{b}"), Drum::Roll(k))));
    all.extend(beats.map(|(b, k)| (format!("rekordcraft_drum_trans_{b}"), Drum::Trans(k))));
    all
}

/// The group of Ableton Link's controls.
pub const LINK: &str = "[AbletonLink]";

/// MIX POINT LINK's functions, each `[ChannelN],rekordcraft_mpl_<name>`: a link's on and off, its
/// SILENT, the next and the last cue as the point, the panel.
pub const MPL: [&str; 5] = ["link", "silent", "next", "back", "panel"];

/// What a controller asked of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum AppAction {
    /// Load the selected track into a deck (`[Channel1]`, `[Sampler3]`, `[PreviewDeck1]`).
    LoadSelected { group: String, play: bool },
    LoadIntoFirstStopped,
    /// Move the selection in the focused list by rows.
    MoveVertical(i32),
    /// Scroll the focused list by pages.
    ScrollVertical(i32),
    MoveHorizontal(i32),
    /// Move the keyboard focus between the sidebar and the track list.
    MoveFocus(i32),
    /// Open the selected sidebar item, or load the selected track.
    GoToItem,
    /// Move the selection in the sidebar.
    SelectPlaylist(i32),
    /// Select a track in the track list.
    SelectTrack(i32),
    ToggleSidebarItem,
    ToggleRecording,
    MaximizeLibrary(bool),
    /// Instant double: load into `group` the track of deck `from` (1-based), at its position.
    Clone { group: String, from: u8 },
    /// The controller's pads went to another mode; the deck's pads on screen follow. 1–11 are
    /// the pad mode menu's entries in its order (1 HOT CUE, 2 PAD FX 1, 3 SLICER, 4 BEAT JUMP,
    /// 5 BEAT LOOP, 6 KEYBOARD, 7 KEY SHIFT, 8 SEQ. CALL, 9 ACT. CENSR, 10 STEMS, 11 MEMORY
    /// CUE), 12 is PAD FX 2, 13 is SLICER LOOP, 14 SAMPLE SCRATCH;
    /// 15 is SAMPLER, which the pads on screen do not have.
    PadMode { group: String, mode: u8 },
    /// A pad (0–7) pressed or let go.
    Pad { group: String, kind: PadKind, pad: u8, down: bool },
    /// Sort the track list by a Mixxx column id (1 artist, 2 title, 15 BPM…); the same column
    /// again flips the order.
    SortColumn(i32),
    /// The sampler's sequence onto a deck.
    SequenceLoad { group: String },
    /// SLICER's eight slices of the deck into the sampler.
    SlicerCapture { group: String },
    /// One of [`MPL`].
    Mpl { group: String, what: &'static str },
    /// A function of GROOVE CIRCUIT pressed or let go.
    Drum { group: String, drum: Drum, down: bool },
    /// Ableton Link's tempo: a tap, or tenths of a BPM.
    LinkTap,
    LinkStep(i32),
}

#[derive(Clone, Copy, Debug)]
enum Helper {
    Up,
    Down,
    UpSmall,
    DownSmall,
    SetDefault,
    SetZero,
    SetOne,
    SetMinusOne,
    Toggle,
    MinusToggle,
    /// Add to the value (key steps in semitones).
    Add(f64),
}

#[derive(Clone, Copy, Debug)]
enum AppKind {
    Load { play: bool },
    LoadFirstStopped,
    Vertical(i32),
    VerticalBy,
    Scroll(i32),
    ScrollBy,
    Horizontal(i32),
    HorizontalBy,
    Focus(i32),
    FocusBy,
    GoTo,
    Playlist(i32),
    PlaylistBy,
    Track(i32),
    TrackBy,
    ToggleItem,
    Recording,
    Maximize,
    Clone,
    PadMode,
    Pad(PadKind, u8),
    Sort,
    SequenceLoad,
    SlicerCapture,
    Mpl(&'static str),
    Drum(Drum),
    LinkTap,
    LinkStep(i32),
    LinkStepBy,
}

/// Writes that need more than a stored value, noted as they happen so none is lost between
/// two polls (an encoder sent +1 twice is two steps).
#[derive(Default)]
pub struct Surface {
    helpers: HashMap<ControlId, (Helper, Arc<Control>)>,
    app: HashMap<ControlId, (AppKind, String)>,
    helper_queue: Mutex<Vec<(ControlId, f64)>>,
    app_queue: Mutex<Vec<AppAction>>,
}

impl Surface {
    /// Register the controls on top of the engine's. Call once, after the engine is built.
    pub fn register(reg: &Registry) -> Arc<Surface> {
        let mut s = Surface::default();
        // Knob helpers for every knob the engine has.
        let pots: Vec<Arc<Control>> = reg
            .keys()
            .into_iter()
            .filter_map(|k| reg.get(&k))
            .filter(|c| crate::soft::applies(c))
            .collect();
        for c in pots {
            s.add_helpers(reg, &c);
        }
        let decks = reg.value("[App]", "num_decks").unwrap_or(4.0) as u32;
        let samplers = reg.value("[App]", "num_samplers").unwrap_or(16.0) as u32;
        let mut players: Vec<String> = (1..=decks).map(|n| format!("[Channel{n}]")).collect();
        players.extend((1..=samplers).map(|n| format!("[Sampler{n}]")));
        players.push("[PreviewDeck1]".into());
        for g in &players {
            s.app_control(reg, g, "LoadSelectedTrack", PUSH, AppKind::Load { play: false });
            s.app_control(reg, g, "LoadSelectedTrackAndPlay", PUSH, AppKind::Load { play: true });
            s.app_control(reg, g, "CloneFromDeck", Behavior::Plain, AppKind::Clone);
            if g.starts_with("[Channel") {
                s.app_control(reg, g, "rekordcraft_pad_mode", Behavior::Plain, AppKind::PadMode);
                s.app_control(reg, g, "rekordcraft_sequence_load", PUSH, AppKind::SequenceLoad);
                s.app_control(reg, g, "rekordcraft_slicer_capture", PUSH, AppKind::SlicerCapture);
                for what in MPL {
                    s.app_control(reg, g, &format!("rekordcraft_mpl_{what}"), PUSH, AppKind::Mpl(what));
                }
                register_lights(reg, g);
                for (item, drum) in drum_controls() {
                    s.app_control(reg, g, &item, PUSH, AppKind::Drum(drum));
                }
                for k in 0..8 {
                    s.app_control(reg, g, &format!("rekordcraft_pad_{}", k + 1), PUSH, AppKind::Pad(PadKind::Screen, k));
                    s.app_control(reg, g, &format!("rekordcraft_pad_{}_shift", k + 1), PUSH, AppKind::Pad(PadKind::ScreenShift, k));
                }
                for mode in MODE_PADS {
                    for k in 0..8 {
                        s.app_control(reg, g, &format!("rekordcraft_mode_{mode}_pad_{}", k + 1), PUSH, AppKind::Pad(PadKind::Mode(mode), k));
                    }
                }
                for k in 0..8 {
                    s.app_control(reg, g, &format!("rekordcraft_mode_14_pad_{}_shift", k + 1), PUSH, AppKind::Pad(PadKind::ModeShift(14), k));
                }
                for mode in [2, 4, 6, 7, 12] {
                    for (k, item) in ["next", "back"].into_iter().enumerate() {
                        s.app_control(reg, g, &format!("rekordcraft_mode_{mode}_page_{item}"), PUSH, AppKind::Pad(PadKind::Page(mode), k as u8));
                    }
                }
                for k in 0..4 {
                    s.app_control(reg, g, &format!("rekordcraft_memory_{}", k + 1), PUSH, AppKind::Pad(PadKind::Memory, k));
                    for (item, kind) in [("active_part", PadKind::Stem), ("fx_part", PadKind::StemFx)] {
                        s.app_control(reg, g, &format!("rekordcraft_{item}_{}", k + 1), PUSH, AppKind::Pad(kind, k));
                    }
                }
                for k in 0..8 {
                    for (item, kind) in [("pad_fx_1", PadKind::Fx(1)), ("pad_fx_2", PadKind::Fx(2)), ("slicer", PadKind::Slicer), ("seq_call", PadKind::SeqCall), ("seq_stop", PadKind::SeqStop)] {
                        s.app_control(reg, g, &format!("rekordcraft_{item}_pad_{}", k + 1), PUSH, AppKind::Pad(kind, k));
                    }
                }
            }
            // Old names of loops and hot cues.
            for size in ["0.03125", "0.0625", "0.125", "0.25", "0.5", "1", "2", "4", "8", "16", "32", "64", "128", "256", "512"] {
                alias(reg, g, &format!("beatloop_{size}"), &format!("beatloop_{size}_activate"));
            }
            for n in 1..=36 {
                alias(reg, g, &format!("hotcue_{n}_activatecue"), &format!("hotcue_{n}_activate"));
            }
            // Key: a semitone, or ten cents, up or down; back to the track's key.
            if let Some(adj) = reg.find(g, "pitch_adjust") {
                for (item, h) in [
                    ("pitch_up", Helper::Add(1.0)),
                    ("pitch_down", Helper::Add(-1.0)),
                    ("pitch_up_small", Helper::Add(0.1)),
                    ("pitch_down_small", Helper::Add(-0.1)),
                    ("reset_key", Helper::SetDefault),
                ] {
                    let c = reg.add(g, item, PUSH, 0.0, false);
                    s.helpers.insert(c.id, (h, adj.clone()));
                }
            }
        }
        for (item, kind, b) in [
            ("MoveUp", AppKind::Vertical(-1), PUSH),
            ("MoveDown", AppKind::Vertical(1), PUSH),
            ("MoveVertical", AppKind::VerticalBy, Behavior::Encoder),
            ("ScrollUp", AppKind::Scroll(-1), PUSH),
            ("ScrollDown", AppKind::Scroll(1), PUSH),
            ("ScrollVertical", AppKind::ScrollBy, Behavior::Encoder),
            ("MoveLeft", AppKind::Horizontal(-1), PUSH),
            ("MoveRight", AppKind::Horizontal(1), PUSH),
            ("MoveHorizontal", AppKind::HorizontalBy, Behavior::Encoder),
            ("MoveFocusForward", AppKind::Focus(1), PUSH),
            ("MoveFocusBackward", AppKind::Focus(-1), PUSH),
            ("MoveFocus", AppKind::FocusBy, Behavior::Encoder),
            ("GoToItem", AppKind::GoTo, PUSH),
        ] {
            s.app_control(reg, "[Library]", item, b, kind);
        }
        for (item, kind, b) in [
            ("SelectNextPlaylist", AppKind::Playlist(1), PUSH),
            ("SelectPrevPlaylist", AppKind::Playlist(-1), PUSH),
            ("SelectPlaylist", AppKind::PlaylistBy, Behavior::Encoder),
            ("ToggleSelectedSidebarItem", AppKind::ToggleItem, PUSH),
            ("SelectNextTrack", AppKind::Track(1), PUSH),
            ("SelectPrevTrack", AppKind::Track(-1), PUSH),
            ("SelectTrackKnob", AppKind::TrackBy, Behavior::Encoder),
            ("LoadSelectedIntoFirstStopped", AppKind::LoadFirstStopped, PUSH),
        ] {
            s.app_control(reg, "[Playlist]", item, b, kind);
        }
        for (item, kind, b) in [("tap", AppKind::LinkTap, PUSH), ("bpm_up", AppKind::LinkStep(1), PUSH), ("bpm_down", AppKind::LinkStep(-1), PUSH), ("bpm", AppKind::LinkStepBy, Behavior::Encoder)] {
            s.app_control(reg, LINK, item, b, kind);
        }
        s.app_control(reg, "[Library]", "sort_column_toggle", Behavior::Plain, AppKind::Sort);
        s.app_control(reg, "[Recording]", "toggle_recording", PUSH, AppKind::Recording);
        reg.add("[Recording]", "status", Behavior::Plain, 0.0, false);
        s.app_control(reg, "[Skin]", "show_maximized_library", TOGGLE, AppKind::Maximize);
        alias(reg, "[Master]", "maximize_library", "[Skin]show_maximized_library");
        s.effect_units(reg);
        compat(reg, &players);
        Arc::new(s)
    }

    fn add_helpers(&mut self, reg: &Registry, c: &Arc<Control>) {
        let k = &c.key;
        for (suffix, h) in [
            ("_up", Helper::Up),
            ("_down", Helper::Down),
            ("_up_small", Helper::UpSmall),
            ("_down_small", Helper::DownSmall),
            ("_set_default", Helper::SetDefault),
            ("_set_zero", Helper::SetZero),
            ("_set_one", Helper::SetOne),
            ("_set_minus_one", Helper::SetMinusOne),
            ("_toggle", Helper::Toggle),
            ("_minus_toggle", Helper::MinusToggle),
        ] {
            let item = format!("{}{suffix}", k.item);
            if reg.find(&k.group, &item).is_some() {
                continue;
            }
            let h_c = reg.add(&k.group, &item, PUSH, 0.0, false);
            self.helpers.insert(h_c.id, (h, c.clone()));
        }
    }

    fn app_control(&mut self, reg: &Registry, group: &str, item: &str, b: Behavior, kind: AppKind) {
        if reg.find(group, item).is_some() {
            return;
        }
        let c = reg.add(group, item, b, 0.0, false);
        self.app.insert(c.id, (kind, group.to_string()));
    }

    /// `[EffectRack1_EffectUnitN]` and their three effect slots, as Mixxx's `EffectChain` and
    /// `EffectSlot` define them.
    /// The engine has the effect units (`rekordcraft_engine::fx`); these are the controls
    /// around them it leaves out, and the knob helpers on theirs.
    fn effect_units(&mut self, reg: &Registry) {
        let decks = reg.value("[App]", "num_decks").unwrap_or(4.0) as u32;
        let samplers = reg.value("[App]", "num_samplers").unwrap_or(16.0) as u32;
        // Inputs the engine cannot route yet: their switches do nothing.
        let mut unrouted: Vec<String> = (1..=samplers).map(|n| format!("[Sampler{n}]")).collect();
        unrouted.extend(["[Microphone]", "[Auxiliary1]"].map(String::from));
        for u in 1..=fx::UNITS {
            let g = format!("[EffectRack1_EffectUnit{u}]");
            reg.add(&g, "num_effectslots", Behavior::Plain, fx::SLOTS as f64, false);
            reg.add(&g, "num_chain_presets", Behavior::Plain, 0.0, false);
            reg.add(&g, "loaded_chain_preset", Behavior::Plain, 0.0, false);
            reg.add(&g, "next_chain_preset", PUSH, 0.0, false);
            reg.add(&g, "prev_chain_preset", PUSH, 0.0, false);
            reg.add(&g, "chain_preset_selector", Behavior::Encoder, 0.0, false);
            alias(reg, &g, "next_chain", "next_chain_preset");
            alias(reg, &g, "prev_chain", "prev_chain_preset");
            alias(reg, &g, "chain_selector", "chain_preset_selector");
            reg.add(&g, "show_focus", TOGGLE, 0.0, false);
            reg.add(&g, "controller_input_active", TOGGLE, 0.0, false);
            reg.add(&g, "show_parameters", TOGGLE, 0.0, false);
            for r in &unrouted {
                reg.add(&g, &format!("group_{r}_enable"), POWER, 0.0, false);
            }
            for item in ["mix", "super1"] {
                if let Some(c) = reg.find(&g, item) {
                    self.add_helpers(reg, &c);
                }
            }
            for e in 1..=fx::SLOTS {
                let eg = format!("[EffectRack1_EffectUnit{u}_Effect{e}]");
                reg.add(&eg, "num_parameterslots", Behavior::Plain, fx::PARAMS as f64, false);
                reg.add(&eg, "num_button_parameterslots", Behavior::Plain, fx::BUTTONS as f64, false);
                let mut knobs = vec!["meta".to_string()];
                for p in 1..=fx::PARAMS {
                    knobs.push(format!("parameter{p}"));
                    reg.add(&eg, &format!("parameter{p}_type"), Behavior::Plain, 0.0, false);
                }
                for p in 1..=fx::BUTTONS {
                    reg.add(&eg, &format!("button_parameter{p}_type"), Behavior::Plain, 0.0, false);
                }
                for k in knobs {
                    if let Some(c) = reg.find(&eg, &k) {
                        self.add_helpers(reg, &c);
                    }
                }
            }
        }
        // Mixxx 1.x's flanger: its deck switches are unit 1's deck switches.
        for n in 1..=decks {
            let g = format!("[Channel{n}]");
            alias(reg, &g, "flanger", &format!("[EffectRack1_EffectUnit1]group_{g}_enable"));
        }
        for item in ["lfoDepth", "lfoDelay", "lfoPeriod"] {
            reg.add("[Flanger]", item, Behavior::pot(0.0, 1.0), 0.5, false);
        }
    }

    /// Called for every value a controller writes.
    pub fn note(&self, c: &Control, v: f64) {
        if self.helpers.contains_key(&c.id) {
            self.helper_queue.lock().unwrap().push((c.id, v));
        }
        if let Some((kind, group)) = self.app.get(&c.id) {
            if let Some(a) = app_action(*kind, group, v) {
                self.app_queue.lock().unwrap().push(a);
            }
        }
    }

    /// Apply the knob helpers pressed since the last call (controller thread).
    pub fn process(&self, reg: &Registry) {
        let q = std::mem::take(&mut *self.helper_queue.lock().unwrap());
        for (id, v) in q {
            if v <= 0.0 {
                continue;
            }
            let Some((h, c)) = self.helpers.get(&id) else { continue };
            let p = c.get_param();
            match h {
                Helper::Up => reg.set_param(c, p + 0.1),
                Helper::Down => reg.set_param(c, p - 0.1),
                Helper::UpSmall => reg.set_param(c, p + 0.01),
                Helper::DownSmall => reg.set_param(c, p - 0.01),
                Helper::SetDefault => reg.reset(c),
                Helper::SetZero => reg.set(c, 0.0),
                Helper::SetOne => reg.set(c, 1.0),
                Helper::SetMinusOne => reg.set(c, -1.0),
                Helper::Toggle => reg.set(c, if c.get() > 0.0 { 0.0 } else { 1.0 }),
                Helper::MinusToggle => reg.set(c, if c.get() > 0.0 { -1.0 } else { 1.0 }),
                Helper::Add(d) => reg.set(c, c.get() + d),
            }
        }
    }

    /// Whether there are app actions waiting.
    pub fn has_app_actions(&self) -> bool {
        !self.app_queue.lock().unwrap().is_empty()
    }

    /// The app's work, oldest first (UI thread).
    pub fn take_app_actions(&self) -> Vec<AppAction> {
        std::mem::take(&mut *self.app_queue.lock().unwrap())
    }
}

/// What the app shows on deck `g`'s pads, for the controllers' lights.
pub fn register_lights(reg: &Registry, g: &str) {
    let lit = |item: &str| drop(reg.add(g, item, Behavior::Plain, 0.0, false));
    lit("rekordcraft_pad_mode_shown");
    for k in 1..=8 {
        lit(&format!("rekordcraft_pad_{k}_lit"));
        for mode in MODE_PADS {
            lit(&format!("rekordcraft_mode_{mode}_pad_{k}_lit"));
        }
    }
    for k in 1..=4 {
        lit(&format!("rekordcraft_active_part_{k}_lit"));
        lit(&format!("rekordcraft_fx_part_{k}_lit"));
    }
    lit("rekordcraft_mpl_linked");
    lit("rekordcraft_mpl_silent_on");
    for (item, _) in drum_controls() {
        lit(&format!("{item}_lit"));
    }
}

fn app_action(kind: AppKind, group: &str, v: f64) -> Option<AppAction> {
    let steps = v.round() as i32;
    let pressed = v > 0.0;
    Some(match kind {
        AppKind::Load { play } if pressed => AppAction::LoadSelected { group: group.to_string(), play },
        AppKind::LoadFirstStopped if pressed => AppAction::LoadIntoFirstStopped,
        AppKind::Vertical(d) if pressed => AppAction::MoveVertical(d),
        AppKind::VerticalBy if steps != 0 => AppAction::MoveVertical(steps),
        AppKind::Scroll(d) if pressed => AppAction::ScrollVertical(d),
        AppKind::ScrollBy if steps != 0 => AppAction::ScrollVertical(steps),
        AppKind::Horizontal(d) if pressed => AppAction::MoveHorizontal(d),
        AppKind::HorizontalBy if steps != 0 => AppAction::MoveHorizontal(steps),
        AppKind::Focus(d) if pressed => AppAction::MoveFocus(d),
        AppKind::FocusBy if steps != 0 => AppAction::MoveFocus(steps),
        AppKind::GoTo if pressed => AppAction::GoToItem,
        AppKind::Playlist(d) if pressed => AppAction::SelectPlaylist(d),
        AppKind::PlaylistBy if steps != 0 => AppAction::SelectPlaylist(steps),
        AppKind::Track(d) if pressed => AppAction::SelectTrack(d),
        AppKind::TrackBy if steps != 0 => AppAction::SelectTrack(steps),
        AppKind::ToggleItem if pressed => AppAction::ToggleSidebarItem,
        AppKind::Recording if pressed => AppAction::ToggleRecording,
        AppKind::Maximize => AppAction::MaximizeLibrary(pressed),
        AppKind::Clone if steps > 0 => AppAction::Clone { group: group.to_string(), from: steps.min(255) as u8 },
        AppKind::PadMode if (1..=15).contains(&steps) => AppAction::PadMode { group: group.to_string(), mode: steps as u8 },
        AppKind::Pad(kind, pad) => AppAction::Pad { group: group.to_string(), kind, pad, down: pressed },
        AppKind::Drum(drum) => AppAction::Drum { group: group.to_string(), drum, down: pressed },
        AppKind::SequenceLoad if pressed => AppAction::SequenceLoad { group: group.to_string() },
        AppKind::SlicerCapture if pressed => AppAction::SlicerCapture { group: group.to_string() },
        AppKind::Mpl(what) if pressed => AppAction::Mpl { group: group.to_string(), what },
        AppKind::LinkTap if pressed => AppAction::LinkTap,
        AppKind::LinkStep(d) if pressed => AppAction::LinkStep(d),
        AppKind::LinkStepBy if steps != 0 => AppAction::LinkStep(steps),
        AppKind::Sort if steps != 0 => AppAction::SortColumn(steps),
        _ => return None,
    })
}

/// `alias` names `target` in `group` (or, with a group in brackets first, `target` as a whole
/// key `[Group]item`).
fn alias(reg: &Registry, group: &str, alias: &str, target: &str) {
    let key = if let Some(rest) = target.strip_prefix('[') {
        let end = rest.find(']').map(|i| i + 1).unwrap_or(0);
        ConfigKey::new(&target[..=end], &target[end + 1..])
    } else {
        ConfigKey::new(group, target)
    };
    if reg.get(&key).is_some() && reg.find(group, alias).is_none() {
        reg.alias(ConfigKey::new(group, alias), key);
    }
}

/// Mixxx's old names, and controls of features rekordcraft does not have yet (vinyl control,
/// microphones, Auto DJ, beat grid editing…). Those hold a value and do nothing, so the
/// mappings that connect to them still start; docs/controllers.md lists them.
fn compat(reg: &Registry, players: &[String]) {
    // The main mix was `[Master]` until Mixxx 2.4; the engine keeps that name.
    for k in reg.keys().into_iter().filter(|k| k.group == "[Master]") {
        if reg.find("[Main]", &k.item).is_none() {
            reg.alias(ConfigKey::new("[Main]", &k.item), k.clone());
        }
    }
    for g in ["[Master]", "[Main]"] {
        alias(reg, g, "VuMeter", "[Master]vu_meter");
        alias(reg, g, "VuMeterL", "[Master]vu_meter_left");
        alias(reg, g, "VuMeterR", "[Master]vu_meter_right");
        alias(reg, g, "PeakIndicator", "[Master]peak_indicator");
        alias(reg, g, "peak_indicator_left", "[Master]peak_indicator");
        alias(reg, g, "peak_indicator_right", "[Master]peak_indicator");
        alias(reg, g, "volume", "[Master]gain");
        alias(reg, g, "samplerate", "[App]samplerate");
        alias(reg, g, "headVolume", "[Master]headGain");
    }
    reg.add("[Master]", "num_effectsavailable", Behavior::Plain, 0.0, false);
    alias(reg, "[Main]", "num_effectsavailable", "[Master]num_effectsavailable");
    for g in players {
        alias(reg, g, "VuMeter", "vu_meter");
        alias(reg, g, "VuMeterL", "vu_meter_left");
        alias(reg, g, "VuMeterR", "vu_meter_right");
        alias(reg, g, "PeakIndicator", "peak_indicator");
        alias(reg, g, "pitch", "pitch_adjust");
        let eq = format!("[EqualizerRack1_{g}_Effect1]");
        if reg.find(&eq, "parameter1").is_some() {
            reg.add(&eq, "num_parameters", Behavior::Plain, 3.0, false);
            reg.add(&eq, "num_button_parameters", Behavior::Plain, 3.0, false);
            reg.add(&eq, "loaded", Behavior::Plain, 1.0, false);
        }
        let quick = format!("[QuickEffectRack1_{g}]");
        if reg.find(&quick, "enabled").is_some() {
            reg.add(&quick, "loaded_chain_preset", Behavior::Plain, 0.0, false);
            reg.add(&quick, "num_chain_presets", Behavior::Plain, 0.0, false);
            reg.add(&quick, "next_chain_preset", PUSH, 0.0, false);
            reg.add(&quick, "prev_chain_preset", PUSH, 0.0, false);
            reg.add(&quick, "chain_preset_selector", Behavior::Encoder, 0.0, false);
            alias(reg, &quick, "next_chain", "next_chain_preset");
            alias(reg, &quick, "prev_chain", "prev_chain_preset");
            alias(reg, &quick, "chain_selector", "chain_preset_selector");
        }
        reg.add(g, "update_replaygain_from_pregain", PUSH, 0.0, false);
        reg.add(g, "beat_closest", Behavior::Plain, -1.0, false);
        reg.add(g, "beat_next", Behavior::Plain, -1.0, false);
        for (i, band) in ["Low", "Mid", "High"].iter().enumerate() {
            alias(reg, g, &format!("filter{band}"), &format!("{eq}parameter{}", i + 1));
            alias(reg, g, &format!("filter{band}Kill"), &format!("{eq}button_parameter{}", i + 1));
        }
        for (item, b) in [
            ("repeat", TOGGLE),
            ("bpm_tap", PUSH),
            ("tempo_tap", PUSH),
            ("key", Behavior::Plain),
            ("passthrough", TOGGLE),
            ("vinylcontrol_enabled", TOGGLE),
            ("vinylcontrol_mode", Behavior::Plain),
            ("vinylcontrol_cueing", Behavior::Plain),
            ("vinylcontrol_status", Behavior::Plain),
            ("vinylcontrol_speed_type", Behavior::Plain),
            ("waveform_zoom", Behavior::Plain),
            ("beats_translate_curpos", PUSH),
            ("beats_translate_earlier", PUSH),
            ("beats_translate_later", PUSH),
            ("beats_translate_match_alignment", PUSH),
            ("beats_adjust_faster", PUSH),
            ("beats_adjust_slower", PUSH),
            ("intro_start_activate", PUSH),
            ("intro_end_activate", PUSH),
            ("outro_start_activate", PUSH),
            ("outro_end_activate", PUSH),
        ] {
            reg.add(g, item, b, 0.0, false);
        }
    }
    for (g, items) in [
        ("[AutoDJ]", &["enabled", "fade_now", "shuffle", "skip_next", "add_random"][..]),
        ("[Controls]", &["touch_shift"][..]),
        ("[Skin]", &["show_effectrack", "show_samplers", "show_mixer", "show_library_coverart", "show_superknobs"][..]),
        ("[Samplers]", &["show_samplers"][..]),
        ("[EffectRack1]", &["show"][..]),
        ("[Microphone]", &["talkover", "enabled", "pfl"][..]),
        ("[Microphone1]", &["talkover", "enabled", "pfl"][..]),
        ("[Auxiliary1]", &["enabled", "pfl"][..]),
    ] {
        for item in items {
            reg.add(g, item, TOGGLE, 0.0, false);
        }
    }
    for g in ["[Microphone]", "[Microphone1]", "[Auxiliary1]"] {
        reg.add(g, "volume", Behavior::pot(0.0, 1.0), 1.0, false);
        reg.add(g, "pregain", Behavior::pot(0.0, 4.0), 1.0, false);
        reg.add(g, "orientation", Behavior::Plain, 1.0, false);
    }
}
