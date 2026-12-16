//! Writes that survive a crash or a drive pulled out right after them.
//!
//! A file is written to a temporary name next to it, flushed to the device, renamed over the
//! old one, and the folder is flushed so the rename itself is kept. A reader then sees the old
//! file or the new one, never a half-written one. The approach follows rbxport's durable
//! publication (chrisle/rbxport, crates/rbl-core/src/durable.rs), written anew here.

use std::fs::File;
use std::io::Write;
use std::path::Path;

/// Replace `path` with `bytes` atomically and durably.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        flush(&f);
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        flush_dir(dir);
    }
    Ok(())
}

/// Push everything written to `f` to the device. On macOS this is `F_FULLFSYNC`, which also
/// empties the drive's own cache; exFAT and some USB drives refuse it, and a plain `fsync`
/// is used then. A flush that fails is not an error: the data was written, only the
/// guarantee is weaker.
fn flush(f: &File) {
    #[cfg(target_os = "macos")]
    if f.sync_all().is_err() {
        use std::os::fd::AsRawFd;
        // SAFETY: fsync on a file descriptor this function borrows for the call.
        unsafe { libc::fsync(f.as_raw_fd()) };
    }
    #[cfg(not(target_os = "macos"))]
    let _ = f.sync_all();
}

/// Make a rename in `dir` durable (Unix; Windows keeps directory entries with the file).
fn flush_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Ask the system to write out everything it still holds in memory for all files (Unix),
/// such as the audio and analysis files an export has just copied, before the databases that
/// point at them are written.
pub fn sync_all_files() {
    #[cfg(target_os = "macos")]
    // SAFETY: sync takes no arguments and cannot fail.
    unsafe {
        libc::sync()
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn replaces_the_file_and_leaves_no_temporary() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("export.pdb");
        std::fs::write(&p, b"old").unwrap();
        super::write(&p, b"new").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["export.pdb"]);
    }
}
