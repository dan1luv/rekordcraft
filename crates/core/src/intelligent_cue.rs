//! INTELLIGENT CUE CREATION: cue points set by themselves when a track is analysed, as
//! rekordbox's Preferences › Analysis › CUE Analysis does.
//!
//! - **Manual** puts a cue on 1.1 Bars and, when asked, one every so many bars after it.
//! - **Auto** puts them where the music changes. rekordbox works those places out with a neural
//!   network, which is not used here: ours are the starts of the track's phrases (see
//!   [`crate::phrase`]), and when there are more of those than cues, the changes DJs mark most.
//!   How often each change is marked was measured on 1134 tracks of a real library with hot cues
//!   already on them ([`weight`]). A track without phrases gets no cues, as in rekordbox.
//!
//! rekordbox's personal trend (its CUE Analysis Playlist) is not done.

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::anlz::Cue;
use crate::phrase::{self, Kind, Phrases};

/// The most cues rekordbox lets one set of each type.
pub const MAX_HOT: u8 = 16;
pub const MAX_MEMORY: u8 = 10;

/// Preferences › Analysis › CUE Analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Set CUE during analysis.
    pub enabled: bool,
    /// Auto, else Manual.
    pub auto: bool,
    /// CUE Type: hot cues, else memory cues.
    pub hot: bool,
    /// Upper limits of the two types.
    pub max_hot: u8,
    pub max_memory: u8,
    /// Manual: Set to 1.1Bars.
    pub first_bar: bool,
    /// Manual: repeat every `bars` bars from 1.1 Bars.
    pub repeat: bool,
    pub bars: u8,
    /// Prohibit overwriting CUEs.
    pub keep: bool,
    /// Add a comment to CUE.
    pub comment: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { enabled: false, auto: false, hot: false, max_hot: 4, max_memory: 4, first_bar: true, repeat: false, bars: 8, keep: true, comment: true }
    }
}

/// Set the cues of an analysed track. Those of the chosen type give way to the new ones; with
/// `keep`, a track that has any is left alone. Returns how many were set.
pub fn set(a: &Analysis, cues: &mut Vec<Cue>, s: &Settings) -> usize {
    let of_type = |c: &Cue| (c.hot_cue > 0) == s.hot;
    if s.keep && cues.iter().any(of_type) {
        return 0;
    }
    let limit = usize::from(if s.hot { s.max_hot.min(MAX_HOT) } else { s.max_memory.min(MAX_MEMORY) });
    let points = if s.auto { auto(a, limit) } else { manual(a, s, limit) };
    if points.is_empty() {
        return 0;
    }
    cues.retain(|c| !of_type(c));
    let n = points.len();
    for (i, (time_ms, comment)) in points.into_iter().enumerate() {
        let comment = if s.comment { comment } else { String::new() };
        cues.push(Cue { comment, ..Cue::point(if s.hot { i as u32 + 1 } else { 0 }, time_ms) });
    }
    cues.sort_by_key(|c| (c.hot_cue == 0, c.hot_cue, c.time_ms));
    n
}

fn manual(a: &Analysis, s: &Settings, limit: usize) -> Vec<(u32, String)> {
    let every = usize::from(s.bars.max(1));
    a.beats
        .iter()
        .filter(|b| b.number == 1)
        .step_by(every)
        .enumerate()
        .filter(|(i, _)| if *i == 0 { s.first_bar } else { s.repeat })
        .take(limit)
        .map(|(i, b)| (b.time_ms, if i == 0 { "1.1Bars".to_owned() } else { format!("1.1Bars+{}", i * every) }))
        .collect()
}

fn auto(a: &Analysis, limit: usize) -> Vec<(u32, String)> {
    // Phrase analysis may be switched off; the places are still found by it.
    let Some(p) = a.phrases.clone().or_else(|| phrase::detect(a)) else { return Vec::new() };
    let mut beats = ranked(&p);
    beats.truncate(limit);
    beats.sort_unstable();
    beats.iter().filter_map(|b| a.beats.get(*b)).map(|b| (b.time_ms, "CUE(Auto)".to_owned())).collect()
}

/// The beats phrases start on, the ones most worth a cue first (the earlier of equals).
fn ranked(p: &Phrases) -> Vec<usize> {
    let mut v: Vec<(u32, usize)> = p.phrases.iter().enumerate().map(|(i, x)| (i.checked_sub(1).map_or(100, |b| weight(p.phrases[b].kind, x.kind)), x.beat)).collect();
    v.sort_by_key(|(w, beat)| (std::cmp::Reverse(*w), *beat));
    v.into_iter().map(|(_, beat)| beat).collect()
}

