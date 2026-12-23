//! TRACK SUGGESTION: every track ranked by how well it goes with a given one. Nothing is left
//! out; the best come first.
//!
//! rekordbox has five modes. Collection Radar and Streaming Radar compare analysis data it
//! uploads to its own server, so they cannot be worked out here. Era, Mood and Association use
//! the library alone.
//!
//! **Order.** rekordbox does not say how it ranks. The weights are fitted to what it showed for
//! three tracks of a library of 1173, the first 15 rows of each mode: 131 of those 135 rows are
//! in our first 15 too, though near ties may stand a few places apart. The three modes share the
//! weights of tempo, key and rating and differ in the rest:
//!
//! - **Era**: the year counts five times as much as in Mood, and a missing one is far off.
//! - **Mood**: tempo, key and rating, with the year hardly counting.
//! - **Association**: Mood, plus a bonus for the same artist, by its name in the title too.
//!   The manual names composer and label as well. None of the three tracks had them, so that they
//!   weigh as much as the artist is an assumption.

use serde::{Deserialize, Serialize};

use crate::library::Track;
use crate::related::{bpm_distance, camelot, key_distance, same, shifted, Camelot, KeyMatch};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Mode {
    /// Released in a similar era.
    Era,
    /// A similar vibe.
    #[default]
    Mood,
    /// The same artist, composer, label.
    Association,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Era, Mode::Mood, Mode::Association];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Era => "Era",
            Mode::Mood => "Mood",
            Mode::Association => "Association",
        }
    }

    /// All `tracks` but `base`, best first. `semitones` is the key shift of the deck playing it.
    pub fn rank<'t>(self, base: &Track, tracks: impl IntoIterator<Item = &'t Track>, semitones: i32) -> Vec<u32> {
        let key = camelot(&base.key).map(|k| shifted(k, semitones));
        let artist = base.artist.to_lowercase();
        let mut found: Vec<(f32, &Track)> = tracks.into_iter().filter(|t| t.id != base.id).map(|t| (self.penalty(base, key, &artist, t), t)).collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)));
        found.into_iter().map(|f| f.1.id).collect()
    }

    /// How badly `t` goes with `base`; see the module's header.
    fn penalty(self, base: &Track, key: Option<Camelot>, artist: &str, t: &Track) -> f32 {
        // A track without a tempo goes after all that have one.
        let bpm = bpm_distance(base.bpm, t.bpm, true).unwrap_or(50.0) * 7.7;
        let key = match key.zip(camelot(&t.key)).and_then(|(a, b)| key_distance(a, b)) {
            Some(KeyMatch::Same) => 0.0,
            Some(KeyMatch::Related1) => 7.3,
            Some(KeyMatch::Related2) => 23.3,
            Some(KeyMatch::Related3) => 37.7,
            None => 31.2,
        };
        let (per_year, unknown) = if self == Mode::Era { (1.2, 73.0) } else { (0.24, 17.0) };
        let year = if base.year > 0 && t.year > 0 { f32::from(base.year.abs_diff(t.year)) * per_year } else { unknown };
        let linked = self == Mode::Association
            && (same(&base.artist, &t.artist)
                || same(&base.composer, &t.composer)
                || same(&base.label, &t.label)
                || (!artist.is_empty() && t.title.to_lowercase().contains(artist)));
        bpm + key + year - 11.5 * f32::from(t.rating) - if linked { 63.0 } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u32, bpm: f32, key: &str, year: u16, rating: u8) -> Track {
        Track { id, bpm, key: key.into(), year, rating, ..Default::default() }
    }

    /// Figures from the lists rekordbox showed for a 135 BPM track in 7A.
    #[test]
    fn ranks_as_rekordbox_does() {
        let base = t(1, 135.01, "7A", 1970, 0);
        let mood = [
            t(2, 135.0, "7A", 0, 4), t(3, 136.0, "7A", 2023, 4), t(4, 135.0, "6A", 2024, 5), t(5, 135.0, "11A", 2023, 5), t(6, 135.0, "7A", 2021, 2),
            t(7, 135.0, "6A", 2023, 4), t(8, 130.0, "7A", 2019, 4), t(9, 140.0, "7A", 2023, 4), t(10, 134.0, "7A", 2022, 2), t(11, 135.0, "9A", 2022, 4),
        ];
        assert_eq!(Mode::Mood.rank(&base, &mood, 0), (2..=11).collect::<Vec<_>>());
        assert_eq!(Mode::Association.rank(&base, &mood, 0), (2..=11).collect::<Vec<_>>());
        let era = [
            t(2, 136.0, "7A", 2023, 4), t(3, 135.0, "8A", 1970, 0), t(4, 135.0, "7A", 0, 4), t(5, 130.06, "7A", 1970, 0), t(6, 135.0, "6A", 2024, 5),
            t(7, 129.0, "7A", 1970, 0), t(8, 133.0, "6A", 1970, 0), t(9, 136.0, "11A", 1970, 0), t(10, 134.0, "10A", 1970, 0), t(11, 135.0, "11A", 2023, 5),
        ];
        assert_eq!(Mode::Era.rank(&base, &era, 0), (2..=11).collect::<Vec<_>>());
    }

    #[test]
    fn association_puts_shared_names_first() {
        let named = |id, bpm, artist: &str, title: &str| Track { artist: artist.into(), title: title.into(), ..t(id, bpm, "4A", 0, 0) };
        let base = Track { composer: "Writer".into(), label: "Records".into(), ..named(1, 125.0, "SOME BAND", "Song") };
        let tracks = [
            named(2, 125.0, "", "Nothing shared"),
            named(3, 124.0, "SOME BAND", "Other"),
            named(4, 123.0, "Else", "Tune (Some Band remix)"),
            Track { label: "Records".into(), ..named(5, 122.0, "Else", "On the label") },
            Track { composer: "Writer".into(), ..named(6, 121.0, "Else", "By the composer") },
        ];
        assert_eq!(Mode::Association.rank(&base, &tracks, 0), [3, 4, 5, 6, 2]);
        assert_eq!(Mode::Mood.rank(&base, &tracks, 0), [2, 3, 4, 5, 6]);
        // Without names of its own nothing is shared.
        assert_eq!(Mode::Association.rank(&t(1, 125.0, "4A", 0, 0), &tracks, 0), [2, 3, 4, 5, 6]);
    }

    #[test]
    fn every_track_is_ranked_and_the_deck_key_counts() {
        let base = t(1, 100.0, "2A", 2020, 0);
        let tracks = [base.clone(), t(2, 0.0, "", 0, 0), t(3, 180.0, "8B", 1990, 0), t(4, 100.0, "2A", 2020, 0), t(5, 100.0, "9A", 2020, 0)];
        for mode in Mode::ALL {
            assert_eq!(mode.rank(&base, &tracks, 0)[..], [4, 5, 3, 2]);
            // A semitone up 2A sounds as 9A.
            assert_eq!(mode.rank(&base, &tracks, 1)[..], [5, 4, 3, 2]);
        }
    }
}
