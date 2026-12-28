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
//! **The personal trend**: the CUE Analysis Playlist's Start button learns from the cues of the
//! playlist's tracks ([`Trend::learn`]). As in rekordbox, it is counted per change of phrase and
//! distance from it; the counting itself is our own. A cue belongs to the nearest start of a
//! phrase, so many bars before or after it. How often each change was marked, and where, is then
//! mixed with the general numbers: the more often a change was seen, the less those count.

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
pub fn set(a: &Analysis, cues: &mut Vec<Cue>, s: &Settings, trend: Option<&Trend>) -> usize {
    let of_type = |c: &Cue| (c.hot_cue > 0) == s.hot;
    if s.keep && cues.iter().any(of_type) {
        return 0;
    }
    let limit = usize::from(if s.hot { s.max_hot.min(MAX_HOT) } else { s.max_memory.min(MAX_MEMORY) });
    let points = if s.auto { auto(a, limit, trend) } else { manual(a, s, limit) };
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

fn auto(a: &Analysis, limit: usize, trend: Option<&Trend>) -> Vec<(u32, String)> {
    // Phrase analysis may be switched off; the places are still found by it.
    let Some(p) = a.phrases.clone().or_else(|| phrase::detect(a)) else { return Vec::new() };
    let mut beats = ranked(a, &p, trend);
    beats.truncate(limit);
    beats.sort_unstable();
    beats.iter().filter_map(|b| a.beats.get(*b)).map(|b| (b.time_ms, "CUE(Auto)".to_owned())).collect()
}

/// The beats most worth a cue, best first (the earlier of equals): the starts of phrases and,
/// with a personal trend, the places near them where the user puts cues.
fn ranked(a: &Analysis, p: &Phrases, trend: Option<&Trend>) -> Vec<usize> {
    let mut v: Vec<(u32, usize)> = Vec::new();
    let bars = Bars::of(a, p);
    for (i, x) in p.phrases.iter().enumerate() {
        let change = change(p, i);
        let general = 10 * change.0.map_or(100, |from| weight(from, change.1));
        let Some(seen) = trend.and_then(|t| t.changes.iter().find(|c| (c.from, c.to) == change)) else {
            v.push((general, x.beat));
            continue;
        };
        v.push(((PRIOR * general + 1000 * seen.at(0)) / (PRIOR + seen.seen), x.beat));
        for (off, n) in seen.marked.iter().filter(|(off, n)| *off != 0 && *n >= 2) {
            let score = 1000 * n / (PRIOR + seen.seen);
            let place = bars.starts.get(i).and_then(|b| usize::try_from(*b as i64 + i64::from(*off)).ok());
            // Nearer to another phrase, it is that one's to mark.
            if let Some(bar) = place.filter(|b| score >= WORTH && bars.nearest(*b) == Some((i, *off))) {
                v.extend(bars.beats.get(bar).map(|beat| (score, *beat)));
            }
        }
    }
    v.sort_by_key(|(w, beat)| (std::cmp::Reverse(*w), *beat));
    v.into_iter().map(|(_, beat)| beat).collect()
}

/// A place counts as marked by the general numbers as if they had been seen this many times.
const PRIOR: u32 = 10;
/// A place off the start of a phrase needs a cue this often, per mille.
const WORTH: u32 = 100;
/// The farthest from a phrase's start, in bars, that a cue is still taken to belong to it.
const REACH: i64 = 16;

/// What the parts of a track are counted as: Verse and Bridge (Mid mood) as Up and Down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    Intro,
    Up,
    Down,
    Chorus,
    Outro,
}

impl From<Kind> for Part {
    fn from(k: Kind) -> Part {
        match k {
            Kind::Intro => Part::Intro,
            Kind::Up | Kind::Verse(_) => Part::Up,
            Kind::Down | Kind::Bridge => Part::Down,
            Kind::Chorus => Part::Chorus,
            Kind::Outro => Part::Outro,
        }
    }
}

/// What the `i`th phrase follows (`None`: it is the first) and is.
fn change(p: &Phrases, i: usize) -> (Option<Part>, Part) {
    (i.checked_sub(1).map(|b| p.phrases[b].kind.into()), p.phrases[i].kind.into())
}

/// A track's bars and those its phrases start on.
struct Bars {
    /// The beat each bar starts on.
    beats: Vec<usize>,
    /// The bar each phrase starts on.
    starts: Vec<usize>,
}

impl Bars {
    fn of(a: &Analysis, p: &Phrases) -> Bars {
        let beats: Vec<usize> = a.beats.iter().enumerate().filter(|(_, b)| b.number == 1).map(|(i, _)| i).collect();
        let starts = p.phrases.iter().map(|x| beats.partition_point(|b| *b < x.beat)).collect();
        Bars { beats, starts }
    }

