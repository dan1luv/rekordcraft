//! Writer for the `ANLZ0000.DAT` / `ANLZ0000.EXT` analysis files (big-endian tagged sections).
//! Layout notes are in `docs/re-notes/anlz.md`.

use crate::analysis::Analysis;

/// Folder for a track's analysis files, relative to the device root, e.g.
/// `PIONEER/USBANLZ/P016/0000875E`. `device_path` is the track's path on the device
/// (`/Contents/...`).
pub fn anlz_dir(device_path: &str) -> String {
    let mut h: u32 = 0;
    for c in device_path.encode_utf16() {
        h = h.wrapping_mul(0x5bc9).wrapping_add(u32::from(c));
        h = h.wrapping_mul(0x93b5).wrapping_add(u32::from(c));
    }
    h %= 200_003;
    let a = (h & 1)
        | ((h >> 1) & 2)
        | ((h >> 4) & 4)
        | ((h >> 4) & 8)
        | ((h >> 5) & 0x10)
        | ((h >> 8) & 0x20)
        | ((h >> 10) & 0x40);
    format!("PIONEER/USBANLZ/P{a:03X}/{h:08X}")
}

/// A cue point for the `PCOB` / `PCO2` sections.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cue {
    /// 0 = memory cue, 1.. = hot cue A, B, C…
    pub hot_cue: u32,
    pub time_ms: u32,
    /// Loop end, if this is a loop.
    pub loop_end_ms: Option<u32>,
    #[serde(default)]
    pub comment: String,
    /// The track's active loop (rekordbox's red loop icon): players start it when playback
    /// reaches it. One per track; `PCPT` status 4.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_loop: bool,
    /// The cue's own colour, 0 without one: see [`crate::cue_color`].
    #[serde(default, skip_serializing_if = "no_color")]
    pub color: u8,
}

fn no_color(color: &u8) -> bool {
    *color == 0
}

impl Cue {
    pub fn point(hot_cue: u32, time_ms: u32) -> Cue {
        Cue { hot_cue, time_ms, loop_end_ms: None, comment: String::new(), active_loop: false, color: 0 }
    }
}

/// rekordbox's loop icon on a saved loop: a click makes it the track's active loop (the
/// one before loses it), a click on the active one turns it off. Cues that are not loops
/// are left alone.
pub fn toggle_active_loop(cues: &mut [Cue], hot_cue: u32, time_ms: u32) {
    let Some(i) = cues.iter().position(|c| c.hot_cue == hot_cue && c.time_ms == time_ms && c.loop_end_ms.is_some()) else {
        return;
    };
    let on = !cues[i].active_loop;
    for c in cues.iter_mut() {
        c.active_loop = false;
    }
    cues[i].active_loop = on;
}

struct Section {
    tag: [u8; 4],
    header: Vec<u8>,
    body: Vec<u8>,
}

impl Section {
    fn new(tag: &[u8; 4]) -> Self {
        Section { tag: *tag, header: Vec::new(), body: Vec::new() }
    }
    fn h_u8(mut self, x: u8) -> Self {
        self.header.push(x);
        self
    }
    fn h_u16(mut self, x: u16) -> Self {
        self.header.extend(x.to_be_bytes());
        self
    }
    fn h_u32(mut self, x: u32) -> Self {
        self.header.extend(x.to_be_bytes());
        self
    }
    fn body(mut self, b: Vec<u8>) -> Self {
        self.body = b;
        self
    }
    fn write(&self, out: &mut Vec<u8>) {
        let len_header = 12 + self.header.len();
        let len_tag = len_header + self.body.len();
        out.extend(self.tag);
        out.extend((len_header as u32).to_be_bytes());
        out.extend((len_tag as u32).to_be_bytes());
        out.extend(&self.header);
        out.extend(&self.body);
    }
}

