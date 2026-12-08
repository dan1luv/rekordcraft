//! Intelligent playlists: a playlist whose tracks are the ones matching a set of rules.

use serde::{Deserialize, Serialize};

use crate::library::{Library, Track};

/// A track property a rule looks at.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Field {
    Title,
    Artist,
    Album,
    Genre,
    Label,
    Remixer,
    Composer,
    Comment,
    Key,
    Bpm,
    Rating,
    Color,
    Year,
    Time,
    Bitrate,
    DateAdded,
    MyTag,
    FileType,
}

/// What kind of value a field holds: it decides the operators and the value editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Number,
    Date,
    /// One of a fixed set (key, colour, rating): picked from a list.
    Choice,
    MyTag,
}

impl Field {
    pub const ALL: [Field; 18] = [
        Field::Title,
        Field::Artist,
        Field::Album,
        Field::Genre,
        Field::Label,
        Field::Remixer,
        Field::Composer,
        Field::Comment,
        Field::Key,
        Field::Bpm,
        Field::Rating,
        Field::Color,
        Field::Year,
        Field::Time,
        Field::Bitrate,
        Field::DateAdded,
        Field::MyTag,
        Field::FileType,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Field::Title => "Track Title",
            Field::Artist => "Artist",
            Field::Album => "Album",
            Field::Genre => "Genre",
            Field::Label => "Label",
            Field::Remixer => "Remixer",
            Field::Composer => "Composer",
            Field::Comment => "Comments",
            Field::Key => "Key",
            Field::Bpm => "BPM",
            Field::Rating => "Rating",
            Field::Color => "Color",
            Field::Year => "Year",
            Field::Time => "Time",
            Field::Bitrate => "Bitrate",
            Field::DateAdded => "Date Added",
            Field::MyTag => "My Tag",
            Field::FileType => "File Type",
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Field::Bpm | Field::Year | Field::Time | Field::Bitrate => Kind::Number,
            Field::Rating | Field::Color | Field::Key => Kind::Choice,
            Field::DateAdded => Kind::Date,
            Field::MyTag => Kind::MyTag,
            _ => Kind::Text,
        }
    }

    /// The operators that make sense for this field, the first being the default.
    pub fn ops(self) -> &'static [Op] {
        match self.kind() {
            Kind::Text => &[Op::Contains, Op::NotContains, Op::Is, Op::IsNot, Op::StartsWith, Op::EndsWith],
            Kind::Number if self == Field::Rating => &[Op::Is, Op::IsNot, Op::Greater, Op::Less],
            Kind::Number => &[Op::Is, Op::IsNot, Op::Greater, Op::Less, Op::Range],
            Kind::Choice if self == Field::Rating => &[Op::Is, Op::IsNot, Op::Greater, Op::Less],
            Kind::Choice => &[Op::Is, Op::IsNot],
            Kind::Date => &[Op::InLast, Op::NotInLast, Op::Is, Op::Before, Op::After, Op::Range],
            Kind::MyTag => &[Op::Contains, Op::NotContains],
        }
    }

    fn text<'a>(self, t: &'a Track) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        match self {
            Field::Title => Cow::Owned(t.display_title()),
            Field::Artist => Cow::Borrowed(&t.artist),
            Field::Album => Cow::Borrowed(&t.album),
            Field::Genre => Cow::Borrowed(&t.genre),
            Field::Label => Cow::Borrowed(&t.label),
            Field::Remixer => Cow::Borrowed(&t.remixer),
            Field::Composer => Cow::Borrowed(&t.composer),
            Field::Comment => Cow::Borrowed(&t.comment),
            Field::Key => Cow::Borrowed(&t.key),
            Field::FileType => Cow::Owned(crate::library::extension(&t.path).to_uppercase()),
            Field::DateAdded => Cow::Borrowed(&t.date_added),
            _ => Cow::Borrowed(""),
        }
    }

    fn number(self, t: &Track) -> f64 {
        match self {
            Field::Bpm => t.bpm as f64,
            Field::Year => t.year as f64,
            Field::Time => t.duration_s as f64,
            Field::Bitrate => t.bitrate as f64,
            Field::Rating => t.rating as f64,
            Field::Color => t.color as f64,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Op {
    Contains,
    NotContains,
    Is,
    IsNot,
    StartsWith,
    EndsWith,
    Greater,
    Less,
    Range,
    /// Date within the last N days.
    InLast,
    NotInLast,
    Before,
    After,
}

impl Op {
    pub fn name(self, field: Field) -> &'static str {
        match (self, field.kind()) {
            (Op::Contains, Kind::MyTag) => "has",
            (Op::NotContains, Kind::MyTag) => "does not have",
            (Op::Contains, _) => "contains",
            (Op::NotContains, _) => "does not contain",
            (Op::Is, _) => "is",
            (Op::IsNot, _) => "is not",
            (Op::StartsWith, _) => "starts with",
            (Op::EndsWith, _) => "ends with",
            (Op::Greater, _) => "is greater than",
            (Op::Less, _) => "is less than",
            (Op::Range, _) => "is in the range",
            (Op::InLast, _) => "is in the last",
            (Op::NotInLast, _) => "is not in the last",
            (Op::Before, _) => "is before",
            (Op::After, _) => "is after",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub field: Field,
    pub op: Op,
    pub value: String,
    /// Upper end of a range.
    #[serde(default)]
    pub value2: String,
}

impl Rule {
    pub fn new(field: Field) -> Self {
        let value = match field {
            Field::Rating => "3".into(),
            Field::Color => "1".into(),
            Field::DateAdded => "30".into(),
            _ => String::new(),
        };
        Rule { field, op: field.ops()[0], value, value2: String::new() }
    }

    /// Does `t` satisfy this rule? `today` counts "in the last N days".
    pub fn matches(&self, t: &Track, today: chrono::NaiveDate) -> bool {
        let f = self.field;
        match f.kind() {
            Kind::Text => {
                let have = f.text(t).to_lowercase();
                let want = self.value.trim().to_lowercase();
                match self.op {
                    Op::Contains => have.contains(&want),
                    Op::NotContains => !have.contains(&want),
                    Op::Is => have == want,
                    Op::IsNot => have != want,
                    Op::StartsWith => have.starts_with(&want),
                    Op::EndsWith => have.ends_with(&want),
                    _ => false,
                }
            }
            _ if f == Field::Key => {
                // Key: compared as written, so "8A" and "8a" are the same key.
                let same = t.key.trim().eq_ignore_ascii_case(self.value.trim());
                if self.op == Op::IsNot { !same } else { same }
            }
            Kind::Number | Kind::Choice => {
                let have = f.number(t);
                let (Some(a), b) = (parse_number(f, &self.value), parse_number(f, &self.value2)) else { return false };
                // BPM and time are shown rounded: "is 128" means 128.0 … 128.04.
                let eps = match f {
                    Field::Bpm => 0.05,
                    Field::Time => 0.5,
                    _ => 1e-6,
                };
                match self.op {
                    Op::Is => (have - a).abs() < eps,
                    Op::IsNot => (have - a).abs() >= eps,
                    Op::Greater => have > a + eps / 2.0,
                    Op::Less => have < a - eps / 2.0,
                    Op::Range => {
                        let b = b.unwrap_or(a);
                        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                        have >= lo - eps / 2.0 && have <= hi + eps / 2.0
                    }
                    _ => false,
                }
            }
            Kind::Date => {
                let Some(have) = chrono::NaiveDate::parse_from_str(t.date_added.get(..10).unwrap_or(""), "%Y-%m-%d").ok() else { return false };
                let date = |s: &str| chrono::NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok();
                match self.op {
                    Op::InLast | Op::NotInLast => {
                        let Ok(days) = self.value.trim().parse::<i64>() else { return false };
                        // A typed day count can be any size; past chrono's range it means "all" (or none).
                        let since = chrono::Duration::try_days(days).and_then(|d| today.checked_sub_signed(d));
                        let inside = since.map_or(days > 0, |since| have > since);
                        if self.op == Op::InLast { inside } else { !inside }
                    }
                    Op::Is => date(&self.value) == Some(have),
                    Op::Before => date(&self.value).is_some_and(|d| have < d),
                    Op::After => date(&self.value).is_some_and(|d| have > d),
                    Op::Range => match (date(&self.value), date(&self.value2)) {
                        (Some(a), Some(b)) => have >= a.min(b) && have <= a.max(b),
                        _ => false,
                    },
                    _ => false,
                }
            }
            Kind::MyTag => {
                let Ok(tag) = self.value.parse::<u32>() else { return false };
                let has = t.tags.contains(&tag);
                if self.op == Op::NotContains { !has } else { has }
            }
        }
    }
}

/// A number as the user types it: time as `m:ss` or minutes, the rest as plain numbers.
pub fn parse_number(f: Field, s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    if f == Field::Time {
        if let Some((m, sec)) = s.split_once(':') {
            return Some(m.trim().parse::<f64>().ok()? * 60.0 + sec.trim().parse::<f64>().ok()?);
        }
        return s.parse::<f64>().ok().map(|m| m * 60.0);
    }
    s.parse().ok()
}

/// How the tracks are picked when the list is limited to a number of tracks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LimitOrder {
    #[default]
    Newest,
    Oldest,
    HighestRated,
    Random,
}

impl LimitOrder {
    pub const ALL: [LimitOrder; 4] = [LimitOrder::Newest, LimitOrder::Oldest, LimitOrder::HighestRated, LimitOrder::Random];
    pub fn name(self) -> &'static str {
        match self {
            LimitOrder::Newest => "most recently added",
            LimitOrder::Oldest => "least recently added",
            LimitOrder::HighestRated => "highest rating",
            LimitOrder::Random => "random",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    /// All rules must match (AND), or any one of them (OR).
    pub match_all: bool,
    pub rules: Vec<Rule>,
    /// Keep at most this many tracks.
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub limit_order: LimitOrder,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { match_all: true, rules: vec![Rule::new(Field::Genre)], limit: None, limit_order: LimitOrder::Newest }
    }
}

impl Rules {
    /// The collection tracks these rules pick, in collection order.
    pub fn evaluate(&self, lib: &Library) -> Vec<u32> {
        let today = chrono::Local::now().date_naive();
        let mut out: Vec<&Track> = lib
            .tracks
            .iter()
            .filter(|t| {
                if self.rules.is_empty() {
                    return false;
                }
                if self.match_all {
                    self.rules.iter().all(|r| r.matches(t, today))
                } else {
                    self.rules.iter().any(|r| r.matches(t, today))
                }
            })
            .collect();
        if let Some(n) = self.limit {
            match self.limit_order {
                LimitOrder::Newest => out.sort_by(|a, b| b.date_added.cmp(&a.date_added).then(b.id.cmp(&a.id))),
                LimitOrder::Oldest => out.sort_by(|a, b| a.date_added.cmp(&b.date_added).then(a.id.cmp(&b.id))),
                LimitOrder::HighestRated => out.sort_by(|a, b| b.rating.cmp(&a.rating).then(b.id.cmp(&a.id))),
                LimitOrder::Random => {
                    // Stable between refreshes: shuffled by a hash of the id, not by the clock.
                    out.sort_by_key(|t| (t.id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(17));
                }
            }
            out.truncate(n as usize);
            out.sort_by_key(|t| t.id);
        }
        out.iter().map(|t| t.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u32, artist: &str, bpm: f32, rating: u8, added: &str) -> Track {
        Track { id, artist: artist.into(), bpm, rating, date_added: added.into(), duration_s: 300.0, key: "8A".into(), ..Default::default() }
    }

    fn lib() -> Library {
        let mut l = Library::default();
        l.tracks = vec![
            track(1, "Charlotte de Witte", 132.0, 5, "2026-12-01"),
            track(2, "Bicep", 124.0, 3, "2026-01-10"),
            track(3, "Bicep", 128.04, 0, "2025-06-01"),
        ];
        l.tracks[1].tags = vec![7];
        l
    }

    fn rule(field: Field, op: Op, v: &str, v2: &str) -> Rule {
        Rule { field, op, value: v.into(), value2: v2.into() }
    }

    fn eval(match_all: bool, rules: Vec<Rule>) -> Vec<u32> {
        Rules { match_all, rules, limit: None, limit_order: LimitOrder::Newest }.evaluate(&lib())
    }

    #[test]
    fn text_number_and_combinations() {
        assert_eq!(eval(true, vec![rule(Field::Artist, Op::Contains, "bic", "")]), vec![2, 3]);
        assert_eq!(eval(true, vec![rule(Field::Artist, Op::Is, "bicep", "")]), vec![2, 3]);
        assert_eq!(eval(true, vec![rule(Field::Bpm, Op::Is, "128", "")]), vec![3]);
        assert_eq!(eval(true, vec![rule(Field::Bpm, Op::Range, "130", "120")]), vec![2, 3]);
        assert_eq!(eval(true, vec![rule(Field::Artist, Op::Contains, "bic", ""), rule(Field::Rating, Op::Greater, "2", "")]), vec![2]);
        assert_eq!(eval(false, vec![rule(Field::Rating, Op::Is, "5", ""), rule(Field::Bpm, Op::Less, "125", "")]), vec![1, 2]);
        assert_eq!(eval(true, vec![rule(Field::Time, Op::Is, "5:00", "")]), vec![1, 2, 3]);
        assert_eq!(eval(true, vec![rule(Field::Key, Op::Is, "8a", "")]), vec![1, 2, 3]);
        assert_eq!(eval(true, vec![rule(Field::MyTag, Op::Contains, "7", "")]), vec![2]);
        assert!(eval(true, vec![]).is_empty());
    }

    #[test]
    fn huge_day_counts_do_not_panic() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        let t = track(1, "Bicep", 124.0, 3, "2026-12-01");
        let in_last = |v: &str| rule(Field::DateAdded, Op::InLast, v, "").matches(&t, today);
        assert!(in_last("30"));
        assert!(!in_last("3"));
        assert!(in_last("100000000"));
        assert!(in_last(&i64::MAX.to_string()));
        assert!(!in_last("-100000000"));
        assert!(!in_last(&i64::MIN.to_string()));
        assert!(!rule(Field::DateAdded, Op::NotInLast, "100000000", "").matches(&t, today));
    }

    #[test]
    fn dates_and_limit() {
        assert_eq!(eval(true, vec![rule(Field::DateAdded, Op::After, "2025-12-31", "")]), vec![1, 2]);
        assert_eq!(eval(true, vec![rule(Field::DateAdded, Op::Range, "2025-01-01", "2026-02-01")]), vec![2, 3]);
        let r = Rules { match_all: true, rules: vec![rule(Field::Artist, Op::Contains, "", "")], limit: Some(2), limit_order: LimitOrder::Newest };
        assert_eq!(r.evaluate(&lib()), vec![1, 2]);
        let r = Rules { limit_order: LimitOrder::HighestRated, ..r };
        assert_eq!(r.evaluate(&lib()), vec![1, 2]);
    }
}
