//! rekordcraft: a desktop app for preparing USB drives for Pioneer DJ players (export mode).

// No console window behind the app on Windows (debug builds keep it for logs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod applemusic;
mod audio;
mod bank_ui;
mod browser;
mod controllers;
mod cue_menu;
mod cue_trend;
mod deck;
mod device;
mod device_import;
mod device_settings;
mod device_update;
mod diag;
mod drives;
mod duplicates;
mod filters;
mod hold_menu;
mod playlist_files;
mod preferences;
mod recordings;
mod related;
mod jobs;
mod matching;
mod menubar;
mod midi_setting;
mod perform;
mod platform;
mod shortcuts;
mod sidebar;
mod smart_ui;
mod split;
mod stems;
mod theme;
mod thumbs;
mod update;
mod wave;
mod waveform;
mod windiag;
#[cfg(windows)]
mod freeze;
/// Diagnostic branch only: a step for the freeze log.
pub(crate) fn step(_s: &str) {
    #[cfg(windows)]
    freeze::note(_s);
}

use eframe::egui;
use rekordcraft_core::analysis::Analysis;
use rekordcraft_core::export::{DeviceManifest, ExportRequest};
use rekordcraft_core::related::RelatedList;
use rekordcraft_core::library::{Library, Track};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use jobs::{Jobs, Msg};

fn main() -> eframe::Result {
    if let Ok(d) = std::env::var("RC_MAKE") {
        std::thread::scope(|s| (0..12).for_each(|i| drop({ let d = d.clone(); s.spawn(move || windiag::wav(&std::path::Path::new(&d).join(format!("Дорожка №{i}.wav")), 180, i + 1)) })));
        return Ok(());
    }
    #[cfg(windows)]
    rekordcraft_core::windrive::no_disk_dialogs();
    // Before anything else may create the data folder: moves a library kept under the old name.
    let _ = Library::default_root();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rekordcraft")
            .with_inner_size([1440.0, 900.0])
            .with_maximized(true)
            .with_min_inner_size([1000.0, 640.0])
            .with_drag_and_drop(true)
            // Our icon in the Dock and app switcher (eframe shows its own otherwise, over the
            // bundle's .icns).
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/rekordcraft.png")).expect("app icon")),
        ..Default::default()
    };
    let done = eframe::run_native("rekordcraft", options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
    stems::shutdown();
    // The others on Ableton Link hear it at once.
    audio::engine().link.set_on(false);
    done
}

/// How many backups of the collection are kept.
pub(crate) const BACKUPS_KEPT: usize = 10;

#[derive(Clone, PartialEq)]
pub enum View {
    Collection,
    /// A browsing node of the Collection tree (Genre, Artist …), or one of its values.
    Category(Category, Option<String>),
    Playlist(u32),
    History(u32),
    Device(PathBuf),
    /// Explorer: collection tracks inside a folder on disk.
    Folder(PathBuf),
    /// rekordbox's Tag List: a scratch list of up to 100 tracks (the TAG button).
    TagList,
    /// A Hot Cue Bank List.
    Bank(u32),
    /// Sampler › Capture: the samples cut out of tracks.
    Captures,
    /// What a Related Tracks list (by its ID) finds for a deck's track, best first.
    Related(String),
    /// Every track as Track Suggestion ranks it for a deck's track.
    Suggestion(rekordcraft_core::suggestion::Mode),
    /// Tracks whose audio file is not found.
    Missing,
    /// Groups of probable duplicates.
    Duplicates,
    /// Apple Music: All Tracks (None) or a Music playlist / folder by persistent ID.
    AppleMusic(Option<String>),
    /// The same of an iTunes library XML.
    Itunes(Option<String>),
}

impl View {
    /// Whether the list is made for a loaded track; its "#" column is then "Rank".
    pub fn ranked(&self) -> bool {
        matches!(self, View::Related(_) | View::Suggestion(_))
    }

    /// Whether the list has an order of its own, so its "#" column means something. rekordbox
    /// has no such column in All Tracks and the collection's other nodes.
    pub fn numbered(&self) -> bool {
        !matches!(self, View::Collection | View::Category(..) | View::Folder(_) | View::Captures | View::Missing | View::Duplicates)
    }
}

/// The fixed browsing nodes under Collection, as in rekordbox's tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Category {
    DateAdded,
    Genre,
    Artist,
    Album,
}

impl Category {
    pub const ALL: [Category; 4] = [Category::DateAdded, Category::Genre, Category::Artist, Category::Album];

    pub fn name(self) -> &'static str {
        match self {
            Category::DateAdded => "Date Added",
            Category::Genre => "Genre",
            Category::Artist => "Artist",
            Category::Album => "Album",
        }
    }

    /// The track's value under this node; dates group by month.
    pub fn value(self, t: &rekordcraft_core::library::Track) -> String {
        let v = match self {
            Category::DateAdded => t.date_added.get(..7).unwrap_or(&t.date_added),
            Category::Genre => &t.genre,
            Category::Artist => &t.artist,
            Category::Album => &t.album,
        };
        v.trim().to_string()
    }
}

impl Prefs {
    /// ACTIVE CENSOR's sections of an older version to the ones with a beat.
    fn move_censors(&mut self) {
        use perform::censor::Section;
        for (id, old) in std::mem::take(&mut self.perf_censors) {
            let new = &mut self.perf_censor.entry(id).or_default().sections;
            if new.is_empty() {
                for (a, b) in old {
                    // Those of the older version could overlap.
                    if b > a && new.last().is_none_or(|s: &Section| a >= s.end) {
                        new.push(Section::new(a, b));
                    }
                }
            }
        }
        self.perf_censor.retain(|_, c| !c.sections.is_empty());
    }

    fn sync_phrase_display(&mut self, xml: &str) {
        // Only import a switch when rekordbox changed it since the last read.
        for (i, (name, local)) in [("showPhrase", &mut self.settings.phrase_enlarged), ("showPhraseFull", &mut self.settings.phrase_overview)].into_iter().enumerate() {
            let Some((_, rest)) = xml.split_once(&format!("name=\"{name}\"")) else { continue };
            let Some((tag, _)) = rest.split_once('>') else { continue };
            let value = match tag.split_once("val=\"").and_then(|(_, v)| v.split_once('"')) {
                Some(("0", _)) => false,
                Some(("1", _)) => true,
                _ => continue,
            };
            if self.imported_phrases[i] != Some(value) {
                *local = value;
                self.imported_phrases[i] = Some(value);
            }
        }
    }

    pub fn wave_color(&self) -> waveform::WaveColor {
        if self.blue_wave {
            waveform::WaveColor::Blue
        } else if self.three_band {
            waveform::WaveColor::ThreeBand
        } else {
            waveform::WaveColor::Rgb
        }
    }

    pub fn set_wave_color(&mut self, c: waveform::WaveColor) {
        self.blue_wave = c == waveform::WaveColor::Blue;
        self.three_band = c == waveform::WaveColor::ThreeBand;
    }
}

/// UI preferences persisted next to the library.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub columns: Vec<browser::Col>,
    pub camelot: bool,
    /// Key display format › Display key information on the database: keys as they were recorded.
    pub key_original: bool,
    /// Draw waveforms in 3-band colours instead of RGB (unless `blue_wave`).
    pub three_band: bool,
    /// Draw waveforms in the one-colour blue look (wins over `three_band`).
    #[serde(default)]
    pub blue_wave: bool,
    /// Track attributes hidden by the header funnel.
    pub hidden_attrs: Vec<browser::Attribute>,
    /// What the bar counter on the enlarged waveform shows.
    pub beat_count: waveform::BeatCount,
    /// Click on the waveform for PLAY and CUE: on the enlarged waveform a click plays and pauses,
    /// the right button works as CUE.
    pub click_wave_cue: bool,
    /// Active Loop Playback: the track's active loop engages when playback reaches it.
    pub active_loop: bool,
    /// Show the My Tag panel above the track list.
    pub my_tag_panel: bool,
    /// Layout revision, to bring old column sets up to date once (0 in files written before).
    #[serde(default)]
    pub layout: u32,
    /// The four playlist tabs above the track list (rekordbox's playlist palette).
    #[serde(default)]
    pub palette: Vec<Option<u32>>,
    /// Which of the three palette banks (four tabs each) the palette shows.
    #[serde(default)]
    pub palette_bank: u8,
    /// The Tag List's tracks, in order (at most 100, as rekordbox).
    #[serde(default)]
    pub tag_list: Vec<u32>,
    #[serde(default)]
    pub request_catalog: Vec<u32>,
    #[serde(default)]
    pub palette_artwork: bool,
    #[serde(default)]
    pub light_appearance: bool,
    /// The playlist search field over the tree.
    #[serde(default)]
    pub tree_search: bool,
    /// What the bar over the list shows, picked in the sidebar toolbar: 0 Tag List,
    /// 1 Request Catalog, 2–4 palette banks 1–3.
    #[serde(default = "bank_one")]
    pub palette_src: u8,
    /// The bar is opened to show its tracks (the toolbar's ☰ button).
    #[serde(default)]
    pub palette_open: bool,
    /// The second browser under the first (the toolbar's ▭ button).
    #[serde(default)]
    pub sub_browser: bool,
    /// The sub browser beside the list rather than under it.
    pub sub_vertical: bool,
    /// Where the browser's own window was last (split screen).
    #[serde(default)]
    pub split_place: Option<split::Place>,
    /// Layout menu toggles: the deck, the playlist palette, the tree, the Related Tracks panel.
    #[serde(default = "yes")]
    pub show_deck: bool,
    #[serde(default = "yes")]
    pub show_palette: bool,
    /// Where the user puts cues, learnt from the CUE Analysis Playlist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_trend: Option<rekordcraft_core::intelligent_cue::Trend>,
    #[serde(default)]
    pub tree_collapsed: bool,
    /// The tree's shortcuts, by place, and whether their column is shown.
    #[serde(default = "shortcuts::defaults")]
    pub shortcuts: Vec<Option<shortcuts::Shortcut>>,
    #[serde(default)]
    pub shortcuts_open: bool,
    #[serde(default)]
    pub related_panel: bool,
    /// Related Tracks: the condition lists, the one shown, and rekordbox's own as last read.
    pub related_lists: Vec<RelatedList>,
    pub related_current: usize,
    pub related_rekordbox: Vec<RelatedList>,
    /// Track Suggestion: the mode shown.
    pub suggestion: rekordcraft_core::suggestion::Mode,
    /// The panel docked at the right of the track list, as rekordbox's right-hand strip opens
    /// one at a time: My Tag, Related Tracks or Information.
    #[serde(default)]
    pub side: Option<browser::Side>,
    pub panel_widths: std::collections::BTreeMap<String, f32>,
    /// The artwork list (taller rows with a large cover) instead of the track list.
    #[serde(default)]
    pub artwork_view: bool,
    /// The Category Filter (Genre / Artist / Album) above the list.
    #[serde(default)]
    pub category_filter: bool,
    /// The Track Filter (BPM, key, rating, colour, My Tag) above the list.
    #[serde(default)]
    pub track_filter: bool,
    /// Traffic Light: whose track the Key column lights green against (0 = the master
    /// player, 1 = player A, 2 = player B).
    #[serde(default = "player_a")]
    pub traffic: u8,
    /// Traffic Light in Performance mode: 0 = the MASTER deck, 1–4 = that deck.
    #[serde(default)]
    pub perf_traffic: u8,
    /// The tree's Column View tab: browse by Date Added, Genre, Artist, Album.
    #[serde(default)]
    pub column_view: bool,
    /// The master volume knob, 0–1 (0.8 is 0 dB).
    #[serde(default = "master_default")]
    pub master: f32,
    /// Which fields the search box looks in.
    #[serde(default)]
    pub search_fields: browser::SearchFields,
    /// The sidebar section chosen in its strip (Collection, Playlists, Histories…).
    #[serde(default)]
    pub sidebar_section: sidebar::Section,
    /// The player layout menu: 1 PLAYER, 2 PLAYER, DUAL PLAYER, SIMPLE PLAYER or FULL BROWSER.
    #[serde(default)]
    pub player_layout: deck::PlayerLayout,
    /// EXPORT or PERFORMANCE.
    #[serde(default)]
    pub mode: perform::Mode,
    /// Performance mode shows four decks instead of two.
    #[serde(default)]
    pub perf_four: bool,
    /// Performance mode's Vertical layouts (rekordbox's 2Deck / 4Deck Vertical): the waveforms
    /// run top to bottom between the decks, over a smaller mixer.
    #[serde(default)]
    pub perf_vertical: bool,
    /// Performance mode's Browse layout: only the decks' headers and overviews over the
    /// browser (2 or 4 decks, as chosen before).
    #[serde(default)]
    pub perf_browse: bool,
    /// The decks without their pads and platters (rekordbox's Show / Hide Pad and Platter);
    /// only the Horizontal layouts follow it.
    #[serde(default)]
    pub perf_hide_pads: bool,
    /// Performance panels hidden with the top bar's icons (rekordbox's Show/Hide FX, Mixer
    /// and Rec panel).
    #[serde(default)]
    pub perf_hide_fx: bool,
    #[serde(default)]
    pub perf_hide_mixer: bool,
    #[serde(default)]
    pub perf_hide_rec: bool,
    /// Whether Export's recording controls are shown in the top bar.
    #[serde(default)]
    pub export_show_rec: bool,
    /// The SAMPLER panel is shown (rekordbox's Show/Hide Sampler panel; hidden at first).
    #[serde(default)]
    pub perf_show_sampler: bool,
    /// The MIX POINT LINK panel is shown in place of the enlarged waveforms.
    #[serde(default)]
    pub perf_show_mpl: bool,
    /// Its zoom step.
    #[serde(default = "mpl_zoom")]
    pub perf_mpl_zoom: u8,
    /// The GROOVE CIRCUIT panels are hidden (they show once the function is on).
    #[serde(default)]
    pub perf_hide_groove: bool,
    /// GROOVE CIRCUIT's slots, presets and choices.
    #[serde(default)]
    pub perf_groove: perform::GroovePrefs,
    /// MERGE FX: what MERGE FX1–4 are made of, and the panel's choices.
    #[serde(default)]
    pub perf_merge: perform::MergePrefs,
    /// FX1's and FX2's single mode: the effect, its beats and snapshots.
    #[serde(default)]
    pub perf_single_fx: [perform::SinglePrefs; 2],
    /// The Automix playlist and its settings.
    #[serde(default)]
    pub automix: perform::AutomixPrefs,
    /// SYNC RATE (×1 / ×2 / ×½) is hidden on the decks (Preferences › View › Layout ›
    /// Display SYNC RATE, on at first).
    #[serde(default)]
    pub perf_hide_sync_rate: bool,
    /// Preferences › View › Layout › PAD Mode: None is Auto (the PAD Display once a DJ
    /// controller is connected), else the PAD Display (true) or the LIST Display (false).
    #[serde(default)]
    pub perf_pad_display: Option<bool>,
    /// The CFX row's mode, bank, effects and PARAM.
    #[serde(default)]
    pub perf_cfx: perform::CfxPrefs,
    /// The sampler's four banks of 16 slots: track ids, 0 for an empty slot.
    #[serde(default)]
    pub perf_sampler: Vec<u32>,
    /// The sampler bank shown (0–3).
    #[serde(default)]
    pub perf_sampler_bank: u8,
    /// The sampler deck's tempo (rekordbox starts at 120).
    #[serde(default = "sampler_bpm")]
    pub perf_sampler_bpm: f64,
    /// BPM SYNC: the sampler's tempo follows the master deck.
    #[serde(default)]
    pub perf_sampler_sync: bool,
    /// Slot SYNC, one bit per slot of the four banks: the sample plays at the sampler's tempo.
    #[serde(default)]
    pub perf_sampler_slot_sync: u64,
    /// Slot play modes, a bit per slot of the four banks: Loop (else One Shot), Gate, and
    /// Master Tempo turned off (it is on at first, as rekordbox's).
    #[serde(default)]
    pub perf_sampler_loop: u64,
    #[serde(default)]
    pub perf_sampler_gate: u64,
    #[serde(default)]
    pub perf_sampler_mt_off: u64,
    /// The slot BPM's /2 and x2, per slot of the four banks: the file's BPM times 2^n.
    #[serde(default)]
    pub perf_sampler_bpm_shift: Vec<i8>,
    /// Each slot's GAIN (linear, 1 = 0 dB), per slot of the four banks.
    #[serde(default)]
    pub perf_sampler_slot_gain: Vec<f32>,
    /// The PAD FX pads that are not rekordbox's own (`perform::padfx`).
    #[serde(default)]
    pub perf_pad_fx: std::collections::BTreeMap<u8, perform::padfx::PadSet>,
    /// Each slot's start point in milliseconds, per slot of the four banks.
    #[serde(default)]
    pub perf_sampler_start: Vec<u32>,
    /// Each slot's colour (0 = rekordbox's purple, 1–16 its palette), per slot of the four banks.
    #[serde(default)]
    pub perf_sampler_color: Vec<u8>,
    /// The sampler's Q: slots start on the next beat, and the sequencer records on its grid.
    #[serde(default)]
    pub perf_sampler_q: bool,
    /// MASTER: the sampler deck leads the decks' sync.
    #[serde(default)]
    pub perf_sampler_master: bool,
    /// The sequencer's length in bars (1, 2 or 4) and the pattern shown (0–7).
    #[serde(default = "one_bar")]
    pub perf_sampler_bars: u8,
    #[serde(default)]
    pub perf_sampler_pattern: u8,
    /// The saved sequences, eight at most: their bars and (slot, beat) hits.
    #[serde(default)]
    pub perf_sampler_seqs: Vec<SavedSeq>,
    /// ACTIVE CENSOR per track.
    #[serde(default)]
    pub perf_censor: HashMap<u32, perform::censor::TrackCensor>,
    /// Its sections before they had a beat: (in, out) in seconds. Moved over at the start.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub perf_censors: HashMap<u32, Vec<(f64, f64)>>,
    /// The Preferences window's settings (rekordbox's categories).
    #[serde(default)]
    pub settings: Settings,
    /// MIDI / HID controllers by device: mapping, on or off, settings.
    #[serde(default)]
    pub controllers: std::collections::BTreeMap<String, controllers::ControllerPref>,
    /// Track list column widths taken from rekordbox (others use their defaults).
    pub column_widths: Vec<(browser::Col, f32)>,
    /// Bumped when widths come from rekordbox, so the list and the tree start from them.
    pub layout_gen: u32,
    /// The tree's width, from rekordbox.
    pub sidebar_width: Option<f32>,
    /// rekordbox's browse layout as last taken, so it is taken again only when rekordbox's
    /// changed and changes made here stand otherwise.
    pub rekordbox_browse: Option<String>,
    imported_phrases: [Option<bool>; 2],
}

