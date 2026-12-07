//! What differs between macOS and Windows: opening and revealing files, the computer's name,
//! a drive's free space, the system font.

use std::path::Path;
use std::process::Command;

/// Open a file, a folder or a web address with the system's default app.
pub fn open(target: impl AsRef<std::ffi::OsStr>) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(target).spawn();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashing up behind the app.
        let _ = Command::new("cmd").args(["/C", "start", ""]).arg(target).creation_flags(0x0800_0000).spawn();
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = Command::new("xdg-open").arg(target).spawn();
}

/// Show a file selected in Finder / Explorer.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(windows)]
    {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        let _ = Command::new("explorer").arg(arg).spawn();
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    if let Some(dir) = path.parent() {
        open(dir);
    }
}

/// What Finder or Explorer is called, for menu items.
pub const FILE_MANAGER: &str = if cfg!(windows) { "Explorer" } else { "Finder" };

/// The name other devices on the network see.
pub fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    {
        Command::new("scutil").args(["--get", "ComputerName"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default()
    }
}

/// (total, free) bytes of the volume holding `path`.
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    Some((fs4::total_space(path).ok()?, fs4::available_space(path).ok()?))
}

/// Fonts behind the sans for symbols it lacks (arrows, ⏏, ✓ …). macOS finds its own.
pub fn symbol_fonts() -> &'static [&'static str] {
    if cfg!(windows) {
        &[r"C:\Windows\Fonts\seguisym.ttf", r"C:\Windows\Fonts\seguiemj.ttf"]
    } else {
        &[]
    }
}

/// The system sans: regular and bold font files, as rekordbox uses them.
pub fn font_files() -> (&'static str, &'static str) {
    if cfg!(windows) {
        (r"C:\Windows\Fonts\arial.ttf", r"C:\Windows\Fonts\arialbd.ttf")
    } else {
        ("/System/Library/Fonts/Supplemental/Arial.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf")
    }
}
