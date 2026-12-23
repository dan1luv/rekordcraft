//! Writer for `PIONEER/rekordbox/export.pdb` (DeviceSQL database read by CDJ/XDJ players).
//!
//! Layout notes are in `docs/re-notes/pdb.md`. The page structure follows what rekordbox
//! produces for a freshly created export: page 0 is the file header, every table starts with
//! an index page (flags `0x64`) followed by its chain of data pages (flags `0x24`).

use std::collections::BTreeMap;

pub const PAGE_SIZE: usize = 4096;
const PAGE_HEADER: usize = 0x28;
const NUM_TABLES: u32 = 20;
const EMPTY_PAGE_REF: u32 = 0x03ff_ffff;
const INDEX_ENTRY_EMPTY: u32 = 0x1fff_fff8;
/// Rows per data page are kept below 256 so the 8-bit row counter is always valid.
const MAX_ROWS_PER_PAGE: usize = 255;

/// Table identifiers (the page `type` field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u32)]
pub enum TableType {
    Tracks = 0,
    Genres = 1,
    Artists = 2,
    Albums = 3,
    Labels = 4,
    Keys = 5,
    Colors = 6,
    PlaylistTree = 7,
    PlaylistEntries = 8,
    /// Hot Cue Bank Lists (rekordbox's `DJDBHOTCUEBANKLIST`): the same columns as the
    /// playlist tree.
    HotCueBankLists = 9,
    /// Slots of the bank lists (`DJDBSONGHOTCUEBANKLIST`).
    HotCueBankEntries = 10,
    HistoryPlaylists = 11,
    HistoryEntries = 12,
    Artwork = 13,
    Unknown14 = 14,
    /// The cue points the slots refer to (`DJDBHOTCUEBANKPOINT`).
    HotCueBankPoints = 15,
    Columns = 16,
    Menu17 = 17,
    Menu18 = 18,
    History = 19,
}

impl TableType {
    fn from_index(i: u32) -> TableType {
        use TableType::*;
        [
            Tracks, Genres, Artists, Albums, Labels, Keys, Colors, PlaylistTree, PlaylistEntries,
            HotCueBankLists, HotCueBankEntries, HistoryPlaylists, HistoryEntries, Artwork, Unknown14, HotCueBankPoints,
            Columns, Menu17, Menu18, History,
        ][i as usize]
    }

    /// Tables whose rows carry an `index_shift` u16 at offset 2 that must match the row's
    /// position on its page.
    fn has_index_shift(self) -> bool {
        matches!(
            self,
            TableType::Tracks | TableType::Artists | TableType::Albums | TableType::History
        )
    }
}

// ---------------------------------------------------------------------------------------------
// DeviceSQL strings
// ---------------------------------------------------------------------------------------------

/// Encode a string the way DeviceSQL stores it.
///
/// * ASCII up to 126 bytes: one header byte `((len + 1) << 1) | 1`, then the bytes.
/// * Longer ASCII: `0x40`, u16 total length (header included), `0x00`, then the bytes.
/// * Anything else: `0x90`, u16 total length, `0x00`, then UTF-16LE.
pub fn device_string(s: &str) -> Vec<u8> {
    if s.is_ascii() && s.len() <= 126 {
        let mut v = Vec::with_capacity(s.len() + 1);
        v.push((((s.len() + 1) << 1) | 1) as u8);
        v.extend_from_slice(s.as_bytes());
        v
    } else if s.is_ascii() {
        let s = truncate_ascii(s, 0x7ff0);
        let mut v = vec![0x40];
        v.extend_from_slice(&((s.len() + 4) as u16).to_le_bytes());
        v.push(0);
        v.extend_from_slice(s.as_bytes());
        v
    } else {
        utf16_string(s)
    }
}