    /// The phrase whose start is nearest to a bar, and how many bars after it that is; of two as
    /// near, the later: a cue leads up to something.
    fn nearest(&self, bar: usize) -> Option<(usize, i8)> {
        let off = |start: usize| bar as i64 - start as i64;
        let (i, start) = self.starts.iter().enumerate().rev().min_by_key(|(_, s)| off(**s).abs())?;
        (off(*start).abs() <= REACH).then(|| (i, off(*start) as i8))
    }
}

/// A change from one part of a track to the next, or a track's beginning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Change {
    from: Option<Part>,
    to: Part,
    /// How many of them the tracks had.
    seen: u32,
    /// How many had a cue so many bars from it.
    marked: Vec<(i8, u32)>,
}

impl Change {
    fn at(&self, off: i8) -> u32 {
        self.marked.iter().find(|m| m.0 == off).map_or(0, |m| m.1)
    }
}

/// The personal CUE tendency: where the user puts cues.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trend {
    /// How many tracks it was learnt from.
    pub tracks: usize,
    changes: Vec<Change>,
}

impl Trend {
    /// Learn from the cues, hot and memory, of one more track. Whether it had any to learn from:
    /// cues on bars, and phrases.
    pub fn learn(&mut self, a: &Analysis, cues: &[Cue]) -> bool {
        let Some(p) = a.phrases.clone().or_else(|| phrase::detect(a)) else { return false };
        let bars = Bars::of(a, &p);
        let mut places: Vec<(usize, i8)> = cues.iter().filter_map(|c| bars.nearest(bar_of(a, &bars, c.time_ms)?)).collect();
        // A hot and a memory cue on one bar are one place.
        places.sort_unstable();
        places.dedup();
        if places.is_empty() {
            return false;
        }
        self.tracks += 1;
        for i in 0..p.phrases.len() {
            let (from, to) = change(&p, i);
            let k = self.changes.iter().position(|c| (c.from, c.to) == (from, to)).unwrap_or_else(|| {
                self.changes.push(Change { from, to, seen: 0, marked: Vec::new() });
                self.changes.len() - 1
            });
            let c = &mut self.changes[k];
            c.seen += 1;
            for (_, off) in places.iter().filter(|x| x.0 == i) {
                match c.marked.iter_mut().find(|m| m.0 == *off) {
                    Some(m) => m.1 += 1,
                    None => c.marked.push((*off, 1)),
                }
            }
        }
        true
    }
}

/// The bar a cue is on: its start is no more than half a beat away.
fn bar_of(a: &Analysis, bars: &Bars, time_ms: u32) -> Option<usize> {
    let away = |k: &usize| bars.beats.get(*k).map_or(u32::MAX, |b| a.beats[*b].time_ms.abs_diff(time_ms));
    let after = bars.beats.partition_point(|b| a.beats[*b].time_ms < time_ms);
    let k = [after.saturating_sub(1), after].into_iter().min_by_key(away)?;
    let b = a.beats.get(*bars.beats.get(k)?)?;
    (b.tempo > 0 && away(&k) <= 3_000_000 / u32::from(b.tempo)).then_some(k)
}

