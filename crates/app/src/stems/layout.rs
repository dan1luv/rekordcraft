//! The order the Stems are shown in (Preferences › Extensions › STEMS › Layout), as in
//! rekordbox 7: Auto, one of six custom layouts, or no display at all. A layout orders the
//! ACTIVE STEM buttons with the STEMS pads, the STEM FX buttons and STEM ISO's knobs, each in
//! its own way. The tables are rekordbox's own.

use rekordcraft_engine::stems::{BASS, DRUMS, INST, VOCAL};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StemLayout {
    /// What suits the connected controller.
    #[default]
    Auto,
    /// `StemsSettings::custom_layout`.
    Custom,
    /// "Do not display": no ACTIVE STEM, STEM ISO or STEM FX on screen; the pads stay.
    Hidden,
}

/// rekordbox starts with CUSTOM3, the layout Auto has without a special controller.
pub const DEFAULT: u8 = 5;

/// The controllers whose buttons stand as in layout 1.
pub const DRUMS_FIRST: [&str; 2] = ["DDJ-FLX10", "PLX-CRSS12"];

/// A layout's name in the list. The first two are named after their order.
pub fn name(layout: u8, four: bool) -> &'static str {
    match (layout, four) {
        (1, true) => "DRUMS-VOCAL-INST-BASS",
        (1, false) => "DRUMS-VOCAL-INST",
        (2, true) => "DRUMS-BASS-INST-VOCAL",
        (2, false) => "DRUMS-INST-VOCAL",
        (3, _) => "CUSTOM1",
        (4, _) => "CUSTOM2",
        (6, _) => "CUSTOM4",
        _ => "CUSTOM3",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StemOrder {
    /// ACTIVE STEM's buttons from the left; the STEMS pads.
    pub active: [usize; 4],
    /// STEM FX's buttons, along the rows.
    pub fx: [usize; 4],
    /// STEM ISO's knobs from the top are INST, VOCAL, DRUMS, not VOCAL, INST, DRUMS.
    pub iso_inst_first: bool,
}

impl StemOrder {
    pub fn of(layout: u8) -> StemOrder {
        const VIBD: [usize; 4] = [VOCAL, INST, BASS, DRUMS];
        const DVIB: [usize; 4] = [DRUMS, VOCAL, INST, BASS];
        const DBIV: [usize; 4] = [DRUMS, BASS, INST, VOCAL];
        const BIVD: [usize; 4] = [BASS, INST, VOCAL, DRUMS];
        let (active, fx, iso_inst_first) = match layout {
            1 => (DVIB, BIVD, true),
            2 => (DBIV, VIBD, false),
            3 => (DVIB, VIBD, false),
            4 => (DBIV, BIVD, true),
            6 => (VIBD, VIBD, true),
            _ => (VIBD, VIBD, false),
        };
        StemOrder { active, fx, iso_inst_first }
    }

    /// The parts on the first four STEMS pads: with three Stems the BASS pad, which does
    /// nothing then, comes last.
    pub fn pads(&self, four: bool) -> [usize; 4] {
        let mut pads = self.active;
        if !four {
            pads.sort_by_key(|&p| p == BASS);
        }
        pads
    }
}

impl Default for StemOrder {
    fn default() -> Self {
        StemOrder::of(DEFAULT)
    }
}

#[test]
fn layouts_order_the_parts_as_named() {
    let names = ["VOCAL", "INST", "BASS", "DRUMS"];
    for layout in [1, 2] {
        let o = StemOrder::of(layout);
        assert_eq!(o.active.map(|p| names[p]).join("-"), name(layout, true));
        assert_eq!(o.pads(false)[..3].iter().map(|&p| names[p]).collect::<Vec<_>>().join("-"), name(layout, false));
    }
    for layout in 1..=6 {
        let o = StemOrder::of(layout);
        for mut list in [o.active, o.fx, o.pads(false)] {
            list.sort();
            assert_eq!(list, [0, 1, 2, 3]);
        }
        assert_eq!(o.pads(false)[3], BASS);
    }
    assert_eq!(StemOrder::default(), StemOrder::of(0));
}
