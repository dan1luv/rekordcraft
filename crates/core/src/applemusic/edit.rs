//! Editing Music's playlists through AppleScript (`osascript`). Music finds a playlist and a
//! track by persistent ID. Values go to the script as arguments, never into its text.

use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A change to one Music playlist (by persistent ID).
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Add library tracks at the end.
    Append { playlist: String, tracks: Vec<String> },
    /// Add files at the end; a file not in Music yet joins its library.
    AddFiles { playlist: String, paths: Vec<PathBuf> },
    /// Take tracks out by 0-based position, each with the pid expected there; nothing is
    /// removed when Music's list no longer matches. They stay in the library.
    RemoveAt { playlist: String, at: Vec<(usize, String)> },
    /// Put the playlist's tracks in this order (Music's `move` does nothing, so the list is
    /// cleared and filled again). Music refuses a track whose file is missing: send this
    /// only when every file of the playlist exists, or the playlist loses those tracks.
    Rewrite { playlist: String, tracks: Vec<String> },
}

impl Edit {
    pub fn playlist(&self) -> &str {
        match self {
            Edit::Append { playlist, .. } | Edit::AddFiles { playlist, .. } | Edit::RemoveAt { playlist, .. } | Edit::Rewrite { playlist, .. } => playlist,
        }
    }
}

const COMMON: &str = r#"
on pl(pid)
  tell application "Music" to return (first user playlist whose persistent ID is pid)
end pl
on tr(pid)
  tell application "Music" to return (first track of library playlist 1 whose persistent ID is pid)
end tr
on ids(p)
  set AppleScript's text item delimiters to linefeed
  tell application "Music" to return (persistent ID of every track of p) as text
end ids
"#;

const APPEND: &str = r#"
on run argv
  set p to pl(item 1 of argv)
  tell application "Music"
    repeat with i from 2 to count of argv
      duplicate my tr(item i of argv) to p
    end repeat
  end tell
  return ids(p)
end run
"#;

const ADD_FILES: &str = r#"
on run argv
  set p to pl(item 1 of argv)
  tell application "Music"
    repeat with i from 2 to count of argv
      add (POSIX file (item i of argv)) to p
    end repeat
  end tell
  return ids(p)
end run
"#;

const REMOVE_AT: &str = r#"
on run argv
  set p to pl(item 1 of argv)
  tell application "Music"
    repeat with i from 2 to count of argv by 2
      set n to (item i of argv) as integer
      if n > (count of tracks of p) then error "the playlist changed in Music; refresh and try again"
      if (persistent ID of track n of p) is not (item (i + 1) of argv) then error "the playlist changed in Music; refresh and try again"
    end repeat
    repeat with i from 2 to count of argv by 2
      delete track ((item i of argv) as integer) of p
    end repeat
  end tell
  return ids(p)
end run
"#;

const REWRITE: &str = r#"
on run argv
  set p to pl(item 1 of argv)
  tell application "Music"
    delete every track of p
    repeat with i from 2 to count of argv
      duplicate my tr(item i of argv) to p
    end repeat
  end tell
  return ids(p)
end run
"#;

const TRACKS: &str = r#"
on run argv
  return ids(pl(item 1 of argv))
end run
"#;

/// How long one script may run before it is stopped.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Apply the change and return the playlist's tracks as Music has them afterwards. A
/// failed rewrite tries to put the old order back.
pub fn run(edit: &Edit) -> Result<Vec<String>> {
    let Edit::Rewrite { playlist, tracks: new } = edit else {
        let (script, args) = script(edit);
        return osascript(script, &args);
    };
    let old = tracks(playlist)?;
    check_same_tracks(&old, new)?;
    let (script, args) = script(edit);
    let Err(e) = osascript(script, &args) else {
        return tracks(playlist);
    };
    let restore = Edit::Rewrite {
        playlist: playlist.clone(),
        tracks: old,
    };
    let (script, args) = self::script(&restore);
    match osascript(script, &args) {
        Ok(_) => Err(e.context("the old order was put back")),
        Err(r) => Err(e.context(format!("putting the old order back failed too: {r:#}"))),
    }
}

/// A reorder must hold exactly Music's current tracks: anything else means the playlist
/// changed in Music since it was read, and rewriting it would lose or add tracks.
fn check_same_tracks(music: &[String], new: &[String]) -> Result<()> {
    let mut a = music.to_vec();
    let mut b = new.to_vec();
    a.sort();
    b.sort();
    if a != b {
        bail!("the playlist changed in Music; refresh and try again");
    }
    Ok(())
}

/// The playlist's track pids in Music's order.
pub fn tracks(playlist: &str) -> Result<Vec<String>> {
    let args = vec![playlist.to_string()];
    osascript(TRACKS, &args)
}

/// The script and its arguments for a change. Positions become 1-based and run from the
/// last, so earlier deletions do not shift later ones.
fn script(edit: &Edit) -> (&'static str, Vec<String>) {
    let mut args = vec![edit.playlist().to_string()];
    let script = match edit {
        Edit::Append { tracks, .. } => {
            args.extend(tracks.iter().cloned());
            APPEND
        }
        Edit::AddFiles { paths, .. } => {
            args.extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
            ADD_FILES
        }
        Edit::RemoveAt { at, .. } => {
            let mut sorted = at.clone();
            sorted.sort_unstable_by_key(|x| std::cmp::Reverse(x.0));
            sorted.dedup_by_key(|x| x.0);
            for (i, pid) in sorted {
                args.push((i + 1).to_string());
                args.push(pid);
            }
            REMOVE_AT
        }
        Edit::Rewrite { tracks, .. } => {
            args.extend(tracks.iter().cloned());
            REWRITE
        }
    };
    (script, args)
}

