//! RELATED TRACKS: tracks that go with a given one, by a list of conditions, as rekordbox's
//! "Criteria" window offers them. All ticked conditions must hold.
//!
//! rekordbox keeps its lists in `djmdRelatedTracks` of `master.db`, the conditions as JSON;
//! [`read_rekordbox`] takes them over. What the keys mean was read off the window next to the
//! stored values.
//!
//! **Order.** rekordbox does not say how it ranks the tracks found. [`Criteria::find`] adds up
//! penalties for the distance in tempo, key and year and takes off a bonus per star. The weights
//! are fitted to three lists rekordbox showed for a library of 1173 tracks; they give its order
//! in 185 of 188 comparisons (the misses are near ties). Only tempo, key, year and rating could
//! be told apart that way.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::library::{HistoryList, Track};

/// Where a number is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Near {
    /// Around the current track's.
    #[default]
    Current,
    Within,
    Outside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KeyMatch {
    Same,
    /// 2A: 2A and 2B.
    Related1,
    /// … and 1A, 3A.
    #[default]
    Related2,
    /// … and 1B, 3B.
    Related3,
}

/// File formats a list can be limited to: the name and its extensions.
pub const FORMATS: [(&str, &[&str]); 6] = [
    ("WAV", &["wav"]),
    ("AIFF", &["aif", "aiff", "aifc"]),
    ("FLAC", &["flac", "fla"]),
    ("MP3", &["mp3"]),
    // The container alone does not tell them apart.
    ("AAC / ALAC", &["aac", "m4a", "mp4", "alac"]),
    ("Ogg", &["ogg", "oga", "opus"]),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Criteria {
    pub bpm: bool,
    pub bpm_near: Near,
    /// ± %.
    pub bpm_percent: f32,
    /// Half and double tempo count too.
    pub bpm_double: bool,
    pub bpm_min: f32,
    pub bpm_max: f32,
    pub key: bool,
    /// The key as it sounds on the deck (with its key shift), not the track's own.
    pub key_current: bool,
    pub key_match: KeyMatch,
    pub year: bool,
    pub year_near: Near,
    pub year_diff: u16,
    pub year_min: u16,
    pub year_max: u16,
    pub added: bool,
    pub added_days: u32,
    /// Only tracks marked as a good match with the Matching button ([`Around::matching`]).
    pub matching: bool,
    /// Played up to `history_n` tracks before or after the track in a history list.
    pub history: bool,
    pub history_n: usize,
    pub artist: bool,
    /// The artist's name in the title counts too ("… feat. X", "… (X remix)").
    pub artist_in_title: bool,
    pub genre: bool,
    pub composer: bool,
    pub remixer: bool,
    pub label: bool,
    pub color: bool,
    pub rating: bool,
    pub rating_min: u8,
    pub comment: bool,
    pub comment_without: bool,
    pub comment_text: String,
    pub tags: bool,
    pub tags_all: bool,
    /// Indices into [`FORMATS`] left out.
    pub formats_off: Vec<usize>,
}

/// A new list starts with rekordbox's default values and nothing ticked.
impl Default for Criteria {
    fn default() -> Self {
        Criteria {
            bpm: false,
            bpm_near: Near::Current,
            bpm_percent: 5.0,
            bpm_double: true,
            bpm_min: 100.0,
            bpm_max: 120.0,
            key: false,
            key_current: true,
            key_match: KeyMatch::Related2,
            year: false,
            year_near: Near::Current,
            year_diff: 0,
            year_min: 2022,
            year_max: 2023,
            added: false,
            added_days: 30,
            matching: false,
            history: false,
            history_n: 3,
            artist: false,
            artist_in_title: true,
            genre: false,
            composer: false,
            remixer: false,
            label: false,
            color: false,
            rating: false,
            rating_min: 0,
            comment: false,
            comment_without: false,
            comment_text: String::new(),
            tags: false,
            tags_all: false,
            formats_off: Vec::new(),
        }
    }
}

/// A named set of conditions.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RelatedList {
    /// rekordbox's ID of the list; empty for the ones rekordcraft starts with.
    pub id: String,
    pub name: String,
    pub criteria: Criteria,
}

