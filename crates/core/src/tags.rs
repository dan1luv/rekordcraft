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
    change(&t.path, &|tag| fill(tag, t, fields), &|_| Ok(()))
}

/// Put a detected key into the tag of the file, unless it already has that key in any notation.
/// Returns whether the file was written.
pub fn write_key(path: &Path, key: &str) -> Result<bool> {
    let has = crate::library::read_tags(path).key;
    if !has.is_empty() && crate::key::classic(&has) == crate::key::classic(key) {
        return Ok(false);
    }
    write(&Track { path: path.to_path_buf(), key: key.to_string(), ..Default::default() }, &[Field::Key])?;
    Ok(true)
}

/// Put a picture (a JPEG or PNG file's bytes) into the file's tag as its cover, or take the
/// file's pictures out. Other pictures than a cover stay when a new one comes in.
pub fn write_artwork(path: &Path, picture: Option<&[u8]>) -> Result<()> {
    use lofty::ogg::OggPictureStorage;
    use lofty::picture::{MimeType, Picture, PictureInformation, PictureType};
    let picture = picture
        .map(|bytes| {
            let mime = match image::guess_format(bytes)? {
                image::ImageFormat::Jpeg => MimeType::Jpeg,
                image::ImageFormat::Png => MimeType::Png,
                _ => bail!("not a JPEG or PNG picture"),
            };
            Ok(Picture::unchecked(bytes.to_vec()).pic_type(PictureType::CoverFront).mime_type(mime).build())
        })
        .transpose()?;
    // MP4 has no kinds of pictures: all read as Other.
    let goes = |kind: PictureType| picture.is_none() || matches!(kind, PictureType::CoverFront | PictureType::Other);
    let tag = |tag: &mut Tag| {
        for i in (0..tag.pictures().len()).rev() {
            if goes(tag.pictures()[i].pic_type()) {
                tag.remove_picture(i);
            }
        }
        if let Some(p) = &picture {
            tag.push_picture(p.clone());
        }
    };
    // FLAC keeps its pictures beside the tag, in blocks of their own.
    let flac = |f: &mut lofty::flac::FlacFile| {
        for i in (0..f.pictures().len()).rev() {
            if goes(f.pictures()[i].0.pic_type()) {
                f.remove_picture(i);
            }
        }
        if let Some(p) = &picture {
            f.insert_picture(p.clone(), Some(PictureInformation::from_picture(p).unwrap_or_default()))?;
        }
        Ok(())
    };
    if matches!(crate::library::extension(path).as_str(), "flac" | "fla") {
        change(path, &|_| (), &flac)
    } else {
        change(path, &tag, &|_| Ok(()))
    }
}