fn file(sections: &[Section]) -> Vec<u8> {
    let mut body = Vec::new();
    for s in sections {
        s.write(&mut body);
    }
    let mut out = Vec::with_capacity(body.len() + 0x1c);
    out.extend(b"PMAI");
    out.extend(0x1cu32.to_be_bytes());
    out.extend(((body.len() + 0x1c) as u32).to_be_bytes());
    out.extend([0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    out.extend(body);
    out
}

/// `ANLZ0000.2EX`: the 3-band waveforms (CDJ-3000 and newer).
///
/// Layout measured on rekordbox's own files: `PPTH`, `PWV7` (detail, 3 bytes per 1/150 s:
/// low, mid, high), `PWV6` (1200-column preview, same byte order), `PWVC` (the three bands'
/// gain in percent, [`Analysis::wave_gain`]; 80/100/100 for analyses made before it).
pub fn build_2ex(device_path: &str, a: &Analysis) -> Vec<u8> {
    let cols = (a.three_band.len() / 3) as u32;
    let pwv7 = Section::new(b"PWV7").h_u32(3).h_u32(cols).h_u32(0x0096_0000).body(a.three_band.clone());
    let pwv6 = Section::new(b"PWV6").h_u32(3).h_u32((a.three_band_preview.len() / 3) as u32).body(a.three_band_preview.clone());
    let pwvc = Section::new(b"PWVC").h_u16(0).body(a.wave_gain.unwrap_or([80, 100, 100]).iter().flat_map(|x| x.to_be_bytes()).collect());
    // Present, without levels, in every .2EX rekordbox 7.3 writes. The levels of a track
    // analysed for vocals ([`crate::vocal`]) are masked, which the top bit says.
    let mut levels = a.vocal.clone();
    crate::vocal::mask(&mut levels);
    let masked = if levels.is_empty() { 0 } else { 0x8000 };
    let pvdi = Section::new(b"PVDI").h_u16(masked).h_u16(0x400).h_u32(0x5622_0001).h_u32(levels.len() as u32).body(levels);
    file(&[ppth(device_path), pwv7, pwv6, pwvc, pvdi])
}

fn ppth(device_path: &str) -> Section {
    let mut b: Vec<u8> = device_path.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    b.extend([0, 0]);
    Section::new(b"PPTH").h_u32(b.len() as u32).body(b)
}

fn pqtz(a: &Analysis) -> Section {
    let mut b = Vec::with_capacity(a.beats.len() * 8);
    for beat in &a.beats {
        b.extend(beat.number.to_be_bytes());
        b.extend(beat.tempo.to_be_bytes());
        b.extend(beat.time_ms.to_be_bytes());
    }
    Section::new(b"PQTZ").h_u32(0).h_u32(0x0008_0000).h_u32(a.beats.len() as u32).body(b)
}

/// The cues of one list, in the order rekordbox writes them: hot cues from the last letter
/// to the first, memory cues from the end of the track to its start.
fn cue_list(kind: u32, cues: &[Cue], hot: std::ops::RangeInclusive<u32>) -> Vec<&Cue> {
    let mut list: Vec<&Cue> =
        cues.iter().filter(|c| if kind == 1 { hot.contains(&c.hot_cue) } else { c.hot_cue == 0 }).collect();
    if kind == 1 {
        list.sort_by_key(|c| std::cmp::Reverse(c.hot_cue));
    } else {
        list.sort_by_key(|c| std::cmp::Reverse(c.time_ms));
    }
    list
}

/// `PCOB` of `PCPT` entries. Hot cues: `ANLZ0000.DAT` holds A–C (what older players show),
/// `ANLZ0000.EXT` holds D–H. Memory cues are linked in file order; hot cues are not.
fn pcob(kind: u32, cues: &[Cue], hot: std::ops::RangeInclusive<u32>) -> Section {
    let list = cue_list(kind, cues, hot);
    let mut body = Vec::new();
    for (i, c) in list.iter().enumerate() {
        let mut e = Vec::with_capacity(0x38);
        e.extend(b"PCPT");
        e.extend(0x1cu32.to_be_bytes());
        e.extend(0x38u32.to_be_bytes());
        e.extend(c.hot_cue.to_be_bytes());
        // Status: 4 marks the active loop (as rekordcrate and crate-digger read it), else 0.
        e.extend((if c.active_loop && c.loop_end_ms.is_some() { 4u32 } else { 0 }).to_be_bytes());
        e.extend(0x0001_0000u32.to_be_bytes());
        let (prev, next) = if kind == 1 {
            (0xffff, 0xffff)
        } else {
            (if i == 0 { 0xffff } else { i as u16 - 1 }, if i + 1 == list.len() { 0xffff } else { i as u16 + 1 })
        };
        e.extend(prev.to_be_bytes());
        e.extend(next.to_be_bytes());
        e.push(if c.loop_end_ms.is_some() { 2 } else { 1 });
        e.push(0);
        e.extend(0x03e8u16.to_be_bytes());
        e.extend(c.time_ms.to_be_bytes());
        e.extend(c.loop_end_ms.unwrap_or(0xffff_ffff).to_be_bytes());
        e.extend([0u8; 16]);
        body.extend(e);
    }
    let last = if kind == 1 || list.is_empty() { 0xffff_ffff } else { list.len() as u32 - 1 };
    Section::new(b"PCOB").h_u32(kind).h_u16(0).h_u16(list.len() as u16).h_u32(last).body(body)
}

/// Extended cue list (`PCO2` of `PCP2` entries): all hot cues A–H, or all memory cues, with
/// comments and colours, for newer players.
fn pco2(kind: u32, cues: &[Cue]) -> Section {
    let list = cue_list(kind, cues, 1..=u32::MAX);
    let mut body = Vec::new();
    for c in &list {
        let comment: Vec<u16> =
            if c.comment.is_empty() { Vec::new() } else { c.comment.encode_utf16().chain(std::iter::once(0)).collect() };
        let mut e = Vec::new();
        e.extend(b"PCP2");
        e.extend(0x10u32.to_be_bytes());
        e.extend(0u32.to_be_bytes()); // len_entry, patched below
        e.extend(c.hot_cue.to_be_bytes());
        e.push(if c.loop_end_ms.is_some() { 2 } else { 1 });
        e.push(0);
        e.extend(0x03e8u16.to_be_bytes());
        e.extend(c.time_ms.to_be_bytes());
        e.extend(c.loop_end_ms.unwrap_or(0xffff_ffff).to_be_bytes());
        // A memory cue's colour label, then the 1 rekordbox always writes.
        e.extend([if kind == 1 { 0 } else { c.color }, 1, 0, 0]);
        e.extend(0u32.to_be_bytes());
        e.extend(0u16.to_be_bytes()); // loop numerator
        e.extend(0u16.to_be_bytes()); // loop denominator
        e.extend(((comment.len() * 2) as u32).to_be_bytes());
        for u in comment {
            e.extend(u.to_be_bytes());
        }
        // Hot cues: the colour's number and what it is on players, or 0 and rekordbox's
        // default hot cue colour; 40 bytes of zeros.
        let mut tail = [0u8; 44];
        if kind == 1 {
            let own = crate::cue_color::device(c.color);
            tail[0] = own.map_or(0, |_| c.color);
            tail[1..4].copy_from_slice(&own.unwrap_or(0x1aff00).to_be_bytes()[1..]);
        }
        e.extend(tail);
        let len = e.len() as u32;
        e[8..12].copy_from_slice(&len.to_be_bytes());
        body.extend(e);
    }
    Section::new(b"PCO2").h_u32(kind).h_u16(list.len() as u16).h_u16(0).body(body)
}

/// `ANLZ0000.DAT`: beat grid, blue waveform previews, cues.
///
/// `total_samples`: the length of an MP3 in samples, as rekordbox counts it (see
/// [`crate::mp3::total_samples`]); rekordbox writes it in the last of the 401 `PVBR` slots and
/// leaves the rest at zero. 0 for other formats.
pub fn build_dat(device_path: &str, a: &Analysis, cues: &[Cue], total_samples: u32) -> Vec<u8> {
    let mut vbr_body = vec![0u8; 0x654 - 0x10];
    let n = vbr_body.len();
    vbr_body[n - 4..].copy_from_slice(&total_samples.to_be_bytes());
    let vbr = Section::new(b"PVBR").h_u32(0).body(vbr_body);
    let pwav = Section::new(b"PWAV")
        .h_u32(a.preview.len() as u32)
        .h_u32(0x0001_0000)
        .body(a.preview.clone());
    let pwv2 = Section::new(b"PWV2")
        .h_u32(a.tiny_preview.len() as u32)
        .h_u32(0x0001_0000)
        .body(a.tiny_preview.clone());
    file(&[ppth(device_path), vbr, pqtz(a), pwav, pwv2, pcob(1, cues, 1..=3), pcob(0, cues, 0..=0)])
}

/// `ANLZ0000.EXT`: detailed and colour waveforms.
pub fn build_ext(device_path: &str, a: &Analysis, cues: &[Cue]) -> Vec<u8> {
    let pwv3 = Section::new(b"PWV3")
        .h_u32(1)
        .h_u32(a.detail.len() as u32)
        .h_u32(0x0096_0000)
        .body(a.detail.clone());
    let pwv5_body: Vec<u8> = a.color_detail.iter().flat_map(|x| x.to_be_bytes()).collect();
    let pwv5 = Section::new(b"PWV5")
        .h_u32(2)
        .h_u32(a.color_detail.len() as u32)
        .h_u16(0x0096)
        .h_u8(3)
        .h_u8(5)
        .body(pwv5_body);
    let pwv4 = Section::new(b"PWV4")
        .h_u32(6)
        .h_u32((a.color_preview.len() / 6) as u32)
        .h_u32(0)
        .body(a.color_preview.clone());
    let mut sections =
        vec![ppth(device_path), pwv3, pcob(1, cues, 4..=u32::MAX), pcob(0, &[], 0..=0), pco2(1, cues), pco2(0, cues), pwv5, pwv4];
    if let Some(p) = a.phrases.as_ref().filter(|p| !p.phrases.is_empty()) {
        sections.push(pssi(p));
    }
    file(&sections)
}

/// `PSSI`: phrases. The first 0x14 bytes after the common header belong to the section
/// header (`len_header = 0x20`), the 24-byte entries are the body.
fn pssi(p: &crate::phrase::Phrases) -> Section {
    let b = crate::phrase::pssi_payload(p);
    Section { tag: *b"PSSI", header: b[..0x14].to_vec(), body: b[0x14..].to_vec() }
}

/// An ANLZ file with each section passed through `f` (tag, header after the common 12 bytes,
/// body), which returns the new header and body, or `None` to keep the section as it is. The
/// file header and the lengths are rewritten to fit. `None` if the file is not an ANLZ file.
fn rewrite_sections(bytes: &[u8], mut f: impl FnMut(&[u8; 4], &[u8], &[u8]) -> Option<(Vec<u8>, Vec<u8>)>) -> Option<Vec<u8>> {
    let head = u32::from_be_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let mut out = bytes.get(..head)?.to_vec();
    for (tag, h, b) in sections(bytes) {
        let (h, b) = f(&tag, h, b).unwrap_or_else(|| (h.to_vec(), b.to_vec()));
        Section { tag, header: h, body: b }.write(&mut out);
    }
    let len = out.len() as u32;
    out.get_mut(8..12)?.copy_from_slice(&len.to_be_bytes());
    Some(out)
}

/// A track's `ANLZ0000.DAT` with its beat grid (`PQTZ`) replaced by `beats`, every other
/// section as it was; a file without one gains it after `PPTH` and `PVBR`.
pub fn with_beat_grid(dat: &[u8], beats: &[crate::analysis::Beat]) -> Option<Vec<u8>> {
    let grid = pqtz(&Analysis { beats: beats.to_vec(), ..Default::default() });
    let has = sections(dat).iter().any(|s| &s.0 == b"PQTZ");
    let mut out = rewrite_sections(dat, |tag, _, _| (tag == b"PQTZ").then(|| (grid.header.clone(), grid.body.clone())))?;
    if !has {
        // Insert after PPTH / PVBR, as rekordbox lays out a fresh .DAT.
        let mut secs: Vec<Section> = sections(&out).into_iter().map(|(t, h, b)| Section { tag: t, header: h.to_vec(), body: b.to_vec() }).collect();
        let at = secs.iter().take_while(|s| &s.tag == b"PPTH" || &s.tag == b"PVBR").count();
        secs.insert(at, Section { tag: *b"PQTZ", header: grid.header.clone(), body: grid.body.clone() });
        let head = u32::from_be_bytes(out[4..8].try_into().ok()?) as usize;
        let mut rebuilt = out[..head].to_vec();
        for s in &secs {
            s.write(&mut rebuilt);
        }
        let len = rebuilt.len() as u32;
        rebuilt[8..12].copy_from_slice(&len.to_be_bytes());
        out = rebuilt;
    }
    Some(out)
}

/// A track's `ANLZ0000.EXT` with its extended beat grid (`PQT2`) emptied, as rekordbox
/// leaves it when the grid is edited: the header's grid fields zeroed and no entries. `None`
/// when the file has no `PQT2` (nothing to change).
pub fn without_extended_grid(ext: &[u8]) -> Option<Vec<u8>> {
    if !sections(ext).iter().any(|s| &s.0 == b"PQT2") {
        return None;
    }
    rewrite_sections(ext, |tag, h, _| {
        (tag == b"PQT2").then(|| {
            let mut h = h.to_vec();
            if h.len() >= 36 {
                h[8..36].fill(0);
            }
            (h, Vec::new())
        })
    })
}

/// The sections of an ANLZ file: tag, header after the common 12 bytes, and body. Stops at
/// the first section that does not fit.
fn sections(bytes: &[u8]) -> Vec<([u8; 4], &[u8], &[u8])> {
    let be = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize);
    let mut out = Vec::new();
    if bytes.get(..4) != Some(b"PMAI") {
        return out;
    }
    let mut o = be(4).unwrap_or(0);
    while let (Some(head), Some(total)) = (be(o + 4), be(o + 8)) {
        if head < 12 || total < head || o + total > bytes.len() {
            break;
        }
        out.push((bytes[o..o + 4].try_into().unwrap(), &bytes[o + 12..o + head], &bytes[o + head..o + total]));
        o += total;
    }
    out
}

/// What a track list shows of a track on a drive, read from its analysis files there
/// (`ANLZ0000.DAT`, `.EXT`, `.2EX`): the waveform previews and the cues.
pub fn read_device(dat: &[u8], ext: &[u8], two_ex: &[u8]) -> (Analysis, Vec<Cue>) {
    let mut a = Analysis::default();
    let mut cues = Vec::new();
    let mut pcob = Vec::new();
    for bytes in [dat, ext, two_ex] {
        for (tag, head, body) in sections(bytes) {
            match &tag {
                b"PWAV" => a.preview = body.to_vec(),
                b"PWV2" => a.tiny_preview = body.to_vec(),
                b"PWV3" => a.detail = body.to_vec(),
                b"PWV4" => a.color_preview = body.to_vec(),
                b"PWV5" => a.color_detail = body.as_chunks::<2>().0.iter().map(|x| u16::from_be_bytes(*x)).collect(),
                b"PWV6" => a.three_band_preview = body.to_vec(),
                b"PWV7" => a.three_band = body.to_vec(),
                b"PWVC" => {
                    let g: Vec<u16> = body.as_chunks::<2>().0.iter().map(|x| u16::from_be_bytes(*x)).collect();
                    if let [low, mid, high] = g[..] {
                        a.wave_gain = Some([low, mid, high]);
                    }
                }
                b"PVDI" => {
                    // One byte per 1024 samples at 22 050 Hz is all there has been so far.
                    a.vocal = if head.get(2..8) == Some(&[4, 0, 0x56, 0x22, 0, 1]) { body.to_vec() } else { Vec::new() };
                    if head.first().is_some_and(|b| b & 0x80 != 0) {
                        crate::vocal::mask(&mut a.vocal);
                    }
                    a.vocal.iter_mut().for_each(|l| *l = (*l & 7).min(crate::vocal::MAX));
                }
                b"PQTZ" => {
                    a.beats = body
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|b| crate::analysis::Beat {
                            number: u16::from_be_bytes([b[0], b[1]]),
                            tempo: u16::from_be_bytes([b[2], b[3]]),
                            time_ms: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
                        })
                        .collect();
                }
                b"PCO2" => cues.extend(read_pco2(body)),
                b"PCOB" => pcob.extend(read_pcob(body)),
                _ => {}
            }
        }
    }
    // Older exports have only the PCOB lists; the active loop is marked in them alone.
    if cues.is_empty() {
        cues = pcob;
    } else {
        mark_active(&mut cues, &pcob);
    }
    // The drive's files are rekordbox's own: current timeline and waveforms.
    a.timeline = crate::analysis::TIMELINE;
    a.wave = crate::analysis::WAVE;
    a.bpm = a.grid_bpm() as f32;
    (a, cues)
}