/// The three lists rekordbox starts with.
pub fn default_lists() -> Vec<RelatedList> {
    let list = |name: &str, criteria| RelatedList { id: String::new(), name: name.into(), criteria };
    vec![
        list("BPM + KEY", Criteria { bpm: true, key: true, ..Default::default() }),
        list("Same genre (last 30 days)", Criteria { genre: true, added: true, ..Default::default() }),
        list("Same artist", Criteria { artist: true, ..Default::default() }),
    ]
}

/// The lists to show after reading rekordbox's: `theirs`, except that one edited here (`ours`)
/// stays as it is until rekordbox's own copy differs from the one last `seen`.
pub fn take_over(ours: &[RelatedList], seen: &[RelatedList], theirs: &[RelatedList]) -> Vec<RelatedList> {
    let kept = |l: &RelatedList| ours.iter().find(|o| o.id == l.id).filter(|_| seen.contains(l));
    theirs.iter().map(|l| kept(l).unwrap_or(l).clone()).collect()
}

/// What a search needs besides the track.
pub struct Around<'a> {
    pub history: &'a [HistoryList],
    pub today: chrono::NaiveDate,
    /// The deck's key shift in semitones, for the current key.
    pub semitones: i32,
    /// The tracks marked as a good match with the current one (`Library::matches_of`).
    pub matching: HashSet<u32>,
}

pub(crate) type Camelot = (i32, char);

pub(crate) fn camelot(key: &str) -> Option<Camelot> {
    let c = crate::key::camelot(key);
    let l = c.chars().last().filter(|l| matches!(l, 'A' | 'B'))?;
    Some((c[..c.len() - 1].parse().ok()?, l))
}

/// A semitone up is seven steps on the Camelot wheel.
pub(crate) fn shifted((n, l): Camelot, semitones: i32) -> Camelot {
    ((n - 1 + 7 * semitones).rem_euclid(12) + 1, l)
}

/// How far apart two keys are: the narrowest [`KeyMatch`] that holds them.
pub(crate) fn key_distance(a: Camelot, b: Camelot) -> Option<KeyMatch> {
    let neighbour = matches!((a.0 - b.0).rem_euclid(12), 1 | 11);
    match (a.0 == b.0, neighbour, a.1 == b.1) {
        (true, _, true) => Some(KeyMatch::Same),
        (true, _, false) => Some(KeyMatch::Related1),
        (_, true, true) => Some(KeyMatch::Related2),
        (_, true, false) => Some(KeyMatch::Related3),
        _ => None,
    }
}

/// The tempo difference in per cent, half and double tempo counted when `double`.
pub(crate) fn bpm_distance(base: f32, bpm: f32, double: bool) -> Option<f32> {
    if !(base > 0.0 && bpm > 0.0) {
        return None;
    }
    let times: &[f32] = if double { &[1.0, 0.5, 2.0] } else { &[1.0] };
    times.iter().map(|m| (bpm * m / base - 1.0).abs() * 100.0).reduce(f32::min)
}

fn in_range<T: PartialOrd>(near: Near, v: T, min: T, max: T) -> bool {
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    (v >= lo && v <= hi) == (near != Near::Outside)
}

pub(crate) fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && a == b
}

impl Criteria {
    /// Whether anything is ticked; an empty list finds nothing.
    pub fn any(&self) -> bool {
        [
            self.bpm, self.key, self.year, self.added, self.matching, self.history, self.artist, self.genre, self.composer, self.remixer, self.label, self.color,
            self.rating, self.comment, self.tags,
        ]
        .contains(&true)
    }