/// What the Preferences window sets, grouped as rekordbox groups it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // View › Display Type
    pub tooltips: bool,
    pub export_keys: deck::keys::Bindings,
    pub perf_keys: perform::keymap::KeyMaps,
    /// The track list's text size and whether it is bold.
    pub list_font: f32,
    pub list_bold: bool,
    /// Extra space between the list's rows (0–8 px).
    pub line_spacing: f32,
    // View › Layout
    /// Sidebar sections switched off in "Media Browser".
    pub hidden_sections: Vec<sidebar::Section>,
    pub hot_cue_bank_lists: bool,
    pub playlist_search: bool,
    pub all_tracks_in_playlists: bool,
    pub tree_counts: bool,
    // Audio
    pub output_device: Option<String>,
    pub record_source: u8,
    /// The audio input that can be recorded, by name (empty: the system's default), and its
    /// level in dB.
    pub record_input: Option<String>,
    pub record_level: f32,
    pub mic: perform::mic::MicSettings,
    /// Buffer size in frames (0: the device's default).
    pub buffer: u32,
    /// Output pair of the master (0 = channels 1–2) and of the headphones (None: no phones).
    pub main_pair: u8,
    pub head_pair: Option<u8>,
    pub booth_pair: Option<u8>,
    /// dB.
    pub booth_level: f32,
    /// Mixer Mode External: decks 1–4, the sampler and the preview on pairs of their own.
    pub external_mixer: bool,
    pub external_pairs: rekordcraft_engine::external::Pairs,
    pub click_sound: u8,
    pub click_level: u8,
    /// Preview Volume (PERFORMANCE mode), 0–1 of the slider.
    pub preview_volume: f32,
    /// PC MASTER OUT: the master on the computer's speakers too.
    pub pc_master_out: bool,
    // Analysis
    /// Track Analysis Mode: one tempo for the track, or one that follows it.
    pub analysis_mode: rekordcraft_core::dynamic::Mode,
    /// Export to exFAT drives without the note about which players read them.
    pub exfat_note_off: bool,
    pub bpm_lo: u16,
    pub bpm_hi: u16,
    /// Track Analysis Setting › BPM / Grid. Off: a track keeps the grid it has.
    pub analyze_grid: bool,
    pub analyze_key: bool,
    /// Key Analysis › Write the value to the ID3 tag.
    pub write_key: bool,
    pub analysis_process: jobs::AnalysisProcess,
    /// Track Analysis Setting › Phrase: detect phrases and export them (`PSSI`).
    pub analyze_phrase: bool,
    pub auto_analyze: bool,
    /// CUE Analysis: cues set when a track is analysed.
    pub intelligent_cue: rekordcraft_core::intelligent_cue::Settings,
    /// View › Layout › CUE Analysis Playlist: shown in the tree.
    pub cue_playlist: bool,
    /// View › Layout › Phrases: the phrase strip on the enlarged (detail) and full (overview) waveforms.
    pub phrase_enlarged: bool,
    pub phrase_overview: bool,
    /// View › Layout › Vocal: where the vocals are, over the enlarged and the full waveforms.
    pub vocal_enlarged: bool,
    pub vocal_overview: bool,
    /// Always show types of phrases: their names stay; else only under the pointer.
    pub phrase_names: bool,
    /// View › Display Type: keep the selected track in the centre of the list.
    pub selected_center: bool,
    /// View › Display Type: highlight the tracks played this session.
    pub highlight_played: bool,
    /// View › Display Type › Switch JOG Display: false CURRENT CUE / SLIP, true HOT CUE COUNTDOWN.
    pub jog_countdown: bool,
    /// View › Display Type › Full/Preview Waveform: Half Waveform.
    pub half_wave: bool,
    /// View › Display Type › Traffic Light: how many related keys light, 1–4.
    pub traffic_range: u8,
    /// View › Color › HOT CUE color.
    pub hot_cue_color: waveform::HotCueColor,
    /// View › Color › PAD FX color: by effect, 1–16 in the pads' palette. Not listed: its own.
    pub padfx_colors: std::collections::BTreeMap<String, u8>,
    /// View › Color › SAMPLER color: the slot buttons in the track's frequency colour instead
    /// of each slot's own (Fixed, rekordbox's default).
    pub sampler_color_sync: bool,
    /// Preferences › Advanced › Other › HOT CUE: Smart Cue (calling a hot cue makes it the cue
    /// point) and Gate Cue (on a stopped deck a hot cue plays only while held). Both off, as
    /// rekordbox's defaults.
    pub smart_cue: bool,
    pub gate_cue: bool,
    /// View › Display Type › Enlarged Waveform: Custom (else Auto) and the order of the four
    /// decks' waveforms across (Horizontal) and down (Vertical): 0 "1-2-3-4", 1 "3-1-2-4".
    pub wave_order_custom: bool,
    pub wave_order_h: u8,
    pub wave_order_v: u8,
    /// View › Layout › Browser panel: hot cues and memory cues on the Preview column's waveform.
    pub preview_cue_markers: bool,
    /// Advanced › rekordbox xml: write the beat grids (BPM change points) into an exported XML.
    pub xml_grid: bool,
    /// Controller › Sampler.
    pub sampler: perform::SamplerSettings,
    /// Controller › MIX POINT LINK.
    pub mpl: perform::MplSettings,
    /// Extensions › STEMS.
    pub stems: StemsSettings,
    // DJ System › General: shown on the players, written to the drive on export.
    /// 0 BLUE, 1 RGB, 2 3Band.
    pub cdj_wave_color: u8,
    pub cdj_wave_left: bool,
    pub cdj_divisions_phrase: bool,
    pub device_template: Option<rekordcraft_core::device_settings::DeviceSettings>,
    #[serde(default)]
    pub jog_image_source: Option<PathBuf>,
    // DJ System › Device
    pub remove_playlist_tracks: bool,
    pub auto_import_history: bool,
    /// Advanced › rekordbox library: show rekordbox's own library (its tracks and playlist
    /// tree) and keep it up to date whenever rekordbox changes it.
    pub rekordbox_library: bool,
    /// Advanced › rekordbox library: take rekordbox's browse settings (the track list's
    /// columns, their order and widths, its sort, the tree's width) when rekordbox changed them.
    pub rekordbox_browse: bool,
    /// Advanced › rekordbox library: write changes made here (ratings, colours, comments,
    /// playlists and folders) into rekordbox's library, while rekordbox is closed.
    pub rekordbox_write: bool,
    /// Controller › Deck › Auto Cue, per deck; `None` follows rekordbox's own setting.
    pub auto_cue: Option<[bool; 4]>,
    /// Controller › Deck › Auto Cue Level: an index into rekordbox's levels (−36 … −78 dB),
    /// 8 = MEMORY; `None` follows rekordbox's own setting.
    pub auto_cue_level: Option<u8>,
    /// Controller › Deck and Mixer: the rest of them.
    pub controller: preferences::controller::ControllerSettings,
    // Advanced
    pub rekordbox_xml: Option<PathBuf>,
    /// Advanced › Database: iTunes Library File; without one, iTunes' own where it is.
    pub itunes_xml: Option<PathBuf>,
    /// A custom folder for new recordings, or the default Music folder.
    pub recordings_folder: Option<PathBuf>,
    pub recording: recordings::RecordingSettings,
    /// Where Import Playlist copies a drive's tracks; `None` is Music/rekordcraft/Imported from Device.
    pub device_import_folder: Option<PathBuf>,
    pub color_names: Vec<String>,
    /// Advanced › Database: Music's Grouping becomes the label of a track imported from it.
    pub grouping_label: bool,
    /// Advanced › Other › Export Loop As WAV: the file's sample rate.
    pub loop_wav_rate: u32,
    /// Advanced › Browse › Drop-down menu: a track held for a second opens its menu.
    pub hold_menu: bool,
    pub tag_list_remove_on_load: bool,
    pub tag_list_clear_on_exit: bool,
    /// Track Information edits also go into the audio files' tags.
    pub write_tags: bool,
    /// Advanced › Browse › Playback time setting: seconds a deck of PERFORMANCE plays without a
    /// pause before its track goes into Histories and shows as played, 1–60.
    pub played_time: u8,
    /// Advanced › Browse › Library Protection: tracks and lists are not edited, deleted or
    /// imported by hand.
    pub library_protection: bool,
    /// Advanced › Browse › Edit Library: a double-click on a cell edits it (Alt loads the track);
    /// off, one click edits and a double-click loads.
    pub dblclick_edit: bool,
    /// Folders searched for files that moved (Advanced › Auto Relocate Search Folders).
    /// Auto Relocate Search Folders: the standard folders, as rekordbox offers them …
    pub relocate_music: bool,
    pub relocate_movies: bool,
    pub relocate_desktop: bool,
    /// … and the "Specified user folders".
    pub relocate_folders: Vec<PathBuf>,
    /// Look for a newer release on GitHub at start.
    pub check_updates: bool,
    /// A version the user chose not to install ("Skip This Version").
    pub skipped_update: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tooltips: true,
            export_keys: Default::default(),
            perf_keys: Default::default(),
            list_font: 14.5,
            list_bold: false,
            line_spacing: 0.0,
            hidden_sections: Vec::new(),
            hot_cue_bank_lists: true,
            playlist_search: true,
            all_tracks_in_playlists: true,
            tree_counts: true,
            output_device: None,
            record_source: 0,
            record_input: None,
            record_level: 0.0,
            mic: Default::default(),
            buffer: 0,
            main_pair: 0,
            head_pair: None,
            booth_pair: None,
            booth_level: 0.0,
            external_mixer: false,
            external_pairs: std::array::from_fn(|k| Some(k as u8)),
            click_sound: 0,
            click_level: 1,
            preview_volume: 0.5,
            pc_master_out: false,
            analysis_mode: Default::default(),
            exfat_note_off: false,
            bpm_lo: 70,
            bpm_hi: 180,
            analyze_grid: true,
            analyze_key: true,
            write_key: false,
            analysis_process: Default::default(),
            analyze_phrase: true,
            auto_analyze: true,
            intelligent_cue: Default::default(),
            cue_playlist: true,
            phrase_enlarged: true,
            phrase_overview: true,
            vocal_enlarged: true,
            vocal_overview: true,
            phrase_names: true,
            selected_center: false,
            highlight_played: false,
            jog_countdown: false,
            half_wave: false,
            traffic_range: 4,
            hot_cue_color: Default::default(),
            padfx_colors: Default::default(),
            sampler_color_sync: false,
            smart_cue: false,
            gate_cue: false,
            wave_order_custom: false,
            wave_order_h: 0,
            wave_order_v: 0,
            preview_cue_markers: true,
            xml_grid: true,
            stems: Default::default(),
            cdj_wave_color: 1,
            cdj_wave_left: false,
            cdj_divisions_phrase: true,
            device_template: None,
            jog_image_source: None,
            remove_playlist_tracks: true,
            auto_import_history: false,
            rekordbox_library: true,
            rekordbox_browse: true,
            rekordbox_write: true,
            auto_cue: None,
            auto_cue_level: None,
            controller: Default::default(),
            sampler: Default::default(),
            mpl: Default::default(),
            rekordbox_xml: None,
            itunes_xml: None,
            recordings_folder: None,
            recording: Default::default(),
            device_import_folder: None,
            color_names: ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"].iter().map(|s| s.to_string()).collect(),
            hold_menu: true,
            grouping_label: false,
            loop_wav_rate: 48_000,
            tag_list_remove_on_load: false,
            tag_list_clear_on_exit: false,
            write_tags: true,
            played_time: 60,
            library_protection: false,
            dblclick_edit: false,
            relocate_music: true,
            relocate_movies: false,
            relocate_desktop: true,
            relocate_folders: dirs::download_dir().into_iter().collect(),
            check_updates: true,
            skipped_update: String::new(),
        }
    }
}

/// Preferences › Extensions › STEMS, with rekordbox's names and defaults.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct StemsSettings {
    pub enabled: bool,
    /// STEMS mode: four parts (VOCAL, INST, BASS, DRUMS) or three (the bass with INST).
    pub four: bool,
    /// STEMS Analysis Process: which of Stemd's models separates.
    pub model: stems::Model,
    /// ACTIVE STEM Setting: SOLO (all parts or one) instead of MUTE.
    pub solo: bool,
    /// Reset the MUTE/SOLO state while loading.
    pub reset: bool,
    /// Layout: the order ACTIVE STEM, STEM ISO and STEM FX show the parts in, or none of them.
    pub layout: stems::layout::StemLayout,
    /// The Custom layout, 1–6.
    pub custom_layout: u8,
    /// STEM Waveform Display: the enlarged waveform shows the parts that sound.
    pub waveform: bool,
    /// Enable the GROOVE CIRCUIT Function (it needs STEMS).
    pub groove: bool,
    /// DRUM SWAP, Eject/Load Lock: nothing is loaded into a slot that plays.
    pub swap_lock: bool,
    /// Display track titles on DRUM SWAP SLOT.
    pub swap_titles: bool,
    /// DRUM CAPTURE takes the original track instead of its drums.
    pub capture_original: bool,
    /// Where DRUM CAPTURE's files go, when not to the usual place.
    pub capture_folder: Option<PathBuf>,
    /// The Stemd program, when it is not in the usual place.
    pub program: Option<PathBuf>,
    /// Track Analysis Setting › Vocal, on the Analysis page: it needs the same engine.
    pub vocal: bool,
}

impl Default for StemsSettings {
    fn default() -> Self {
        StemsSettings { enabled: false, four: true, model: Default::default(), solo: false, reset: true, layout: Default::default(), custom_layout: stems::layout::DEFAULT, waveform: true, groove: false, swap_lock: false, swap_titles: true, capture_original: false, capture_folder: None, program: None, vocal: false }
    }
}

impl StemsSettings {
    pub fn config(&self) -> stems::Config {
        stems::Config { path: self.program.clone(), model: self.model }
    }