/// How often, in percent, the change from one phrase to the next has a hot cue on it.
fn weight(from: Part, to: Part) -> u32 {
    use Part::{Chorus, Down, Intro, Outro, Up};
    match (from, to) {
        (Down, Chorus) => 72,
        (Chorus, Down) => 61,
        (Up, Down) => 49,
        (Up | Intro, Chorus) => 46,
        (Intro, Down) => 42,
        (Chorus | Down | Intro, Up) => 39,
        (Down, Down) => 31,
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
        assert_eq!(set(&a, &mut cues, &s, None), 1, "the first bar only");
        assert_eq!((cues[0].hot_cue, cues[0].comment.as_str()), (0, "1.1Bars"));

        let s = Settings { hot: true, repeat: true, ..s };
        assert_eq!(set(&a, &mut cues, &s, None), 4);
        let hot: Vec<Cue> = cues.iter().filter(|c| c.hot_cue > 0).cloned().collect();
        assert_eq!(bars(&a, &hot), [1, 9, 17, 25]);
        assert_eq!(hot.iter().map(|c| c.hot_cue).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(hot.iter().map(|c| c.comment.as_str()).collect::<Vec<_>>(), ["1.1Bars", "1.1Bars+8", "1.1Bars+16", "1.1Bars+24"]);
        assert_eq!(cues.len(), 5, "the memory cue stays");

        // Fewer bars than the limit asks for, and no first bar.
        let mut cues = Vec::new();
        let s = Settings { first_bar: false, repeat: true, bars: 32, max_memory: 10, comment: false, ..Default::default() };
        set(&a, &mut cues, &s, None);
        assert_eq!(bars(&a, &cues), [33, 65]);
        assert!(cues.iter().all(|c| c.comment.is_empty()));
    }

    #[test]
    fn auto_marks_the_changes_that_matter_in_track_order() {
        let a = track();
        let mut cues = Vec::new();
        let s = Settings { auto: true, hot: true, max_hot: 3, ..Default::default() };
        assert_eq!(set(&a, &mut cues, &s, None), 3);
        assert_eq!(bars(&a, &cues), [1, 33, 65], "the start and both drops");
        assert!(cues.iter().all(|c| c.comment == "CUE(Auto)"));
        let mut cues = Vec::new();
        assert_eq!(set(&a, &mut cues, &Settings { max_hot: 16, ..s.clone() }, None), a.phrases.as_ref().unwrap().phrases.len(), "no more than there are phrases");
        assert_eq!(set(&Analysis::default(), &mut Vec::new(), &s, None), 0, "no phrases, no cues");
    }

    #[test]
    fn cues_already_there_are_kept_unless_allowed() {
        let a = track();
        let mine = Cue { comment: "Mine".into(), ..Cue::point(0, 1234) };
        let mut cues = vec![mine.clone()];
        let s = Settings::default();
        assert_eq!(set(&a, &mut cues, &s, None), 0);
        assert_eq!(cues, std::slice::from_ref(&mine));
        // Nothing to set: nothing is lost either.
        assert_eq!(set(&Analysis::default(), &mut cues, &Settings { keep: false, ..s.clone() }, None), 0);
        assert_eq!(cues, [mine]);
        assert_eq!(set(&a, &mut cues, &Settings { keep: false, ..s }, None), 1);
        assert_eq!(cues[0].comment, "1.1Bars");
    }

    /// The cue points of `cues` bars.
    fn at_bars(a: &Analysis, bars: &[usize]) -> Vec<Cue> {
        let downs: Vec<u32> = a.beats.iter().filter(|b| b.number == 1).map(|b| b.time_ms).collect();
        bars.iter().map(|b| Cue::point(0, downs[b - 1])).collect()
    }

    #[test]
    fn a_personal_trend_puts_cues_where_the_user_does() {
        // The drops are on bars 33 and 65: this user marks eight bars before them.
        let a = track();
        let mut trend = Trend::default();
        for _ in 0..30 {
            assert!(trend.learn(&a, &at_bars(&a, &[25, 57])));
        }
        assert_eq!(trend.tracks, 30);
        let s = Settings { auto: true, hot: true, max_hot: 2, ..Default::default() };
        let marked = |s: &Settings, t: Option<&Trend>| {
            let mut cues = Vec::new();
            set(&a, &mut cues, s, t);
            bars(&a, &cues)
        };
        assert_eq!(marked(&s, Some(&trend)), [25, 57]);
        assert_ne!(marked(&s, None), [25, 57]);
        // More than the user sets: the starts of phrases after those, each place once.
        let all = marked(&Settings { max_hot: 16, ..s.clone() }, Some(&trend));
        assert!(all.contains(&25) && all.contains(&33) && all.windows(2).all(|w| w[0] < w[1]), "{all:?}");
        // One track is not a habit.
        let mut one = Trend::default();
        one.learn(&a, &at_bars(&a, &[25, 57]));
        assert_eq!(marked(&s, Some(&one)), marked(&s, None));
        let json = serde_json::to_string(&trend).unwrap();
        assert_eq!(serde_json::from_str::<Trend>(&json).unwrap(), trend);
    }

    #[test]
    fn cues_off_the_bars_teach_nothing() {
        let a = track();
        let mut trend = Trend::default();
        let beat = a.beats[1].time_ms - a.beats[0].time_ms;
        let off: Vec<Cue> = at_bars(&a, &[33]).into_iter().map(|c| Cue::point(0, c.time_ms + beat * 2)).collect();
        assert!(!trend.learn(&a, &off) && !trend.learn(&a, &[]) && !trend.learn(&Analysis::default(), &at_bars(&a, &[1])));
        assert_eq!(trend, Trend::default());
        // A little off the bar, by hand, is on it; a hot and a memory cue there are one.
        let both = [Cue::point(1, a.beats[128].time_ms + beat / 4), Cue::point(0, a.beats[128].time_ms)];
        assert!(trend.learn(&a, &both));
        assert_eq!(trend.changes.iter().flat_map(|c| &c.marked).map(|m| m.1).sum::<u32>(), 1);
    }
}