    /// The tracks that go with `base`, best first.
    pub fn find<'t>(&self, base: &Track, tracks: impl IntoIterator<Item = &'t Track>, around: &Around) -> Vec<u32> {
        if !self.any() {
            return Vec::new();
        }
        let key = camelot(&base.key).map(|k| if self.key_current { shifted(k, around.semitones) } else { k });
        let artist = base.artist.to_lowercase();
        let played: std::collections::HashSet<u32> = if self.history { played_near(base.id, around.history, self.history_n) } else { Default::default() };
        let mut found: Vec<(f32, &Track)> = tracks
            .into_iter()
            .filter(|t| t.id != base.id && (!self.matching || around.matching.contains(&t.id)) && self.matches(base, key, &artist, &played, t, around.today))
            .map(|t| (penalty(base, key, t), t))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)));
        found.into_iter().map(|f| f.1.id).collect()
    }

    fn matches(&self, base: &Track, key: Option<Camelot>, artist: &str, played: &std::collections::HashSet<u32>, t: &Track, today: chrono::NaiveDate) -> bool {
        let bpm = || match self.bpm_near {
            // The margin keeps 5 % at exactly 5 %.
            Near::Current => bpm_distance(base.bpm, t.bpm, self.bpm_double).is_some_and(|d| d <= self.bpm_percent + 0.001),
            near => t.bpm > 0.0 && in_range(near, t.bpm, self.bpm_min, self.bpm_max),
        };
        let key_ok = || match (key, camelot(&t.key)) {
            (Some(a), Some(b)) => key_distance(a, b).is_some_and(|d| d as u8 <= self.key_match as u8),
            _ => false,
        };
        let year = || match self.year_near {
            Near::Current => base.year > 0 && t.year > 0 && base.year.abs_diff(t.year) <= self.year_diff,
            near => t.year > 0 && in_range(near, t.year, self.year_min, self.year_max),
        };
        let added = || {
            chrono::NaiveDate::parse_from_str(t.date_added.get(..10).unwrap_or_default(), "%Y-%m-%d")
                .is_ok_and(|d| (0..=i64::from(self.added_days)).contains(&(today - d).num_days()))
        };
        let artist_ok = || same(&base.artist, &t.artist) || (self.artist_in_title && !artist.is_empty() && t.title.to_lowercase().contains(artist));
        let comment = || {
            let text = self.comment_text.trim().to_lowercase();
            text.is_empty() || t.comment.to_lowercase().contains(&text) != self.comment_without
        };
        let tags = || {
            let mut has = base.tags.iter().map(|g| t.tags.contains(g));
            !base.tags.is_empty() && if self.tags_all { has.all(|h| h) } else { has.any(|h| h) }
        };
        (!self.bpm || bpm())
            && (!self.key || key_ok())
            && (!self.year || year())
            && (!self.added || added())
            && (!self.history || played.contains(&t.id))
            && (!self.artist || artist_ok())
            && (!self.genre || same(&base.genre, &t.genre))
            && (!self.composer || same(&base.composer, &t.composer))
            && (!self.remixer || same(&base.remixer, &t.remixer))
            && (!self.label || same(&base.label, &t.label))
            && (!self.color || (base.color > 0 && base.color == t.color))
            && (!self.rating || t.rating >= self.rating_min)
            && (!self.comment || comment())
            && (!self.tags || tags())
            && (self.formats_off.is_empty() || format_of(t).is_none_or(|f| !self.formats_off.contains(&f)))
    }
}

/// Which of [`FORMATS`] a track's file is.
fn format_of(t: &Track) -> Option<usize> {
    let ext = t.path.extension()?.to_str()?.to_ascii_lowercase();
    FORMATS.iter().position(|(_, e)| e.contains(&ext.as_str()))
}

/// Tracks played up to `n` places from `id` in any history list.
fn played_near(id: u32, history: &[HistoryList], n: usize) -> std::collections::HashSet<u32> {
    let mut out = std::collections::HashSet::new();
    for h in history {
        for (i, _) in h.track_ids.iter().enumerate().filter(|(_, t)| **t == id) {
            out.extend(&h.track_ids[i.saturating_sub(n)..(i + n + 1).min(h.track_ids.len())]);
        }
    }
    out
}

/// How badly `t` goes with `base`; see the module's header.
fn penalty(base: &Track, key: Option<Camelot>, t: &Track) -> f32 {
    let bpm = bpm_distance(base.bpm, t.bpm, true).unwrap_or(12.0).min(12.0) * 7.7;
    let key = match key.zip(camelot(&t.key)).and_then(|(a, b)| key_distance(a, b)) {
        Some(KeyMatch::Same) => 0.0,
        Some(KeyMatch::Related1) => 38.0,
        Some(KeyMatch::Related2) => 72.0,
        _ => 110.0,
    };
    let year = if base.year > 0 && t.year > 0 { f32::from(base.year.abs_diff(t.year)) } else { 52.0 };
    bpm + key + year - 35.0 * f32::from(t.rating)
}