/// The active loop, which only the `PCOB` lists mark, on the same cues of the `PCO2` lists.
fn mark_active(cues: &mut [Cue], pcob: &[Cue]) {
    for c in cues {
        c.active_loop = pcob.iter().any(|p| p.active_loop && p.hot_cue == c.hot_cue && p.time_ms == c.time_ms);
    }
}

/// The cues in a track's `ANLZ0000.DAT` and `.EXT`, as each kind of player keeps them.
#[derive(Debug, Default)]
pub struct DeviceCues {
    /// The `PCO2` lists newer players read; `None` when the files have none.
    pub extended: Option<Vec<Cue>>,
    /// The `PCOB` lists: all an older player reads and writes. Without names.
    pub basic: Vec<Cue>,
}

/// The cues of a track on a drive; `None` when neither file has a cue list (a missing or
/// damaged file is not a track without cues).
pub fn read_cues(dat: &[u8], ext: &[u8]) -> Option<DeviceCues> {
    let mut out = DeviceCues::default();
    let mut any = false;
    for (tag, _, body) in sections(dat).into_iter().chain(sections(ext)) {
        match &tag {
            b"PCOB" => out.basic.extend(read_pcob(body)),
            b"PCO2" => out.extended.get_or_insert_default().extend(read_pco2(body)),
            _ => continue,
        }
        any = true;
    }
    if let Some(cues) = &mut out.extended {
        mark_active(cues, &out.basic);
    }
    any.then_some(out)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|x| u32::from_be_bytes(x.try_into().unwrap()))
}