    /// Whether anything needs the engine.
    pub fn needed(&self) -> bool {
        self.enabled || self.vocal
    }

    /// Whether ACTIVE STEM, STEM ISO and STEM FX are on screen.
    pub fn shown(&self) -> bool {
        self.enabled && self.layout != stems::layout::StemLayout::Hidden
    }

    pub fn capture_dir(&self) -> PathBuf {
        self.capture_folder.clone().unwrap_or_else(perform::capture_dir)
    }
}

impl Settings {
    pub fn recordings_dir(&self) -> PathBuf {
        self.recordings_folder.clone().unwrap_or_else(audio::recordings_dir)
    }

    /// Where Auto Relocate looks: the ticked standard folders, then the specified ones.
    pub fn relocate_search_folders(&self) -> Vec<PathBuf> {
        // The system's own Music, Movies (Videos on Windows) and Desktop folders.
        let mut v: Vec<PathBuf> = [(self.relocate_music, dirs::audio_dir()), (self.relocate_movies, dirs::video_dir()), (self.relocate_desktop, dirs::desktop_dir())]
            .into_iter()
            .filter_map(|(on, d)| d.filter(|_| on))
            .collect();
        for f in &self.relocate_folders {
            if !v.contains(f) {
                v.push(f.clone());
            }
        }
        v
    }

    /// Hand the settings that live outside the UI to the audio and analysis code.
    pub fn apply(&self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering::Relaxed;
        audio::CLICK_SOUND.store(self.click_sound, Relaxed);
        audio::CLICK_LEVEL.store(self.click_level, Relaxed);
        if let Ok(mut d) = audio::OUTPUT_DEVICE.lock() {
            *d = self.output_device.clone();
        }
        audio::BUFFER_FRAMES.store(self.buffer, Relaxed);
        let external = if self.external_mixer { self.external_pairs } else { Default::default() };
        audio::set_routing(audio::Routing { main: self.main_pair, head: self.head_pair, booth: self.booth_pair, external });
        audio::PC_MASTER_OUT.store(self.pc_master_out, Relaxed);
        rekordcraft_core::dynamic::set_mode(self.analysis_mode);
        rekordcraft_core::beat::set_bpm_range(f32::from(self.bpm_lo), f32::from(self.bpm_hi));
        rekordcraft_core::analysis::ANALYZE_KEY.store(self.analyze_key, Relaxed);
        rekordcraft_core::analysis::ANALYZE_PHRASE.store(self.analyze_phrase, Relaxed);
        let tooltips = self.tooltips;
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = if tooltips { 0.5 } else { f32::INFINITY });
    }

    pub fn color_name(&self, i: usize) -> String {
        self.color_names.get(i).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| browser::COLOR_NAMES[i].to_string())
    }
}

fn one_bar() -> u8 {
    1
}

/// A sampler sequence the user saved.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct SavedSeq {
    pub bars: u8,
    pub hits: Vec<(u8, f64)>,
}

fn sampler_bpm() -> f64 {
    120.0
}

fn yes() -> bool {
    true
}

/// The fourth of MIX POINT LINK's zoom steps, 84 s.
fn mpl_zoom() -> u8 {
    3
}

fn player_a() -> u8 {
    1
}

fn master_default() -> f32 {
    MASTER_UNITY
}

/// The knob position that leaves the level unchanged; the top fifth adds up to +6 dB.
pub const MASTER_UNITY: f32 = 0.8;

/// Gain in dB for a master knob position: silent at 0, −48 dB just above, 0 dB at
/// [`MASTER_UNITY`], +6 dB at the end.
pub fn master_db(k: f32) -> f32 {
    if k >= MASTER_UNITY {
        (k - MASTER_UNITY) / (1.0 - MASTER_UNITY) * 6.0
    } else {
        (k - MASTER_UNITY) / MASTER_UNITY * 48.0
    }
}

pub fn master_gain(k: f32) -> f32 {
    if k <= 0.005 {
        0.0
    } else {
        10f32.powf(master_db(k) / 20.0)
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            columns: browser::Col::default_set(),
            camelot: false,
            key_original: false,
            three_band: false,
            blue_wave: false,
            hidden_attrs: Vec::new(),
            beat_count: waveform::BeatCount::Position,
            click_wave_cue: false,
            active_loop: true,
            my_tag_panel: false,
            layout: 1,
            palette: vec![None; 12],
            palette_bank: 0,
            tag_list: Vec::new(),
            request_catalog: Vec::new(),
            palette_artwork: false,
            light_appearance: false,
            tree_search: false,
            palette_src: 2,
            palette_open: false,
            sub_browser: false,
            sub_vertical: false,
            split_place: None,
            show_deck: true,
            show_palette: true,
            cue_trend: None,
            related_lists: rekordcraft_core::related::default_lists(),
            related_current: 0,
            related_rekordbox: Vec::new(),
            suggestion: Default::default(),
            tree_collapsed: false,
            shortcuts: shortcuts::defaults(),
            shortcuts_open: false,
            related_panel: false,
            side: None,
            panel_widths: Default::default(),
            artwork_view: false,
            category_filter: false,
            track_filter: false,
            traffic: 1,
            perf_traffic: 0,
            column_view: false,
            master: MASTER_UNITY,
            search_fields: browser::SearchFields::default(),
            player_layout: deck::PlayerLayout::One,
            mode: perform::Mode::Export,
            perf_four: false,
            perf_vertical: false,
            perf_browse: false,
            perf_hide_pads: false,
            perf_hide_fx: false,
            perf_hide_mixer: false,
            perf_hide_rec: false,
            export_show_rec: false,
            perf_show_sampler: false,
            perf_show_mpl: false,
            perf_mpl_zoom: mpl_zoom(),
            perf_merge: Default::default(),
            perf_single_fx: Default::default(),
            automix: Default::default(),
            perf_hide_groove: false,
            perf_groove: Default::default(),
            perf_hide_sync_rate: false,
            perf_pad_display: None,
            perf_cfx: Default::default(),
            perf_sampler: Vec::new(),
            perf_sampler_bank: 0,
            perf_sampler_bpm: 120.0,
            perf_sampler_sync: false,
            perf_sampler_slot_sync: 0,
            perf_sampler_loop: 0,
            perf_sampler_gate: 0,
            perf_sampler_mt_off: 0,
            perf_sampler_bpm_shift: Vec::new(),
            perf_sampler_slot_gain: Vec::new(),
            perf_pad_fx: Default::default(),
            perf_sampler_start: Vec::new(),
            perf_sampler_color: Vec::new(),
            perf_sampler_q: false,
            perf_sampler_master: false,
            perf_sampler_bars: 1,
            perf_sampler_pattern: 0,
            perf_sampler_seqs: Vec::new(),
            perf_censor: Default::default(),
            perf_censors: Default::default(),
            settings: Settings::default(),
            controllers: Default::default(),
            column_widths: Vec::new(),
            layout_gen: 0,
            sidebar_width: None,
            rekordbox_browse: None,
            imported_phrases: [None; 2],
            sidebar_section: sidebar::Section::Playlists,
        }
    }
}

/// Drag-and-drop payloads.
#[derive(Clone)]
pub struct DragTracks(pub Vec<u32>);
/// Whether something a deck can load is being dragged: collection tracks, a drive's track or
/// Music tracks.
pub fn dragging_loadable(ctx: &egui::Context) -> bool {
    egui::DragAndDrop::has_payload_of_type::<DragTracks>(ctx)
        || egui::DragAndDrop::has_payload_of_type::<DragDriveTrack>(ctx)
        || egui::DragAndDrop::has_payload_of_type::<applemusic::DragAmTracks>(ctx)
}

/// Take a `T` let go over `r`. Use this where a widget takes several kinds of payload: egui's
/// own `dnd_release_payload` clears the payload whatever its type, so asking for one kind loses
/// the others.
pub(crate) fn dropped_on<T: std::any::Any + Send + Sync>(r: &egui::Response) -> Option<std::sync::Arc<T>> {
    r.dnd_hover_payload::<T>()?;
    r.dnd_release_payload::<T>()
}

/// What was dropped on a deck.
pub enum Dropped {
    Track(u32),
    Drive(DragDriveTrack),
    /// A Music track's persistent id: it joins the collection first.
    Music(String),
}

/// Take what was dropped on a deck: the first collection or Music track, or a drive's track.
pub fn take_drop(ctx: &egui::Context) -> Option<Dropped> {
    use egui::DragAndDrop as Dnd;
    // `take_payload` clears the payload whatever its type, so look at the type first.
    if Dnd::has_payload_of_type::<DragTracks>(ctx) {
        return Dnd::take_payload::<DragTracks>(ctx)?.0.first().copied().map(Dropped::Track);
    }
    if Dnd::has_payload_of_type::<applemusic::DragAmTracks>(ctx) {
        return Dnd::take_payload::<applemusic::DragAmTracks>(ctx)?.pids.first().cloned().map(Dropped::Music);
    }
    Dnd::take_payload::<DragDriveTrack>(ctx).map(|d| Dropped::Drive((*d).clone()))
}

/// Test harness: carry `payload` from an empty corner and let go at `pos`, drawing with `draw`.
#[cfg(test)]
pub(crate) fn drop_at<T: std::any::Any + Send + Sync>(payload: T, pos: egui::Pos2, mut draw: impl FnMut(&mut egui::Ui)) {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut frame = |events| {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 400.0))), events, ..Default::default() };
        let _ = ctx.run_ui(input, &mut draw);
    };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let corner = egui::pos2(1190.0, 390.0);
    frame(vec![]);
    frame(vec![egui::Event::PointerMoved(corner), button(corner, true)]);
    egui::DragAndDrop::set_payload(&ctx, payload);
    frame(vec![egui::Event::PointerMoved(pos)]);
    frame(vec![button(pos, false)]);
}

impl App {
    /// The id a deck loads for a drop ([`take_drop`]).
    pub(crate) fn resolve_drop(&mut self, x: Dropped) -> Option<u32> {
        match x {
            Dropped::Track(id) => Some(id),
            Dropped::Drive(d) => self.device_track_id(&d.root, d.index),
            Dropped::Music(pid) => self.am_add(&[pid])?.ids.first().copied(),
        }
    }

    /// Take what was dropped on a deck and the id to load it by.
    pub(crate) fn take_loadable(&mut self, ctx: &egui::Context) -> Option<u32> {
        take_drop(ctx).and_then(|x| self.resolve_drop(x))
    }
}

/// A track of a drive that is not in the collection: it can only be loaded on a deck.
#[derive(Clone)]
pub struct DragDriveTrack {
    pub root: PathBuf,
    /// Index into the drive's manifest tracks.
    pub index: usize,
}
#[derive(Clone)]
pub struct DragNode(pub u32);
/// A folder of Explorer.
#[derive(Clone)]
pub struct DragFolder(pub PathBuf);

pub struct DeviceCache {
    settings_editor: Option<anyhow::Result<device_settings::Editor>>,
    pub root: PathBuf,
    /// The read under way: what follows is empty until it is done.
    pub reading: Option<u64>,
    /// Plugged in while the app runs, and not read yet.
    pub arrived: bool,
    pub manifest: DeviceManifest,
    pub space: Option<(u64, u64)>,
    pub has_db: bool,
    /// History playlists the players recorded on the drive, mapped to source files.
    pub history: Vec<(String, Vec<PathBuf>)>,
    /// The node of the drive's tree being browsed.
    pub node: DevNode,
    pub search: String,
    /// The column the list is sorted by and whether ascending; `None` keeps the drive's order.
    pub sort: Option<(browser::Col, bool)>,
    /// The row a controller's browse knob is on (its device path), and a row to scroll to.
    pub cursor: Option<String>,
    pub scroll: Option<usize>,
}

/// A node under a drive in the Devices tree, as in rekordbox.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DevNode {
    Settings,
    #[default]
    All,
    /// Index into the manifest's playlists.
    Playlist(usize),
    /// Index into the history the players recorded.
    History(usize),
    /// Index into the manifest's hot cue bank lists.
    Bank(usize),
}

fn bank_one() -> u8 {
    2
}

/// What the sub browser keeps apart from the main one.
pub struct SubBrowser {
    view: View,
    selection: BTreeSet<u32>,
    anchor: Option<u32>,
    range_end: Option<(u32, u32)>,
    search: String,
    sort: (browser::Col, bool),
    other_sort: (browser::Col, bool),
    section: sidebar::Section,
    column_view: bool,
    device_selection: BTreeSet<String>,
}

impl Default for SubBrowser {
    fn default() -> Self {
        SubBrowser {
            view: View::Collection,
            selection: BTreeSet::new(),
            anchor: None,
            range_end: None,
            search: String::new(),
            sort: (browser::Col::Index, true),
            other_sort: (browser::Col::Index, true),
            section: sidebar::Section::Playlists,
            column_view: false,
            device_selection: BTreeSet::new(),
        }
    }
}

