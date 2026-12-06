//! Writing edits from the collection back into the audio files' own tags.
//!
//! Each format's tag is split into the fields lofty knows (title, artist …) and the rest
//! (other programs' data, such as cue points other DJ software keeps in ID3 GEOB frames),
//! the known fields are changed, and the two are merged back. Nothing else in the file
//! changes.

use crate::library::Track;
use anyhow::{bail, Context, Result};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::prelude::*;
use lofty::tag::items::Timestamp;
use lofty::tag::Tag;
use std::path::Path;

/// A field of [`Track`] that can be written to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Title,
    Artist,
    Album,
    Genre,
    Label,
    Remixer,
    Composer,
    Key,
    Year,
    Comment,
}

impl Field {
    pub const ALL: [Field; 10] =
        [Field::Title, Field::Artist, Field::Album, Field::Genre, Field::Label, Field::Remixer, Field::Composer, Field::Key, Field::Year, Field::Comment];
}

/// Put the given fields of `t` into the tag of its file. An empty field removes the item.
pub fn write(t: &Track, fields: &[Field]) -> Result<()> {
    if fields.is_empty() {
        return Ok(());
    }
    let path = &t.path;
    let ext = crate::library::extension(path);
    let mut file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let opts = ParseOptions::new();
    match ext.as_str() {
        "mp3" => {
            let mut f = lofty::mpeg::MpegFile::read_from(&mut file, opts)?;
            let tag = edited(f.remove_id3v2(), t, fields);
            f.set_id3v2(tag);
            save(f, path)
        }
        "flac" => {
            let mut f = lofty::flac::FlacFile::read_from(&mut file, opts)?;
            let tag = edited(f.remove_vorbis_comments(), t, fields);
            f.set_vorbis_comments(tag);
            save(f, path)
        }
        "m4a" | "aac" | "mp4" | "alac" => {
            let mut f = lofty::mp4::Mp4File::read_from(&mut file, opts)?;
            let tag = edited(f.remove_ilst(), t, fields);
            f.set_ilst(tag);
            save(f, path)
        }
        "wav" | "wave" => {
            let mut f = lofty::iff::wav::WavFile::read_from(&mut file, opts)?;
            let tag = edited(f.remove_id3v2(), t, fields);
            f.set_id3v2(tag);
            save(f, path)
        }
        "aif" | "aiff" | "aifc" => {
            let mut f = lofty::iff::aiff::AiffFile::read_from(&mut file, opts)?;
            let tag = edited(f.remove_id3v2(), t, fields);
            f.set_id3v2(tag);
            save(f, path)
        }
        _ => bail!("writing tags to .{ext} files is not supported"),
    }
}

fn save(f: impl AudioFile, path: &Path) -> Result<()> {
    f.save_to_path(path, WriteOptions::default()).with_context(|| format!("write tags to {}", path.display()))
}

/// The format's tag (or a new one) with the fields changed and everything else kept.
fn edited<T>(old: Option<T>, t: &Track, fields: &[Field]) -> T
where
    T: SplitTag + Default,
    T::Remainder: MergeTag<Merged = T>,
{
    let (rest, mut tag) = old.unwrap_or_default().split_tag();
    fill(&mut tag, t, fields);
    rest.merge_tag(tag)
}