/// The conditions as rekordbox stores them.
fn from_rekordbox(json: &str) -> Option<Criteria> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let num = |path: &str| v.pointer(path).and_then(serde_json::Value::as_f64);
    let on = |k: &str| num(&format!("/{k}/True")).is_some_and(|n| n != 0.0);
    let d = Criteria::default();
    let whole = |path: &str, or: u16| num(path).map_or(or, |n| n.clamp(0.0, 65535.0) as u16);
    Some(Criteria {
        bpm: on("BPM"),
        bpm_near: match (num("/BPM/Type"), num("/BPM/Rang/Type")) {
            (Some(1.0) | None, _) => Near::Current,
            (_, Some(1.0) | None) => Near::Within,
            _ => Near::Outside,
        },
        bpm_percent: num("/BPM/Diff/Diff").map_or(d.bpm_percent, |n| n as f32),
        bpm_double: num("/BPM/Diff/HaDo").is_some_and(|n| n != 0.0),
        bpm_min: num("/BPM/Rang/Min").map_or(d.bpm_min, |n| n as f32 / 100.0),
        bpm_max: num("/BPM/Rang/Max").map_or(d.bpm_max, |n| n as f32 / 100.0),
        key: on("Key"),
        key_current: num("/Key/Typ1") == Some(1.0),
        key_match: match num("/Key/Typ2") {
            Some(1.0) => KeyMatch::Related1,
            Some(2.0) => KeyMatch::Related2,
            Some(3.0) => KeyMatch::Related3,
            _ => KeyMatch::Same,
        },
        year: on("Year"),
        year_near: if matches!(num("/Year/Type"), Some(1.0) | None) { Near::Current } else { Near::Within },
        year_diff: whole("/Year/Diff/Diff", d.year_diff),
        year_min: whole("/Year/Rang/Min", d.year_min),
        year_max: whole("/Year/Rang/Max", d.year_max),
        added: on("DAdd"),
        added_days: u32::from(whole("/DAdd/Days", 30)),
        matching: on("Matc"),
        history: on("Hist"),
        history_n: usize::from(whole("/Hist/Diff", 3).clamp(1, 5)),
        artist: on("Arti"),
        artist_in_title: num("/Arti/Titl").is_some_and(|n| n != 0.0),
        genre: on("Genr"),
        composer: on("Comp"),
        remixer: on("Remi"),
        label: on("Labe"),
        color: on("Colo"),
        rating: on("Rate"),
        rating_min: whole("/Rate/Rate", 0).min(5) as u8,
        comment: on("Comm"),
        comment_without: num("/Comm/Type").is_some_and(|n| n != 1.0),
        comment_text: v
            .pointer("/Comm/Word")
            .and_then(serde_json::Value::as_array)
            .map(|w| w.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join(" "))
            .unwrap_or_default(),
        tags: on("MTag"),
        tags_all: num("/MTag/Type").is_some_and(|n| n != 0.0),
        // `Form` is a bit set whose bits are not known; the usual value is every format.
        formats_off: Vec::new(),
    })
}

/// rekordbox's own lists, in its order (from a copy of its library).
pub fn read_rekordbox(loc: &crate::masterdb::Location) -> anyhow::Result<Vec<RelatedList>> {
    read_conn(&crate::masterdb::open(&loc.db, &loc.passphrase)?.conn)
}