/// How often, in percent, the change from one phrase to the next has a hot cue on it. Verse and
/// Bridge (Mid mood) stand for Up and Down.
fn weight(from: Kind, to: Kind) -> u32 {
    use Kind::{Bridge, Chorus, Down, Intro, Outro, Up, Verse};
    match (from, to) {
        (Down | Bridge, Chorus) => 72,
        (Chorus, Down | Bridge) => 61,
        (Up | Verse(_), Down | Bridge) => 49,
        (Up | Verse(_) | Intro, Chorus) => 46,
        (Intro, Down | Bridge) => 42,
        (Chorus | Down | Bridge | Intro, Up | Verse(_)) => 39,
        (Down | Bridge, Down | Bridge) => 31,
        (Outro, Outro) => 6,
        (_, Outro) => 12,
        _ => 24,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phrase::tests::sectioned;

    fn track() -> Analysis {
        // 16 bars each: intro, breakdown, drop, breakdown, drop, outro.
        let mut a = sectioned(&[(16, 60, 20, 20), (16, 10, 40, 20), (16, 100, 90, 90), (16, 10, 40, 20), (16, 100, 90, 90), (16, 60, 20, 20)]);
        a.phrases = phrase::detect(&a);
        a
    }

    fn bars(a: &Analysis, cues: &[Cue]) -> Vec<i64> {
        cues.iter().map(|c| a.bar_beat_at(f64::from(c.time_ms)).unwrap().0).collect()
    }

    #[test]
    fn manual_sets_the_first_bar_and_repeats() {
        let a = track();
        let mut cues = Vec::new();
        let s = Settings { enabled: true, ..Default::default() };
        assert_eq!(set(&a, &mut cues, &s), 1, "the first bar only");
        assert_eq!((cues[0].hot_cue, cues[0].comment.as_str()), (0, "1.1Bars"));

        let s = Settings { hot: true, repeat: true, ..s };
        assert_eq!(set(&a, &mut cues, &s), 4);
        let hot: Vec<Cue> = cues.iter().filter(|c| c.hot_cue > 0).cloned().collect();
        assert_eq!(bars(&a, &hot), [1, 9, 17, 25]);
        assert_eq!(hot.iter().map(|c| c.hot_cue).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(hot.iter().map(|c| c.comment.as_str()).collect::<Vec<_>>(), ["1.1Bars", "1.1Bars+8", "1.1Bars+16", "1.1Bars+24"]);
        assert_eq!(cues.len(), 5, "the memory cue stays");

        // Fewer bars than the limit asks for, and no first bar.
        let mut cues = Vec::new();
        let s = Settings { first_bar: false, repeat: true, bars: 32, max_memory: 10, comment: false, ..Default::default() };
        set(&a, &mut cues, &s);
        assert_eq!(bars(&a, &cues), [33, 65]);
        assert!(cues.iter().all(|c| c.comment.is_empty()));
    }

    #[test]
    fn auto_marks_the_changes_that_matter_in_track_order() {
        let a = track();
        let mut cues = Vec::new();
        let s = Settings { auto: true, hot: true, max_hot: 3, ..Default::default() };
        assert_eq!(set(&a, &mut cues, &s), 3);
        assert_eq!(bars(&a, &cues), [1, 33, 65], "the start and both drops");
        assert!(cues.iter().all(|c| c.comment == "CUE(Auto)"));
        let mut cues = Vec::new();
        assert_eq!(set(&a, &mut cues, &Settings { max_hot: 16, ..s.clone() }), a.phrases.as_ref().unwrap().phrases.len(), "no more than there are phrases");
        assert_eq!(set(&Analysis::default(), &mut Vec::new(), &s), 0, "no phrases, no cues");
    }

    #[test]
    fn cues_already_there_are_kept_unless_allowed() {
        let a = track();
        let mine = Cue { comment: "Mine".into(), ..Cue::point(0, 1234) };
        let mut cues = vec![mine.clone()];
        let s = Settings::default();
        assert_eq!(set(&a, &mut cues, &s), 0);
        assert_eq!(cues, std::slice::from_ref(&mine));
        // Nothing to set: nothing is lost either.
        assert_eq!(set(&Analysis::default(), &mut cues, &Settings { keep: false, ..s.clone() }), 0);
        assert_eq!(cues, [mine]);
        assert_eq!(set(&a, &mut cues, &Settings { keep: false, ..s }), 1);
        assert_eq!(cues[0].comment, "1.1Bars");
    }
}