pub struct App {
    ctx: egui::Context,
    /// Ctrl+Shift+D: frame rate, GPU and audio readout.
    diag: diag::Diag,
    updater: update::Updater,
    lib: Library,
    view: View,
    selection: BTreeSet<u32>,
    anchor: Option<u32>,
    range_end: Option<(u32, u32)>,
    search: String,
    sort: (browser::Col, bool),
    jobs: Jobs,
    devices: Vec<PathBuf>,
    target_device: Option<PathBuf>,
    last_browsed_device: Option<PathBuf>,
    /// What is on each connected drive, loaded when first shown.
    devices_cache: HashMap<PathBuf, DeviceCache>,
    drives: drives::Drives,
    /// Apple Music: Music's library, read when the section first opens.
    am: applemusic::AmState,
    /// The iTunes library XML, likewise.
    itunes: applemusic::AmState,
    device_selection: BTreeSet<String>,
    waveform_cache: HashMap<u32, Arc<Analysis>>,
    artwork: HashMap<u32, Option<egui::TextureHandle>>,
    /// The pictures of playlists shown so far, each with its file's time.
    list_artwork: HashMap<PathBuf, (std::time::SystemTime, Option<egui::TextureHandle>)>,
    pub thumbs: thumbs::Thumbs,
    /// Waveform previews, cues and covers of tracks on drives, from the drives' files.
    pub device_thumbs: thumbs::DeviceThumbs,
    renaming: Option<(u32, String)>,
    /// The same for a hot cue bank list or its folder.
    bank_renaming: Option<(u32, String)>,
    rename_needs_focus: bool,
    editing: Option<browser::TrackEdit>,
    /// The Information panel: its tab (0 brief, 1 information, 2 artwork), the fields being
    /// edited there for the selected track, and its BPM as typed.
    info_tab: u8,
    info_edit: Option<browser::TrackEdit>,
    info_bpm: String,
    /// A cell of the track list edited in place, and one about to open (track, column, when
    /// it was clicked).
    inline_edit: Option<browser::InlineEdit>,
    inline_pending: Option<(u32, browser::Col, f64, egui::Rect)>,
    confirm: Option<Confirm>,
    /// The "Update Collection with USB Device" window.
    device_update: Option<device_update::UpdateWindow>,
    /// Import Playlist / Import Folder from a drive.
    device_import: Option<device_import::DeviceImport>,
    /// Recordings that have ended, with the windows that follow.
    recordings: std::collections::VecDeque<recordings::Ended>,
    status: String,
    player: audio::Player,
    /// Listening from the browser's Preview column, apart from the deck.
    preview: audio::Player,
    /// Where to start the preview once its track is decoded (0–1 of the track).
    preview_start: Option<browser::PreviewAt>,
    /// The track previewing from its artwork's play button: it stops once the pointer leaves
    /// that artwork.
    art_preview: Option<(u32, bool)>,
    /// The deck in use (double-click and Space go to it); in 2 PLAYER the other one is kept in
    /// `other_deck` / `other_player` and swapped in while it is drawn.
    deck: deck::Deck,
    other_deck: deck::Deck,
    other_player: audio::Player,
    /// Which deck number (1 or 2) is in `deck`.
    active_no: u8,
    /// The deck in `self.deck` right now (1 or 2): the active one, or the one `with_deck` holds.
    deck_in_hand: u8,
    /// 2 PLAYER and DUAL PLAYER crossfader: 0 = A, 1 = B.
    xfader: f32,
    /// DUAL PLAYER's DUAL CONTROL: jump, CUE and play act on both players.
    dual_control: bool,
    /// Performance mode's decks, keys and recorder.
    perf: perform::Perf,
    /// Set while Performance mode draws a deck's GRID EDIT panel (see `GridCells`).
    grid_cells: Option<deck::GridCells>,
    prefs: Prefs,
    last_device_scan: f64,
    /// rekordbox's library is being read on a thread.
    rekordbox_reading: bool,
    /// Changes are being written into rekordbox's library on a thread.
    rekordbox_writing: bool,
    /// rekordbox's library was copied aside before this session's first write.
    rekordbox_backed_up: bool,
    /// Said that changes wait for rekordbox to close (said once while they wait).
    rekordbox_wait_said: bool,
    ctl: controllers::Ctl,
    /// My Tag filter: tracks must carry all of these.
    tag_filter: BTreeSet<u32>,
    /// The header funnel's attribute filter while open: where it opened, and the attributes
    /// unticked so far (applied on OK).
    attr_edit: Option<(egui::Pos2, Vec<browser::Attribute>)>,
    /// The header menu's Auto-fit, done on the next frame: one column, or all (None).
    col_fit: Option<Option<browser::Col>>,
    /// My Tag panel clicks filter instead of tagging.
    tag_filter_mode: bool,
    /// The track filter of the list's funnel button.
    filter: filters::TrackFilter,
    /// The Category Filter's choices.
    category: filters::CategoryFilter,
    /// Inline rename in the My Tag panel: (is category, id, text).
    tag_renaming: Option<(bool, u32, String)>,
    /// The sub browser's own view, selection and so on, swapped in while it is drawn.
    sub: SubBrowser,
    split: split::Split,
    /// Drawing the sub browser now.
    in_sub: bool,
    /// The keyboard goes to the sub browser (it was clicked last).
    sub_focus: bool,
    /// Where the sub browser was drawn last frame, and the main sidebar's width.
    sub_rect: Option<egui::Rect>,
    sidebar_w: f32,
    /// The Preferences window: open, its category and tab, and its search field.
    prefs_open: bool,
    stems_setup: stems::engine::Setup,
    /// Whether vocals were being found at the last frame.
    finding_vocals: bool,
    /// The CUE Analysis Playlist is being learnt from.
    learning_cues: bool,
    /// The Related Tracks conditions being edited, with the list's place in the prefs.
    /// The order of the other kind of list (ranked or not) while one is shown.
    other_sort: (browser::Col, bool),
    related_edit: Option<RelatedList>,
    /// The cue comment being written.
    cue_text: Option<cue_menu::CueText>,
    /// The Related Tracks and Track Suggestion panels: what they go by and where they look.
    related_options: [browser::RelatedOptions; 2],
    /// The same for the two as lists in the browser.
    related_main: [browser::RelatedOptions; 2],
    /// A folder of Related Tracks being named.
    related_renaming: Option<(String, String)>,
    /// The row of Related Tracks clicked last: Delete takes it away until something else is clicked.
    related_key: Option<String>,
    /// rekordbox's condition lists were asked for in this session.
    related_asked: bool,
    /// Tracks played this session (Preferences › View › Highlight played tracks).
    played: std::collections::HashSet<u32>,
    /// Row of the track list to scroll to on the next frame (keyboard selection).
    list_scroll: Option<usize>,
    /// Scroll the keyboard selection to the top of the list (Alphabet Search does).
    list_scroll_top: bool,
    /// The track list was the last thing clicked: typed letters search it (Alphabet Search)
    /// instead of working the players.
    list_focus: bool,
    /// Alphabet Search: the letters typed so far and when the last one came.
    alpha: (String, f64),
    /// Ctrl+F: put the cursor in the search field on the next frame.
    focus_search: bool,
    /// Master level to go back to when Mute is pressed again.
    unmute_to: Option<f32>,
    prefs_cat: usize,
    prefs_tab: usize,
    prefs_query: String,
    /// The conditions panel of an intelligent playlist, while it is open.
    smart_edit: Option<smart_ui::SmartEdit>,
    /// Messages shown in the top bar, with their times (the ⓘ log).
    log: Vec<(String, String)>,
    /// Master level, decaying between audio callbacks.
    meter: [f32; 2],
    /// Tracks whose file is not found, and when that was last checked.
    pub missing: std::collections::HashSet<u32>,
    missing_checked: f64,
    /// The Duplicates view's groups, found when it is opened.
    pub dupes: Vec<Vec<u32>>,
    /// The "Select Representative File" window.
    merge: Option<duplicates::Merge>,
    /// The macOS menu bar.
    menubar: Option<menubar::MenuBar>,
}

pub enum Confirm {
    /// Put a backup in place of the collection.
    Restore(PathBuf),
    /// Sync a drive with the collection's playlists.
    Sync { root: PathBuf, plan: rekordcraft_core::export::SyncPlan },
    RemoveFromCollection(Vec<u32>),
    /// Other missing tracks' files, found where a relocated one's place leads.
    RelocateMore(Vec<(u32, PathBuf)>),
    DeleteNode(u32),
    /// A hot cue bank list, or a folder with everything in it.
    DeleteBank(u32),
    /// A Related Tracks condition, or a folder with everything in it.
    DeleteRelated(String),
    /// Sort Items: the playlists and folders of a folder (0 = root) by name.
    SortItems(u32),
    DeleteHistory(u32),
    /// A recorded file, from the disk.
    RemoveRecording(PathBuf),
    RemoveFromDevice { root: PathBuf, tracks: Vec<String>, playlists: Vec<(Vec<String>, String)> },
    /// Export to an exFAT drive, which not every player reads. `quiet`: do not ask again.
    ExFat { root: PathBuf, req: Box<ExportRequest>, quiet: bool },
}

fn export_players() -> [audio::Player; 2] {
    [audio::Player::deck(1), audio::Player::deck(2)]
}

#[test]
fn export_players_have_independent_channels() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap();
    audio::init_offline();
    let [a, b] = export_players();
    assert!(std::ptr::eq(a.controls(), audio::engine().deck(rekordcraft_engine::Channel::Deck(1))));
    assert!(std::ptr::eq(b.controls(), audio::engine().deck(rekordcraft_engine::Channel::Deck(2))));
}