fn utf16_string(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().take(0x3ff0).collect();
    let mut v = vec![0x90];
    v.extend_from_slice(&((units.len() * 2 + 4) as u16).to_le_bytes());
    v.push(0);
    for u in units {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v
}

/// Append a DeviceSQL string to a row and return the row offset it starts at. A long ASCII
/// (`0x40`) or UTF-16 (`0x90`) string starts on a four-byte boundary of the row, with zero
/// bytes before it, as rekordbox lays them out. Packed at any offset, such strings froze a
/// CDJ-2000NXS (reported to rbxport, chrisle/rbxport#321; the layout was observed there in
/// rekordbox-written exports, where every long string sits at a multiple of four).
fn push_string(row: &mut Vec<u8>, s: &str) -> usize {
    let encoded = device_string(s);
    if matches!(encoded.first(), Some(0x40 | 0x90)) {
        while !row.len().is_multiple_of(4) {
            row.push(0);
        }
    }
    let at = row.len();
    row.extend(encoded);
    at
}

fn truncate_ascii(s: &str, max: usize) -> &str {
    if s.len() <= max {
        s
    } else {
        &s[..max]
    }
}

// ---------------------------------------------------------------------------------------------
// Row encoders
// ---------------------------------------------------------------------------------------------

/// Everything a player needs to know about one track.
#[derive(Debug, Clone, Default)]
pub struct TrackRow {
    pub id: u32,
    pub title: String,
    pub artist_id: u32,
    pub composer_id: u32,
    pub original_artist_id: u32,
    pub remixer_id: u32,
    pub album_id: u32,
    pub genre_id: u32,
    pub label_id: u32,
    pub key_id: u32,
    pub artwork_id: u32,
    pub color_id: u8,
    pub rating: u8,
    pub sample_rate: u32,
    pub sample_depth: u16,
    pub bitrate: u32,
    pub file_size: u32,
    pub duration_s: u16,
    /// BPM × 100.
    pub tempo: u32,
    pub track_number: u32,
    pub disc_number: u16,
    pub year: u16,
    pub play_count: u16,
    /// rekordbox file type code: 1 mp3, 4 m4a, 5 flac, 11 wav, 12 aiff.
    pub file_type: u16,
    pub isrc: String,
    pub comment: String,
    pub mix_name: String,
    /// String slot 15, what the players show and sort as DATE ADDED (rekordbox's `StockDate`,
    /// `exportLibrary.db`'s `dateAdded`).
    pub date_added: String,
    pub release_date: String,
    pub analyze_path: String,
    /// String slot 10: the file's creation date (`dateCreated`).
    pub date_created: String,
    pub filename: String,
    /// Path on the device, e.g. `/Contents/Artist/Album/file.mp3`.
    pub file_path: String,
}

fn put_u16(v: &mut [u8], at: usize, x: u16) {
    v[at..at + 2].copy_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut [u8], at: usize, x: u32) {
    v[at..at + 4].copy_from_slice(&x.to_le_bytes());
}

/// `analysedBits` of a track rekordbox analysed with a constant beat grid, the most common
/// value on its exports (748 of 909 tracks; 41 and 105 are the others). The track row's word at
/// 0x56 and `exportLibrary.db`'s `content.analysedBits` hold the same number.
pub(crate) const ANALYSED_BITS: u16 = 57;

/// A stable number standing for this library: `masterDbId` in `exportLibrary.db`, `myTagMasterDBID`,
/// and the word at 0x18 of each track row.
pub(crate) const MASTER_DB_ID: u32 = {
    let name = b"rekordcraft";
    let mut h = 0x811c_9dc5u32;
    let mut i = 0;
    while i < name.len() {
        h = (h ^ name[i] as u32).wrapping_mul(0x0100_0193);
        i += 1;
    }
    h >> 1
};

fn encode_track(t: &TrackRow) -> Vec<u8> {
    const FIXED: usize = 0x5e;
    const NSTR: usize = 21;
    let mut v = vec![0u8; FIXED + NSTR * 2];
    put_u16(&mut v, 0x00, 0x24);
    // 0x02: index_shift, filled in by the page builder.
    put_u32(&mut v, 0x04, 0x000c_0700);
    put_u32(&mut v, 0x08, t.sample_rate);
    put_u32(&mut v, 0x0c, t.composer_id);
    put_u32(&mut v, 0x10, t.file_size);
    // rekordbox's DJDBCONTENT columns MASTERCONTENTID and MASTERDBID: the same numbers as
    // `exportLibrary.db`'s `masterContentId` and `masterDbId` (they agree on every track of a
    // rekordbox 7 export).
    put_u32(&mut v, 0x14, t.id);
    put_u32(&mut v, 0x18, MASTER_DB_ID);
    put_u32(&mut v, 0x1c, t.artwork_id);
    put_u32(&mut v, 0x20, t.key_id);
    put_u32(&mut v, 0x24, t.original_artist_id);
    put_u32(&mut v, 0x28, t.label_id);
    put_u32(&mut v, 0x2c, t.remixer_id);
    put_u32(&mut v, 0x30, t.bitrate);
    put_u32(&mut v, 0x34, t.track_number);
    put_u32(&mut v, 0x38, t.tempo);
    put_u32(&mut v, 0x3c, t.genre_id);
    put_u32(&mut v, 0x40, t.album_id);
    put_u32(&mut v, 0x44, t.artist_id);
    put_u32(&mut v, 0x48, t.id);
    put_u16(&mut v, 0x4c, t.disc_number);
    put_u16(&mut v, 0x4e, t.play_count);
    put_u16(&mut v, 0x50, t.year);
    put_u16(&mut v, 0x52, t.sample_depth);
    put_u16(&mut v, 0x54, t.duration_s);
    put_u16(&mut v, 0x56, ANALYSED_BITS);
    v[0x58] = t.color_id;
    v[0x59] = t.rating;
    put_u16(&mut v, 0x5a, t.file_type);
    put_u16(&mut v, 0x5c, 3);

    let lossless = matches!(t.file_type, 11 | 12);
    // Free text from tags has no length limit, but the whole row must fit in one page.
    let strings: [&str; NSTR] = [
        cut_chars(&t.isrc, 32),
        "",
        // Slots 2-4: rekordbox's information, analysis and cue update counts
        // (`exportLibrary.db`'s `informationUpdateCount`, `analysisDataUpdateCount`,
        // `cueUpdateCount`).
        "3",
        if lossless { "2" } else { "3" },
        "",
        // Slot 5: the KUVO message.
        "",
        // KUVO publishing on, as rekordbox writes it (`isKuvoDeliverStatusOn` = 1).
        "ON",
        // Hot cues load with the track.
        "ON",
        "",
        "",
        &t.date_created,
        &t.release_date,
        cut_chars(&t.mix_name, 128),
        "",
        &t.analyze_path,
        &t.date_added,
        cut_chars(&t.comment, 256),
        cut_chars(&t.title, 256),
        "",
        &t.filename,
        &t.file_path,
    ];
    for (i, s) in strings.iter().enumerate() {
        let ofs = push_string(&mut v, s);
        put_u16(&mut v, FIXED + i * 2, ofs as u16);
    }
    v
}

/// `s` cut to at most `n` chars.
fn cut_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

fn id_name_row(id: u32, name: &str) -> Vec<u8> {
    let mut v = id.to_le_bytes().to_vec();
    v.extend(device_string(name));
    v
}

fn artist_row(id: u32, name: &str) -> Vec<u8> {
    let mut v = vec![0u8; 10];
    put_u16(&mut v, 0, 0x60);
    put_u32(&mut v, 4, id);
    v[8] = 0x03;
    // A short name at 0x0a; a long or UTF-16 one at 0x0c, after two zero bytes.
    v[9] = push_string(&mut v, name) as u8;
    v
}

fn album_row(id: u32, artist_id: u32, name: &str) -> Vec<u8> {
    let mut v = vec![0u8; 0x16];
    put_u16(&mut v, 0, 0x80);
    put_u32(&mut v, 8, artist_id);
    put_u32(&mut v, 12, id);
    v[0x14] = 0x03;
    // A short name at 0x16; a long or UTF-16 one at 0x18, after two zero bytes.
    v[0x15] = push_string(&mut v, name) as u8;
    v
}

fn key_row(id: u32, name: &str) -> Vec<u8> {
    let mut v = id.to_le_bytes().to_vec();
    v.extend(id.to_le_bytes());
    v.extend(device_string(name));
    v
}

fn color_row(id: u8, name: &str) -> Vec<u8> {
    let mut v = vec![0, 0, 0, 0, id, id, 0, 0];
    v.extend(device_string(name));
    v
}

fn playlist_tree_row(p: &PlaylistNode) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(p.parent_id.to_le_bytes());
    v.extend(0u32.to_le_bytes());
    v.extend(p.sort_order.to_le_bytes());
    v.extend(p.id.to_le_bytes());
    v.extend(u32::from(p.is_folder).to_le_bytes());
    v.extend(device_string(&p.name));
    v
}

// DeviceSQL lays a row out from its schema: the INT32 columns in reverse order, then the
// smaller integers, then the strings. rekordbox's schema for the bank tables:
//   DJDBSONGHOTCUEBANKLIST  HOTCUEBANKLISTID, CONTENTID, TRACKNO, CUEID         (INT32)
//   DJDBHOTCUEBANKPOINT     ID, CONTENTID, INMSEC, INFRAME, INMPEGFRAME, INMPEGABS,
//                           OUTMSEC, OUTFRAME, OUTMPEGFRAME, OUTMPEGABS (INT32), KIND (INT8)

fn bank_entry_row(bank_id: u32, track_id: u32, slot: u32, point_id: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(16);
    for x in [point_id, slot, track_id, bank_id] {
        v.extend(x.to_le_bytes());
    }
    v
}

/// rekordbox's "frame" is 1/150 s.
fn ms_to_frame(ms: u32) -> u32 {
    (u64::from(ms) * 150 / 1000) as u32
}

fn bank_point_row(p: &BankPoint) -> Vec<u8> {
    // Without a loop rekordbox writes OUTMSEC = -1 and zeros for the other OUT columns.
    let (out_ms, out_frame) = match p.out_ms {
        Some(ms) => (ms, ms_to_frame(ms)),
        None => (u32::MAX, 0),
    };
    let mut v = Vec::with_capacity(44);
    for x in [0, 0, out_frame, out_ms, 0, 0, ms_to_frame(p.in_ms), p.in_ms, p.track_id, p.id] {
        v.extend(x.to_le_bytes());
    }
    // KIND: rekordbox always writes 0x65 here.
    v.extend([0x65, 0, 0, 0]);
    v
}

fn playlist_entry_row(entry_index: u32, track_id: u32, playlist_id: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(12);
    v.extend(entry_index.to_le_bytes());
    v.extend(track_id.to_le_bytes());
    v.extend(playlist_id.to_le_bytes());
    v
}