fn read_conn(c: &rusqlite::Connection) -> anyhow::Result<Vec<RelatedList>> {
    // Attribute 11 is a list; 10 is the root and others are folders.
    let mut q = c.prepare("select ID, Name, Criteria from djmdRelatedTracks where Attribute = 11 and coalesce(rb_local_deleted, 0) = 0 order by Seq")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, json) = row?;
        if let Some(criteria) = json.as_deref().and_then(from_rekordbox) {
            out.push(RelatedList { id, name: name.unwrap_or_default(), criteria });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u32, bpm: f32, key: &str) -> Track {
        Track { id, bpm, key: key.into(), ..Default::default() }
    }

    fn find(c: &Criteria, base: &Track, tracks: &[Track]) -> Vec<u32> {
        let mut v = find_in_order(c, base, tracks, 0);
        v.sort_unstable();
        v
    }

    fn find_in_order(c: &Criteria, base: &Track, tracks: &[Track], semitones: i32) -> Vec<u32> {
        let history = [HistoryList { id: 1, name: String::new(), date: String::new(), track_ids: vec![9, 2, 3, 1, 4, 5] }];
        c.find(base, tracks, &Around { history: &history, today: chrono::NaiveDate::from_ymd_opt(2026, 12, 23).unwrap(), semitones, matching: HashSet::from([3, 5]) })
    }

    #[test]
    fn key_matches_widen_as_rekordbox_explains_them() {
        let base = track(1, 100.0, "2A");
        let keys = ["2A", "2B", "1A", "3A", "1B", "3B", "4A", ""];
        let tracks: Vec<Track> = keys.iter().zip(2..).map(|(k, id)| track(id, 100.0, k)).collect();
        for (m, last) in [(KeyMatch::Same, 2), (KeyMatch::Related1, 3), (KeyMatch::Related2, 5), (KeyMatch::Related3, 7)] {
            let c = Criteria { key: true, key_match: m, ..Default::default() };
            assert_eq!(find(&c, &base, &tracks), (2..=last).collect::<Vec<_>>());
        }
        // The deck plays it a semitone up: 2A sounds as 9A.
        let c = Criteria { key: true, key_match: KeyMatch::Same, ..Default::default() };
        let up = [track(2, 100.0, "2A"), track(3, 100.0, "9A")];
        assert_eq!(find_in_order(&c, &base, &up, 1), [3]);
        assert_eq!(find_in_order(&Criteria { key_current: false, ..c }, &base, &up, 1), [2]);
    }

    #[test]
    fn bpm_counts_the_edge_and_double_tempo() {
        let base = track(1, 100.0, "");
        let tracks = [track(2, 105.0, ""), track(3, 105.2, ""), track(4, 50.0, ""), track(5, 204.0, ""), track(6, 0.0, "")];
        let c = Criteria { bpm: true, ..Default::default() };
        assert_eq!(find(&c, &base, &tracks), [2, 4, 5]);
        assert_eq!(find(&Criteria { bpm_double: false, ..c.clone() }, &base, &tracks), [2]);
        assert_eq!(find(&Criteria { bpm_near: Near::Within, bpm_min: 40.0, bpm_max: 105.0, ..c.clone() }, &base, &tracks), [2, 4]);
        assert_eq!(find(&Criteria { bpm_near: Near::Outside, bpm_min: 40.0, bpm_max: 105.0, ..c }, &base, &tracks), [3, 5]);
        assert!(find(&Criteria::default(), &base, &tracks).is_empty(), "nothing ticked finds nothing");
    }

    #[test]
    fn the_artist_is_looked_for_in_titles_too() {
        let named = |id, artist: &str, title: &str| Track { id, artist: artist.into(), title: title.into(), ..Default::default() };
        let base = named(1, "SOME BAND", "Song");
        let tracks = [named(2, "SOME BAND", "Other"), named(3, "Else", "Tune (Some Band remix)"), named(4, "126 Some Band", "x")];
        let c = Criteria { artist: true, ..Default::default() };
        assert_eq!(find(&c, &base, &tracks), [2, 3]);
        assert_eq!(find(&Criteria { artist_in_title: false, ..c.clone() }, &base, &tracks), [2]);
        assert!(find(&c, &named(1, "", "Song"), &tracks).is_empty());
    }

    #[test]
    fn matching_finds_only_the_marked_tracks() {
        let tracks: Vec<Track> = (2..7).map(|id| track(id, if id == 5 { 150.0 } else { 100.0 }, "")).collect();
        let base = track(1, 100.0, "");
        let c = Criteria { matching: true, ..Default::default() };
        assert_eq!(find(&c, &base, &tracks), [3, 5]);
        assert_eq!(find(&Criteria { bpm: true, ..c }, &base, &tracks), [3]);
    }

    #[test]
    fn the_other_conditions() {
        let full = Track {
            genre: "House".into(), composer: "C".into(), remixer: "R".into(), label: "L".into(), color: 3, rating: 4, year: 2020,
            comment: "Peak time".into(), tags: vec![1, 2], date_added: "2026-12-01".into(), path: "a.mp3".into(), ..Default::default()
        };
        let base = Track { id: 1, ..full.clone() };
        let bare = Track { id: 7, date_added: "2026-01-01".into(), path: "b.wav".into(), ..Default::default() };
        let tracks = [Track { id: 2, ..full }, bare];
        let d = Criteria::default;
        for c in [
            Criteria { genre: true, ..d() },
            Criteria { composer: true, ..d() },
            Criteria { remixer: true, ..d() },
            Criteria { label: true, ..d() },
            Criteria { color: true, ..d() },
            Criteria { rating: true, rating_min: 4, ..d() },
            Criteria { year: true, ..d() },
            Criteria { added: true, ..d() },
            Criteria { history: true, ..d() },
            Criteria { comment: true, comment_text: "peak".into(), ..d() },
            Criteria { tags: true, tags_all: true, ..d() },
            Criteria { rating: true, formats_off: vec![0], ..d() },
        ] {
            assert_eq!(find(&c, &base, &tracks), [2], "{c:?}");
        }
        assert_eq!(find(&Criteria { comment: true, comment_without: true, comment_text: "peak".into(), ..d() }, &base, &tracks), [7]);
        let near = [2, 3, 4, 5, 9].map(|id| track(id, 0.0, ""));
        assert_eq!(find(&Criteria { history: true, history_n: 1, ..d() }, &base, &near), [3, 4]);
    }

    #[test]
    fn best_first_as_rekordbox_ranks() {
        let t = |id, bpm, key: &str, year, rating| Track { year, rating, ..track(id, bpm, key) };
        // Figures from a list rekordbox showed for a 135 BPM track in 7A.
        let base = t(1, 135.01, "7A", 1970, 0);
        let tracks = [
            t(2, 136.0, "7A", 2023, 4), t(3, 130.0, "7A", 2019, 4), t(4, 141.0, "7A", 2024, 4), t(5, 135.0, "6A", 2024, 5), t(6, 140.0, "8A", 2020, 5),
            t(7, 140.0, "6A", 2023, 5), t(8, 135.0, "7A", 2021, 2), t(9, 135.0, "6A", 2023, 4), t(10, 134.0, "7A", 2022, 2), t(11, 140.0, "6A", 2022, 4),
        ];
        let c = Criteria { bpm: true, key: true, ..Default::default() };
        assert_eq!(find_in_order(&c, &base, &tracks, 0), (2..=11).collect::<Vec<_>>());
    }

    #[test]
    fn reads_rekordboxs_lists() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            r#"create table djmdRelatedTracks (ID text, Name text, Seq int, Attribute int, Criteria text, rb_local_deleted int);
            insert into djmdRelatedTracks values
            ('1', 'root', 1, 10, '{}', 0), ('4', 'gone', 3, 11, '{}', 1),
            ('3', 'Mine', 2, 11, '{"BPM":{"Type":0,"True":1,"Diff":{"Diff":5,"HaDo":1},"Rang":{"Type":0,"Min":9000,"Max":12050}},"Key":{"Typ1":0,"Typ2":3},"Hist":{"Diff":4},"Arti":{"Titl":0},"Comm":{"Type":0,"Word":["a"]}}', 0),
            ('2', 'BPM + KEY', 1, 11, '{"Ver":1,"Hist":{"Diff":3},"Matc":{},"BPM":{"True":1,"Type":1,"Diff":{"Diff":5,"HaDo":1},"Rang":{"Type":1,"Min":10000,"Max":12000}},"Key":{"True":1,"Typ1":1,"Typ2":2},"DAdd":{"Days":30},"Rate":{"Rate":0},"MTag":{"Type":0},"Arti":{"Titl":1},"Comm":{"Type":1,"Word":[]},"Year":{"Type":1,"Diff":{"Diff":0},"Rang":{"Min":2022,"Max":2023}},"Form":{"Form":32767,"BitR":-1}}', 0)"#,
        )
        .unwrap();
        let lists = read_conn(&c).unwrap();
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0], RelatedList { id: "2".into(), ..default_lists()[0].clone() });
        let mine = &lists[1].criteria;
        assert_eq!((mine.bpm_near, mine.bpm_min, mine.bpm_max), (Near::Outside, 90.0, 120.5));
        assert_eq!((mine.key, mine.key_current, mine.key_match, mine.history_n, mine.artist_in_title), (false, false, KeyMatch::Related3, 4, false));
        assert!(mine.comment_without && mine.comment_text == "a");
    }

    #[test]
    fn an_edited_list_stays_until_rekordbox_changes_its_own() {
        let list = |id: &str, name: &str| RelatedList { id: id.into(), name: name.into(), ..Default::default() };
        let seen = [list("2", "A"), list("3", "B")];
        let ours = [list("2", "mine"), list("3", "mine too")];
        assert_eq!(take_over(&default_lists(), &[], &seen), seen);
        assert_eq!(take_over(&ours, &seen, &[list("2", "A"), list("3", "B2"), list("4", "C")]), [list("2", "mine"), list("3", "B2"), list("4", "C")]);
    }
}