fn insert_waveform(
    cache: &mut HashMap<u32, Arc<Analysis>>,
    id: u32,
    analysis: Arc<Analysis>,
    deck: Option<u32>,
    perf: &[u32],
) {
    if cache.len() >= 64 && !cache.contains_key(&id) {
        cache.retain(|id, _| Some(*id) == deck || perf.contains(id));
    }
    cache.insert(id, analysis);
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let root = Library::default_root();
        let (lib, status) = match Library::open(&root) {
            Ok(l) => {
                let n = l.tracks.len();
                (l, format!("{n} tracks in collection"))
            }
            Err(e) => (Library::default(), format!("Could not open library: {e:#}")),
        };
        let mut prefs: Prefs = std::fs::read(root.join("ui.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        theme::set_appearance(&cc.egui_ctx, prefs.light_appearance);
        if !prefs.show_deck {
            // The old "Player" checkbox is now the FULL BROWSER layout.
            prefs.show_deck = true;
            prefs.player_layout = deck::PlayerLayout::FullBrowser;
        }
        if prefs.layout < 1 {
            // The rekordbox-like list: Preview and Artwork columns, rekordbox's column order.
            prefs.columns = browser::Col::default_set();
            prefs.layout = 1;
        }
        if prefs.settings.tag_list_clear_on_exit {
            // "Delete all tracks from Tag List when exiting": done at the next start.
            prefs.tag_list.clear();
        }
        prefs.move_censors();
        prefs.settings.apply(&cc.egui_ctx);
        let cli_paths: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect();
        let mut app = Self::from_state(cc, lib, prefs, root, status);
        app.menubar = menubar::MenuBar::install(cc);
        app.apply_rekordbox_browse();
        app.initialize(cli_paths);
        update::clean_up();
        if app.prefs.settings.check_updates {
            app.updater.check(&cc.egui_ctx, false);
        }
        app
    }

    #[cfg(test)]
    fn test_app() -> Self {
        audio::init_offline();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = Self::from_state(&cc, Library::default(), Prefs::default(), PathBuf::new(), String::new());
        app.prefs.mode = perform::Mode::Performance;
        app
    }

    fn from_state(cc: &eframe::CreationContext<'_>, lib: Library, prefs: Prefs, root: PathBuf, status: String) -> Self {
        let [player, other_player] = export_players();
        App {
            ctx: cc.egui_ctx.clone(),
            diag: diag::Diag::new(cc),
            updater: update::Updater::default(),
            lib,
            view: View::Collection,
            selection: BTreeSet::new(),
            anchor: None,
            range_end: None,
            search: String::new(),
            sort: (browser::Col::Index, true),
            jobs: Jobs::new(cc.egui_ctx.clone()),
            target_device: None,
            last_browsed_device: None,
            devices: Vec::new(),
            devices_cache: HashMap::new(),
            drives: drives::Drives::default(),
            am: applemusic::AmState::default(),
            itunes: applemusic::AmState::default(),
            device_selection: BTreeSet::new(),
            waveform_cache: HashMap::new(),
            artwork: HashMap::new(),
            list_artwork: HashMap::new(),
            thumbs: thumbs::Thumbs::new(root.clone(), cc.egui_ctx.clone()),
            device_thumbs: thumbs::DeviceThumbs::new(cc.egui_ctx.clone()),
            renaming: None,
            bank_renaming: None,
            rename_needs_focus: false,
            editing: None,
            info_tab: 0,
            info_edit: None,
            info_bpm: String::new(),
            inline_edit: None,
            inline_pending: None,
            confirm: None,
            device_update: None,
            device_import: None,
            recordings: Default::default(),
            status,
            player,
            preview: audio::Player::preview(),
            preview_start: None,
            art_preview: None,
            deck: deck::Deck::default(),
            other_deck: deck::Deck::default(),
            other_player,
            active_no: 1,
            deck_in_hand: 1,
            xfader: 0.5,
            dual_control: false,
            perf: perform::Perf::default(),
            grid_cells: None,
            prefs,
            // The first look at the drives is made in the first frame.
            last_device_scan: f64::NEG_INFINITY,
            rekordbox_reading: false,
            rekordbox_writing: false,
            rekordbox_backed_up: false,
            rekordbox_wait_said: false,
            ctl: controllers::Ctl::default(),
            tag_filter: BTreeSet::new(),
            attr_edit: None,
            col_fit: None,
            tag_filter_mode: false,
            filter: filters::TrackFilter::default(),
            category: filters::CategoryFilter::default(),
            tag_renaming: None,
            sub: SubBrowser::default(),
            split: Default::default(),
            in_sub: false,
            sub_focus: false,
            sub_rect: None,
            sidebar_w: 305.0,
            prefs_open: false,
            stems_setup: Default::default(),
            finding_vocals: false,
            learning_cues: false,
            other_sort: (browser::Col::Index, true),
            related_edit: None,
            cue_text: None,
            related_options: Default::default(),
            related_main: Default::default(),
            related_renaming: None,
            related_key: None,
            related_asked: false,
            played: Default::default(),
            list_scroll: None,
            list_scroll_top: false,
            list_focus: false,
            alpha: (String::new(), 0.0),
            focus_search: false,
            unmute_to: None,
            prefs_cat: 0,
            prefs_tab: 0,
            prefs_query: String::new(),
            smart_edit: None,
            log: Vec::new(),
            meter: [0.0; 2],
            missing: Default::default(),
            missing_checked: 0.0,
            dupes: Vec::new(),
            merge: None,
            menubar: None,
        }
    }

    fn initialize(&mut self, cli_paths: Vec<PathBuf>) {
        let app = self;
        audio::set_master(master_gain(app.prefs.master));
        // Tracks analysed before key detection existed: take keys from cached analysis.
        let ids: Vec<u32> = app.lib.tracks.iter().filter(|t| t.key.is_empty() && t.analyzed).map(|t| t.id).collect();
        for id in ids {
            if let Some(k) = app.lib.load_analysis(id).and_then(|a| a.key) {
                if let Some(t) = app.lib.track_mut(id) {
                    t.key = k;
                }
            }
        }
        app.lib.refresh_smart();
        app.refresh_missing();
        // A backup a day, made in the background from what is on disk.
        let day = std::time::Duration::from_secs(24 * 3600);
        if app.lib.root().join("library.json").is_file()
            && rekordcraft_core::tidy::last_backup(app.lib.root()).is_none_or(|t| t.elapsed().unwrap_or_default() > day)
        {
            let root = app.lib.root().to_path_buf();
            std::thread::spawn(move || {
                let _ = rekordcraft_core::tidy::backup_at(&root, BACKUPS_KEPT);
            });
        }
        app.import(cli_paths);
    }

    /// Check which tracks' files are gone.
    pub(crate) fn refresh_missing(&mut self) {
        self.missing = self.lib.missing().into_iter().collect();
        if self.view == View::Duplicates {
            self.dupes = self.lib.duplicates();
        }
    }

    /// Auto Relocate: search the relocate folders for the files of the missing tracks `among`,
    /// or of all of them when it is empty.
    pub(crate) fn relocate(&mut self, among: &[u32]) {
        let found = self.lib.relocate(&self.prefs.settings.relocate_search_folders(), among);
        for id in &found {
            self.waveform_cache.remove(id);
        }
        self.refresh_missing();
        self.status = format!("Relocated {} track(s); {} still missing", found.len(), self.missing.len());
        if !found.is_empty() {
            self.save();
        }
    }

    /// Relocate: the track `id` is at `file` now. Other missing tracks that are where that
    /// place leads are found with it: those selected at once, the rest when the user agrees.
    pub(crate) fn relocate_to(&mut self, id: u32, file: &std::path::Path, selected: &[u32]) {
        let Some(old) = self.lib.track(id).map(|t| t.path.clone()) else { return };
        let was_missing = !old.is_file();
        if let Err(e) = self.lib.set_track_file(id, file) {
            self.status = format!("Could not relocate: {e:#}");
            return;
        }
        self.waveform_cache.remove(&id);
        self.status = format!("Relocated to {}", file.display());
        if was_missing {
            let (now, ask): (Vec<_>, Vec<_>) = self.lib.moved_along(&old, file).into_iter().partition(|(id, _)| selected.contains(id));
            if !now.is_empty() {
                self.status = format!("Relocated {} track(s)", 1 + self.set_files(&now));
            }
            if !ask.is_empty() {
                self.confirm = Some(Confirm::RelocateMore(ask));
            }
        }
        self.refresh_missing();
        self.save();
    }

    fn set_files(&mut self, files: &[(u32, PathBuf)]) -> usize {
        let done = files.iter().filter(|(id, f)| self.lib.set_track_file(*id, f).is_ok());
        let done: Vec<u32> = done.map(|(id, _)| *id).collect();
        done.iter().for_each(|id| drop(self.waveform_cache.remove(id)));
        done.len()
    }

    /// Plan a sync of the target drive and ask before carrying it out.
    pub(crate) fn ask_sync(&mut self) {
        let Some(root) = self.target_device.clone() else {
            self.status = "Select a device first".into();
            return;
        };
        step("sync asked");
        let plan = rekordcraft_core::export::sync_plan(&self.lib, &root, &[]);
        step("sync planned");
        if plan.is_empty() {
            self.status = "Nothing to sync: no rekordcraft playlists on this drive. Export playlists to it first.".into();
            return;
        }
        self.confirm = Some(Confirm::Sync { root, plan });
    }

    fn save(&mut self) {
        // Intelligent playlists follow every change to the collection.
        self.lib.refresh_smart();
        if let Err(e) = self.lib.save() {
            self.status = format!("Could not save library: {e:#}");
        }
    }

    /// rekordbox's browse settings (`browseSetting.xml`), as rbxport takes them at start: the
    /// collection list's visible columns in rekordbox's order with their widths, its sort, and
    /// the tree's width. Taken only when rekordbox's differ from what was taken last time.
    fn apply_rekordbox_browse(&mut self) {
        if !self.prefs.settings.rekordbox_browse {
            return;
        }
        if let Some(dir) = rekordcraft_core::rbbrowse::settings_dir() {
            if let Ok(xml) = std::fs::read_to_string(dir.join("rekordbox3.settings")) {
                self.prefs.sync_phrase_display(&xml);
            }
        }
        let Some(l) = rekordcraft_core::rbbrowse::read() else { return };
        let key = format!("{l:?}");
        if self.prefs.rekordbox_browse.as_deref() == Some(key.as_str()) {
            if let Some((c, asc)) = l.sort.and_then(|(id, asc)| browser::Col::from_rekordbox(id).map(|c| (c, asc))) {
                self.sort = (c, asc);
            }
            return;
        }
        let cols: Vec<(browser::Col, f32)> = l.columns.iter().filter(|c| c.visible).filter_map(|c| browser::Col::from_rekordbox(c.id).map(|k| (k, c.width))).collect();
        if cols.iter().any(|c| c.0 == browser::Col::Title) {
            let mut seen = Vec::new();
            self.prefs.columns = cols.iter().map(|c| c.0).filter(|c| if seen.contains(c) { false } else { seen.push(*c); true }).collect();
            self.prefs.column_widths = cols;
        }
        if let Some((c, asc)) = l.sort.and_then(|(id, asc)| browser::Col::from_rekordbox(id).map(|c| (c, asc))) {
            self.sort = (c, asc);
        }
        if l.tree_width.is_some() {
            self.prefs.sidebar_width = l.tree_width;
        }
        self.prefs.layout_gen += 1;
        self.prefs.rekordbox_browse = Some(key);
        self.save_prefs();
    }

    fn save_prefs(&self) {
        #[cfg(test)]
        if self.lib.root().as_os_str().is_empty() {
            return;
        }
        if let Ok(b) = serde_json::to_vec_pretty(&self.prefs) {
            // Tests save beside their own library, never to the settings of whoever runs them.
            let root = if cfg!(test) { self.lib.root().to_path_buf() } else { Library::default_root() };
            let _ = std::fs::write(root.join("ui.json"), b);
        }
    }

    /// Library Protection (Preferences › Advanced › Browse): while it is on, an edit or a delete
    /// asked for by hand is refused, and the status line says why.
    pub(crate) fn protected(&mut self) -> bool {
        if self.prefs.settings.library_protection {
            self.status = "Unable to edit or delete because Library Protection is enabled.".into();
        }
        self.prefs.settings.library_protection
    }

    /// The same for bringing tracks and playlists in.
    pub(crate) fn import_protected(&mut self) -> bool {
        if self.prefs.settings.library_protection {
            self.status = "Unable to import tracks because Library Protection is enabled.".into();
        }
        self.prefs.settings.library_protection
    }

    fn import(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.import_protected() {
            return;
        }
        // A dropped rekordbox collection XML imports the collection.
        let (xml, paths): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")));
        for f in &xml {
            self.import_rekordbox(f);
        }
        if paths.is_empty() {
            return;
        }
        let added = self.lib.import_paths(&paths);
        if let View::Playlist(pid) = self.view {
            if let Some(p) = self.lib.playlist_mut(pid) {
                if !p.is_folder {
                    p.track_ids.extend(&added);
                }
            }
        }
        self.status = format!("Imported {} tracks", added.len());
        self.save();
        if self.prefs.settings.auto_analyze {
            self.analyze(added);
        }
    }

    /// Bring in a rekordbox collection XML: tracks, grids, cues and the playlist tree.
    fn import_rekordbox(&mut self, file: &std::path::Path) {
        if self.import_protected() {
            return;
        }
        match rekordcraft_core::rbxml::read(file) {
            Ok(rb) => self.import_rekordbox_collection(&rb),
            Err(e) => self.status = format!("Could not import {}: {e:#}", file.display()),
        }
    }

    /// Read rekordbox's own library again now (File › Import › Import rekordbox Library).
    pub(crate) fn import_rekordbox_library(&mut self) {
        self.check_rekordbox(true);
    }

    /// rekordbox's library is mirrored like rbxport shows it: at start and whenever rekordbox
    /// changes its files, it is read on a thread (from a copy) and its tracks and playlist tree
    /// are synced (`Library::sync_rekordbox`). `now`: read it even if unchanged, and say so
    /// when there is none.
    pub(crate) fn check_rekordbox(&mut self, now: bool) {
        if self.rekordbox_reading || (!now && !self.prefs.settings.rekordbox_library) {
            return;
        }
        let Some(loc) = rekordcraft_core::masterdb::locate() else {
            if now {
                self.status = "No rekordbox library found on this computer".into();
            }
            return;
        };
        // A base from before cues and grids were synced: read rekordbox again first.
        if !now && !self.lib.rekordbox_base_stale() && self.lib.rekordbox_synced.as_deref() == Some(rekordcraft_core::masterdb::signature(&loc).as_str()) {
            if !std::mem::replace(&mut self.related_asked, true) {
                self.jobs.related_read(loc.clone());
            }
            // rekordbox's side is as last read: write what was changed here, if anything.
            self.write_rekordbox(loc);
            return;
        }
        if self.rekordbox_writing {
            return;
        }
        self.rekordbox_reading = true;
        self.related_asked = true;
        self.jobs.related_read(loc.clone());
        self.jobs.rekordbox_read(loc);
    }

    /// Changes made here go into rekordbox's library on a thread, while rekordbox is closed
    /// (`rbsync::write`); the first write of a session copies rekordbox's library aside.
    fn write_rekordbox(&mut self, loc: rekordcraft_core::masterdb::Location) {
        if self.rekordbox_writing || !self.prefs.settings.rekordbox_write {
            return;
        }
        let Some(wanted) = self.lib.rekordbox_changes() else {
            self.rekordbox_wait_said = false;
            return;
        };
        let Some(base) = self.lib.rekordbox_base.clone() else { return };
        let backup = Library::default_root().join("backups").join("rekordbox");
        self.rekordbox_writing = true;
        self.jobs.rekordbox_write(loc, wanted, base, backup, !self.rekordbox_backed_up);
    }

    fn rekordbox_written(&mut self, r: Result<(rekordcraft_core::rbsync::Written, String), String>) {
        self.rekordbox_writing = false;
        match r {
            Ok((w, sig)) => {
                if w.backup.is_some() {
                    self.rekordbox_backed_up = true;
                }
                self.lib.rekordbox_written(&w);
                self.lib.rekordbox_synced = Some(sig);
                self.rekordbox_wait_said = false;
                self.status = format!("Saved to rekordbox's library ({} changes)", w.rows);
                self.save();
            }
            Err(e) if e.contains("rekordbox is running") => {
                if !self.rekordbox_wait_said {
                    self.rekordbox_wait_said = true;
                    self.status = "rekordbox is open: changes go to its library once it is closed".into();
                }
            }
            Err(e) => self.status = format!("Could not write to rekordbox's library: {e}"),
        }
    }

    fn rekordbox_read(&mut self, r: Result<(rekordcraft_core::rbxml::RbCollection, rekordcraft_core::masterdb::ReadNotes, String), String>) {
        self.rekordbox_reading = false;
        let (rb, notes, sig) = match r {
            Ok(x) => x,
            Err(e) => {
                self.status = format!("Could not read the rekordbox library: {e}");
                return;
            }
        };
        let r = self.lib.sync_rekordbox(&rb);
        self.lib.rekordbox_synced = Some(sig);
        for id in &r.updated {
            self.waveform_cache.remove(id);
        }
        let mut msg = format!("rekordbox library: {} tracks ({} new), {} playlists", r.added.len() + r.updated.len(), r.added.len(), r.playlists);
        if !r.missing.is_empty() {
            msg.push_str(&format!("; {} files not found (e.g. {})", r.missing.len(), r.missing[0].display()));
        }
        if notes.smart_playlists > 0 {
            msg.push_str(&format!("; {} intelligent playlists left out", notes.smart_playlists));
        }
        self.status = msg;
        self.save();
        if !r.added.is_empty() {
            self.analyze(r.added);
        }
    }

    fn import_rekordbox_collection(&mut self, rb: &rekordcraft_core::rbxml::RbCollection) {
        let r = self.lib.import_rekordbox(rb);
        for id in &r.updated {
            self.waveform_cache.remove(id);
        }
        let mut msg = format!(
            "rekordbox import: {} new tracks, {} updated, {} playlists",
            r.added.len(),
            r.updated.len(),
            r.playlists
        );
        if let Some(folder) = self.lib.rekordbox_import_folder() {
            msg.push_str(&format!(" in the \"{}\" folder", folder.name));
        }
        if !r.missing.is_empty() {
            msg.push_str(&format!("; {} files not found (e.g. {})", r.missing.len(), r.missing[0].display()));
        }
        self.status = msg;
        self.save();
        self.analyze(r.added);
    }

    fn analyze(&mut self, ids: Vec<u32>) {
        let work: Vec<(u32, PathBuf, Option<f32>)> = ids
            .iter()
            .filter_map(|id| self.lib.track(*id))
            .map(|t| (t.id, t.path.clone(), (t.bpm > 0.0 && !t.analyzed).then_some(t.bpm)))
            .collect();
        if !work.is_empty() {
            self.jobs.analyze(work, self.prefs.settings.analysis_process);
        }
    }

    /// Preferences › Analysis › CUE Analysis: the cues of a track that was just analysed. A
    /// drive's own track keeps the drive's cues; a captured sample gets none.
    fn set_intelligent_cues(&mut self, id: u32, a: &Analysis) {
        let s = &self.prefs.settings.intelligent_cue;
        if !s.enabled || Library::is_drive_track(id) || self.lib.track(id).is_some_and(|t| t.capture) {
            return;
        }
        if let Some(t) = self.lib.track_mut(id) {
            rekordcraft_core::intelligent_cue::set(a, &mut t.cues, s, self.prefs.cue_trend.as_ref());
        }
    }

    /// Export to a given drive (a drop on it in the Devices tree).
    fn export_to(&mut self, device: PathBuf, req: ExportRequest) {
        self.target_device = Some(device);
        self.export(req);
    }

    /// The whole collection with its playlists' tracks and every hot cue bank list.
    pub(crate) fn collection_export(&self) -> ExportRequest {
        ExportRequest {
            track_ids: self.lib.collection().map(|t| t.id).collect(),
            bank_ids: self.lib.hot_cue_banks.iter().map(|b| b.id).collect(),
            ..Default::default()
        }
    }

    fn export(&mut self, mut req: ExportRequest) {
        step(&format!("export asked: {} tracks, {} playlists, drive {:?}, view {}", req.track_ids.len(), req.playlist_ids.len(), self.target_device.as_ref().map(|d| (self.file_system(d), self.devices_cache.get(d).map(|c| (c.reading, c.manifest.tracks.len(), c.has_db)))), matches!(self.view, View::Device(_))));
        req.camelot_keys = self.prefs.camelot;
        let st = &self.prefs.settings;
        req.device_template.clone_from(&st.device_template);
        req.player_settings = Some(rekordcraft_core::export::PlayerSettings {
            waveform_color: st.cdj_wave_color,
            waveform_left: st.cdj_wave_left,
            key_alphanumeric: self.prefs.camelot,
            divisions_phrase: st.cdj_divisions_phrase,
        });
        let Some(device) = self.target_device.clone() else {
            self.status = "Select a device first".into();
            return;
        };
        if let Some(why) = self.export_refused(&device) {
            self.status = why;
            return;
        }
        if self.file_system(&device) == rekordcraft_core::export::FileSystem::ExFat && !self.prefs.settings.exfat_note_off {
            self.confirm = Some(Confirm::ExFat { root: device, req: Box::new(req), quiet: false });
            return;
        }
        self.jobs.export(self.lib.clone(), device, req);
        step("export started");
    }

    /// Take in the analysis of a track. Returns whether the library changed.
    fn analyzed(&mut self, id: u32, mut a: Analysis) -> bool {
        let grid = self.prefs.settings.analyze_grid;
        // A locked grid, or one from rekordbox, survives re-analysis; any does without BPM / Grid.
        if !grid || self.lib.track(id).is_some_and(|t| t.grid_locked || t.rekordbox_grid) {
            if let Some(old) = self.lib.load_analysis(id).filter(|o| !o.beats.is_empty()) {
                a.set_sections(&old.sections());
            } else if !grid {
                a.beats.clear();
                a.phrases = None;
                a.bpm = self.lib.track(id).map_or(0.0, |t| t.bpm);
            }
        }
        // The vocals found before stay with the same recording.
        if a.vocal.is_empty() {
            a.vocal = self.lib.load_analysis(id).filter(|o| (o.duration_s - a.duration_s).abs() < 1.0).map_or_else(Vec::new, |o| o.vocal);
        }
        let find_vocals = a.vocal.is_empty() && self.prefs.settings.stems.vocal && !Library::is_drive_track(id);
        if let Some(t) = self.lib.track(id).filter(|t| find_vocals && !t.capture) {
            self.jobs.vocal(id, t.path.clone());
        }
        // A beat grid imported from rekordbox replaces the detected one.
        if let Err(e) = self.lib.save_analysis_result(id, &mut a) {
            self.status = format!("Could not store analysis: {e:#}");
            return false;
        }
        let write = self.prefs.settings.write_key && !Library::is_drive_track(id);
        if let (Some(t), Some(k)) = (self.lib.track_mut(id), a.key.clone()) {
            if t.key.is_empty() {
                t.key = k.clone();
            }
            // A key the user or the file gave, unlike the detected one, stays.
            if write && rekordcraft_core::key::classic(&t.key) == k {
                match rekordcraft_core::tags::write_key(&t.path, &k) {
                    Ok(true) => t.file_size = std::fs::metadata(&t.path).map_or(t.file_size, |m| m.len()),
                    Ok(false) => {}
                    Err(e) => self.status = format!("Could not write the key to {}: {e:#}", t.path.display()),
                }
            }
        }
        self.set_intelligent_cues(id, &a);
        self.thumbs.update(id, &a);
        self.cache_waveform(id, Arc::new(a));
        true
    }

    fn handle_messages(&mut self) {
        let mut dirty = false;
        for msg in self.jobs.poll() {
            match msg {
                Msg::Analyzed(id, Ok(a)) => dirty |= self.analyzed(id, a),
                Msg::Analyzed(id, Err(e)) => {
                    let name = self.lib.track(id).map(|t| t.display_title()).unwrap_or_default();
                    self.status = format!("Analysis failed for {name}: {e}");
                }
                Msg::ExportDone(root, Ok(r)) => {
                    step(&format!("export done, {} errors", r.errors.len()));
                    let c = &r.check;
                    let name = device::device_name(&root);
                    self.status = if r.cancelled {
                        format!("Export to {name} cancelled: {} tracks are on the drive, its playlists are as before", r.exported)
                    } else if !r.errors.is_empty() {
                        format!("Export to {name} finished with {} errors: {}", r.errors.len(), r.errors.join("; "))
                    } else if !c.ok() {
                        format!("Export to {name} written, but the check of the drive found {} problem(s): {}", c.problems.len(), c.problems.join("; "))
                    } else {
                        format!(
                            "Export to {name} finished: {} tracks ({} copied). Drive checked: {} tracks, {} playlists, {} bank lists ✓. Eject the drive before unplugging.",
                            r.exported, r.copied, c.tracks, c.playlists, c.banks
                        )
                    };
                    if let Some(Ok(editor)) = self.devices_cache.get_mut(&root).and_then(|c| c.settings_editor.as_mut()) {
                        editor.flush(&root);
                    }
                    // The other drive may still be written to.
                    self.devices_cache.remove(&root);
                    let root = Library::default_root();
                    for t in &mut self.lib.tracks {
                        if !t.analyzed {
                            if let Some(a) = Library::load_analysis_at(&root, t.id) {
                                t.bpm = a.bpm;
                                t.duration_s = a.duration_s as f32;
                                if t.key.is_empty() {
                                    t.key = a.key.unwrap_or_default();
                                }
                                t.analyzed = true;
                                dirty = true;
                            }
                        }
                    }
                }
                Msg::ExportDone(root, Err(e)) => self.status = format!("Export to {} failed: {e}", device::device_name(&root)),
                Msg::DeviceCompared(root, r) => self.device_compared(&root, r),
                Msg::DeviceTrackCopied(path, r) => self.device_track_copied(path, r.map(|x| *x)),
                Msg::DeviceImported(r) => self.device_imported(r),
                Msg::DeviceMarked(root, r) => self.device_marked(&root, r),
                Msg::AppleMusicLoaded(r) => self.am_loaded(r),
                Msg::ItunesLoaded(f, r) => self.itunes_loaded(f, r),
                Msg::AppleMusicEdited(p, r) => self.am_edited(p, r),
                Msg::ThreeBand(id, Ok(w)) => {
                    // The same track's analysis: older waveforms may differ in length by a point.
                    if let Some(mut a) = self.lib.load_analysis(id).filter(|a| a.wave < w.wave || a.detail.len() == w.detail.len()) {
                        a.three_band = w.three_band;
                        a.three_band_preview = w.three_band_preview;
                        a.detail = w.detail;
                        a.color_detail = w.color_detail;
                        a.wave = w.wave;
                        a.preview = w.preview;
                        a.tiny_preview = w.tiny_preview;
                        a.color_preview = w.color_preview;
                        a.wave_gain = w.wave_gain;
                        let _ = self.lib.store_analysis(id, &a);
                        self.thumbs.update(id, &a);
                        self.cache_waveform(id, Arc::new(a));
                    }
                }
                Msg::AutoGain(id, Ok(db)) => {
                    if let Some(mut a) = self.lib.load_analysis(id) {
                        a.auto_gain = Some(db);
                        let _ = self.lib.store_analysis(id, &a);
                        self.cache_waveform(id, Arc::new(a));
                    }
                }
                Msg::AutoGain(id, Err(e)) => {
                    let name = self.lib.track(id).map(|t| t.display_title()).unwrap_or_default();
                    self.status = format!("Could not measure the level of {name}: {e}");
                }
                Msg::CuesLearnt(r) => self.cues_learnt(r),
                Msg::Vocal(id, Ok(levels)) => {
                    if let Some(mut a) = self.lib.load_analysis(id) {
                        a.vocal = levels;
                        match self.lib.store_analysis(id, &a) {
                            Ok(()) => self.cache_waveform(id, Arc::new(a)),
                            Err(e) => self.status = format!("Could not store analysis: {e:#}"),
                        }
                    }
                }
                Msg::Vocal(id, Err(e)) => {
                    let name = self.lib.track(id).map(|t| t.display_title()).unwrap_or_default();
                    self.status = format!("Could not find the vocals of {name}: {e}");
                }
                Msg::RelatedRead(Ok(lists)) => self.related_read(lists),
                Msg::RelatedRead(Err(e)) => self.status = format!("Could not read rekordbox's Related Tracks lists: {e}"),
                Msg::RekordboxRead(r) => self.rekordbox_read(r),
                Msg::RekordboxWritten(r) => self.rekordbox_written(r),
                Msg::ThreeBand(_, Err(e)) => self.status = format!("3-band waveform failed: {e}"),
            }
        }
        if dirty {
            self.save();
        }
    }

    /// Track Analysis Setting › Vocal: go through the tracks waiting for it, while the STEMS
    /// Engine is there.
    fn vocal_tick(&mut self) {
        let s = &self.prefs.settings.stems;
        if !s.vocal {
            self.jobs.stop_vocals();
        } else if self.stems_setup.there(s) {
            let config = s.config();
            self.jobs.run_vocals(move |f, wanted| stems::vocal::find(f, &config, wanted));
        }
        let runs = self.jobs.vocals_progress().is_some();
        if std::mem::replace(&mut self.finding_vocals, runs) && !runs && !s.enabled {
            // Its models take a gigabyte of memory: not kept when the decks do not need it.
            std::thread::spawn(stems::shutdown);
        }
    }

    fn cache_waveform(&mut self, id: u32, analysis: Arc<Analysis>) {
        let perf = self.perf_tracks();
        insert_waveform(&mut self.waveform_cache, id, analysis, self.deck.track_id, &perf);
    }

    pub fn analysis_for(&mut self, id: u32) -> Option<Arc<Analysis>> {
        if let Some(a) = self.waveform_cache.get(&id) {
            return Some(a.clone());
        }
        let mut a = self.lib.load_analysis(id)?;
        // Analyses made before phrase analysis get their phrases now.
        if a.phrases.is_none() && !a.three_band.is_empty() && self.prefs.settings.analyze_phrase {
            a.phrases = rekordcraft_core::phrase::detect(&a);
            if a.phrases.is_some() {
                let _ = self.lib.store_analysis(id, &a);
            }
        }
        let a = Arc::new(a);
        self.cache_waveform(id, a.clone());
        Some(a)
    }

    pub fn artwork_texture(&mut self, ctx: &egui::Context, id: u32) -> Option<egui::TextureHandle> {
        if let Some(t) = self.artwork.get(&id) {
            return t.clone();
        }
        let tex = self
            .lib
            .track(id)
            .filter(|t| t.has_artwork)
            .and_then(|_| std::fs::read(self.lib.artwork_path(id)).ok())
            .and_then(|b| image::load_from_memory(&b).ok())
            .map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture(format!("art{id}"), ci, egui::TextureOptions::LINEAR)
            });
        self.artwork.insert(id, tex.clone());
        tex
    }

    /// A playlist's or bank list's picture, read again when its file changed.
    pub(crate) fn list_artwork_texture(&mut self, ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureHandle> {
        let Ok(time) = path.metadata().and_then(|m| m.modified()) else {
            self.list_artwork.remove(path);
            return None;
        };
        if let Some((_, tex)) = self.list_artwork.get(path).filter(|(t, _)| *t == time) {
            return tex.clone();
        }
        let tex = image::open(path).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            ctx.load_texture(format!("list-art{}", path.display()), egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), egui::TextureOptions::LINEAR)
        });
        self.list_artwork.insert(path.to_path_buf(), (time, tex.clone()));
        tex
    }

    /// A track's key as the lists and decks show it.
    pub fn key_display(&self, key: &str) -> String {
        if self.prefs.key_original {
            key.to_string()
        } else {
            self.key_notation(key)
        }
    }

    /// A key in the chosen notation, for menus and keys worked out here.
    pub fn key_notation(&self, key: &str) -> String {
        if key.is_empty() {
            String::new()
        } else if self.prefs.camelot {
            rekordcraft_core::key::camelot(key)
        } else {
            rekordcraft_core::key::classic(key)
        }
    }

    /// Swap the sub browser's state with the main one's (before and after drawing it).
    fn swap_sub(&mut self) {
        std::mem::swap(&mut self.view, &mut self.sub.view);
        std::mem::swap(&mut self.selection, &mut self.sub.selection);
        std::mem::swap(&mut self.anchor, &mut self.sub.anchor);
        std::mem::swap(&mut self.range_end, &mut self.sub.range_end);
        std::mem::swap(&mut self.search, &mut self.sub.search);
        std::mem::swap(&mut self.sort, &mut self.sub.sort);
        std::mem::swap(&mut self.other_sort, &mut self.sub.other_sort);
        std::mem::swap(&mut self.prefs.column_view, &mut self.sub.column_view);
        std::mem::swap(&mut self.prefs.sidebar_section, &mut self.sub.section);
        std::mem::swap(&mut self.device_selection, &mut self.sub.device_selection);
    }

    fn toggle_side(&mut self, side: Option<browser::Side>) {
        if let Some(side) = side {
            self.prefs.side = (self.prefs.side != Some(side)).then_some(side);
            self.prefs.sub_browser = false;
            self.save_prefs();
        } else {
            self.toggle_sub_browser(true);
        }
    }

    fn toggle_sub_browser(&mut self, vertical: bool) {
        self.prefs.sub_browser = !(self.prefs.sub_browser && self.prefs.sub_vertical == vertical);
        self.prefs.sub_vertical = vertical;
        self.prefs.side = None;
        self.save_prefs();
    }

    fn remember_width(&mut self, ui: &egui::Ui, key: &str, width: f32) {
        if ui.input(|i| i.pointer.any_released()) && self.prefs.panel_widths.get(key) != Some(&width) {
            self.prefs.panel_widths.insert(key.to_owned(), width);
            self.save_prefs();
        }
    }

    /// The sub browser has its own tree, view mode and list.
    fn sub_browser(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        self.sub_rect = Some(full);
        ui.painter().line_segment([full.left_top(), full.right_top()], egui::Stroke::new(2.0, egui::Color32::BLACK));
        self.swap_sub();
        self.in_sub = true;
        let tree = egui::Panel::left("sub-tree")
            .resizable(true)
            .default_size(self.prefs.panel_widths.get("sub-tree").copied().unwrap_or(self.sidebar_w))
            .size_range(145.0..=(full.width() * 0.62).max(145.0))
            .frame(theme::side_frame())
            .show(ui, |ui| self.sidebar(ui));
        let side = tree.response.rect;
        let tree_width = side.width();
        let list = egui::Rect::from_min_max(egui::pos2(side.right() + 4.0, side.top()), full.right_bottom());
        let mut l = ui.new_child(egui::UiBuilder::new().id_salt("sub-list").max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
        l.set_clip_rect(list);
        match self.view.clone() {
            View::Device(d) => self.device_view(&mut l, d),
            View::Bank(b) => self.bank_view(&mut l, b),
            View::AppleMusic(p) => self.apple_music_view(&mut l, p),
            View::Itunes(p) => self.itunes_view(&mut l, p),
            _ => self.browser(&mut l),
        }
        self.in_sub = false;
        self.swap_sub();
        self.remember_width(ui, "sub-tree", tree_width);
        ui.advance_cursor_after_rect(list);
    }

    /// Keyboard shortcuts go to the browser clicked last.
    pub(crate) fn has_keys(&self) -> bool {
        self.in_sub == (self.sub_focus && self.prefs.sub_browser)
    }

    fn set_view(&mut self, v: View) {
        if self.view != v {
            if let View::Device(root) = &self.view {
                self.last_browsed_device = Some(root.clone());
            }
            // The ranked lists keep an order of their own: by rank at first.
            if self.view.ranked() != v.ranked() {
                std::mem::swap(&mut self.sort, &mut self.other_sort);
            }
            self.selection.clear();
            self.anchor = None;
            self.range_end = None;
            self.device_selection.clear();
            self.am.selection.clear();
            self.am.anchor = None;
            self.itunes.selection.clear();
            self.itunes.anchor = None;
        }
        self.view = v;
    }

    /// The slim bar at the top, as in rekordbox: the mode menu (import, analysis) on the left,
    /// progress and messages in the middle, export, settings and the clock on the right.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().button_padding = egui::vec2(6.0, 1.0);
        ui.horizontal(|ui| {
            ui.set_height(21.0);
            self.mode_menu(ui);
            ui.add_space(14.0);
            if self.performance() {
                self.perf_layout_menu(ui);
                ui.add_space(14.0);
                self.perf_panel_icons(ui);
            } else {
                self.layout_menu(ui);
                if ui.selectable_label(self.prefs.export_show_rec, egui::RichText::new("REC").font(theme::bold(10.5))).on_hover_text("Show/Hide Rec panel").clicked() {
                    self.prefs.export_show_rec = !self.prefs.export_show_rec;
                    self.save_prefs();
                }
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(chrono::Local::now().format("%H:%M").to_string()).font(theme::bold(11.0)).color(theme::TEXT));
                ui.add_space(10.0);
                // As rekordbox on a laptop: the battery's charge, then its gauge.
                if let Some(pct) = battery_percent() {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(52.0, 14.0), egui::Sense::hover());
                    let p = ui.painter();
                    let body = egui::Rect::from_min_size(egui::pos2(r.right() - 22.0, r.center().y - 4.5), egui::vec2(19.0, 9.0));
                    p.rect_stroke(body, 1.0, egui::Stroke::new(1.0, egui::Color32::from_gray(0x60)), egui::StrokeKind::Inside);
                    p.rect_filled(egui::Rect::from_min_size(egui::pos2(body.right(), body.center().y - 2.0), egui::vec2(1.5, 4.0)), 0.0, egui::Color32::from_gray(0x60));
                    let fill = body.shrink(1.5);
                    p.rect_filled(egui::Rect::from_min_size(fill.min, egui::vec2(fill.width() * f32::from(pct) / 100.0, fill.height())), 0.0, egui::Color32::WHITE);
                    p.text(egui::pos2(body.left() - 5.0, r.center().y), egui::Align2::RIGHT_CENTER, format!("{pct}%"), theme::bold(11.0), theme::TEXT);
                    ui.add_space(10.0);
                }
                cpu_graph(ui, audio::cpu_load());
                ui.add_space(10.0);
                if !self.performance() && self.prefs.export_show_rec {
                    let width = if self.shows_record_source() { 320.0 } else { 220.0 };
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 20.0), egui::Sense::hover());
                    self.recording_controls(ui, rect, 1.0);
                } else {
                    self.level_meter(ui);
                    ui.add_space(6.0);
                    self.master_knob(ui);
                }
                ui.add_space(10.0);
                self.pc_master_out_icon(ui);
                ui.add_space(10.0);
                // rekordbox's gear: flat and white (the font's ⚙ draws as a coloured emoji).
                let (gr, gresp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
                {
                    let p = ui.painter();
                    let c = gr.center();
                    let col = if gresp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0xe6) };
                    for k in 0..8 {
                        let a = k as f32 * std::f32::consts::TAU / 8.0;
                        let d = egui::vec2(a.cos(), a.sin());
                        let n = egui::vec2(-d.y, d.x);
                        let pts = vec![c + d * 5.5 - n * 2.2, c + d * 8.5 - n * 1.6, c + d * 8.5 + n * 1.6, c + d * 5.5 + n * 2.2];
                        p.add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
                    }
                    p.circle_stroke(c, 4.6, egui::Stroke::new(3.2, col));
                }
                if gresp.on_hover_text("Preferences").clicked() {
                    self.open_preferences();
                }
                ui.add_space(10.0);
                // rekordbox's information icon: a white hexagon with a black "i".
                let info = egui::Button::new(egui::RichText::new("   ").size(14.0)).frame(false);
                let (info_resp, _) = egui::containers::menu::MenuButton::from_button(info).ui(ui, |ui| {
                    ui.set_min_width(360.0);
                    ui.label(egui::RichText::new("Messages").color(theme::DIM));
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        if self.log.is_empty() {
                            ui.label("No messages");
                        }
                        for (t, m) in self.log.iter().rev() {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(t).size(11.0).color(theme::DIM));
                                ui.label(egui::RichText::new(m).size(11.0));
                            });
                        }
                    });
                });
                {
                    let c = info_resp.rect.center();
                    let col = if info_resp.hovered() { egui::Color32::WHITE } else { egui::Color32::from_gray(0xe8) };
                    let pts: Vec<egui::Pos2> = (0..6).map(|k| {
                        let a = std::f32::consts::FRAC_PI_3 * k as f32 - std::f32::consts::FRAC_PI_2;
                        c + egui::vec2(a.cos(), a.sin()) * 8.0
                    }).collect();
                    ui.painter().add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
                    ui.painter().circle_filled(c + egui::vec2(0.0, -3.6), 1.3, egui::Color32::BLACK);
                    ui.painter().line_segment([c + egui::vec2(0.0, -1.2), c + egui::vec2(0.0, 4.2)], egui::Stroke::new(2.0, egui::Color32::BLACK));
                }
                if self.performance() {
                    // rekordbox's MIDI (dim while no controller is connected) and PAD (the pad
                    // editor), dim.
                    ui.add_space(14.0);
                    let on = self.ctl.devices.iter().any(|d| d.kind == rekordcraft_control::manager::Kind::Midi);
                    let text = egui::RichText::new("MIDI").font(theme::bold(10.5)).color(if on { theme::TEXT } else { egui::Color32::from_gray(0x40) });
                    let resp = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
                    if resp.on_hover_text(if on { "MIDI setting" } else { "MIDI setting: no MIDI controller is connected" }).clicked() && on {
                        self.open_midi_setting();
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("PAD").font(theme::bold(10.5)).color(egui::Color32::from_gray(0x40))).on_hover_text("The pad editor is not ready yet");
                    ui.add_space(8.0);
                }
            });
        });
    }

    /// PC MASTER OUT in the top bar: a laptop with a speaker, lit while the master plays on
    /// the computer too.
    fn pc_master_out_icon(&mut self, ui: &mut egui::Ui) {
        let on = self.prefs.settings.pc_master_out;
        let (r, resp) = ui.allocate_exact_size(egui::vec2(22.0, 18.0), egui::Sense::click());
        let col = if on { theme::TEXT } else if resp.hovered() { egui::Color32::from_gray(0xb0) } else { egui::Color32::from_gray(0x70) };
        let p = ui.painter();
        let st = egui::Stroke::new(1.3, col);
        // Screen, base, and a speaker in front.
        let scr = egui::Rect::from_min_max(r.min + egui::vec2(3.0, 2.0), r.min + egui::vec2(19.0, 12.0));
        p.rect_stroke(scr, 1.0, st, egui::StrokeKind::Inside);
        p.line_segment([r.min + egui::vec2(1.0, 15.0), r.min + egui::vec2(21.0, 15.0)], st);
        let c = scr.center() + egui::vec2(-1.0, 0.0);
        p.add(egui::Shape::convex_polygon(
            vec![c + egui::vec2(-4.0, -1.5), c + egui::vec2(-2.0, -1.5), c + egui::vec2(1.0, -4.0), c + egui::vec2(1.0, 4.0), c + egui::vec2(-2.0, 1.5), c + egui::vec2(-4.0, 1.5)],
            col,
            egui::Stroke::NONE,
        ));
        p.line_segment([c + egui::vec2(3.0, -2.0), c + egui::vec2(3.0, 2.0)], st);
        let tip = if on { "PC MASTER OUT: the master also plays on the computer's speakers (on)" } else { "PC MASTER OUT: also play the master on the computer's speakers (off)" };
        if resp.on_hover_text(tip).clicked() {
            self.set_pc_master_out(!on);
        }
    }

    /// Turn PC MASTER OUT on or off, now and in the settings.
    pub(crate) fn set_pc_master_out(&mut self, on: bool) {
        self.prefs.settings.pc_master_out = on;
        audio::PC_MASTER_OUT.store(on, std::sync::atomic::Ordering::Relaxed);
        if let Err(e) = audio::apply_pc_master_out() {
            self.status = format!("PC MASTER OUT: {e}");
        }
        self.save_prefs();
    }

    /// rekordbox's layout menu: which parts of the window are shown.
    fn layout_menu(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        if let Some(l) = deck::player_layout_menu(ui, self.prefs.player_layout) {
            self.set_player_layout(l);
            changed = true;
        }
        let b = egui::Button::new(egui::RichText::new("☰").size(13.0).color(theme::TEXT)).frame(false);
        egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
            ui.set_min_width(200.0);
            ui.label(egui::RichText::new("Panels").color(theme::DIM));
            changed |= ui.checkbox(&mut self.prefs.show_palette, "Playlist palette").changed();
            let mut tree = !self.prefs.tree_collapsed;
            if ui.checkbox(&mut tree, "Tree view").changed() {
                self.prefs.tree_collapsed = !tree;
                changed = true;
            }
            changed |= ui.checkbox(&mut self.prefs.my_tag_panel, "My Tag").changed();
            let mut related = self.prefs.side == Some(browser::Side::Related);
            if ui.checkbox(&mut related, "Related Tracks").changed() {
                self.toggle_side(Some(browser::Side::Related));
                changed = true;
            }
            ui.separator();
            changed |= ui.checkbox(&mut self.prefs.artwork_view, "Artwork list").changed();
            changed |= ui.checkbox(&mut self.prefs.category_filter, "Category Filter").changed();
            changed |= ui.checkbox(&mut self.prefs.track_filter, "Track Filter").changed();
            ui.separator();
            for c in waveform::WaveColor::ALL {
                if ui.radio(self.prefs.wave_color() == c, format!("Waveform: {}", c.label())).clicked() {
                    self.prefs.set_wave_color(c);
                    changed = true;
                }
            }
        })
        .0
        .on_hover_text("Panels");
        if changed {
            self.save_prefs();
        }
    }

    /// rekordbox's master volume knob: a ring that fills clockwise in blue from seven o'clock
    /// to five o'clock, with a white pointer. Drag up or down or scroll to turn it; double-click
    /// returns it to 0 dB.
    fn master_knob(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click_and_drag());
        let mut k = self.prefs.master;
        if resp.dragged() {
            k -= resp.drag_delta().y / 150.0;
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            k += scroll / 600.0;
        }
        if resp.double_clicked() {
            k = MASTER_UNITY;
        }
        let k = k.clamp(0.0, 1.0);
        if (k - self.prefs.master).abs() > 1e-6 {
            self.prefs.master = k;
            audio::set_master(master_gain(k));
        }
        if resp.drag_stopped() || resp.double_clicked() || (resp.hovered() && ui.input(|i| i.smooth_scroll_delta.y != 0.0)) {
            self.save_prefs();
        }

        let c = rect.center();
        let r = 7.0;
        let p = ui.painter();
        // 300° of travel, from 7 o'clock (210° from 12) clockwise.
        let start = std::f32::consts::PI * (2.0 / 3.0);
        let sweep = std::f32::consts::PI * (5.0 / 3.0);
        let arc = |from: f32, to: f32, color: egui::Color32| {
            let n = 32;
            let pts: Vec<egui::Pos2> = (0..=n)
                .map(|i| {
                    let a = from + (to - from) * i as f32 / n as f32;
                    c + egui::vec2(a.cos(), a.sin()) * r
                })
                .collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(2.5, color)));
        };
        arc(start, start + sweep, egui::Color32::from_gray(0x3c));
        let end = start + sweep * k;
        if k > 0.0 {
            arc(start, end, egui::Color32::from_rgb(0x2e, 0x7c, 0xf6));
        }
        let tip = c + egui::vec2(end.cos(), end.sin()) * (r + 1.5);
        let base = c + egui::vec2(end.cos(), end.sin()) * (r - 2.5);
        p.line_segment([base, tip], egui::Stroke::new(2.0, egui::Color32::WHITE));
        let db = master_db(k);
        let text = if k <= 0.005 { "Master: muted".to_string() } else { format!("Master {db:+.1} dB") };
        resp.on_hover_text(format!("{text}\nDrag or scroll to turn, double-click for 0 dB"));
    }

    /// The master level: two thin bars, green to red.
    fn level_meter(&mut self, ui: &mut egui::Ui) {
        let a = audio::take_master_peak();
        for k in 0..2 {
            let p = a[k].min(1.0);
            self.meter[k] = if p > self.meter[k] { p } else { self.meter[k] * 0.85 };
        }
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), egui::Sense::hover());
        let p = ui.painter();
        for (k, level) in self.meter.iter().enumerate() {
            let row = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 1.0 + k as f32 * 5.0), egui::vec2(rect.width(), 3.0));
            p.rect_filled(row, 0.0, egui::Color32::from_gray(0x3a));
            // Segments, as on a hardware meter, on a dB scale from -48 dB.
            let db = 20.0 * level.max(1e-6).log10();
            let level = ((db + 48.0) / 48.0).clamp(0.0, 1.0);
            let n = 30;
            let seg_w = row.width() / n as f32;
            for i in 0..n {
                let f = (i as f32 + 1.0) / n as f32;
                if f > level + 1e-3 {
                    break;
                }
                let c = if f > 0.93 {
                    egui::Color32::from_rgb(0xe0, 0x40, 0x30)
                } else if f > 0.8 {
                    egui::Color32::from_rgb(0xe0, 0xb0, 0x30)
                } else {
                    egui::Color32::from_rgb(0x40, 0xc0, 0x60)
                };
                let r = egui::Rect::from_min_size(egui::pos2(row.left() + i as f32 * seg_w, row.top()), egui::vec2(seg_w - 1.0, row.height()));
                p.rect_filled(r, 0.0, c);
            }
        }
        resp.on_hover_text("Master level");
        if self.meter[0] > 1e-3 || self.meter[1] > 1e-3 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
    }

    /// The black bar at the bottom: the logo, and the list's track count, length and size.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_height(22.0);
            ui.label(egui::RichText::new("◉").size(16.0).color(theme::TEXT));
            ui.label(egui::RichText::new("rekordcraft").font(theme::bold(17.0)).color(theme::TEXT));
            ui.add_space(16.0);
            // Jobs and the last message (all messages: ⓘ at the top right).
            if let Some(p) = self.jobs.progress() {
                ui.add(egui::ProgressBar::new(p.fraction()).desired_width(180.0).desired_height(12.0).text(egui::RichText::new(p.text.clone()).size(10.0)));
            }
            if let Some(p) = self.jobs.vocals_progress() {
                ui.add(egui::ProgressBar::new(p.fraction()).desired_width(180.0).desired_height(12.0).text(egui::RichText::new(&p.text).size(10.0))).on_hover_text(&p.text);
                if ui.add(egui::Button::new(egui::RichText::new("×").size(12.0)).frame(false)).on_hover_text("Stop finding vocals (Analyze Track goes on with the tracks left)").clicked() {
                    self.jobs.stop_vocals();
                }
            }
            for d in self.jobs.drive_jobs() {
                let name = device::device_name(&d.root);
                let text = if d.cancelled() { format!("{name}: stopping…") } else { format!("{name}: {}", d.progress.text) };
                let bar = egui::ProgressBar::new(d.progress.fraction()).desired_width(180.0).desired_height(12.0).text(egui::RichText::new(&text).size(10.0));
                ui.add(bar).on_hover_text(text);
                if ui.add_enabled(!d.cancelled(), egui::Button::new(egui::RichText::new("×").size(12.0)).frame(false)).on_hover_text(format!("Stop writing to {name}")).clicked() {
                    self.jobs.cancel_export(&d.root);
                }
            }
            let status = self.status.clone();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.split_buttons(ui);
                if !matches!(self.view, View::Device(_) | View::AppleMusic(_) | View::Itunes(_)) {
                    let rows = self.visible_track_rows();
                    let text = footer_totals(&rows, &self.selection);
                    ui.label(egui::RichText::new(text).size(11.0).color(theme::DIM));
                }
                ui.add_space(16.0);
                ui.add(egui::Label::new(egui::RichText::new(status).size(11.0).color(theme::DIM)).truncate());
            });
        });
    }

    /// The dialogs the browser opens.
    pub(crate) fn dialogs(&mut self, ctx: &egui::Context) {
        self.track_editor(ctx);
        self.confirm_dialog(ctx);
        self.representative_window(ctx);
        self.device_update_window(ctx);
        self.device_import_window(ctx);
        self.automix_windows(ctx);
        self.link_windows(ctx);
    }

    /// Records status messages in the log as they change.
    fn log_status(&mut self) {
        if !self.status.is_empty() && self.log.last().is_none_or(|(_, m)| *m != self.status) {
            self.log.push((chrono::Local::now().format("%H:%M:%S").to_string(), self.status.clone()));
            if self.log.len() > 200 {
                self.log.remove(0);
            }
        }
    }

    pub(crate) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let text = match c {
            Confirm::Restore(p) => format!(
                "Replace the collection with the backup \"{}\"? The current collection is backed up first, so this can be undone by restoring that backup.",
                p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            ),
            Confirm::Sync { root, plan } => {
                let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut t = format!(
                    "Sync {name} with the collection: update {} playlist(s) and copy {} new track(s).",
                    plan.playlist_ids.len(),
                    plan.new_tracks
                );
                if !plan.remove_playlists.is_empty() {
                    let names: Vec<&str> = plan.remove_playlists.iter().map(|(_, n)| n.as_str()).take(5).collect();
                    t.push_str(&format!(
                        "\nRemove {} playlist(s) no longer in the collection: {}{}.",
                        plan.remove_playlists.len(),
                        names.join(", "),
                        if plan.remove_playlists.len() > 5 { " …" } else { "" }
                    ));
                }
                if !plan.remove_tracks.is_empty() {
                    t.push_str(&format!("\nDelete {} track file(s) from the drive that no playlist needs any more.", plan.remove_tracks.len()));
                }
                t.push_str("\nTracks exported on their own stay. Cues and grids are written again.");
                t
            }
            Confirm::RemoveFromCollection(ids) => format!(
                "Remove {} track(s) from the collection? Audio files stay on disk; cues and grid edits are lost.",
                ids.len()
            ),
            Confirm::RelocateMore(files) => format!("{} other missing file(s) can be found using the location of this track. Relocate them too?", files.len()),
            Confirm::DeleteNode(id) => {
                let name = self.lib.playlists.iter().find(|p| p.id == *id).map(|p| p.name.clone()).unwrap_or_default();
                format!("Delete \"{name}\" and everything inside it? Tracks stay in the collection.")
            }
            Confirm::DeleteBank(id) => match self.bank(*id) {
                Some(b) if b.is_folder => format!("Delete the folder \"{}\" and every Hot Cue Bank List inside it? Tracks and their cues stay.", b.name),
                b => format!("Delete the Hot Cue Bank List \"{}\"? Tracks and their cues stay.", b.map_or("", |b| &b.name)),
            },
            Confirm::DeleteRelated(id) => match self.prefs.related_lists.iter().find(|l| l.id == *id) {
                Some(l) if l.folder => format!("Delete the folder \"{}\" and every \"Related Tracks\" inside it?", l.name),
                l => format!("Are you sure you want to delete the \"Related Tracks\"?\n{}", l.map_or("", |l| &l.name)),
            },
            Confirm::SortItems(parent) => {
                let name = self.lib.playlists.iter().find(|p| p.id == *parent).map_or("Playlists", |p| p.name.as_str());
                format!("Sort the {} items of \"{name}\" by name? The order they are in now is lost.", self.lib.children(*parent).len())
            }
            Confirm::DeleteHistory(id) => {
                let name = self.lib.history.iter().find(|h| h.id == *id).map(|h| h.name.clone()).unwrap_or_default();
                format!("Delete the history \"{name}\"? Tracks stay in the collection.")
            }
            Confirm::RemoveRecording(path) => {
                let known = if self.lib.tracks.iter().any(|t| t.path == *path) { " Its track stays in the collection without a file." } else { "" };
                format!("Delete the recorded file \"{}\" from this computer? This cannot be undone.{known}", path.file_name().unwrap_or_default().to_string_lossy())
            }
            Confirm::ExFat { root, .. } => format!(
                "{} is formatted as exFAT. Of the players, only newer ones read it: CDJ-3000X, CDJ-1500X, XDJ-AZ, XDJ-AN, OPUS-QUAD, OMNIS-DUO. For any other, use a drive formatted as FAT32.",
                device::device_name(root)
            ),
            Confirm::RemoveFromDevice { tracks, playlists, .. } => format!(
                "Remove {} track(s) and {} playlist(s) from the device? Their files on the drive are deleted{}.",
                tracks.len(),
                playlists.len(),
                if self.prefs.settings.remove_playlist_tracks && !playlists.is_empty() { ", with the playlists' own tracks" } else { "" }
            ),
        };
        let action = match c {
            Confirm::Restore(_) => "Restore",
            Confirm::Sync { .. } => "Sync",
            Confirm::SortItems(_) => "Sort",
            Confirm::RelocateMore(_) => "Relocate",
            Confirm::ExFat { .. } => "Export",
            _ => "Remove",
        };
        // Exporting takes nothing away.
        let fill = if matches!(c, Confirm::ExFat { .. }) { theme::ACCENT } else { egui::Color32::from_rgb(0x8a, 0x22, 0x22) };
        let mut answer = None;
        egui::Window::new("Confirm")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(text);
                ui.add_space(8.0);
                if let Some(Confirm::ExFat { quiet, .. }) = &mut self.confirm {
                    ui.checkbox(quiet, "Don't ask me again");
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                    if ui.add(egui::Button::new(action).fill(fill)).clicked() {
                        answer = Some(true);
                    }
                });
            });
        match answer {
            Some(true) => {
                let c = self.confirm.take().unwrap();
                self.apply_confirmed(c);
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    fn apply_confirmed(&mut self, c: Confirm) {
        match c {
            Confirm::Restore(path) => match self.jobs.restore(&self.lib, &path, BACKUPS_KEPT) {
                Ok(lib) => {
                    self.device_update = None;
                    self.device_import = None;
                    self.player.unload();
                    self.other_player.unload();
                    self.deck = deck::Deck::default();
                    self.other_deck = deck::Deck::default();
                    self.lib = lib;
                    self.lib.refresh_smart();
                    self.waveform_cache.clear();
                    self.artwork.clear();
                    self.selection.clear();
                    self.set_view(View::Collection);
                    self.refresh_missing();
                    self.status = format!("Restored the backup: {} tracks", self.lib.tracks.len());
                }
                Err(e) => self.status = format!("Could not restore: {e:#}"),
            },
            Confirm::Sync { root, plan } => {
                if let Some(why) = self.export_refused(&root) {
                    self.status = why;
                } else {
                    self.target_device = Some(root.clone());
                    self.jobs.sync(self.lib.clone(), root, plan, self.prefs.camelot);
                }
            }
            Confirm::ExFat { root, req, quiet } => {
                if quiet {
                    self.prefs.settings.exfat_note_off = true;
                    self.save_prefs();
                }
                if let Some(why) = self.export_refused(&root) {
                    self.status = why;
                } else {
                    self.jobs.export(self.lib.clone(), root, *req);
                    step("export started after the exFAT note");
                }
            }
            Confirm::RemoveRecording(path) => {
                self.status = match std::fs::remove_file(&path) {
                    Ok(()) => format!("Deleted {}", path.display()),
                    Err(e) => format!("Could not delete {}: {e}", path.display()),
                };
                self.refresh_missing();
            }
            Confirm::RemoveFromCollection(ids) => {
                let s: std::collections::HashSet<u32> = ids.into_iter().collect();
                if self.deck.track_id.is_some_and(|id| s.contains(&id)) {
                    self.player.unload();
                    self.deck = deck::Deck::default();
                }
                if self.other_deck.track_id.is_some_and(|id| s.contains(&id)) {
                    self.other_player.unload();
                    self.other_deck = deck::Deck::default();
                }
                self.lib.remove_tracks(&s);
                self.selection.clear();
                self.save();
                self.refresh_missing();
            }
            Confirm::RelocateMore(files) => {
                let n = self.set_files(&files);
                self.refresh_missing();
                self.status = format!("Relocated {n} track(s); {} still missing", self.missing.len());
                self.save();
            }
            Confirm::DeleteNode(id) => {
                self.lib.delete_node(id);
                if matches!(self.view, View::Playlist(p) if self.lib.playlists.iter().all(|x| x.id != p)) {
                    self.set_view(View::Collection);
                }
                self.save();
            }
            Confirm::DeleteBank(id) => self.delete_bank(id),
            Confirm::DeleteRelated(id) => self.delete_related(&id),
            Confirm::SortItems(parent) => {
                self.lib.sort_children(parent);
                self.save();
            }
            Confirm::DeleteHistory(id) => {
                self.lib.history.retain(|h| h.id != id);
                if self.view == View::History(id) {
                    self.set_view(View::Collection);
                }
                self.save();
            }
            Confirm::RemoveFromDevice { root, mut tracks, playlists } => {
                // Preferences › DJ System › Device: a removed playlist takes its tracks along,
                // unless another playlist on the drive still holds them.
                if self.prefs.settings.remove_playlist_tracks && !playlists.is_empty() {
                    let m = &self.device_cache(&root).manifest;
                    let (gone, kept): (Vec<_>, Vec<_>) = m.playlists.iter().partition(|p| playlists.iter().any(|(f, n)| *f == p.folder && *n == p.name));
                    for p in gone {
                        for t in &p.tracks {
                            if !kept.iter().any(|k| k.tracks.contains(t)) && !tracks.contains(t) {
                                tracks.push(t.clone());
                            }
                        }
                    }
                }
                let set = tracks.into_iter().collect();
                match rekordcraft_core::export::remove_from_device(&root, &set, &playlists) {
                    Ok(m) => self.status = format!("Device now has {} tracks", m.tracks.len()),
                    Err(e) => self.status = format!("Could not update device: {e:#}"),
                }
                self.devices_cache.remove(&root);
                self.device_selection.clear();
            }
        }
    }
}

/// rekordbox's audio CPU graph: a short bar that fills in blue (red near the limit).
fn cpu_graph(ui: &mut egui::Ui, load: f32) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(36.0, 10.0), egui::Sense::hover());
    let bar = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), 3.0));
    let p = ui.painter();
    p.rect_filled(bar, 0.0, egui::Color32::from_gray(0x3a));
    let color = if load > 0.7 { egui::Color32::from_rgb(0xe0, 0x40, 0x30) } else { egui::Color32::from_rgb(0x2e, 0x7c, 0xf6) };
    let w = bar.width() * load.clamp(0.04, 1.0);
    p.rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(w, bar.height())), 0.0, color);
    resp.on_hover_text(format!("Audio CPU load {:.0} %", load * 100.0));
}