/// The player's browse categories. Names are wrapped in U+FFFA / U+FFFB and always stored as
/// UTF-16.
pub(crate) const COLUMNS: [(u16, u16, &str); 27] = [
    (1, 0x80, "GENRE"),
    (2, 0x81, "ARTIST"),
    (3, 0x82, "ALBUM"),
    (4, 0x83, "TRACK"),
    (5, 0x85, "BPM"),
    (6, 0x86, "RATING"),
    (7, 0x87, "YEAR"),
    (8, 0x88, "REMIXER"),
    (9, 0x89, "LABEL"),
    (10, 0x8a, "ORIGINAL ARTIST"),
    (11, 0x8b, "KEY"),
    (12, 0x8d, "CUE"),
    (13, 0x8e, "COLOR"),
    (14, 0x92, "TIME"),
    (15, 0x93, "BITRATE"),
    (16, 0x94, "FILE NAME"),
    (17, 0x84, "PLAYLIST"),
    (18, 0x98, "HOT CUE BANK"),
    (19, 0x95, "HISTORY"),
    (20, 0x91, "SEARCH"),
    (21, 0x96, "COMMENTS"),
    (22, 0x8c, "DATE ADDED"),
    (23, 0x97, "DJ PLAY COUNT"),
    (24, 0x90, "FOLDER"),
    (25, 0xa1, "DEFAULT"),
    (26, 0xa2, "ALPHABET"),
    (27, 0xaa, "MATCHING"),
];

fn column_row(id: u16, code: u16, name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(id.to_le_bytes());
    v.extend(code.to_le_bytes());
    v.extend(utf16_string(&format!("\u{fffa}{name}\u{fffb}")));
    v
}

/// Default browse-menu layout (table 17): four u16 per row.
pub(crate) const MENU17: [[u16; 4]; 22] = [
    [1, 1, 0x163, 0],
    [5, 6, 0x105, 0],
    [6, 7, 0x163, 0],
    [7, 8, 0x163, 0],
    [8, 9, 0x163, 0],
    [9, 10, 0x163, 0],
    [10, 11, 0x163, 0],
    [13, 15, 0x163, 0],
    [14, 19, 0x104, 0],
    [15, 20, 0x106, 0],
    [16, 21, 0x163, 0],
    [18, 23, 0x163, 0],
    [2, 2, 2, 1],
    [3, 3, 3, 2],
    [4, 4, 1, 3],
    [11, 12, 0x63, 4],
    [17, 5, 0x63, 5],
    [19, 22, 0x63, 6],
    [20, 18, 0x63, 7],
    [27, 26, 0x263, 8],
    [24, 17, 0x63, 9],
    [22, 27, 0x63, 10],
];

/// Default sort/info-column layout (table 18): four u16 per row.
pub(crate) const MENU18: [[u16; 4]; 17] = [
    [1, 6, 1, 0],
    [21, 7, 1, 0],
    [14, 8, 1, 0],
    [8, 9, 1, 0],
    [9, 10, 1, 0],
    [10, 11, 1, 0],
    [15, 13, 1, 0],
    [13, 15, 1, 0],
    [23, 16, 1, 0],
    [22, 17, 1, 0],
    [25, 0, 0x100, 0],
    [26, 1, 0x200, 0],
    [2, 2, 0x300, 0],
    [3, 3, 0x400, 0],
    [5, 4, 0x500, 0],
    [6, 5, 0x600, 0],
    [11, 12, 0x700, 0],
];

fn quad_row(q: &[u16; 4]) -> Vec<u8> {
    q.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn history_row(date: &str) -> Vec<u8> {
    let mut v = vec![0x80, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    v.extend(device_string(date));
    v.extend([0x19, 0x1e]);
    v.extend(device_string("1000"));
    v.push(0x03);
    v.resize(40, 0);
    v
}

fn history_playlist_row(id: u32, name: &str) -> Vec<u8> {
    id_name_row(id, name)
}

fn history_entry_row(track_id: u32, playlist_id: u32, entry_index: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(12);
    v.extend(track_id.to_le_bytes());
    v.extend(playlist_id.to_le_bytes());
    v.extend(entry_index.to_le_bytes());
    v
}

pub const COLOR_NAMES: [&str; 8] = ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];

// ---------------------------------------------------------------------------------------------
// Database model
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PlaylistNode {
    pub id: u32,
    pub parent_id: u32,
    pub sort_order: u32,
    pub is_folder: bool,
    pub name: String,
    pub track_ids: Vec<u32>,
    /// Its picture (0 none); only `exportLibrary.db` has a place for it.
    pub artwork_id: u32,
}

/// A Hot Cue Bank List (or a folder of them) for the device: `entries` are (slot 1–8,
/// track id, point id).
#[derive(Debug, Clone, Default)]
pub struct BankNode {
    pub id: u32,
    /// Enclosing folder, 0 = root.
    pub parent_id: u32,
    pub sort_order: u32,
    pub is_folder: bool,
    pub name: String,
    pub entries: Vec<(u32, u32, u32)>,
    /// Its picture; only the device library has it.
    pub artwork_id: u32,
}

/// One cue point of a bank list slot.
#[derive(Debug, Clone)]
pub struct BankPoint {
    pub id: u32,
    pub track_id: u32,
    pub in_ms: u32,
    pub out_ms: Option<u32>,
}

/// Contents of one export. IDs start at 1; 0 means "none".
#[derive(Debug, Default, Clone)]
pub struct Database {
    pub tracks: Vec<TrackRow>,
    pub artists: BTreeMap<u32, String>,
    /// id → (name, artist id)
    pub albums: BTreeMap<u32, (String, u32)>,
    pub genres: BTreeMap<u32, String>,
    pub labels: BTreeMap<u32, String>,
    pub keys: BTreeMap<u32, String>,
    pub artwork: BTreeMap<u32, String>,
    pub playlists: Vec<PlaylistNode>,
    /// History playlists recorded by the players: (id, name, track ids in play order).
    pub history: Vec<(u32, String, Vec<u32>)>,
    /// `YYYY-MM-DD`, used for the history row.
    pub today: String,
    pub hot_cue_banks: Vec<BankNode>,
    pub bank_points: Vec<BankPoint>,
}

impl Database {
    fn table_rows(&self, t: TableType) -> Vec<Vec<u8>> {
        use TableType::*;
        match t {
            Tracks => {
                let mut tracks: Vec<&TrackRow> = self.tracks.iter().collect();
                tracks.sort_by_key(|t| t.id);
                tracks.into_iter().map(encode_track).collect()
            }
            Genres => self.genres.iter().map(|(id, n)| id_name_row(*id, n)).collect(),
            Artists => self.artists.iter().map(|(id, n)| artist_row(*id, n)).collect(),
            Albums => self
                .albums
                .iter()
                .map(|(id, (n, a))| album_row(*id, *a, n))
                .collect(),
            Labels => self.labels.iter().map(|(id, n)| id_name_row(*id, n)).collect(),
            Keys => self.keys.iter().map(|(id, n)| key_row(*id, n)).collect(),
            Colors => COLOR_NAMES
                .iter()
                .enumerate()
                .map(|(i, n)| color_row(i as u8 + 1, n))
                .collect(),
            PlaylistTree => self.playlists.iter().map(playlist_tree_row).collect(),
            PlaylistEntries => self
                .playlists
                .iter()
                .filter(|p| !p.is_folder)
                .flat_map(|p| {
                    p.track_ids
                        .iter()
                        .enumerate()
                        .map(move |(i, t)| playlist_entry_row(i as u32 + 1, *t, p.id))
                })
                .collect(),
            Artwork => self.artwork.iter().map(|(id, p)| id_name_row(*id, p)).collect(),
            Columns => COLUMNS.iter().map(|(i, c, n)| column_row(*i, *c, n)).collect(),
            Menu17 => MENU17.iter().map(quad_row).collect(),
            Menu18 => MENU18.iter().map(quad_row).collect(),
            HistoryPlaylists => self.history.iter().map(|(id, name, _)| history_playlist_row(*id, name)).collect(),
            HistoryEntries => self
                .history
                .iter()
                .flat_map(|(pid, _, tracks)| {
                    tracks.iter().enumerate().map(move |(i, t)| history_entry_row(*t, *pid, i as u32 + 1))
                })
                .collect(),
            History => vec![history_row(&self.today)],
            HotCueBankLists => self
                .hot_cue_banks
                .iter()
                .map(|b| {
                    playlist_tree_row(&PlaylistNode {
                        id: b.id,
                        parent_id: b.parent_id,
                        sort_order: b.sort_order,
                        is_folder: b.is_folder,
                        name: b.name.clone(),
                        track_ids: Vec::new(),
                        artwork_id: 0,
                    })
                })
                .collect(),
            HotCueBankEntries => self
                .hot_cue_banks
                .iter()
                .flat_map(|b| b.entries.iter().map(move |(slot, t, p)| bank_entry_row(b.id, *t, *slot, *p)))
                .collect(),
            HotCueBankPoints => self.bank_points.iter().map(bank_point_row).collect(),
            _ => Vec::new(),
        }
    }

    /// Serialize the whole database to the bytes of `export.pdb`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let tables: Vec<TableSpec> = (0..NUM_TABLES)
            .map(|i| {
                let t = TableType::from_index(i);
                TableSpec { kind: i, index_shift: t.has_index_shift(), rows: self.table_rows(t) }
            })
            .collect();
        write_file(&tables)
    }
}