/// Change the file's tag with `fill`, or a FLAC file's blocks outside it with `flac`. A WAV or
/// AIFF file without an ID3 tag gets one with the format's own texts in it: the new tag is read
/// instead of them.
fn change(path: &Path, fill: &dyn Fn(&mut Tag), flac: &dyn Fn(&mut lofty::flac::FlacFile) -> Result<()>) -> Result<()> {
    let ext = crate::library::extension(path);
    let mut file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let opts = ParseOptions::new();
    match ext.as_str() {
        "mp3" => {
            let mut f = lofty::mpeg::MpegFile::read_from(&mut file, opts)?;
            let tag = edited(f.remove_id3v2(), fill);
            f.set_id3v2(tag);
            save(f, path)
        }
        "flac" | "fla" => {
            let mut f = lofty::flac::FlacFile::read_from(&mut file, opts)?;
            let tag = edited(f.remove_vorbis_comments(), fill);
            f.set_vorbis_comments(tag);
            flac(&mut f)?;
            save(f, path)
        }
        "m4a" | "aac" | "mp4" | "alac" => {
            let mut f = lofty::mp4::Mp4File::read_from(&mut file, opts)?;
            let tag = edited(f.remove_ilst(), fill);
            f.set_ilst(tag);
            save(f, path)
        }
        "wav" | "wave" => {
            let mut f = lofty::iff::wav::WavFile::read_from(&mut file, opts)?;
            let own = f.riff_info().cloned().map(Tag::from);
            let tag = edited(f.remove_id3v2().or(own.map(Into::into)), fill);
            f.set_id3v2(tag);
            save(f, path)
        }
        "aif" | "aiff" | "aifc" => {
            let mut f = lofty::iff::aiff::AiffFile::read_from(&mut file, opts)?;
            let own = f.text_chunks().cloned().map(Tag::from);
            let tag = edited(f.remove_id3v2().or(own.map(Into::into)), fill);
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
fn edited<T>(old: Option<T>, fill: &dyn Fn(&mut Tag)) -> T
where
    T: SplitTag + Default,
    T::Remainder: MergeTag<Merged = T>,
{
    let (rest, mut tag) = old.unwrap_or_default().split_tag();
    fill(&mut tag);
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

    #[test]
    fn a_detected_key_goes_to_the_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        wav(&path);
        write(&Track { path: path.clone(), title: "Kept".into(), ..Default::default() }, &[Field::Title]).unwrap();
        assert!(write_key(&path, "Am").unwrap());
        let back = crate::library::read_tags(&path);
        assert_eq!((back.key.as_str(), back.title.as_str()), ("Am", "Kept"));
        assert!(!write_key(&path, "Am").unwrap(), "already there");
        write(&Track { path: path.clone(), key: "8A".into(), ..Default::default() }, &[Field::Key]).unwrap();
        assert!(!write_key(&path, "Am").unwrap(), "the same key in another notation");
        assert_eq!(crate::library::read_tags(&path).key, "8A");
        assert!(write_key(&dir.path().join("gone.wav"), "Am").is_err());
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
        // So does a new cover.
        write_artwork(&path, Some(&picture(9, image::ImageFormat::Jpeg))).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.windows(secret.len()).any(|w| w == secret), "GEOB frame lost");
        assert_eq!(crate::library::read_tags(&path).title, "New");
    }

    fn picture(shade: u8, format: image::ImageFormat) -> Vec<u8> {
        let mut b = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3])).write_to(&mut b, format).unwrap();
        b.into_inner()
    }

    /// A FLAC file with a stream header and a comment, and bytes in the place of audio.
    fn flac(path: &Path) {
        let mut b = b"fLaC".to_vec();
        b.extend([0, 0, 0, 34]);
        b.extend([0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0x0A, 0xC4, 0x42, 0xF0, 0, 0, 0, 0]);
        b.extend([0; 16]);
        // A Vorbis comment block: no vendor, one comment.
        let c = b"TITLE=Old";
        b.extend([0x84, 0, 0, (4 + 4 + 4 + c.len()) as u8]);
        b.extend([0, 0, 0, 0, 1, 0, 0, 0, c.len() as u8, 0, 0, 0]);
        b.extend(c);
        b.extend([0xFF, 0xF8].repeat(200));
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn a_new_id3_tag_keeps_the_wav_files_own_texts() {
        let dir = tempfile::tempdir().unwrap();
        for cover in [true, false] {
            let path = dir.path().join(format!("{cover}.wav"));
            wav(&path);
            let mut b = std::fs::read(&path).unwrap();
            b.extend(b"LIST\x1c\0\0\0INFOINAM\x04\0\0\0NameIART\x04\0\0\0Band");
            let len = (b.len() as u32 - 8).to_le_bytes();
            b[4..8].copy_from_slice(&len);
            std::fs::write(&path, b).unwrap();
            let mut t = crate::library::read_tags(&path);
            assert_eq!((t.title.as_str(), t.artist.as_str()), ("Name", "Band"));
            if cover {
                write_artwork(&path, Some(&picture(1, image::ImageFormat::Png))).unwrap();
            } else {
                t.title = "New".into();
                write(&t, &[Field::Title]).unwrap();
            }
            let back = crate::library::read_tags(&path);
            assert_eq!((back.title.as_str(), back.artist.as_str()), (if cover { "Name" } else { "New" }, "Band"));
        }
    }

    #[test]
    fn a_cover_goes_into_the_file_and_out_of_it() {
        use image::ImageFormat::{Jpeg, Png};
        let dir = tempfile::tempdir().unwrap();
        let of = |p: &Path| crate::library::extract_artwork(p);
        for name in ["t.mp3", "t.wav", "t.flac"] {
            let path = dir.path().join(name);
            match name {
                "t.mp3" => mp3(&path, b"x"),
                "t.wav" => wav(&path),
                _ => flac(&path),
            }
            let mut t = crate::library::read_tags(&path);
            t.title = "Kept".into();
            write(&t, &[Field::Title]).unwrap();
            assert_eq!(of(&path), None);
            for (shade, format) in [(10, Jpeg), (200, Png)] {
                let p = picture(shade, format);
                write_artwork(&path, Some(&p)).unwrap();
                assert_eq!(of(&path), Some(p.clone()), "{name}: the picture as it is");
                // The text and the picture leave each other alone.
                assert_eq!(crate::library::read_tags(&path).title, "Kept", "{name}");
                write(&t, &[Field::Title]).unwrap();
                assert_eq!(of(&path), Some(p), "{name}");
            }
            let before = std::fs::read(&path).unwrap();
            assert!(write_artwork(&path, Some(b"GIF89a")).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
            write_artwork(&path, None).unwrap();
            assert_eq!((of(&path), crate::library::read_tags(&path).title.as_str()), (None, "Kept"), "{name}");
        }
    }
}