pub fn format_bpm(bpm: f32) -> String {
    if bpm > 0.0 {
        format!("{bpm:.2}")
    } else {
        "--".into()
    }
}

pub fn format_time(s: f32) -> String {
    let s = s.round() as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.split_input(ctx, raw);
    }

    /// Before each frame, and in place of it while the window is covered or minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        freeze::frame();
        // With the browser in a window of its own, frames go on while either is seen.
        let hidden = ctx.input(|i| i.raw.viewports.values().all(|v| v.visible() == Some(false)));
        if self.continuous_hidden(hidden) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Settings edited just before quitting are still being written to the drive.
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            self.flush_device_settings();
            self.close_split();
        }
        #[cfg(windows)]
        freeze::frame();
        windiag::tick(self, &ui.ctx().clone());
        self.handle_messages();
        if self.perf.recorder.as_ref().is_some_and(|r| !r.is_active()) {
            self.toggle_recording();
        }
        self.thumbs.poll();
        self.device_thumbs.poll();
        self.poll_preview();
        self.poll_drives();
        let ctx = ui.ctx().clone();

        let now = ctx.input(|i| i.time);
        // While an export or sync writes to a drive, the drives are not looked at (a busy USB
        // drive can hold file-system calls, and with them the window) and rekordbox's library
        // is not checked; both carry on when it is done.
        if now - self.last_device_scan > 3.0 && !self.jobs.writing_drive() {
            self.last_device_scan = now;
            self.rescan_devices();
            self.check_rekordbox(false);
        }
        self.sync_hot_cue_prefs();
        self.sync_controller_prefs();
        self.mic_tick();
        self.line_tick();
        self.sync_look();
        self.sync_hold_menu(&ctx);
        self.controllers_tick(now);
        if now - self.missing_checked > 30.0 {
            self.missing_checked = now;
            self.missing = self.lib.missing().into_iter().collect();
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
        });
        if !dropped.is_empty() {
            self.files_dropped(dropped);
        }
        self.handle_shortcuts(&ctx);
        self.menu_bar(&ctx);

        self.log_status();
        if !self.performance() {
            self.apply_gains();
        }
        egui::Panel::top("top").frame(theme::bar_frame()).show(ui, |ui| self.top_bar(ui));
        if self.performance() {
            let h = self.perf_height(ui.available_width());
            egui::Panel::top("perf").resizable(false).exact_size(h).frame(theme::deck_frame()).show(ui, |ui| self.perf_panel(ui));
        } else if self.prefs.player_layout != deck::PlayerLayout::FullBrowser {
            egui::Panel::top("deck").frame(theme::deck_frame()).show(ui, |ui| self.decks(ui));
        }
        egui::Panel::bottom("status").frame(theme::status_frame()).show(ui, |ui| self.status_bar(ui));
        if self.is_split() {
            egui::CentralPanel::default().frame(theme::central_frame()).show(ui, |_| {});
        } else {
            self.browser_area(ui);
        }

        if !self.split_active() {
            self.dialogs(&ctx);
        }
        self.split_window(&ctx);
        self.recording_windows(&ctx);
        self.preferences_window(&ctx);
        self.related_window(&ctx);
        self.midi_window(&ctx);
        self.merge_window(&ctx);
        self.vocal_tick();
        if !self.prefs_open {
            let before = self.prefs.settings.stems.clone();
            self.stems_window(&ctx);
            if self.prefs.settings.stems != before {
                self.save_prefs();
            }
        }
        match self.updater.window(&ctx, &self.prefs.settings.skipped_update) {
            Some(update::Action::Skip(v)) => {
                self.prefs.settings.skipped_update = v;
                self.save_prefs();
            }
            Some(update::Action::Restart) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            None => {}
        }
        self.diag.frame(&ctx, frame);

        if self.preview.is_playing() || self.other_player.is_playing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else if self.jobs.busy() || self.player.is_loading() || self.preview.is_loading() || self.other_player.is_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
}