/// The entries of a cue list body: each starts with its tag and the header and entry lengths.
fn entries<'a>(body: &'a [u8], tag: &[u8; 4]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut o = 0;
    while body.get(o..o + 4) == Some(tag) {
        let Some(len) = be32(body, o + 8).map(|l| l as usize).filter(|l| *l >= 0x1c && o + l <= body.len()) else { break };
        out.push(&body[o..o + len]);
        o += len;
    }
    out
}

fn cue_at(hot_cue: u32, kind: u8, time_ms: u32, end: u32) -> Cue {
    Cue { loop_end_ms: (kind == 2 && end != u32::MAX).then_some(end), ..Cue::point(hot_cue, time_ms) }
}

fn read_pcob(body: &[u8]) -> Vec<Cue> {
    entries(body, b"PCPT")
        .into_iter()
        .filter_map(|e| {
            let mut c = cue_at(be32(e, 0x0c)?, *e.get(0x1c)?, be32(e, 0x20)?, be32(e, 0x24)?);
            c.active_loop = be32(e, 0x10) == Some(4);
            Some(c)
        })
        .collect()
}

fn read_pco2(body: &[u8]) -> Vec<Cue> {
    entries(body, b"PCP2")
        .into_iter()
        .filter_map(|e| {
            let mut c = cue_at(be32(e, 0x0c)?, *e.get(0x10)?, be32(e, 0x14)?, be32(e, 0x18)?);
            let n = be32(e, 0x28).unwrap_or(0) as usize;
            if let Some(utf16) = e.get(0x2c..0x2c + n) {
                let units: Vec<u16> = utf16.as_chunks::<2>().0.iter().map(|u| u16::from_be_bytes(*u)).take_while(|u| *u != 0).collect();
                c.comment = String::from_utf16_lossy(&units);
            }
            let color = e.get(if c.hot_cue > 0 { 0x2c + n } else { 0x1c }).copied().unwrap_or(0);
            c.color = crate::cue_color::valid(c.hot_cue, color);
            Some(c)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_analysis_reads_back_what_was_written() {
        let mut a = Analysis { preview: (0..400).map(|i| (i % 32) as u8).collect(), color_preview: vec![7; 1200 * 6], ..Default::default() };
        a.three_band_preview = vec![3; 1200 * 3];
        a.beats = vec![
            crate::analysis::Beat { number: 1, tempo: 12800, time_ms: 500 },
            crate::analysis::Beat { number: 2, tempo: 12800, time_ms: 969 },
        ];
        a.detail = vec![9; 150 * 4];
        a.color_detail = vec![0x1234; 150 * 4];
        a.three_band = vec![5; 150 * 4 * 3];
        a.vocal = (0..87).map(|i| i % 5).collect();
        let cues = vec![
            Cue { comment: "Drop".into(), color: 42, ..Cue::point(1, 1500) },
            Cue { loop_end_ms: Some(9000), ..Cue::point(5, 8000) },
            Cue { color: 7, ..Cue::point(0, 300) },
        ];
        let dat = build_dat("/Contents/a.mp3", &a, &cues, 0);
        let ext = build_ext("/Contents/a.mp3", &a, &cues);
        let two = build_2ex("/Contents/a.mp3", &a);
        let (back, mut got) = read_device(&dat, &ext, &two);
        assert_eq!(back.beats.len(), 2);
        assert_eq!((back.beats[1].number, back.beats[1].tempo, back.beats[1].time_ms), (2, 12800, 969));
        assert_eq!(back.detail, a.detail);
        assert_eq!(back.color_detail, a.color_detail);
        assert_eq!(back.three_band, a.three_band);
        assert_eq!(back.wave_gain, Some([80, 100, 100]));
        assert_eq!(back.vocal, a.vocal);
        // The section as rekordbox writes it: its head, then a byte per step, masked.
        let at = two.windows(4).position(|w| w == b"PVDI").unwrap();
        assert_eq!(two[at + 4..at + 0x18], [0, 0, 0, 0x18, 0, 0, 0, 0x18 + 87, 0x80, 0, 4, 0, 0x56, 0x22, 0, 1, 0, 0, 0, 87]);
        assert_eq!((two.len(), two[at + 0x18]), (at + 0x18 + 87, 0x1e));
        // As it stands in rekordbox's own library: not masked.
        let mut plain = two.clone();
        plain[at + 12] = 0;
        plain[at + 0x18..].copy_from_slice(&a.vocal);
        assert_eq!(read_device(&[], &[], &plain).0.vocal, a.vocal);
        let none = build_2ex("/Contents/a.mp3", &Analysis::default());
        assert_eq!(none[none.len() - 12..], [0, 0, 4, 0, 0x56, 0x22, 0, 1, 0, 0, 0, 0]);
        assert_eq!(back.preview, a.preview);
        assert_eq!(back.color_preview, a.color_preview);
        assert_eq!(back.three_band_preview.len(), 1200 * 3);
        got.sort_by_key(|c| (c.hot_cue, c.time_ms));
        assert_eq!(got, vec![cues[2].clone(), cues[0].clone(), cues[1].clone()]);
        // Only the PCOB lists (older exports): hot cues A–C from the DAT, the memory cue.
        let (_, mut old) = read_device(&dat, &[], &[]);
        old.sort_by_key(|c| (c.hot_cue, c.time_ms));
        assert_eq!(old, vec![Cue::point(0, 300), Cue::point(1, 1500)]);
        // Hot cue colour 42 with what it is on players, after the name; memory label 7 (blue).
        let named = ext.windows(10).position(|w| w == b"\0D\0r\0o\0p\0\0").unwrap() + 10;
        assert_eq!(&ext[named..named + 4], &[42, 0xff, 0, 0]);
        let memory = ext.windows(4).rposition(|w| w == b"PCP2").unwrap();
        assert_eq!(&ext[memory + 0x1c..memory + 0x20], &[7, 1, 0, 0]);
        assert!(read_device(b"junk", &[], &[]).1.is_empty());
    }

    #[test]
    fn one_active_loop_per_track_as_rekordbox() {
        let lp = |hot_cue, t| Cue { loop_end_ms: Some(t + 1000), ..Cue::point(hot_cue, t) };
        let mut cues = vec![lp(0, 0), lp(0, 5000), Cue::point(0, 9000), lp(2, 7000)];
        toggle_active_loop(&mut cues, 0, 0);
        assert!(cues[0].active_loop);
        // Another loop takes it over, a hot cue loop too.
        toggle_active_loop(&mut cues, 0, 5000);
        assert_eq!(cues.iter().map(|c| c.active_loop).collect::<Vec<_>>(), [false, true, false, false]);
        toggle_active_loop(&mut cues, 2, 7000);
        assert_eq!(cues.iter().map(|c| c.active_loop).collect::<Vec<_>>(), [false, false, false, true]);
        // A cue that is no loop cannot be one; a second click turns it off.
        toggle_active_loop(&mut cues, 0, 9000);
        assert!(cues[3].active_loop && !cues[2].active_loop);
        toggle_active_loop(&mut cues, 2, 7000);
        assert!(cues.iter().all(|c| !c.active_loop));
    }

    #[test]
    fn folder_hash_matches_rekordbox() {
        assert_eq!(
            anlz_dir("/Contents/Loopmasters/UnknownAlbum/Demo Track 1.mp3"),
            "PIONEER/USBANLZ/P016/0000875E"
        );
        assert_eq!(
            anlz_dir("/Contents/UnknownArtist/UnknownAlbum/NOISE.wav"),
            "PIONEER/USBANLZ/P019/00020AA9"
        );
    }

    /// Sections of a file: (tag, header bytes after the common 12, whole section).
    fn sections(b: &[u8]) -> Vec<(String, Vec<u8>, Vec<u8>)> {
        let be = |o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
        let mut out = Vec::new();
        let mut o = be(4);
        while o + 12 <= b.len() {
            let (lh, lt) = (be(o + 4), be(o + 8));
            out.push((String::from_utf8_lossy(&b[o..o + 4]).into_owned(), b[o + 12..o + lh].to_vec(), b[o..o + lt].to_vec()));
            o += lt;
        }
        out
    }

    /// Layout as rekordbox 7.3 writes it (measured on its exports; rekordcrate 0.3 cannot
    /// read those files, so it is no reference for them).
    #[test]
    fn layout_matches_rekordbox() {
        let a = crate::analysis::tests::synthetic_analysis();
        let mut cues: Vec<Cue> = (1..=8).map(|n| Cue::point(n, n * 1000)).collect();
        cues.push(Cue { hot_cue: 0, time_ms: 500, loop_end_ms: None, comment: "Cue 1".into(), active_loop: false, color: 0 });
        cues.push(Cue::point(0, 9000));

        let dat = sections(&build_dat("/Contents/a.mp3", &a, &cues, 1152 * 10));
        let tags: Vec<&str> = dat.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(tags, ["PPTH", "PVBR", "PQTZ", "PWAV", "PWV2", "PCOB", "PCOB"]);
        let pvbr = &dat[1].2;
        assert_eq!(&pvbr[pvbr.len() - 4..], &(1152u32 * 10).to_be_bytes());
        // Hot cues A–C only, C first, unlinked.
        assert_eq!(dat[5].1, [0, 0, 0, 1, 0, 0, 0, 3, 0xff, 0xff, 0xff, 0xff]);
        let hot: Vec<u8> = dat[5].2[24..].chunks(0x38).map(|e| e[15]).collect();
        assert_eq!(hot, [3, 2, 1]);
        assert_eq!(&dat[5].2[24 + 24..24 + 28], &[0xff; 4]);
        // Memory cues: latest first, linked, header ends with count - 1.
        assert_eq!(dat[6].1, [0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1]);
        let first = &dat[6].2[24..24 + 0x38];
        assert_eq!(&first[24..28], &[0xff, 0xff, 0, 1]);
        assert_eq!(&first[0x20..0x24], &9000u32.to_be_bytes());

        let ext = sections(&build_ext("/Contents/a.mp3", &a, &cues));
        let tags: Vec<&str> = ext.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(&tags[..8], ["PPTH", "PWV3", "PCOB", "PCOB", "PCO2", "PCO2", "PWV5", "PWV4"]);
        // Hot cues D–H in the EXT's PCOB, H first.
        let hot: Vec<u8> = ext[2].2[24..].chunks(0x38).map(|e| e[15]).collect();
        assert_eq!(hot, [8, 7, 6, 5, 4]);
        assert_eq!(ext[3].1, [0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
        // PCP2: 88 bytes without a comment, 100 with "Cue 1"; hot cues carry the default colour.
        let pco2_hot = &ext[4].2;
        assert_eq!(u32::from_be_bytes(pco2_hot[28..32].try_into().unwrap()), 88);
        assert_eq!(&pco2_hot[20 + 16 + 12..20 + 16 + 16], &[0, 1, 0, 0]);
        assert_eq!(&pco2_hot[20 + 88 - 44..20 + 88 - 40], &[0, 0x1a, 0xff, 0]);
        let pco2_mem = &ext[5].2;
        let lens: Vec<u32> = {
            let mut v = Vec::new();
            let mut o = 20;
            while o < pco2_mem.len() {
                let l = u32::from_be_bytes(pco2_mem[o + 8..o + 12].try_into().unwrap());
                v.push(l);
                o += l as usize;
            }
            v
        };
        assert_eq!(lens, [88, 100]);

        let two = sections(&build_2ex("/Contents/a.mp3", &a));
        let tags: Vec<&str> = two.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(tags, ["PPTH", "PWV7", "PWV6", "PWVC", "PVDI"]);
        assert_eq!(two[4].2, [b"PVDI".as_slice(), &[0, 0, 0, 0x18, 0, 0, 0, 0x18, 0, 0, 4, 0, 0x56, 0x22, 0, 1, 0, 0, 0, 0]].concat());
    }
}