fn osascript(script: &str, args: &[String]) -> Result<Vec<String>> {
    let mut cmd = Command::new("/usr/bin/osascript");
    cmd.arg("-").args(args);
    let text = format!("{COMMON}{script}");
    let out = run_piped(cmd, &text)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(music_error(&err));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let pids = pid_lines(&text);
    Ok(pids)
}

/// Run `cmd` with `input` on stdin, stopping it after [`TIMEOUT`]. Both pipes are read while
/// it runs: a full pipe (~64 KB, a playlist of ~3800 tracks) would block it until the timeout.
fn run_piped(mut cmd: Command, input: &str) -> Result<Output> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not start {}", cmd.get_program().to_string_lossy()))?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    child.stdin.take().context("stdin")?.write_all(input.as_bytes())?;

    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Music did not answer in {} s", TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    let out = Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    };
    Ok(out)
}

/// Read a child's pipe to the end on its own thread.
fn drain(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    })
}

fn pid_lines(out: &str) -> Vec<String> {
    out.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

fn music_error(stderr: &str) -> anyhow::Error {
    if stderr.contains("-1743") {
        return anyhow!("rekordcraft may not control Music. Allow it in System Settings › Privacy & Security › Automation.");
    }
    anyhow!("Music: {}", stderr.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn output_larger_than_the_pipe_buffer_does_not_block() {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg("head -c 200000 /dev/zero | tr '\\0' a");
        let start = Instant::now();
        let out = run_piped(cmd, "").unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 200_000);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn remove_positions_become_one_based_from_the_last_with_their_pid() {
        let e = Edit::RemoveAt {
            playlist: "P".into(),
            at: vec![(0, "A".into()), (4, "E".into()), (2, "C".into()), (4, "E".into())],
        };
        let (s, args) = script(&e);
        assert_eq!(s, REMOVE_AT);
        assert_eq!(args, ["P", "5", "E", "3", "C", "1", "A"]);
    }

    #[test]
    fn reorder_must_hold_musics_tracks() {
        let v = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
        assert!(check_same_tracks(&v("ABA"), &v("AAB")).is_ok());
        assert!(check_same_tracks(&v("ABC"), &v("AB")).is_err(), "a track would be lost");
        assert!(check_same_tracks(&v("AB"), &v("ABB")).is_err());
    }

    #[test]
    fn values_go_as_arguments() {
        let e = Edit::AddFiles {
            playlist: "P".into(),
            paths: vec!["/a/\"quoted\" b.mp3".into()],
        };
        let (s, args) = script(&e);
        assert_eq!(s, ADD_FILES);
        assert_eq!(args, ["P", "/a/\"quoted\" b.mp3"]);
        assert!(!s.contains("quoted"));
        let e = Edit::Rewrite {
            playlist: "P".into(),
            tracks: vec!["B".into(), "A".into()],
        };
        assert_eq!(script(&e), (REWRITE, vec!["P".to_string(), "B".into(), "A".into()]));
    }

    #[test]
    fn output_lines_become_pids_and_errors_are_explained() {
        assert_eq!(pid_lines("A1\nB2\n\n"), ["A1", "B2"]);
        assert!(pid_lines("\n").is_empty());
        let e = music_error("execution error: Not authorized to send Apple events to Music. (-1743)");
        assert!(e.to_string().contains("Automation"));
        assert_eq!(music_error(" boom \n").to_string(), "Music: boom");
    }

    /// Edits a temporary Music playlist on the machine running the tests, then deletes it:
    /// `cargo test -- --ignored`. Needs at least 3 library tracks whose files exist.
    #[test]
    #[ignore]
    fn edits_a_real_music_playlist() {
        let am = super::super::read().unwrap();
        let ok: Vec<String> = am.all.iter().filter(|p| am.tracks[*p].available).take(3).cloned().collect();
        assert_eq!(ok.len(), 3, "need 3 tracks with files");
        let made = Command::new("/usr/bin/osascript")
            .args(["-e", r#"tell application "Music" to get persistent ID of (make new user playlist with properties {name:"rekordcraft-test"})"#])
            .output()
            .unwrap();
        let pl = String::from_utf8_lossy(&made.stdout).trim().to_string();
        let result = std::panic::catch_unwind(|| {
            let append = Edit::Append {
                playlist: pl.clone(),
                tracks: ok.clone(),
            };
            assert_eq!(run(&append).unwrap(), ok);
            let rev: Vec<String> = ok.iter().rev().cloned().collect();
            let rewrite = Edit::Rewrite {
                playlist: pl.clone(),
                tracks: rev.clone(),
            };
            assert_eq!(run(&rewrite).unwrap(), rev);
            let stale = Edit::RemoveAt {
                playlist: pl.clone(),
                at: vec![(1, rev[0].clone())],
            };
            assert!(run(&stale).is_err(), "a wrong pid removes nothing");
            let remove = Edit::RemoveAt {
                playlist: pl.clone(),
                at: vec![(1, rev[1].clone())],
            };
            assert_eq!(run(&remove).unwrap(), [rev[0].clone(), rev[2].clone()]);
            let lost = Edit::Rewrite {
                playlist: pl.clone(),
                tracks: vec![rev[0].clone()],
            };
            assert!(run(&lost).is_err(), "a rewrite that drops a track is refused");
            let file = Edit::AddFiles {
                playlist: pl.clone(),
                paths: vec![am.tracks[&ok[1]].path.clone()],
            };
            assert_eq!(run(&file).unwrap(), [rev[0].clone(), rev[2].clone(), ok[1].clone()]);
        });
        let script = format!(r#"tell application "Music" to delete (every user playlist whose persistent ID is "{pl}")"#);
        Command::new("/usr/bin/osascript").args(["-e", &script]).status().unwrap();
        assert!(result.is_ok());
    }
}