/// The battery's charge in percent, read with `pmset` in the background about once a
/// minute; `None` on a Mac without a battery and on other systems.
fn battery_percent() -> Option<u8> {
    use std::sync::{Mutex, OnceLock};
    static STATE: OnceLock<Mutex<(Option<std::time::Instant>, Option<u8>)>> = OnceLock::new();
    let st = STATE.get_or_init(|| Mutex::new((None, None)));
    let mut g = st.lock().ok()?;
    let due = g.0.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60));
    if due && cfg!(target_os = "macos") {
        g.0 = Some(std::time::Instant::now());
        std::thread::spawn(|| {
            let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "batt"]).output().ok();
            let pct = out.and_then(|o| {
                let t = String::from_utf8_lossy(&o.stdout).to_string();
                let i = t.find('%')?;
                let start = t[..i].rfind(|c: char| !c.is_ascii_digit())? + 1;
                t[start..i].parse::<u8>().ok()
            });
            if let Some(m) = STATE.get() {
                if let Ok(mut g) = m.lock() {
                    g.1 = pct;
                }
            }
        });
    }
    g.1
}

fn footer_totals(rows: &[&Track], selection: &BTreeSet<u32>) -> String {
    let selected = rows.iter().any(|t| selection.contains(&t.id));
    let (count, secs, bytes) = rows.iter()
        .filter(|t| !selected || selection.contains(&t.id))
        .fold((0, 0.0f32, 0u64), |(n, s, b), t| (n + 1, s + t.duration_s, b + t.file_size));
    let s = secs.round() as u64;
    let unit = if count == 1 { "track" } else { "tracks" };
    let suffix = if selected { " selected" } else { "" };
    format!("{count} {unit}{suffix}, {} h {} min, {:.1} MB", s / 3600, (s % 3600) / 60, bytes as f64 / 1_048_576.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interface is in English: no Cyrillic in the code before a file's tests, comments aside.
    #[test]
    fn interface_text_is_english() {
        fn check(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    check(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let code = text.lines().enumerate().take_while(|(_, l)| l.trim() != "#[test]");
                    for (n, line) in code.filter(|(_, l)| !l.trim_start().starts_with("//")) {
                        if line.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c)) {
                            found.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        check(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    #[test]
    fn footer_totals_for_visible_selection() {
        let a = Track { id: 1, duration_s: 3660.0, file_size: 1_048_576, ..Default::default() };
        let b = Track { id: 2, duration_s: 120.0, file_size: 2 * 1_048_576, ..Default::default() };
        let rows = [&a, &b];
        assert_eq!(footer_totals(&rows, &BTreeSet::from([1, 3])), "1 track selected, 1 h 1 min, 1.0 MB");
        assert_eq!(footer_totals(&rows, &BTreeSet::from([3])), "2 tracks, 1 h 3 min, 3.0 MB");
        assert_eq!(footer_totals(&rows, &BTreeSet::new()), "2 tracks, 1 h 3 min, 3.0 MB");
    }

    #[test]
    fn export_rec_toggle_shows_recording_controls_without_starting_recording() {
        let mut app = App::test_app();
        app.prefs.mode = perform::Mode::Export;
        let perf_hidden = app.prefs.perf_hide_rec;
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let frame = |app: &mut App, events| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 100.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.top_bar(ui));
            output.textures_delta.clear();
            output
        };
        let text_center = |output: &egui::FullOutput, text: &str| output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() / 2.0),
            _ => None,
        });
        let initial = frame(&mut app, vec![]);
        let pos = text_center(&initial, "REC").expect("export REC toggle");
        assert!(text_center(&initial, "00:00:00").is_none());
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
        let shown = frame(&mut app, vec![button(false)]);
        assert!(text_center(&shown, "00:00:00").is_some());
        assert!(text_center(&shown, "03:00:00").is_some());
        // Without a controller the source shows only when it is not the whole mix.
        assert!(text_center(&shown, "Master Out").is_none());
        app.prefs.settings.record_source = 1;
        assert!(text_center(&frame(&mut app, vec![]), "Deck 1").is_some(), "a recording of one deck must say so");
        app.prefs.settings.record_source = 5;
        assert!(text_center(&frame(&mut app, vec![]), "Sampler").is_none(), "no sampler in EXPORT: the master is recorded");
        app.prefs.settings.record_source = 0;
        frame(&mut app, vec![]);
        frame(&mut app, vec![button(true)]);
        let hidden = frame(&mut app, vec![button(false)]);
        assert!(text_center(&hidden, "00:00:00").is_none());
        assert!(app.perf.recorder.is_none());
        assert_eq!(app.prefs.perf_hide_rec, perf_hidden);
    }
}