fn fill(tag: &mut Tag, t: &Track, fields: &[Field]) {
    let text = |tag: &mut Tag, key: ItemKey, v: &str| {
        let v = v.trim();
        if v.is_empty() {
            tag.remove_key(key);
        } else {
            tag.insert_text(key, v.to_string());
        }
    };
    for f in fields {
        match f {
            Field::Title => text(tag, ItemKey::TrackTitle, &t.title),
            Field::Artist => text(tag, ItemKey::TrackArtist, &t.artist),
            Field::Album => text(tag, ItemKey::AlbumTitle, &t.album),
            Field::Genre => text(tag, ItemKey::Genre, &t.genre),
            Field::Label => {
                // ID3's TPUB reads back as Publisher; the collection shows it as the label.
                tag.remove_key(ItemKey::Publisher);
                text(tag, ItemKey::Label, &t.label)
            }
            Field::Remixer => text(tag, ItemKey::Remixer, &t.remixer),
            Field::Composer => text(tag, ItemKey::Composer, &t.composer),
            Field::Key => text(tag, ItemKey::InitialKey, &t.key),
            Field::Comment => text(tag, ItemKey::Comment, &t.comment),
            Field::Year => {
                // Keep a full date when only its year is unchanged.
                if t.year == 0 {
                    tag.remove_date();
                } else if tag.date().is_none_or(|d| d.year != t.year) {
                    tag.set_date(Timestamp { year: t.year, ..Default::default() });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short 16-bit mono WAV file.
    fn wav(path: &Path) {
        let samples = 4410u32;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + samples * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(44_100u32.to_le_bytes());
        b.extend((44_100u32 * 2).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((samples * 2).to_le_bytes());
        for i in 0..samples {
            b.extend((((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn writes_and_keeps_other_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        wav(&path);
        let mut t = crate::library::read_tags(&path);
        t.title = "Первый".into();
        t.artist = "Artist".into();
        t.key = "Am".into();
        t.year = 2021;
        t.label = "Label".into();
        write(&t, &Field::ALL).unwrap();
        let back = crate::library::read_tags(&path);
        assert_eq!((back.title.as_str(), back.artist.as_str(), back.key.as_str(), back.year, back.label.as_str()), ("Первый", "Artist", "Am", 2021, "Label"));
        // Only the title changes; the other fields stay as they are in the file.
        let mut t2 = back.clone();
        t2.title = "Second".into();
        t2.artist = "ignored".into();
        write(&t2, &[Field::Title]).unwrap();
        let back = crate::library::read_tags(&path);
        assert_eq!((back.title.as_str(), back.artist.as_str(), back.key.as_str()), ("Second", "Artist", "Am"));
        // The audio is untouched.
        assert!((back.duration_s - 0.1).abs() < 0.01, "{}", back.duration_s);
        // An emptied field goes away.
        let mut t3 = back.clone();
        t3.label.clear();
        write(&t3, &[Field::Label]).unwrap();
        assert_eq!(crate::library::read_tags(&path).label, "");
    }

    fn syncsafe(n: usize) -> [u8; 4] {
        [((n >> 21) & 0x7f) as u8, ((n >> 14) & 0x7f) as u8, ((n >> 7) & 0x7f) as u8, (n & 0x7f) as u8]
    }

    /// An MP3 with an ID3v2.4 tag holding a title and another program's GEOB frame, then ten
    /// silent MPEG-1 Layer III frames.
    fn mp3(path: &Path, geob: &[u8]) {
        let frame = |id: &[u8], body: &[u8]| {
            let mut f = id.to_vec();
            f.extend(syncsafe(body.len()));
            f.extend([0, 0]);
            f.extend(body);
            f
        };
        let mut g = vec![0u8];
        g.extend(b"application/octet-stream\0\0Serato Markers2\0");
        g.extend(geob);
        let mut frames = frame(b"TIT2", b"\x03Old");
        frames.extend(frame(b"GEOB", &g));
        let mut b = b"ID3\x04\x00\x00".to_vec();
        b.extend(syncsafe(frames.len()));
        b.extend(frames);
        for _ in 0..10 {
            let mut f = vec![0xFF, 0xFB, 0x90, 0x64];
            f.resize(417, 0);
            b.extend(f);
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn mp3_keeps_other_programs_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.mp3");
        let secret = b"cue data from another program";
        mp3(&path, secret);
        let mut t = crate::library::read_tags(&path);
        assert_eq!(t.title, "Old");
        t.title = "New".into();
        t.genre = "Techno".into();
        write(&t, &[Field::Title, Field::Genre]).unwrap();
        let back = crate::library::read_tags(&path);
        assert_eq!((back.title.as_str(), back.genre.as_str()), ("New", "Techno"));
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.windows(secret.len()).any(|w| w == secret), "GEOB frame lost");
        assert!(bytes.windows(4).any(|w| w == [0xFF, 0xFB, 0x90, 0x64]), "audio lost");
    }
}