/// One table of a DeviceSQL file: its type, whether rows carry an `index_shift`, and rows.
pub struct TableSpec {
    pub kind: u32,
    pub index_shift: bool,
    pub rows: Vec<Vec<u8>>,
}

/// Lay out a DeviceSQL file: header page, then for each table an index page followed by data
/// pages (or an empty candidate page).
pub fn write_file(specs: &[TableSpec]) -> Vec<u8> {
    let mut pages: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut next_page: u32 = 1;
    let mut sequence: u32 = 1;
    // (first, last, empty_candidate); the candidate for tables with data is assigned later.
    let mut tables: Vec<(u32, u32, Option<u32>)> = Vec::new();
    let mut pending_tail: Vec<(usize, u32)> = Vec::new(); // (table, last data page)

    for spec in specs {
        let t = spec.kind;
        let index_page = next_page;
        next_page += 1;

        if spec.rows.is_empty() {
            let candidate = next_page;
            next_page += 1;
            pages.insert(index_page, index_page_bytes(index_page, t, candidate, None));
            pages.insert(candidate, vec![0u8; PAGE_SIZE]);
            tables.push((index_page, index_page, Some(candidate)));
            continue;
        }

        let chunks = split_rows(t, spec.rows.clone());
        let first_data = next_page;
        let data_pages: Vec<u32> = (0..chunks.len() as u32).map(|i| first_data + i).collect();
        next_page += chunks.len() as u32;
        pages.insert(index_page, index_page_bytes(index_page, t, first_data, Some(first_data)));
        for (i, chunk) in chunks.into_iter().enumerate() {
            sequence += 1;
            // `next` of the last data page is patched once the empty candidate is known.
            let next = data_pages.get(i + 1).copied().unwrap_or(0);
            pages.insert(data_pages[i], data_page_bytes(data_pages[i], t, spec.index_shift, next, sequence, &chunk));
        }
        let last = *data_pages.last().unwrap();
        pending_tail.push((tables.len(), last));
        tables.push((index_page, last, None));
    }

    // Tables with data get a fresh, not-yet-written page as their empty candidate.
    for (table, last) in pending_tail {
        let candidate = next_page;
        next_page += 1;
        tables[table].2 = Some(candidate);
        let page = pages.get_mut(&last).unwrap();
        put_u32(page, 0x0c, candidate);
    }

    let mut header = vec![0u8; PAGE_SIZE];
    put_u32(&mut header, 0x04, PAGE_SIZE as u32);
    put_u32(&mut header, 0x08, specs.len() as u32);
    put_u32(&mut header, 0x0c, next_page);
    put_u32(&mut header, 0x10, 5);
    put_u32(&mut header, 0x14, sequence + 1);
    for (i, (first, last, cand)) in tables.iter().enumerate() {
        let o = 0x1c + i * 16;
        put_u32(&mut header, o, specs[i].kind);
        put_u32(&mut header, o + 4, cand.unwrap());
        put_u32(&mut header, o + 8, *first);
        put_u32(&mut header, o + 12, *last);
    }

    let max_page = *pages.keys().max().unwrap();
    let mut out = header;
    for p in 1..=max_page {
        match pages.get(&p) {
            Some(bytes) => out.extend_from_slice(bytes),
            None => out.extend(std::iter::repeat_n(0u8, PAGE_SIZE)),
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// exportExt.pdb (My Tag)
// ---------------------------------------------------------------------------------------------

/// A My Tag category ("column") and its tags, as exported.
#[derive(Debug, Clone)]
pub struct TagCategoryRow {
    /// 1-based category id.
    pub id: u32,
    pub name: String,
    /// (tag id, name).
    pub tags: Vec<(u32, String)>,
}

/// Contents of `exportExt.pdb`.
#[derive(Debug, Default, Clone)]
pub struct ExtDatabase {
    pub categories: Vec<TagCategoryRow>,
    /// (track id, tag id).
    pub track_tags: Vec<(u32, u32)>,
}

/// Number of tables in `exportExt.pdb` (types 0–8).
const EXT_TABLES: u32 = 9;
const EXT_TAGS: u32 = 3;
const EXT_TAG_TRACKS: u32 = 4;
const EXT_UNKNOWN7: u32 = 7;

/// The single row rekordbox writes to table 7 of every `exportExt.pdb` (meaning unknown).
const EXT_TABLE7_ROW: [u8; 60] = [
    0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x81, 0xfa, 0xe7, 0x05, 0x03, 0x22, 0x23, 0x24, 0x25, 0x26, 0x03, 0x03, 0x03, 0x03, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// A row of the tag table: either a category (`is_category`) or a tag inside `category`.
///
/// Layout (from rekordbox's own files): u16 0x0680, u16 index_shift, 8 zero bytes,
/// u32 category, u32 position, u32 id, u32 flags (byte 27 = 1 for a category), u8 0x03,
/// u8 name offset (31), u8 offset of a second, empty string, the name, the empty string,
/// then 8 zero bytes after 4-byte alignment.
fn tag_row(category: u32, position: u32, id: u32, is_category: bool, name: &str) -> Vec<u8> {
    let mut v = vec![0u8; 28];
    put_u16(&mut v, 0, 0x0680);
    put_u32(&mut v, 12, category);
    put_u32(&mut v, 16, position);
    put_u32(&mut v, 20, id);
    v[27] = u8::from(is_category);
    let name = device_string(truncate_ascii(name, 200));
    v.push(0x03);
    v.push(31);
    v.push((31 + name.len()).min(255) as u8);
    v.extend(name);
    v.push(0x03);
    let len = ((v.len() + 3) & !3) + 8;
    v.resize(len, 0);
    v
}

/// A row linking a track to a tag. Not seen in a reference file yet: the layout follows the
/// community notes (u32 0, track id, tag id, u32 3).
fn tag_track_row(track_id: u32, tag_id: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(16);
    v.extend(0u32.to_le_bytes());
    v.extend(track_id.to_le_bytes());
    v.extend(tag_id.to_le_bytes());
    v.extend(3u32.to_le_bytes());
    v
}

impl ExtDatabase {
    fn tag_rows(&self) -> Vec<Vec<u8>> {
        let mut rows = Vec::new();
        for (ci, c) in self.categories.iter().enumerate() {
            rows.push(tag_row(0, ci as u32, c.id, true, &c.name));
            for (ti, (id, name)) in c.tags.iter().enumerate() {
                rows.push(tag_row(c.id, ti as u32, *id, false, name));
            }
        }
        rows
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let tables: Vec<TableSpec> = (0..EXT_TABLES)
            .map(|kind| {
                let rows = match kind {
                    EXT_TAGS => self.tag_rows(),
                    EXT_TAG_TRACKS => self.track_tags.iter().map(|(t, g)| tag_track_row(*t, *g)).collect(),
                    EXT_UNKNOWN7 => vec![EXT_TABLE7_ROW.to_vec()],
                    _ => Vec::new(),
                };
                TableSpec { kind, index_shift: kind == EXT_TAGS, rows }
            })
            .collect();
        write_file(&tables)
    }
}

// ---------------------------------------------------------------------------------------------
// Reading (history written by the players)
// ---------------------------------------------------------------------------------------------

/// Decode a DeviceSQL string at `at` in `row`.
pub fn read_device_string(row: &[u8], at: usize) -> Option<String> {
    let h = *row.get(at)?;
    if h & 1 == 1 {
        let len = usize::from(h >> 1).checked_sub(1)?;
        return Some(String::from_utf8_lossy(row.get(at + 1..at + 1 + len)?).into_owned());
    }
    let total = usize::from(u16::from_le_bytes([*row.get(at + 1)?, *row.get(at + 2)?]));
    let body = row.get(at + 4..at + total)?;
    match h {
        0x40 => Some(String::from_utf8_lossy(body).into_owned()),
        0x90 => {
            let units: Vec<u16> = body.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            Some(String::from_utf16_lossy(&units))
        }
        _ => None,
    }
}

fn get_u16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn get_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// All live rows of table `kind`, each as a slice from the row start to the end of its page.
pub fn read_rows(file: &[u8], kind: u32) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let Some(n) = get_u32(file, 8) else { return out };
    let Some(entry) = (0..n as usize).map(|i| 0x1c + 16 * i).find(|o| get_u32(file, *o) == Some(kind)) else {
        return out;
    };
    let (Some(first), Some(last)) = (get_u32(file, entry + 8), get_u32(file, entry + 12)) else { return out };
    let mut page_no = first;
    let mut guard = 0;
    while let Some(page) = file.get(page_no as usize * PAGE_SIZE..(page_no as usize + 1) * PAGE_SIZE) {
        let is_data = page[0x1b] & 0x40 == 0;
        if is_data && get_u32(page, 8) == Some(kind) {
            let count = (u32::from(page[0x18]) | (u32::from(page[0x19]) << 8)) & 0x1fff;
            for g in 0..(count as usize).div_ceil(16) {
                let base = PAGE_SIZE - g * 0x24;
                let present = get_u16(page, base - 4).unwrap_or(0);
                for i in 0..16.min(count as usize - g * 16) {
                    if present & (1 << i) == 0 {
                        continue;
                    }
                    let ofs = usize::from(get_u16(page, base - 6 - 2 * i).unwrap_or(0));
                    if let Some(row) = page.get(PAGE_HEADER + ofs..) {
                        out.push(row);
                    }
                }
            }
        }
        if page_no == last {
            break;
        }
        page_no = get_u32(page, 0x0c).unwrap_or(0);
        guard += 1;
        if page_no == 0 || guard > 100_000 {
            break;
        }
    }
    out
}

/// History playlists in an `export.pdb`: (name, file paths of the played tracks, in order).
pub fn read_history(file: &[u8]) -> Vec<(String, Vec<String>)> {
    let mut paths: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
    for row in read_rows(file, TableType::Tracks as u32) {
        let (Some(id), Some(ofs)) = (get_u32(row, 0x48), get_u16(row, 0x5e + 20 * 2)) else { continue };
        if let Some(p) = read_device_string(row, usize::from(ofs)) {
            paths.insert(id, p);
        }
    }
    let mut lists: Vec<HistoryList> = read_rows(file, TableType::HistoryPlaylists as u32)
        .into_iter()
        .filter_map(|r| Some((get_u32(r, 0)?, read_device_string(r, 4)?, Vec::new())))
        .collect();
    for r in read_rows(file, TableType::HistoryEntries as u32) {
        let (Some(track), Some(pl), Some(idx)) = (get_u32(r, 0), get_u32(r, 4), get_u32(r, 8)) else { continue };
        if let Some(l) = lists.iter_mut().find(|l| l.0 == pl) {
            l.2.push((idx, track));
        }
    }
    lists.sort_by_key(|l| l.0);
    lists
        .into_iter()
        .map(|(_, name, mut entries)| {
            entries.sort_by_key(|e| e.0);
            (name, entries.into_iter().filter_map(|(_, t)| paths.get(&t).cloned()).collect())
        })
        .collect()
}

/// A history list read from a drive: id, name and its (entry index, track id) rows.
pub type HistoryList = (u32, String, Vec<(u32, u32)>);
/// A hot cue bank list read from a drive.
#[derive(Debug, Clone, PartialEq)]
pub struct HotCueBank {
    /// Names of the folders above it, outermost first.
    pub folder: Vec<String>,
    pub name: String,
    /// (slot 1–8, track id, in ms, loop end ms)
    pub slots: Vec<(u32, u32, u32, Option<u32>)>,
}

/// What an `export.pdb` holds, read back: track paths by id, the playlist tree with its
/// entries, and the Hot Cue Bank Lists.
#[derive(Debug, Default)]
pub struct DeviceContents {
    pub tracks: std::collections::HashMap<u32, String>,
    /// (id, parent id, is folder, name, track ids in order)
    pub playlists: Vec<(u32, u32, bool, String, Vec<u32>)>,
    pub banks: Vec<HotCueBank>,
}

impl DeviceContents {
    /// Names of the folders above a playlist, outermost first.
    pub fn folder_path(&self, parent: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = parent;
        let mut guard = 0;
        while cur != 0 && guard < 64 {
            let Some(p) = self.playlists.iter().find(|p| p.0 == cur) else { break };
            out.push(p.3.clone());
            cur = p.1;
            guard += 1;
        }
        out.reverse();
        out
    }
}

/// A track as a drive's `export.pdb` lists it: every field rekordcraft writes back when it
/// keeps a library rekordbox wrote.
#[derive(Debug, Default, Clone)]
pub struct TrackInfo {
    pub id: u32,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub label: String,
    pub remixer: String,
    pub composer: String,
    pub original_artist: String,
    pub key: String,
    pub bpm: f32,
    pub duration_s: u16,
    pub sample_rate: u32,
    pub sample_depth: u16,
    pub bitrate: u32,
    pub file_size: u32,
    pub track_number: u32,
    pub disc_number: u16,
    pub year: u16,
    pub color: u8,
    pub rating: u8,
    pub isrc: String,
    pub comment: String,
    pub date_added: String,
    pub analyze_path: String,
    /// Path of the cover on the drive (`/PIONEER/Artwork/…`), empty if none.
    pub artwork: String,
}

type Names = std::collections::HashMap<u32, String>;

/// id → name of an artist or album row: the name's offset is a byte at `near`, or (long rows,
/// subtype bit 0x04) a u16 right after it.
fn read_named(file: &[u8], kind: TableType, id_at: usize, near: usize) -> Names {
    read_rows(file, kind as u32)
        .into_iter()
        .filter_map(|r| {
            let ofs = if get_u16(r, 0)? & 0x04 != 0 { usize::from(get_u16(r, near + 1)?) } else { usize::from(*r.get(near)?) };
            Some((get_u32(r, id_at)?, read_device_string(r, ofs)?))
        })
        .collect()
}

/// id → name of a table whose rows are an id and a string (genres, labels, artwork paths), or
/// with the name at `at` (keys).
fn read_id_names(file: &[u8], kind: TableType, at: usize) -> Names {
    read_rows(file, kind as u32).into_iter().filter_map(|r| Some((get_u32(r, 0)?, read_device_string(r, at)?))).collect()
}

/// Every track row with its tags and names resolved.
pub fn read_tracks(file: &[u8]) -> Vec<TrackInfo> {
    let artists = read_named(file, TableType::Artists, 4, 9);
    let albums = read_named(file, TableType::Albums, 12, 0x15);
    // An album's artist is the album row's artist id.
    let album_artists: std::collections::HashMap<u32, u32> =
        read_rows(file, TableType::Albums as u32).into_iter().filter_map(|r| Some((get_u32(r, 12)?, get_u32(r, 8)?))).collect();
    let genres = read_id_names(file, TableType::Genres, 4);
    let labels = read_id_names(file, TableType::Labels, 4);
    let keys = read_id_names(file, TableType::Keys, 8);
    let artwork = read_id_names(file, TableType::Artwork, 4);
    let string = |row: &[u8], i: usize| get_u16(row, 0x5e + i * 2).and_then(|o| read_device_string(row, usize::from(o))).unwrap_or_default();
    let name = |m: &Names, id: Option<u32>| id.and_then(|i| m.get(&i).cloned()).unwrap_or_default();
    read_rows(file, TableType::Tracks as u32)
        .into_iter()
        .filter_map(|r| {
            let album_id = get_u32(r, 0x40);
            let album_artist = album_id.and_then(|a| album_artists.get(&a).copied());
            Some(TrackInfo {
                id: get_u32(r, 0x48)?,
                file_path: string(r, 20),
                title: string(r, 17),
                artist: name(&artists, get_u32(r, 0x44)),
                album: name(&albums, album_id),
                album_artist: name(&artists, album_artist),
                genre: name(&genres, get_u32(r, 0x3c)),
                label: name(&labels, get_u32(r, 0x28)),
                remixer: name(&artists, get_u32(r, 0x2c)),
                composer: name(&artists, get_u32(r, 0x0c)),
                original_artist: name(&artists, get_u32(r, 0x24)),
                key: name(&keys, get_u32(r, 0x20)),
                bpm: get_u32(r, 0x38)? as f32 / 100.0,
                duration_s: get_u16(r, 0x54)?,
                sample_rate: get_u32(r, 0x08)?,
                sample_depth: get_u16(r, 0x52)?,
                bitrate: get_u32(r, 0x30)?,
                file_size: get_u32(r, 0x10)?,
                track_number: get_u32(r, 0x34)?,
                disc_number: get_u16(r, 0x4c)?,
                year: get_u16(r, 0x50)?,
                color: *r.get(0x58)?,
                rating: *r.get(0x59)?,
                isrc: string(r, 0),
                comment: string(r, 16),
                // Slot 15 is the date added (slot 10 the file's creation date).
                date_added: Some(string(r, 15)).filter(|d| !d.is_empty()).unwrap_or_else(|| string(r, 10)),
                analyze_path: string(r, 14),
                artwork: name(&artwork, get_u32(r, 0x1c)),
            })
        })
        .collect()
}

fn read_tree(file: &[u8], kind: TableType) -> Vec<(u32, u32, u32, bool, String)> {
    read_rows(file, kind as u32)
        .into_iter()
        .filter_map(|r| Some((get_u32(r, 12)?, get_u32(r, 0)?, get_u32(r, 8)?, get_u32(r, 16)? & 0xff != 0, read_device_string(r, 20)?)))
        .collect()
}

pub fn read_contents(file: &[u8]) -> DeviceContents {
    let mut c = DeviceContents::default();
    for row in read_rows(file, TableType::Tracks as u32) {
        let (Some(id), Some(ofs)) = (get_u32(row, 0x48), get_u16(row, 0x5e + 20 * 2)) else { continue };
        if let Some(p) = read_device_string(row, usize::from(ofs)) {
            c.tracks.insert(id, p);
        }
    }
    let mut entries: std::collections::HashMap<u32, Vec<(u32, u32)>> = std::collections::HashMap::new();
    for r in read_rows(file, TableType::PlaylistEntries as u32) {
        if let (Some(idx), Some(t), Some(p)) = (get_u32(r, 0), get_u32(r, 4), get_u32(r, 8)) {
            entries.entry(p).or_default().push((idx, t));
        }
    }
    let mut tree = read_tree(file, TableType::PlaylistTree);
    tree.sort_by_key(|n| (n.1, n.2));
    for (id, parent, _, folder, name) in tree {
        let mut e = entries.remove(&id).unwrap_or_default();
        e.sort_by_key(|x| x.0);
        c.playlists.push((id, parent, folder, name, e.into_iter().map(|x| x.1).collect()));
    }
    let points: std::collections::HashMap<u32, (u32, Option<u32>)> = read_rows(file, TableType::HotCueBankPoints as u32)
        .into_iter()
        .filter_map(|r| {
            let out = get_u32(r, 12)?;
            Some((get_u32(r, 36)?, (get_u32(r, 28)?, (out != u32::MAX).then_some(out))))
        })
        .collect();
    let mut slots: std::collections::HashMap<u32, Vec<(u32, u32, u32)>> = std::collections::HashMap::new();
    for r in read_rows(file, TableType::HotCueBankEntries as u32) {
        if let (Some(point), Some(slot), Some(t), Some(b)) = (get_u32(r, 0), get_u32(r, 4), get_u32(r, 8), get_u32(r, 12)) {
            slots.entry(b).or_default().push((slot, t, point));
        }
    }
    let mut banks = read_tree(file, TableType::HotCueBankLists);
    banks.sort_by_key(|n| (n.1, n.2));
    for (id, parent, _, folder, name) in &banks {
        if *folder {
            continue;
        }
        let mut s = slots.remove(id).unwrap_or_default();
        s.sort_by_key(|x| x.0);
        let slots = s.into_iter().filter_map(|(n, t, p)| points.get(&p).map(|(i, o)| (n, t, *i, *o))).collect();
        let (mut above, mut up) = (Vec::new(), *parent);
        while let Some(f) = banks.iter().find(|b| b.0 == up).filter(|_| above.len() < banks.len()) {
            above.push(f.4.clone());
            up = f.1;
        }
        above.reverse();
        c.banks.push(HotCueBank { folder: above, name: name.clone(), slots });
    }
    c
}

fn padded_len(row: &[u8]) -> usize {
    (row.len() + 3) & !3
}

fn index_bytes(n: usize) -> usize {
    n * 2 + n.div_ceil(16) * 4
}

/// Split rows into page-sized chunks.
fn split_rows(t: u32, rows: Vec<Vec<u8>>) -> Vec<Vec<Vec<u8>>> {
    let capacity = PAGE_SIZE - PAGE_HEADER;
    let mut chunks = Vec::new();
    let mut cur: Vec<Vec<u8>> = Vec::new();
    let mut used = 0;
    for row in rows {
        let need = padded_len(&row);
        assert!(
            need + index_bytes(1) <= capacity,
            "row of table {t} does not fit in a page ({need} bytes)"
        );
        if !cur.is_empty()
            && (used + need + index_bytes(cur.len() + 1) > capacity || cur.len() >= MAX_ROWS_PER_PAGE)
        {
            chunks.push(std::mem::take(&mut cur));
            used = 0;
        }
        used += need;
        cur.push(row);
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

fn page_header(page: &mut [u8], index: u32, t: u32, next: u32, seq: u32) {
    put_u32(page, 0x04, index);
    put_u32(page, 0x08, t);
    put_u32(page, 0x0c, next);
    put_u32(page, 0x10, seq);
}

fn index_page_bytes(index: u32, t: u32, next: u32, first_data: Option<u32>) -> Vec<u8> {
    let mut p = vec![0u8; PAGE_SIZE];
    page_header(&mut p, index, t, next, 1);
    // Row counters: 13 bits of 1s marks "no row index" on index pages.
    p[0x18] = 0;
    p[0x19] = 0;
    p[0x1a] = 0;
    p[0x1b] = 0x64;
    put_u16(&mut p, 0x20, 0x1fff);
    put_u16(&mut p, 0x22, 0x1fff);
    put_u16(&mut p, 0x24, 0x3ec);
    put_u16(&mut p, 0x26, 0);

    let b = PAGE_HEADER;
    put_u32(&mut p, b, index);
    put_u32(&mut p, b + 4, first_data.unwrap_or(EMPTY_PAGE_REF));
    put_u32(&mut p, b + 8, EMPTY_PAGE_REF);
    put_u32(&mut p, b + 12, 0);
    put_u16(&mut p, b + 16, 0);
    put_u16(&mut p, b + 18, 0x1fff);
    let mut o = b + 20;
    for _ in 0..0x3ec {
        put_u32(&mut p, o, INDEX_ENTRY_EMPTY);
        o += 4;
    }
    p
}

fn data_page_bytes(index: u32, t: u32, index_shift: bool, next: u32, seq: u32, rows: &[Vec<u8>]) -> Vec<u8> {
    let mut p = vec![0u8; PAGE_SIZE];
    page_header(&mut p, index, t, next, seq);
    let n = rows.len();

    let mut heap = PAGE_HEADER;
    let mut offsets = Vec::with_capacity(n);
    for (i, row) in rows.iter().enumerate() {
        offsets.push((heap - PAGE_HEADER) as u16);
        p[heap..heap + row.len()].copy_from_slice(row);
        if index_shift {
            put_u16(&mut p, heap + 2, (i as u16) << 5);
        }
        heap += padded_len(row);
    }
    let used = heap - PAGE_HEADER;

    // Row index at the end of the page: groups of 16, growing towards the heap.
    for (g, chunk) in offsets.chunks(16).enumerate() {
        let base = PAGE_SIZE - g * 0x24;
        let present: u16 = if chunk.len() == 16 { 0xffff } else { (1u16 << chunk.len()) - 1 };
        put_u16(&mut p, base - 4, present);
        put_u16(&mut p, base - 2, present);
        for (i, ofs) in chunk.iter().enumerate() {
            put_u16(&mut p, base - 6 - 2 * i, *ofs);
        }
    }

    // 24-bit packed counters: 13 bits row offsets, 11 bits live rows.
    let packed = (n as u32) | ((n as u32) << 13);
    p[0x18] = packed as u8;
    p[0x19] = (packed >> 8) as u8;
    p[0x1a] = (packed >> 16) as u8;
    p[0x1b] = 0x24;
    let free = PAGE_SIZE - PAGE_HEADER - used - index_bytes(n);
    put_u16(&mut p, 0x1c, free as u16);
    put_u16(&mut p, 0x1e, used as u16);
    put_u16(&mut p, 0x20, n as u16);
    put_u16(&mut p, 0x22, 0);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_tag_text_still_fits_in_a_page() {
        let mut db = Database { today: "2026-12-08".into(), ..Default::default() };
        db.tracks.push(TrackRow {
            id: 1,
            file_path: "/Contents/a.mp3".into(),
            title: "é".repeat(3000),
            mix_name: "m".repeat(3000),
            comment: "lyrics ".repeat(1000),
            isrc: "😀".repeat(100),
            ..Default::default()
        });
        let bytes = db.to_bytes();
        assert_eq!(read_contents(&bytes).tracks.len(), 1);
        assert_eq!(cut_chars("héllo", 2), "hé");
        assert_eq!(cut_chars("hi", 5), "hi");
    }

    #[test]
    fn hot_cue_banks_read_back() {
        let mut db = Database { today: "2026-12-04".into(), ..Default::default() };
        for (id, path) in [(1, "/Contents/a.mp3"), (2, "/Contents/b.wav")] {
            db.tracks.push(TrackRow { id, file_path: path.into(), title: path.into(), ..Default::default() });
        }
        db.playlists.push(PlaylistNode { id: 1, parent_id: 0, sort_order: 0, is_folder: true, name: "Sets".into(), track_ids: vec![], artwork_id: 0 });
        db.playlists.push(PlaylistNode { id: 2, parent_id: 1, sort_order: 0, is_folder: false, name: "Friday".into(), track_ids: vec![2, 1], artwork_id: 0 });
        db.bank_points = vec![
            BankPoint { id: 1, track_id: 2, in_ms: 61_000, out_ms: None },
            BankPoint { id: 2, track_id: 1, in_ms: 1_500, out_ms: Some(3_500) },
        ];
        db.hot_cue_banks = vec![
            BankNode { id: 1, is_folder: true, name: "Night".into(), ..Default::default() },
            BankNode { id: 2, parent_id: 1, name: "Drops".into(), entries: vec![(2, 2, 1), (5, 1, 2)], ..Default::default() },
        ];
        let bytes = db.to_bytes();
        let c = read_contents(&bytes);
        assert_eq!(c.tracks.len(), 2);
        let friday = c.playlists.iter().find(|p| p.3 == "Friday").unwrap();
        assert_eq!(friday.4, vec![2, 1]);
        assert_eq!(c.folder_path(friday.1), vec!["Sets".to_string()]);
        let slots = vec![(2, 2, 61_000, None), (5, 1, 1_500, Some(3_500))];
        assert_eq!(c.banks, vec![HotCueBank { folder: vec!["Night".into()], name: "Drops".into(), slots }]);
        // Row layouts follow rekordbox's schema (INT32 columns reversed, then KIND).
        let point = read_rows(&bytes, TableType::HotCueBankPoints as u32)[0];
        assert_eq!(get_u32(point, 12), Some(u32::MAX)); // OUTMSEC without a loop
        assert_eq!(get_u32(point, 24), Some(61_000 * 150 / 1000)); // INFRAME, 1/150 s
        assert_eq!(get_u32(point, 32), Some(2)); // CONTENTID
        assert_eq!(point[40], 0x65); // KIND
    }

    #[test]
    fn short_and_long_strings() {
        assert_eq!(device_string(""), vec![0x03]);
        assert_eq!(device_string("Pink"), b"\x0bPink".to_vec());
        let long = "a".repeat(200);
        let enc = device_string(&long);
        assert_eq!(enc[0], 0x40);
        assert_eq!(u16::from_le_bytes([enc[1], enc[2]]), 204);
        let uni = device_string("Ё");
        assert_eq!(uni, vec![0x90, 6, 0, 0, 0x01, 0x04]);
    }

    #[test]
    fn long_strings_start_on_four_byte_boundaries() {
        // An artist with a UTF-16 name, as rekordbox writes it (the index shift at 2 is
        // the page builder's): the name at 0x0c after two zero bytes.
        let row = artist_row(0x76, "LÜRUM");
        assert_eq!(&row[..12], &[0x60, 0, 0, 0, 0x76, 0, 0, 0, 0x03, 0x0c, 0, 0]);
        assert_eq!(&row[12..16], &[0x90, 0x0e, 0, 0]);
        // A short ASCII name stays at 0x0a.
        assert_eq!(artist_row(1, "Pink")[9], 0x0a);
        // Albums: 0x18 for a long name, 0x16 for a short one.
        assert_eq!(album_row(1, 0, "Café Del Mar (Extended Mix)")[0x15], 0x18);
        assert_eq!(album_row(1, 0, "Freak EP")[0x15], 0x16);
        // Every long string of a track row sits at a multiple of four.
        let t = TrackRow {
            title: "Песня".into(),
            comment: "c".repeat(150),
            file_path: "/Contents/Исполнитель/Альбом/Песня.mp3".into(),
            filename: "Песня.mp3".into(),
            ..Default::default()
        };
        let row = encode_track(&t);
        for i in 0..21 {
            let at = usize::from(u16::from_le_bytes([row[0x5e + i * 2], row[0x5f + i * 2]]));
            if matches!(row[at], 0x40 | 0x90) {
                assert_eq!(at % 4, 0, "string {i} at {at:#x}");
            }
        }
        assert_eq!(read_device_string(&row, usize::from(u16::from_le_bytes([row[0x5e + 17 * 2], row[0x5f + 17 * 2]]))).as_deref(), Some("Песня"));
    }

    #[test]
    fn empty_database_matches_reference_generated_tables() {
        // The colour, column and menu tables of a fresh rekordbox export must come out
        // byte-identical to the reference file shipped with rekordcrate.
        let reference = reference_file("empty/PIONEER/rekordbox/export.pdb");
        let db = Database { today: "2022-02-02".into(), ..Default::default() };
        let ours = db.to_bytes();
        for t in [TableType::Colors, TableType::Columns, TableType::Menu17, TableType::Menu18, TableType::History] {
            assert_eq!(
                heap_of(&ours, t),
                heap_of(&reference, t),
                "heap of {t:?} differs"
            );
        }
    }

    #[test]
    fn tag_rows_match_reference_export_ext() {
        // Re-encode every tag row of rekordbox's exportExt.pdb from its decoded fields and
        // compare byte for byte, padding included.
        let reference = reference_file("empty/PIONEER/rekordbox/exportExt.pdb");
        let rows = read_rows(&reference, EXT_TAGS);
        assert_eq!(rows.len(), 28);
        let mut offsets: Vec<usize> = rows.iter().map(|r| reference.len() - r.len()).collect();
        offsets.sort();
        for (i, row) in rows.iter().enumerate() {
            let start = reference.len() - row.len();
            let next = offsets.iter().copied().find(|o| *o > start).unwrap_or(start + 64);
            let original = &row[..next - start];
            let name = read_device_string(row, 31).unwrap();
            let mut ours = tag_row(
                get_u32(row, 12).unwrap(),
                get_u32(row, 16).unwrap(),
                get_u32(row, 20).unwrap(),
                row[27] == 1,
                &name,
            );
            put_u16(&mut ours, 2, (i as u16) << 5);
            assert_eq!(&ours[..], &original[..ours.len()], "row {i} ({name})");
        }
        let t7 = read_rows(&reference, EXT_UNKNOWN7);
        assert_eq!(&t7[0][..60], &EXT_TABLE7_ROW[..]);
    }

    #[test]
    fn ext_database_reads_back() {
        let db = ExtDatabase {
            categories: vec![TagCategoryRow { id: 1, name: "Genre".into(), tags: vec![(0x101, "Techno".into())] }],
            track_tags: vec![(7, 0x101)],
        };
        let bytes = db.to_bytes();
        assert_eq!(get_u32(&bytes, 8), Some(EXT_TABLES));
        let tags = read_rows(&bytes, EXT_TAGS);
        assert_eq!(tags.len(), 2);
        assert_eq!(read_device_string(tags[1], 31).as_deref(), Some("Techno"));
        let links = read_rows(&bytes, EXT_TAG_TRACKS);
        assert_eq!((get_u32(links[0], 4), get_u32(links[0], 8)), (Some(7), Some(0x101)));
    }

    pub(crate) fn reference_file(rel: &str) -> Vec<u8> {
        let home = std::env::var("HOME").unwrap();
        let reg = std::path::Path::new(&home).join(".cargo/registry/src");
        for entry in std::fs::read_dir(reg).unwrap() {
            let p = entry.unwrap().path().join("rekordcrate-0.3.0/data/complete_export").join(rel);
            if p.exists() {
                return std::fs::read(p).unwrap();
            }
        }
        panic!("reference file {rel} not found");
    }

    fn heap_of(file: &[u8], t: TableType) -> Vec<u8> {
        let first = u32::from_le_bytes(file[0x1c + 16 * t as usize + 8..][..4].try_into().unwrap());
        let idx = &file[first as usize * PAGE_SIZE..][..PAGE_SIZE];
        let data = u32::from_le_bytes(idx[0x2c..0x30].try_into().unwrap());
        let page = &file[data as usize * PAGE_SIZE..][..PAGE_SIZE];
        let used = u16::from_le_bytes([page[0x1e], page[0x1f]]) as usize;
        page[PAGE_HEADER..PAGE_HEADER + used].to_vec()
    }
}