#[cfg(test)]
mod waveform_cache_tests {
    use super::*;

    #[test]
    fn waveform_insertions_stay_bounded_and_keep_loaded_tracks() {
        let mut cache = HashMap::new();
        let analysis = Arc::new(Analysis::default());
        let replacement = Arc::new(Analysis::default());
        for id in 0..64 {
            insert_waveform(&mut cache, id, analysis.clone(), Some(0), &[1, 2]);
        }

        insert_waveform(&mut cache, 63, replacement.clone(), Some(0), &[1, 2]);
        assert_eq!(cache.len(), 64);
        assert!(Arc::ptr_eq(&cache[&63], &replacement));

        for id in 64..512 {
            insert_waveform(&mut cache, id, analysis.clone(), Some(0), &[1, 2]);
            assert!(cache.len() <= 64, "cache grew to {} entries", cache.len());
            assert!(cache.contains_key(&id));
            assert!([0, 1, 2].iter().all(|loaded| cache.contains_key(loaded)));
        }
    }
}

#[test]
fn parity_phrase_display_matches_export_preferences() {
    let mut prefs = Prefs::default();
    let xml = r#"<SETTINGS><VALUE name="showPhrase" val="0"/><VALUE name="showPhraseFull" val="0"/></SETTINGS>"#;
    prefs.sync_phrase_display(xml);
    assert!(!prefs.settings.phrase_enlarged && !prefs.settings.phrase_overview);
    prefs.settings.phrase_overview = true;
    prefs.sync_phrase_display(xml);
    assert!(prefs.settings.phrase_overview, "preserve a later local edit");
    prefs.sync_phrase_display(r#"<SETTINGS><VALUE name="showPhrase" val="1"/><VALUE name="showPhraseFull" val="0"/></SETTINGS>"#);
    assert!(prefs.settings.phrase_enlarged && prefs.settings.phrase_overview);
}

#[test]
fn tests_do_not_write_to_the_users_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = Library::open(dir.path()).unwrap();
    app.save_prefs();
    assert!(dir.path().join("ui.json").is_file(), "saved beside the test's library");
}

#[test]
fn vocals_are_kept_with_a_track_and_looked_for_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::test_app();
    app.lib = Library::open(dir.path()).unwrap();
    for id in [1, 2] {
        app.lib.tracks.push(Track { id, path: dir.path().join(format!("{id}.mp3")), ..Default::default() });
    }
    let a = || Analysis { duration_s: 60.0, ..Default::default() };
    let run = |app: &App| {
        app.jobs.run_vocals(|_, _| Ok(Some(vec![0, 4, 2])));
        for _ in 0..500 {
            if app.jobs.vocals_progress().is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("not in time");
    };
    assert!(app.analyzed(1, a()));
    run(&app);
    app.handle_messages();
    assert!(app.analysis_for(1).unwrap().vocal.is_empty(), "Vocal is off");

    app.prefs.settings.stems.vocal = true;
    assert!(app.analyzed(1, a()));
    run(&app);
    app.handle_messages();
    assert_eq!(app.analysis_for(1).unwrap().vocal, [0, 4, 2]);
    assert_eq!(app.lib.load_analysis(1).unwrap().vocal, [0, 4, 2]);
    // Analysed again: they stay, and are not looked for a second time.
    assert!(app.analyzed(1, a()));
    assert_eq!(app.lib.load_analysis(1).unwrap().vocal, [0, 4, 2]);
    app.jobs.run_vocals(|_, _| panic!("nothing waits"));
    // Another recording in its place: looked for anew.
    assert!(app.analyzed(1, Analysis { duration_s: 90.0, ..a() }));
    assert!(app.lib.load_analysis(1).unwrap().vocal.is_empty());
    // Vocal switched off: nothing waits any more.
    app.prefs.settings.stems.vocal = false;
    app.vocal_tick();
    app.jobs.run_vocals(|_, _| panic!("nothing waits"));
}
