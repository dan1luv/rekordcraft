//! rekordcraft core: collection, analysis and USB export in the Pioneer DJ device format.

pub mod analysis;
pub mod applemusic;
#[doc(hidden)]
pub mod beat;
pub mod cue_color;
pub mod dynamic;
pub mod durable;
pub mod anlz;
pub mod artwork;
pub mod device_import;
pub mod device_settings;
pub mod device_update;
pub mod export;
pub mod intelligent_cue;
pub mod key;
pub mod library;
pub mod loudness;
pub mod masterdb;
pub mod mp3;
pub mod onelib;
pub mod pdb;
pub mod phrase;
pub mod rbbrowse;
pub mod rbkeys;
pub mod rbsync;
pub mod rbxml;
pub mod related;
pub mod smart;
pub mod suggestion;
pub mod tags;
pub mod tidy;
pub mod vocal;
pub mod wave_creator;
#[cfg(windows)]
pub mod windrive;
